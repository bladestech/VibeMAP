//! Chunk decoding (Java Edition 1.18+ / 26.x chunk NBT) into a lazily-resolved view.
//!
//! Relevant NBT (root compound):
//! - `DataVersion: Int`, `xPos/zPos/yPos: Int`, `Status: String` ("minecraft:full" renders)
//! - `sections: List<Compound>` each with `Y: Byte`,
//!   `block_states: { palette: List<{Name: String, Properties?: Compound}>, data?: LongArray }`,
//!   `biomes: { palette: List<String>, data?: LongArray }`.
//!   Missing `data` means every entry is palette[0].
//! - `Heightmaps: { WORLD_SURFACE: LongArray(37), ... }` 9 bits per entry, index `x + z*16`,
//!   value = (top non-air y + 1) − min_y; 0 = no blocks in column.
//!
//! Packed arrays never span longs: entries_per_long = 64 / bits;
//! index i → long i / epl, shift (i % epl) * bits.
//! Block bits = max(4, ceil_log2(palette_len)); biome bits = ceil_log2(palette_len) (0 when len 1).
//! Block index within section = (y & 15) << 8 | z << 4 | x. Biome cell index = (y>>2 & 3) << 4 | (z>>2) << 2 | (x>>2).
//!
//! Decoding is one structural pass over the NBT: every payload is read once, and sections are
//! descended into during that pass. For each section it records where the palette names and the
//! packed longs sit inside the chunk's own copy of the NBT. Nothing is interned and no long array
//! is byte-swapped until a section is first read through `block`, `biome` or `section_*`. A
//! resolved section's buffers are recycled on the next decode.
#![forbid(unsafe_code)]

use rustc_hash::FxHashMap;
use std::cell::{OnceCell, RefCell};
use std::sync::Arc;
use thiserror::Error;
use vibemap_nbt::{LongArray, NbtError, TagType, skip_payload};
use vibemap_palette::{BiomeId, BlockId, Palette};

#[derive(Debug, Error)]
pub enum WorldError {
    #[error("nbt: {0}")]
    Nbt(#[from] vibemap_nbt::NbtError),
    #[error("malformed chunk: {0}")]
    Malformed(&'static str),
}

pub type Result<T> = std::result::Result<T, WorldError>;

/// Number of entries in a section's block-state grid (16×16×16).
const BLOCK_ENTRIES: usize = 4096;
/// Number of entries in a section's biome grid (4×4×4 cells).
const BIOME_ENTRIES: usize = 64;
/// Longs in a WORLD_SURFACE heightmap: 256 entries × 9 bits, 7 per long.
const HEIGHTMAP_LONGS: usize = 37;

/// Decoder for chunk NBT. Holds the palette; name caches and buffers live in each `Chunk`.
/// Create one per worker thread.
pub struct ChunkDecoder {
    palette: Arc<Palette>,
}

impl ChunkDecoder {
    pub fn new(palette: Arc<Palette>) -> Self {
        Self { palette }
    }

    /// Decode chunk NBT bytes (already decompressed). The bytes are copied into the chunk's own
    /// reused buffer, so `nbt` may be any scratch slice. Sections resolve lazily on first access.
    /// Returns Ok(false) if the chunk is not fully generated (Status != full); `chunk` is then
    /// unspecified and must not be used.
    pub fn decode(&mut self, nbt: &[u8], chunk: &mut Chunk) -> Result<bool> {
        chunk.raw.clear();
        chunk.raw.extend_from_slice(nbt);
        self.finish(chunk)
    }

    /// Same as [`decode`](Self::decode) without the copy: the buffers are swapped, so `nbt` gets
    /// the chunk's previous buffer back and its contents afterwards are unspecified.
    pub fn decode_owned(&mut self, nbt: &mut Vec<u8>, chunk: &mut Chunk) -> Result<bool> {
        std::mem::swap(&mut chunk.raw, nbt);
        self.finish(chunk)
    }

    fn finish(&mut self, chunk: &mut Chunk) -> Result<bool> {
        // Parse from a detached buffer so section spans can borrow it while `chunk` is mutated.
        let raw = std::mem::take(&mut chunk.raw);
        let indexed = self.index(&raw, chunk);
        chunk.raw = raw;
        match indexed? {
            None => Ok(false),
            Some(true) => Ok(true),
            Some(false) => {
                // Heightmap missing or malformed: scan the columns (this may resolve sections).
                chunk.surface = chunk.scan_surface();
                chunk.surface_computed = true;
                Ok(true)
            }
        }
    }

    /// Reads the chunk in one pass and records every section. `Ok(None)` means not full;
    /// `Ok(Some(surface_ok))` otherwise.
    fn index(&mut self, raw: &[u8], chunk: &mut Chunk) -> Result<Option<bool>> {
        let (tag, rest) = u8_at(raw)?;
        if tag != TagType::Compound as u8 {
            return Err(WorldError::Nbt(NbtError::RootNotCompound));
        }
        let (_, body) = name_at(rest)?;
        let base = raw.as_ptr() as usize;

        if chunk.palette.as_ref().is_none_or(|p| !Arc::ptr_eq(p, &self.palette)) {
            // Name caches map names to ids of one palette instance only.
            chunk.palette = Some(Arc::clone(&self.palette));
            let names = chunk.names.get_mut();
            names.blocks.clear();
            names.biomes.clear();
        }
        chunk.recycle_sections();

        let mut full: Option<bool> = None;
        let mut x_pos = None;
        let mut z_pos = None;
        let mut y_pos = None;
        let mut data_version = 0;
        let mut heightmap: Option<&[u8]> = None;
        // Bitmask of root fields we need; once all 7 are seen we can skip trailing root fields
        // (structures, block_entities, ticks, etc.).
        let mut seen = 0u8;
        const ALL_SEEN: u8 = 0b0111_1111;
        // Sections are written in encounter order into `chunk.sections[..used]`.
        let mut used = 0usize;
        let mut d = body;
        loop {
            let (t, rest) = u8_at(d)?;
            if t == TagType::End as u8 {
                break;
            }
            let tag = TagType::from_u8(t)?;
            let (name, p) = name_at(rest)?;
            d = match name {
                b"DataVersion" => {
                    data_version = int_payload(tag, p).unwrap_or(0);
                    seen |= 1 << 0;
                    skip(tag, p)?
                }
                b"xPos" => {
                    x_pos = int_payload(tag, p);
                    seen |= 1 << 1;
                    skip(tag, p)?
                }
                b"zPos" => {
                    z_pos = int_payload(tag, p);
                    seen |= 1 << 2;
                    skip(tag, p)?
                }
                b"yPos" => {
                    y_pos = int_payload(tag, p);
                    seen |= 1 << 3;
                    skip(tag, p)?
                }
                b"Status" => {
                    seen |= 1 << 4;
                    if tag == TagType::String {
                        let (s, rest) = name_at(p)?;
                        let is_full = is_full_status(s);
                        full = Some(is_full);
                        if !is_full {
                            return Ok(None);
                        }
                        rest
                    } else {
                        full = None;
                        skip(tag, p)?
                    }
                }
                b"sections" if tag == TagType::List => {
                    seen |= 1 << 5;
                    let (elem, len, mut list) = list_header(p)?;
                    for _ in 0..len {
                        list = if elem == TagType::Compound {
                            section_at(list, base, &mut chunk.sections, &mut used)?
                        } else {
                            skip(elem, list)?
                        };
                    }
                    list
                }
                b"Heightmaps" if tag == TagType::Compound => {
                    seen |= 1 << 6;
                    compound_entries(p, |t2, n2, p2| {
                        if n2 == b"WORLD_SURFACE" && t2 == TagType::LongArray {
                            let (bytes, _, rest) = long_array(p2)?;
                            heightmap = Some(bytes);
                            return Ok(rest);
                        }
                        skip(t2, p2)
                    })?
                }
                _ => skip(tag, p)?,
            };
            if seen == ALL_SEEN {
                break;
            }
        }

        if full != Some(true) {
            return Ok(None);
        }
        let (Some(cx), Some(cz)) = (x_pos, z_pos) else {
            return Err(WorldError::Malformed("missing xPos/zPos"));
        };

        // Order by Y, keep the last of any duplicate Y, and make the range contiguous.
        // Fast path: vanilla chunks are already contiguous and ascending from `min_section`.
        chunk.sections.truncate(used);
        let fast_min = y_pos.or_else(|| chunk.sections.first().map(|s| i32::from(s.y))).unwrap_or(-4);
        if !(-128..=127).contains(&fast_min) {
            return Err(WorldError::Malformed("yPos out of range"));
        }
        let already_contiguous = !chunk.sections.is_empty()
            && chunk.sections.iter().enumerate().all(|(i, s)| i32::from(s.y) == fast_min + i as i32);
        let min_section = if already_contiguous {
            fast_min
        } else {
            chunk.sections.sort_by_key(|s| s.y);
            chunk.sections.dedup_by(|later, kept| {
                if later.y == kept.y {
                    std::mem::swap(later, kept);
                    true
                } else {
                    false
                }
            });
            let lo = chunk.sections.first().map(|s| i32::from(s.y));
            let ms = y_pos.or(lo).unwrap_or(-4);
            if !(-128..=127).contains(&ms) {
                return Err(WorldError::Malformed("yPos out of range"));
            }
            chunk.sections.retain(|s| i32::from(s.y) >= ms);
            if let Some(top) = chunk.sections.last().map(|s| i32::from(s.y)) {
                for (i, y) in (ms..=top).enumerate() {
                    if !chunk.sections.get(i).is_some_and(|s| i32::from(s.y) == y) {
                        chunk.sections.insert(i, Section { y: y as i8, ..Section::default() });
                    }
                }
            }
            ms
        };

        chunk.data_version = data_version;
        chunk.cx = cx;
        chunk.cz = cz;
        chunk.min_section = min_section;

        let mut surface_ok = false;
        if let Some(bytes) = heightmap.filter(|b| b.len() == HEIGHTMAP_LONGS * 8) {
            let la = LongArray(bytes);
            let min_y = chunk.min_y();
            for (i, s) in chunk.surface.iter_mut().enumerate() {
                let v = (la.get_u64(i / 7) >> ((i % 7) * 9)) & 0x1FF;
                *s = v as i32 + min_y;
            }
            surface_ok = true;
        }
        chunk.surface_computed = !surface_ok;
        Ok(Some(surface_ok))
    }
}

// ---- single-pass NBT cursor ----
//
// Each helper returns the value it read and the bytes after it. Payloads that are not needed are
// skipped with `skip_payload`; the rest is descended into exactly once.

#[inline]
fn take(d: &[u8], n: usize) -> Result<(&[u8], &[u8])> {
    if d.len() < n {
        return Err(WorldError::Nbt(NbtError::Eof));
    }
    Ok(d.split_at(n))
}

#[inline]
fn u8_at(d: &[u8]) -> Result<(u8, &[u8])> {
    let (h, r) = take(d, 1)?;
    Ok((h.first().copied().unwrap_or(0), r))
}

#[inline]
fn i32_at(d: &[u8]) -> Result<(i32, &[u8])> {
    let (h, r) = take(d, 4)?;
    Ok((<[u8; 4]>::try_from(h).map_or(0, i32::from_be_bytes), r))
}

/// A `u16`-length-prefixed name or string payload.
#[inline]
fn name_at(d: &[u8]) -> Result<(&[u8], &[u8])> {
    let (h, r) = take(d, 2)?;
    let n = <[u8; 2]>::try_from(h).map_or(0, |b| usize::from(u16::from_be_bytes(b)));
    take(r, n)
}

/// Element type, element count and body of a list payload. Empty lists carry `End`; negative
/// counts are treated as zero.
#[inline]
fn list_header(d: &[u8]) -> Result<(TagType, usize, &[u8])> {
    let (e, rest) = u8_at(d)?;
    let elem = TagType::from_u8(e)?;
    let (n, body) = i32_at(rest)?;
    let len = if elem == TagType::End || n <= 0 { 0 } else { n as usize };
    Ok((elem, len, body))
}

/// Visits the entries of a compound payload up to its End tag and returns the bytes after it.
/// `visit` receives (tag, name, payload) and must return the bytes after that payload, either by
/// descending into it or by skipping it.
#[inline]
fn compound_entries<'a>(
    mut d: &'a [u8],
    mut visit: impl FnMut(TagType, &'a [u8], &'a [u8]) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    loop {
        let (t, rest) = u8_at(d)?;
        if t == TagType::End as u8 {
            return Ok(rest);
        }
        let tag = TagType::from_u8(t)?;
        let (name, payload) = name_at(rest)?;
        d = visit(tag, name, payload)?;
    }
}

/// Bytes after one payload of `tag`, without visiting it.
#[inline]
fn skip(tag: TagType, d: &[u8]) -> Result<&[u8]> {
    skip_payload(tag, d).map_err(WorldError::Nbt)
}

/// Integer tag (Byte/Short/Int/Long) widened to i32, if it fits.
#[inline]
fn int_payload(tag: TagType, p: &[u8]) -> Option<i32> {
    match tag {
        TagType::Byte => p.first().map(|&b| i32::from(b as i8)),
        TagType::Short => <[u8; 2]>::try_from(p.get(..2)?).ok().map(|b| i32::from(i16::from_be_bytes(b))),
        TagType::Int => <[u8; 4]>::try_from(p.get(..4)?).ok().map(i32::from_be_bytes),
        TagType::Long => <[u8; 8]>::try_from(p.get(..8)?).ok().and_then(|b| i32::try_from(i64::from_be_bytes(b)).ok()),
        _ => None,
    }
}

/// LongArray payload: (data bytes, element count, bytes after).
#[inline]
fn long_array(d: &[u8]) -> Result<(&[u8], usize, &[u8])> {
    let (n, body) = i32_at(d)?;
    let n = usize::try_from(n).map_err(|_| WorldError::Nbt(NbtError::Eof))?;
    let (bytes, rest) = take(body, n.checked_mul(8).ok_or(WorldError::Nbt(NbtError::Eof))?)?;
    Ok((bytes, n, rest))
}

/// One element of the `sections` list (a compound payload). Writes into `sections[*used]` and
/// advances `used` when the section has a Y. Records only the raw byte spans of `block_states`
/// and `biomes` compounds so untouched underground/sky sections never parse their palettes.
fn section_at<'a>(d: &'a [u8], base: usize, sections: &mut Vec<Section>, used: &mut usize) -> Result<&'a [u8]> {
    if *used == sections.len() {
        sections.push(Section::default());
    }
    let sec = &mut sections[*used];
    sec.src.clear();
    let mut y = None;
    let rest = compound_entries(d, |t, n, p| match n {
        b"Y" => {
            y = int_payload(t, p);
            skip(t, p)
        }
        b"block_states" if t == TagType::Compound => {
            let after = skip(t, p)?;
            let slice_len = (after.as_ptr() as usize) - (p.as_ptr() as usize);
            sec.src.block_states = Some(span_of(base, &p[..slice_len])?);
            Ok(after)
        }
        b"biomes" if t == TagType::Compound => {
            let after = skip(t, p)?;
            let slice_len = (after.as_ptr() as usize) - (p.as_ptr() as usize);
            sec.src.biomes = Some(span_of(base, &p[..slice_len])?);
            Ok(after)
        }
        _ => skip(t, p),
    })?;
    if let Some(y8) = y.and_then(|v| i8::try_from(v).ok()) {
        sec.y = y8;
        *used += 1;
    }
    Ok(rest)
}

/// Parses a `block_states` compound directly into a resolved [`BlockStates`].
fn parse_block_states(
    d: &[u8],
    palette: Option<&Palette>,
    cache: &mut FxHashMap<Box<[u8]>, BlockId>,
    out: &mut BlockStates,
) -> Result<()> {
    out.palette.clear();
    out.bits = 0;
    out.data.clear();
    let mut data: Option<(&[u8], usize)> = None;
    compound_entries(d, |t, n, p| match n {
        b"palette" if t == TagType::List => block_palette_resolved(p, palette, cache, &mut out.palette),
        b"data" if t == TagType::LongArray => {
            let (bytes, count, rest) = long_array(p)?;
            data = Some((bytes, count));
            Ok(rest)
        }
        _ => skip(t, p),
    })?;
    if out.palette.is_empty() {
        out.palette.push(BlockId::AIR);
    }
    let bits = packed_bits(out.palette.len(), 4);
    if let Some((bytes, count)) = data
        && bits > 0
        && count == expected_longs(bits, BLOCK_ENTRIES)
    {
        out.bits = bits;
        out.data.extend(bytes.as_chunks::<8>().0.iter().map(|c| u64::from_be_bytes(*c)));
    }
    Ok(())
}

/// Parses a `biomes` compound directly into a resolved [`Biomes`].
fn parse_biomes(
    d: &[u8],
    palette: Option<&Palette>,
    cache: &mut FxHashMap<Box<[u8]>, BiomeId>,
    out: &mut Biomes,
) -> Result<()> {
    out.palette.clear();
    out.bits = 0;
    out.data.clear();
    let mut data: Option<(&[u8], usize)> = None;
    compound_entries(d, |t, n, p| match n {
        b"palette" if t == TagType::List => biome_palette_resolved(p, palette, cache, &mut out.palette),
        b"data" if t == TagType::LongArray => {
            let (bytes, count, rest) = long_array(p)?;
            data = Some((bytes, count));
            Ok(rest)
        }
        _ => skip(t, p),
    })?;
    if out.palette.is_empty() {
        out.palette.push(BiomeId::PLAINS);
    }
    let bits = packed_bits(out.palette.len(), 1);
    if let Some((bytes, count)) = data
        && bits > 0
        && count == expected_longs(bits, BIOME_ENTRIES)
    {
        out.bits = bits;
        out.data.extend(bytes.as_chunks::<8>().0.iter().map(|c| u64::from_be_bytes(*c)));
    }
    Ok(())
}

#[inline]
fn strip_block_props(name: &[u8]) -> &[u8] {
    name.iter().position(|&ch| ch == b'[').map_or(name, |i| &name[..i])
}

/// Block palette list resolved straight to global [`BlockId`]s.
fn block_palette_resolved<'a>(
    d: &'a [u8],
    palette: Option<&Palette>,
    cache: &mut FxHashMap<Box<[u8]>, BlockId>,
    out: &mut Vec<BlockId>,
) -> Result<&'a [u8]> {
    let (elem, len, mut body) = list_header(d)?;
    for _ in 0..len {
        match elem {
            TagType::String => {
                let (s, rest) = name_at(body)?;
                let id = palette.map_or(BlockId::AIR, |p| cached_block(cache, p, strip_block_props(s)));
                out.push(id);
                body = rest;
            }
            TagType::Compound => {
                let mut name: Option<&[u8]> = None;
                let mut decided = false;
                body = compound_entries(body, |t, n, p| {
                    if !decided && matches!(n, b"id" | b"Name" | b"") {
                        decided = true;
                        if t == TagType::String {
                            let (s, rest) = name_at(p)?;
                            name = Some(strip_block_props(s));
                            return Ok(rest);
                        }
                    }
                    skip(t, p)
                })?;
                let id = match (palette, name) {
                    (Some(p), Some(n)) => cached_block(cache, p, n),
                    _ => BlockId::AIR,
                };
                out.push(id);
            }
            _ => {
                body = skip(elem, body)?;
                out.push(BlockId::AIR);
            }
        }
    }
    Ok(body)
}

/// Biome palette list resolved straight to global [`BiomeId`]s.
fn biome_palette_resolved<'a>(
    d: &'a [u8],
    palette: Option<&Palette>,
    cache: &mut FxHashMap<Box<[u8]>, BiomeId>,
    out: &mut Vec<BiomeId>,
) -> Result<&'a [u8]> {
    let (elem, len, mut body) = list_header(d)?;
    for _ in 0..len {
        if elem == TagType::String {
            let (s, rest) = name_at(body)?;
            let id = palette.map_or(BiomeId::PLAINS, |p| cached_biome(cache, p, s));
            out.push(id);
            body = rest;
        } else {
            body = skip(elem, body)?;
            out.push(BiomeId::PLAINS);
        }
    }
    Ok(body)
}

/// Byte range of `sub` inside the buffer that starts at `base`.
#[inline]
fn span_of(base: usize, sub: &[u8]) -> Result<Span> {
    let start = (sub.as_ptr() as usize)
        .checked_sub(base)
        .and_then(|s| u32::try_from(s).ok())
        .ok_or(WorldError::Malformed("nbt slice outside chunk buffer"))?;
    let len = u32::try_from(sub.len()).map_err(|_| WorldError::Malformed("nbt slice too long"))?;
    Ok(Span { start, len })
}

/// The bytes of a span in `raw`, or None for an out-of-range span.
#[inline]
fn span_bytes(raw: &[u8], sp: Span) -> Option<&[u8]> {
    let start = sp.start as usize;
    raw.get(start..start.checked_add(sp.len as usize)?)
}

/// Interns a block name through the chunk's cache.
fn cached_block(cache: &mut FxHashMap<Box<[u8]>, BlockId>, palette: &Palette, name: &[u8]) -> BlockId {
    if let Some(&id) = cache.get(name) {
        return id;
    }
    let id = match std::str::from_utf8(name) {
        Ok(s) => palette.block(s),
        Err(_) => palette.block(&String::from_utf8_lossy(name)),
    };
    cache.insert(name.into(), id);
    id
}

/// Interns a biome name through the chunk's cache.
fn cached_biome(cache: &mut FxHashMap<Box<[u8]>, BiomeId>, palette: &Palette, name: &[u8]) -> BiomeId {
    if let Some(&id) = cache.get(name) {
        return id;
    }
    let id = match std::str::from_utf8(name) {
        Ok(s) => palette.biome(s),
        Err(_) => palette.biome(&String::from_utf8_lossy(name)),
    };
    cache.insert(name.into(), id);
    id
}

fn is_full_status(s: &[u8]) -> bool {
    matches!(s, b"minecraft:full" | b"full")
}

/// Bits per entry for a palette of `len` entries: 0 for single-entry palettes, otherwise
/// max(`min`, ceil_log2(len)). Returns 0 (treated as corrupt, all palette[0]) when > 16.
#[inline]
fn packed_bits(len: usize, min: u8) -> u8 {
    if len <= 1 {
        return 0;
    }
    let log2 = (usize::BITS - (len - 1).leading_zeros()) as u8;
    let bits = log2.max(min);
    if bits > 16 { 0 } else { bits }
}

/// Number of longs needed for `entries` values of `bits` bits each (entries never span longs).
#[inline]
fn expected_longs(bits: u8, entries: usize) -> usize {
    let per_long = 64 / bits as usize;
    entries.div_ceil(per_long)
}

/// Block-state grid of one section, palette resolved to global ids and packed data as native u64.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct BlockStates {
    /// Local palette resolved to global ids. Never empty.
    pub palette: Vec<BlockId>,
    /// Bits per entry; 0 means every entry is `palette[0]`.
    pub bits: u8,
    /// Packed longs, already byte-swapped.
    pub data: Vec<u64>,
}

/// Biome grid of one section (4×4×4 cells), resolved like [`BlockStates`].
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Biomes {
    /// Local palette resolved to global ids. Never empty.
    pub palette: Vec<BiomeId>,
    pub bits: u8,
    pub data: Vec<u64>,
}

/// A byte range in `Chunk::raw`.
#[derive(Clone, Copy, Debug, Default)]
struct Span {
    start: u32,
    len: u32,
}

/// Where a section's unresolved `block_states` and `biomes` compounds live in `Chunk::raw`.
#[derive(Clone, Copy, Default)]
struct Src {
    block_states: Option<Span>,
    biomes: Option<Span>,
}

impl Src {
    fn clear(&mut self) {
        self.block_states = None;
        self.biomes = None;
    }
}

/// One section (16×16×16). Blocks and biomes resolve independently on first access.
#[derive(Default, Clone)]
pub struct Section {
    pub y: i8,
    src: Src,
    blocks: OnceCell<BlockStates>,
    biomes: OnceCell<Biomes>,
}

impl Section {
    /// Builds an already resolved section, for chunks assembled directly (tests, tooling).
    pub fn from_resolved(
        y: i8,
        blocks_palette: Vec<BlockId>,
        blocks_bits: u8,
        blocks_data: Vec<u64>,
        biomes_palette: Vec<BiomeId>,
        biomes_bits: u8,
        biomes_data: Vec<u64>,
    ) -> Self {
        Self {
            y,
            src: Src::default(),
            blocks: OnceCell::from(BlockStates { palette: blocks_palette, bits: blocks_bits, data: blocks_data }),
            biomes: OnceCell::from(Biomes { palette: biomes_palette, bits: biomes_bits, data: biomes_data }),
        }
    }

    /// Replaces the biome grid with a resolved one.
    pub fn set_biomes(&mut self, palette: Vec<BiomeId>, bits: u8, data: Vec<u64>) {
        self.biomes = OnceCell::from(Biomes { palette, bits, data });
    }
}

/// Block at a flat index (`(y&15)<<8 | z<<4 | x`). Never panics.
#[inline]
fn block_at(bs: &BlockStates, idx: usize) -> BlockId {
    let bits = bs.bits as usize;
    // Fast paths for the common widths (4..=8) avoid a slow runtime integer division.
    let raw = match bits {
        0 => 0,
        4 => word_field(&bs.data, idx >> 4, (idx & 15) * 4, 4),
        5 => word_field(&bs.data, idx / 12, (idx % 12) * 5, 5),
        6 => word_field(&bs.data, idx / 10, (idx % 10) * 6, 6),
        7 => word_field(&bs.data, idx / 9, (idx % 9) * 7, 7),
        8 => word_field(&bs.data, idx >> 3, (idx & 7) * 8, 8),
        _ => {
            let epl = 64 / bits;
            word_field(&bs.data, idx / epl, (idx % epl) * bits, bits)
        }
    };
    bs.palette.get(raw).copied().unwrap_or(BlockId::AIR)
}

/// Biome at a flat 4×4×4 cell index. Never panics.
#[inline]
fn biome_at(bs: &Biomes, cell: usize) -> BiomeId {
    let bits = bs.bits as usize;
    let raw = match bits {
        0 => 0,
        _ => {
            let epl = 64 / bits;
            word_field(&bs.data, cell / epl, (cell % epl) * bits, bits)
        }
    };
    bs.palette.get(raw).copied().unwrap_or(BiomeId::PLAINS)
}

/// Extracts a `bits`-wide field from packed word `li` at bit offset `shift`. Never panics.
#[inline]
fn word_field(data: &[u64], li: usize, shift: usize, bits: usize) -> usize {
    let word = data.get(li).copied().unwrap_or(0);
    ((word >> shift) & ((1u64 << bits) - 1)) as usize
}

/// Name caches, one per kind, kept across decodes of the same palette.
#[derive(Default)]
struct NameCaches {
    blocks: FxHashMap<Box<[u8]>, BlockId>,
    biomes: FxHashMap<Box<[u8]>, BiomeId>,
}

/// Resolved buffers handed back by sections on the next decode, so resolution reuses capacity.
#[derive(Default)]
struct Pool {
    blocks: Vec<BlockStates>,
    biomes: Vec<Biomes>,
}

/// Decoded chunk view. Reused across decodes (buffers keep capacity).
pub struct Chunk {
    pub data_version: i32,
    pub cx: i32,
    pub cz: i32,
    /// Lowest section Y (yPos), e.g. -4 for min_y = -64.
    pub min_section: i32,
    /// Sections ordered by Y ascending, contiguous from `min_section` (gaps filled with empty
    /// all-air sections).
    pub sections: Vec<Section>,
    /// WORLD_SURFACE heightmap decoded to absolute "top y + 1" (empty columns store `min_y`).
    pub surface: [i32; 256],
    /// True if the heightmap was missing and `surface` was computed by scanning down.
    pub surface_computed: bool,
    /// Copy of the chunk NBT; section spans point into it.
    raw: Vec<u8>,
    /// Palette that names resolve against. None until the first decode.
    palette: Option<Arc<Palette>>,
    names: RefCell<NameCaches>,
    pool: RefCell<Pool>,
}

impl Default for Chunk {
    fn default() -> Self {
        Self {
            data_version: 0,
            cx: 0,
            cz: 0,
            min_section: -4,
            sections: Vec::new(),
            surface: [-64; 256],
            surface_computed: false,
            raw: Vec::new(),
            palette: None,
            names: RefCell::new(NameCaches::default()),
            pool: RefCell::new(Pool::default()),
        }
    }
}

impl Chunk {
    pub fn min_y(&self) -> i32 { self.min_section * 16 }
    pub fn max_y(&self) -> i32 { (self.min_section + self.sections.len() as i32) * 16 }
    /// Absolute y of the top non-air block + 1 (== min_y for empty columns). x,z in 0..16.
    #[inline]
    pub fn surface_y(&self, x: u32, z: u32) -> i32 { self.surface[(x + z * 16) as usize] }
    /// Block at local x,z (0..16) and absolute y. Out-of-range y → AIR.
    #[inline]
    pub fn block(&self, x: u32, y: i32, z: u32) -> BlockId {
        let Some(si) = (y >> 4).checked_sub(self.min_section) else {
            return BlockId::AIR;
        };
        let Some(sec) = usize::try_from(si).ok().and_then(|i| self.sections.get(i)) else {
            return BlockId::AIR;
        };
        let idx = ((y & 15) as usize) << 8 | ((z & 15) as usize) << 4 | (x & 15) as usize;
        block_at(sec.blocks.get_or_init(|| self.resolve_blocks(&sec.src)), idx)
    }
    /// Biome at local x,z (0..16) and absolute y. Y is clamped to the nearest existing section,
    /// so biomes above or below the world use the edge section.
    #[inline]
    pub fn biome(&self, x: u32, y: i32, z: u32) -> BiomeId {
        if self.sections.is_empty() {
            return BiomeId::PLAINS;
        }
        let yc = y.clamp(self.min_y(), self.max_y() - 1);
        let si = ((yc >> 4) - self.min_section) as usize;
        let Some(sec) = self.sections.get(si) else {
            return BiomeId::PLAINS;
        };
        let cell = ((yc & 15) as usize >> 2) << 4 | ((z & 15) as usize >> 2) << 2 | ((x & 15) as usize >> 2);
        biome_at(sec.biomes.get_or_init(|| self.resolve_biomes(&sec.src)), cell)
    }

    /// Resolved block grid of section `index` (in `sections` order), resolved on first use.
    pub fn section_blocks(&self, index: usize) -> Option<&BlockStates> {
        let sec = self.sections.get(index)?;
        Some(sec.blocks.get_or_init(|| self.resolve_blocks(&sec.src)))
    }

    /// Resolved biome grid of section `index` (in `sections` order), resolved on first use.
    pub fn section_biomes(&self, index: usize) -> Option<&Biomes> {
        let sec = self.sections.get(index)?;
        Some(sec.biomes.get_or_init(|| self.resolve_biomes(&sec.src)))
    }

    /// Moves every resolved buffer back to the pool so the next resolutions reuse capacity.
    fn recycle_sections(&mut self) {
        let pool = self.pool.get_mut();
        for sec in &mut self.sections {
            if let Some(b) = sec.blocks.take() {
                pool.blocks.push(b);
            }
            if let Some(b) = sec.biomes.take() {
                pool.biomes.push(b);
            }
        }
    }

    /// Cold path of `block`: parses the section's `block_states` compound, interns its names and
    /// unpacks its longs on first access.
    #[cold]
    #[inline(never)]
    fn resolve_blocks(&self, src: &Src) -> BlockStates {
        let mut out = self.pool.borrow_mut().blocks.pop().unwrap_or_default();
        out.palette.clear();
        out.bits = 0;
        out.data.clear();
        if let Some(sp) = src.block_states
            && let Some(bytes) = span_bytes(&self.raw, sp)
        {
            let mut names = self.names.borrow_mut();
            let _ = parse_block_states(bytes, self.palette.as_deref(), &mut names.blocks, &mut out);
        }
        if out.palette.is_empty() {
            out.palette.push(BlockId::AIR);
        }
        out
    }

    /// Cold path of `biome`, as in `resolve_blocks`.
    #[cold]
    #[inline(never)]
    fn resolve_biomes(&self, src: &Src) -> Biomes {
        let mut out = self.pool.borrow_mut().biomes.pop().unwrap_or_default();
        out.palette.clear();
        out.bits = 0;
        out.data.clear();
        if let Some(sp) = src.biomes
            && let Some(bytes) = span_bytes(&self.raw, sp)
        {
            let mut names = self.names.borrow_mut();
            let _ = parse_biomes(bytes, self.palette.as_deref(), &mut names.biomes, &mut out);
        }
        if out.palette.is_empty() {
            out.palette.push(BiomeId::PLAINS);
        }
        out
    }

    /// Heightmap-free surface: scans each column from the top section down. Returns the new
    /// `surface`; columns with no block store `min_y`.
    fn scan_surface(&self) -> [i32; 256] {
        let min_y = self.min_y();
        let mut surface = [min_y; 256];
        for z in 0..16u32 {
            for x in 0..16u32 {
                let mut top = min_y;
                'column: for si in (0..self.sections.len()).rev() {
                    let sec = &self.sections[si];
                    let bs = sec.blocks.get_or_init(|| self.resolve_blocks(&sec.src));
                    if bs.bits == 0 && bs.palette.first() == Some(&BlockId::AIR) {
                        continue;
                    }
                    let base = (self.min_section + si as i32) * 16;
                    for ly in (0..16usize).rev() {
                        if block_at(bs, (ly << 8) | (z as usize) << 4 | x as usize) != BlockId::AIR {
                            top = base + ly as i32 + 1;
                            break 'column;
                        }
                    }
                }
                surface[(x + z * 16) as usize] = top;
            }
        }
        surface
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- test-only NBT writer (big-endian, uncompressed) ----

    fn named(tag: u8, name: &str, payload: &[u8]) -> Vec<u8> {
        let mut v = vec![tag];
        v.extend_from_slice(&(name.len() as u16).to_be_bytes());
        v.extend_from_slice(name.as_bytes());
        v.extend_from_slice(payload);
        v
    }

    /// Compound payload: entries followed by End.
    fn comp(entries: Vec<Vec<u8>>) -> Vec<u8> {
        let mut v: Vec<u8> = entries.concat();
        v.push(0);
        v
    }

    fn int(name: &str, x: i32) -> Vec<u8> {
        named(3, name, &x.to_be_bytes())
    }

    fn string(name: &str, s: &str) -> Vec<u8> {
        let mut p = (s.len() as u16).to_be_bytes().to_vec();
        p.extend_from_slice(s.as_bytes());
        named(8, name, &p)
    }

    fn long_array(name: &str, vals: &[u64]) -> Vec<u8> {
        let mut p = (vals.len() as i32).to_be_bytes().to_vec();
        for v in vals {
            p.extend_from_slice(&v.to_be_bytes());
        }
        named(12, name, &p)
    }

    fn compound(name: &str, entries: Vec<Vec<u8>>) -> Vec<u8> {
        named(10, name, &comp(entries))
    }

    /// List of compounds (each item is a compound payload from `comp`).
    fn list_of_compounds(name: &str, items: Vec<Vec<u8>>) -> Vec<u8> {
        let mut p = vec![10u8];
        p.extend_from_slice(&(items.len() as i32).to_be_bytes());
        for i in items {
            p.extend_from_slice(&i);
        }
        named(9, name, &p)
    }

    fn list_of_strings(name: &str, items: &[&str]) -> Vec<u8> {
        let mut p = vec![8u8];
        p.extend_from_slice(&(items.len() as i32).to_be_bytes());
        for s in items {
            p.extend_from_slice(&(s.len() as u16).to_be_bytes());
            p.extend_from_slice(s.as_bytes());
        }
        named(9, name, &p)
    }

    /// Packs `values` with `bits` per entry, never spanning longs (test reference packer).
    fn pack(values: &[u64], bits: u32) -> Vec<u64> {
        let epl = (64 / bits) as usize;
        let mut out = vec![0u64; values.len().div_ceil(epl)];
        for (i, &v) in values.iter().enumerate() {
            out[i / epl] |= v << ((i % epl) as u32 * bits);
        }
        out
    }

    /// Section compound with block states (palette of names, optional packed data) and biomes.
    fn section(
        y: i8,
        blocks: &[&str],
        block_data: Option<&[u64]>,
        biomes: &[&str],
        biome_data: Option<&[u64]>,
    ) -> Vec<u8> {
        let mut bs = vec![list_of_compounds(
            "palette",
            blocks
                .iter()
                .map(|n| comp(vec![string("Name", n)]))
                .collect(),
        )];
        if let Some(d) = block_data {
            bs.push(long_array("data", d));
        }
        let mut bi = vec![list_of_strings("palette", biomes)];
        if let Some(d) = biome_data {
            bi.push(long_array("data", d));
        }
        comp(vec![
            named(1, "Y", &[y as u8]),
            compound("block_states", bs),
            compound("biomes", bi),
        ])
    }

    /// Full chunk document. `sections` are compound payloads from `section`.
    fn chunk_doc(
        status: &str,
        y_pos: Option<i32>,
        sections: Vec<Vec<u8>>,
        heightmap: Option<&[u64]>,
    ) -> Vec<u8> {
        let mut entries = vec![
            int("DataVersion", 4325),
            int("xPos", 3),
            int("zPos", -2),
            string("Status", status),
        ];
        if let Some(y) = y_pos {
            entries.push(int("yPos", y));
        }
        entries.push(list_of_compounds("sections", sections));
        entries.push(compound(
            "block_entities",
            vec![list_of_compounds("junk", vec![comp(vec![int("x", 1)])])],
        ));
        if let Some(hm) = heightmap {
            entries.push(compound("Heightmaps", vec![long_array("WORLD_SURFACE", hm)]));
        }
        let mut doc = vec![10u8, 0, 0];
        doc.extend(comp(entries));
        doc
    }

    /// Heightmap longs (9 bits per entry, 7 per long) from 256 raw values.
    fn heightmap_longs(values: &[u64; 256]) -> Vec<u64> {
        let mut out = vec![0u64; HEIGHTMAP_LONGS];
        for (i, &v) in values.iter().enumerate() {
            out[i / 7] |= v << ((i % 7) * 9);
        }
        out
    }

    /// One palette instance for the whole test run. Palette ids are interned per instance, so
    /// the decoder and the assertions must share it.
    fn shared_palette() -> Arc<Palette> {
        static P: std::sync::OnceLock<Arc<Palette>> = std::sync::OnceLock::new();
        P.get_or_init(|| Arc::new(Palette::builtin())).clone()
    }

    fn decoder() -> ChunkDecoder {
        ChunkDecoder::new(shared_palette())
    }

    fn block_idx(x: u32, y: u32, z: u32) -> usize {
        ((y & 15) << 8 | z << 4 | x) as usize
    }

    // ---- tests ----

    #[test]
    fn multi_sections_negative_y_and_gaps() {
        let p = shared_palette();
        let stone = p.block("minecraft:stone");
        let bedrock = p.block("minecraft:bedrock");
        assert_ne!(stone, BlockId::AIR);

        // Stone at local (1, 2, 3) of section -1 => absolute y = -16 + 2 = -14.
        let mut vals = vec![0u64; BLOCK_ENTRIES];
        vals[block_idx(1, 2, 3)] = 1;
        let packed = pack(&vals, 4);
        let s_bedrock = section(-4, &["minecraft:bedrock"], None, &["minecraft:plains"], None);
        let s_m1 = section(
            -1,
            &["minecraft:air", "minecraft:stone"],
            Some(&packed),
            &["minecraft:plains"],
            None,
        );
        let s_0 = section(0, &["minecraft:air"], None, &["minecraft:plains"], None);
        let s_2 = section(2, &["minecraft:air"], None, &["minecraft:plains"], None);
        let doc = chunk_doc("minecraft:full", Some(-4), vec![s_m1, s_bedrock, s_2, s_0], None);

        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(chunk.min_section, -4);
        assert_eq!(chunk.sections.len(), 7); // -4..=2
        assert_eq!((chunk.cx, chunk.cz, chunk.data_version), (3, -2, 4325));
        assert_eq!(chunk.block(0, -64, 0), bedrock);
        assert_eq!(chunk.block(15, -49, 15), bedrock);
        assert_eq!(chunk.block(1, -14, 3), stone);
        assert_eq!(chunk.block(1, -15, 3), BlockId::AIR);
        // Gap sections -3..=-2 (y -48..-33) are all air.
        assert_eq!(chunk.block(0, -40, 0), BlockId::AIR);
        // Out of range below and above.
        assert_eq!(chunk.block(0, -65, 0), BlockId::AIR);
        assert_eq!(chunk.block(0, 200, 0), BlockId::AIR);
    }

    #[test]
    fn single_entry_palette_without_data_and_missing_data_means_palette0() {
        let p = shared_palette();
        let stone = p.block("minecraft:stone");
        // Palette of two entries but no data: every entry is palette[0] (stone).
        let s = section(0, &["minecraft:stone", "minecraft:dirt"], None, &["minecraft:plains"], None);
        let doc = chunk_doc("minecraft:full", Some(0), vec![s], None);
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(chunk.block(7, 7, 7), stone);
        assert_eq!(chunk.block(15, 15, 15), stone);
    }

    #[test]
    fn bits4_packing_exact_positions() {
        let p = shared_palette();
        let names = ["minecraft:air", "minecraft:stone", "minecraft:dirt"];
        let ids: Vec<BlockId> = names.iter().map(|n| p.block(n)).collect();
        let mut vals = vec![0u64; BLOCK_ENTRIES];
        vals[block_idx(0, 0, 0)] = 2;
        vals[block_idx(1, 0, 0)] = 1;
        vals[block_idx(15, 0, 0)] = 2;
        vals[block_idx(0, 0, 1)] = 1;
        vals[block_idx(0, 1, 0)] = 2;
        vals[block_idx(15, 15, 15)] = 1;
        let packed = pack(&vals, 4);
        assert_eq!(packed.len(), 256);
        let s = section(0, &names, Some(&packed), &["minecraft:plains"], None);
        let doc = chunk_doc("minecraft:full", Some(0), vec![s], None);
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(chunk.section_blocks(0).unwrap().bits, 4);
        assert_eq!(chunk.block(0, 0, 0), ids[2]);
        assert_eq!(chunk.block(1, 0, 0), ids[1]);
        assert_eq!(chunk.block(15, 0, 0), ids[2]);
        assert_eq!(chunk.block(0, 0, 1), ids[1]);
        assert_eq!(chunk.block(0, 1, 0), ids[2]);
        assert_eq!(chunk.block(15, 15, 15), ids[1]);
        assert_eq!(chunk.block(3, 3, 3), ids[0]);
    }

    #[test]
    fn bits5_and_bits8_packing_full_check() {
        let p = shared_palette();
        // 17 entries => 5 bits.
        let names5: Vec<String> = (0..17).map(|i| format!("minecraft:test_five_{i}")).collect();
        let refs5: Vec<&str> = names5.iter().map(String::as_str).collect();
        let vals5: Vec<u64> = (0..BLOCK_ENTRIES).map(|i| ((i * 7) % 17) as u64).collect();
        let s5 = section(0, &refs5, Some(&pack(&vals5, 5)), &["minecraft:plains"], None);
        let doc5 = chunk_doc("minecraft:full", Some(0), vec![s5], None);
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc5, &mut chunk).unwrap());
        assert_eq!(chunk.section_blocks(0).unwrap().bits, 5);
        for y in 0..16u32 {
            for z in 0..16u32 {
                for x in 0..16u32 {
                    let i = block_idx(x, y, z);
                    let want = p.block(&names5[(i * 7) % 17]);
                    assert_eq!(chunk.block(x, y as i32, z), want, "bits5 at {x},{y},{z}");
                }
            }
        }

        // 200 entries => 8 bits.
        let names8: Vec<String> = (0..200).map(|i| format!("minecraft:test_eight_{i}")).collect();
        let refs8: Vec<&str> = names8.iter().map(String::as_str).collect();
        let vals8: Vec<u64> = (0..BLOCK_ENTRIES).map(|i| ((i * 13 + 5) % 200) as u64).collect();
        let s8 = section(1, &refs8, Some(&pack(&vals8, 8)), &["minecraft:plains"], None);
        let doc8 = chunk_doc("minecraft:full", Some(1), vec![s8], None);
        assert!(dec.decode(&doc8, &mut chunk).unwrap());
        assert_eq!(chunk.section_blocks(0).unwrap().bits, 8);
        for y in 0..16u32 {
            for z in 0..16u32 {
                for x in 0..16u32 {
                    let i = block_idx(x, y, z);
                    let want = p.block(&names8[(i * 13 + 5) % 200]);
                    assert_eq!(chunk.block(x, 16 + y as i32, z), want, "bits8 at {x},{y},{z}");
                }
            }
        }
    }

    #[test]
    fn palette_index_out_of_range_is_air() {
        // Palette len 2 at bits 4 but stored index 5 => AIR.
        let mut vals = vec![0u64; BLOCK_ENTRIES];
        vals[block_idx(4, 4, 4)] = 5;
        let s = section(
            0,
            &["minecraft:stone", "minecraft:dirt"],
            Some(&pack(&vals, 4)),
            &["minecraft:plains"],
            None,
        );
        let doc = chunk_doc("minecraft:full", Some(0), vec![s], None);
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(chunk.block(4, 4, 4), BlockId::AIR);
        assert_ne!(chunk.block(0, 0, 0), BlockId::AIR);
    }

    #[test]
    fn heightmap_decode() {
        let p = shared_palette();
        let stone = p.block("minecraft:stone");
        let s = section(-4, &["minecraft:stone"], None, &["minecraft:plains"], None);
        let mut raw = [0u64; 256];
        for (i, r) in raw.iter_mut().enumerate() {
            *r = (i as u64 * 2) % 512; // max 510 fits in 9 bits
        }
        let hm = heightmap_longs(&raw);
        let doc = chunk_doc("minecraft:full", Some(-4), vec![s], Some(&hm));
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert!(!chunk.surface_computed);
        let min_y = -64;
        for z in 0..16u32 {
            for x in 0..16u32 {
                let i = (x + z * 16) as usize;
                assert_eq!(chunk.surface_y(x, z), (i as i32 * 2) % 512 + min_y);
            }
        }
        assert_eq!(chunk.block(0, -64, 0), stone);
    }

    #[test]
    fn missing_heightmap_falls_back_to_scan() {
        let names = ["minecraft:air", "minecraft:stone"];
        let mut v0 = vec![0u64; BLOCK_ENTRIES];
        v0[block_idx(3, 5, 7)] = 1;
        let mut v1 = vec![0u64; BLOCK_ENTRIES];
        v1[block_idx(3, 4, 7)] = 1; // absolute y = 16 + 4 = 20
        let s0 = section(0, &names, Some(&pack(&v0, 4)), &["minecraft:plains"], None);
        let s1 = section(1, &names, Some(&pack(&v1, 4)), &["minecraft:plains"], None);
        let doc = chunk_doc("minecraft:full", Some(0), vec![s0, s1], None);
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert!(chunk.surface_computed);
        assert_eq!(chunk.surface_y(3, 7), 21);
        // Column with nothing: min_y.
        assert_eq!(chunk.surface_y(0, 0), 0);
    }

    #[test]
    fn wrong_length_heightmap_falls_back_to_scan() {
        let names = ["minecraft:air", "minecraft:stone"];
        let mut v0 = vec![0u64; BLOCK_ENTRIES];
        v0[block_idx(9, 9, 9)] = 1;
        let s0 = section(0, &names, Some(&pack(&v0, 4)), &["minecraft:plains"], None);
        let bad_hm = vec![0u64; 10];
        let doc = chunk_doc("minecraft:full", Some(0), vec![s0], Some(&bad_hm));
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert!(chunk.surface_computed);
        assert_eq!(chunk.surface_y(9, 9), 10);
    }

    #[test]
    fn non_full_status_returns_false() {
        let s = section(0, &["minecraft:stone"], None, &["minecraft:plains"], None);
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        for status in ["minecraft:features", "minecraft:liquid_carvers", "", "minecraft:Full"] {
            let doc = chunk_doc(status, Some(0), vec![s.clone()], None);
            assert!(!dec.decode(&doc, &mut chunk).unwrap(), "status {status:?}");
        }
        let doc = chunk_doc("full", Some(0), vec![s.clone()], None);
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        let doc = chunk_doc("minecraft:full", Some(0), vec![s], None);
        assert!(dec.decode(&doc, &mut chunk).unwrap());
    }

    #[test]
    fn corrupt_data_length_treated_as_palette0() {
        let p = shared_palette();
        let stone = p.block("minecraft:stone");
        // 3 entries => bits 4 => expects 256 longs; give 100.
        let bad = vec![0xFFFF_FFFF_FFFF_FFFFu64; 100];
        let s = section(
            0,
            &["minecraft:stone", "minecraft:dirt", "minecraft:grass_block"],
            Some(&bad),
            &["minecraft:plains", "minecraft:desert", "minecraft:ocean"],
            Some(&[u64::MAX; 3]),
        );
        let doc = chunk_doc("minecraft:full", Some(0), vec![s], None);
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(chunk.block(0, 0, 0), stone);
        assert_eq!(chunk.block(15, 15, 15), stone);
        assert_eq!(chunk.biome(0, 0, 0), p.biome("minecraft:plains"));
        assert_eq!(chunk.biome(15, 15, 15), p.biome("minecraft:plains"));
    }

    #[test]
    fn buffer_reuse_has_no_stale_data() {
        let p = shared_palette();
        let mut dec = decoder();
        let mut chunk = Chunk::default();

        // Chunk A: five dense sections of stone with a heightmap.
        let names = ["minecraft:air", "minecraft:stone"];
        let ones = pack(&vec![1u64; BLOCK_ENTRIES], 4);
        let sa: Vec<Vec<u8>> = (0..5)
            .map(|y| section(y, &names, Some(&ones), &["minecraft:desert", "minecraft:ocean"], None))
            .collect();
        let hm_a = heightmap_longs(&[100; 256]);
        let doc_a = chunk_doc("minecraft:full", Some(0), sa, Some(&hm_a));
        assert!(dec.decode(&doc_a, &mut chunk).unwrap());
        assert_eq!(chunk.sections.len(), 5);
        assert_eq!(chunk.block(0, 40, 0), p.block("minecraft:stone"));

        // Chunk B: sections at Y=0 and Y=2 only, different palette, no heightmap.
        let sb = vec![
            section(0, &["minecraft:dirt"], None, &["minecraft:plains"], None),
            section(2, &["minecraft:dirt"], None, &["minecraft:plains"], None),
        ];
        let doc_b = chunk_doc("minecraft:full", Some(0), sb, None);
        assert!(dec.decode(&doc_b, &mut chunk).unwrap());
        assert_eq!(chunk.sections.len(), 3);
        assert!(chunk.surface_computed);
        assert_eq!(chunk.block(0, 0, 0), p.block("minecraft:dirt"));
        // Y=1 was never present in B: must be air, not A's stone.
        assert_eq!(chunk.block(0, 20, 0), BlockId::AIR);
        assert_eq!(chunk.biome(0, 20, 0), BiomeId::PLAINS);
        assert_eq!(chunk.section_blocks(1).unwrap().data.len(), 0);
        // Section Y=2 (y 32..47) is solid dirt, so the scanned top is 47 + 1 = 48.
        assert_eq!(chunk.surface_y(0, 0), 48);
    }

    #[test]
    fn biomes_palette_and_cells() {
        let p = shared_palette();
        let plains = p.biome("minecraft:plains");
        let desert = p.biome("minecraft:desert");
        let ocean = p.biome("minecraft:ocean");
        // 3 entries => 2 bits. Cell index = (y>>2&3)<<4 | (z>>2)<<2 | (x>>2).
        let mut cells = vec![0u64; BIOME_ENTRIES];
        cells[(1 << 4) | (2 << 2) | 3] = 1; // local y 4..8, z 8..12, x 12..16 => desert
        cells[(3 << 4) | 1] = 2; // y 12..16, z 0..4, x 4..8 => ocean
        let packed = pack(&cells, 2);
        let s = section(
            0,
            &["minecraft:stone"],
            None,
            &["minecraft:plains", "minecraft:desert", "minecraft:ocean"],
            Some(&packed),
        );
        let doc = chunk_doc("minecraft:full", Some(0), vec![s], None);
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(chunk.biome(13, 5, 9), desert);
        assert_eq!(chunk.biome(15, 4, 11), desert);
        assert_eq!(chunk.biome(5, 14, 1), ocean);
        assert_eq!(chunk.biome(0, 0, 0), plains);
        // Out-of-world y clamps to the edge section (y 0..15 here).
        assert_eq!(chunk.biome(0, 1000, 0), chunk.biome(0, 15, 0));
        assert_eq!(chunk.biome(0, -1000, 0), chunk.biome(0, 0, 0));
    }

    #[test]
    fn biome_clamps_to_edge_sections_multi() {
        let p = shared_palette();
        let desert = p.biome("minecraft:desert");
        // Only section Y=1 exists (y 16..32), with desert everywhere.
        let packed = pack(&vec![0u64; BIOME_ENTRIES], 1);
        let s = section(1, &["minecraft:stone"], None, &["minecraft:desert", "minecraft:plains"], Some(&packed));
        let doc = chunk_doc("minecraft:full", Some(1), vec![s], None);
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(chunk.biome(0, -500, 0), desert);
        assert_eq!(chunk.biome(15, 500, 15), desert);
        assert_eq!(chunk.block(0, 500, 0), BlockId::AIR);
    }

    #[test]
    fn unknown_block_names_resolve_through_palette_and_cache() {
        let p = shared_palette();
        let name = "minecraft:definitely_not_a_real_block_xyz";
        let s = section(0, &["minecraft:air", name], Some(&pack(&vec![1u64; BLOCK_ENTRIES], 4)), &["minecraft:plains"], None);
        let doc = chunk_doc("minecraft:full", Some(0), vec![s.clone()], None);
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(chunk.block(5, 5, 5), p.block(name));
        assert!(chunk.names.borrow().blocks.contains_key(name.as_bytes()));
        // Second decode hits the cache and gives the same result.
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(chunk.block(5, 5, 5), p.block(name));
    }

    #[test]
    fn y_pos_missing_derives_from_lowest_section() {
        let s_a = section(-2, &["minecraft:stone"], None, &["minecraft:plains"], None);
        let s_b = section(0, &["minecraft:dirt"], None, &["minecraft:plains"], None);
        let doc = chunk_doc("minecraft:full", None, vec![s_b, s_a], None);
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(chunk.min_section, -2);
        assert_eq!(chunk.sections.len(), 3);
        assert_eq!(chunk.block(0, -32, 0), dec.palette.block("minecraft:stone"));
        assert_eq!(chunk.block(0, 0, 0), dec.palette.block("minecraft:dirt"));
    }

    #[test]
    fn empty_chunk_and_missing_coords() {
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        let doc = chunk_doc("minecraft:full", Some(-4), vec![], None);
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert!(chunk.sections.is_empty());
        assert_eq!(chunk.block(0, 0, 0), BlockId::AIR);
        assert_eq!(chunk.biome(0, 0, 0), BiomeId::PLAINS);
        assert_eq!(chunk.surface_y(0, 0), -64);

        // Missing xPos => Malformed error, not a panic.
        let mut entries = vec![int("zPos", 0), string("Status", "minecraft:full")];
        entries.push(list_of_compounds("sections", vec![]));
        let mut doc = vec![10u8, 0, 0];
        doc.extend(comp(entries));
        assert!(matches!(dec.decode(&doc, &mut chunk), Err(WorldError::Malformed(_))));
    }

    #[test]
    fn truncated_input_errors_instead_of_panicking() {
        let s = section(0, &["minecraft:stone"], None, &["minecraft:plains"], None);
        let doc = chunk_doc("minecraft:full", Some(0), vec![s], None);
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        for cut in [0, 1, 5, doc.len() / 2, doc.len() - 3] {
            let r = dec.decode(&doc[..cut], &mut chunk);
            assert!(r.is_err(), "cut at {cut} should error");
        }
    }

    /// Not a timed assertion: decodes the same chunk many times with reused buffers and checks
    /// that no vector was reallocated after warm-up.
    #[test]
    fn decode_loop_does_not_grow_allocations() {
        let names = ["minecraft:air", "minecraft:stone", "minecraft:dirt"];
        let mut v = vec![0u64; BLOCK_ENTRIES];
        for (i, e) in v.iter_mut().enumerate() {
            *e = (i % 3) as u64;
        }
        let secs: Vec<Vec<u8>> = (-4..4)
            .map(|y| section(y, &names, Some(&pack(&v, 4)), &["minecraft:plains", "minecraft:desert"], None))
            .collect();
        let hm = heightmap_longs(&[50; 256]);
        let doc = chunk_doc("minecraft:full", Some(-4), secs, Some(&hm));

        let mut dec = decoder();
        let mut chunk = Chunk::default();
        // Resolves every section, so each decode has buffers to recycle.
        fn touch_all(chunk: &Chunk) {
            for i in 0..chunk.sections.len() {
                chunk.section_blocks(i);
                chunk.section_biomes(i);
            }
        }
        // The multiset of resolved buffers (address, capacity). Recycling may hand a section a
        // different buffer than before, but the set itself must not change.
        fn buffers(chunk: &Chunk) -> Vec<(usize, usize)> {
            let mut v = Vec::new();
            for i in 0..chunk.sections.len() {
                let b = chunk.section_blocks(i).unwrap();
                v.push((b.data.as_ptr() as usize, b.data.capacity()));
                let bi = chunk.section_biomes(i).unwrap();
                v.push((bi.palette.as_ptr() as usize, bi.palette.capacity()));
            }
            v.sort_unstable();
            v
        }
        for _ in 0..2 {
            assert!(dec.decode(&doc, &mut chunk).unwrap());
            touch_all(&chunk);
        }
        let before = buffers(&chunk);
        let sections_ptr = chunk.sections.as_ptr();
        let sections_cap = chunk.sections.capacity();
        for _ in 0..1000 {
            assert!(dec.decode(&doc, &mut chunk).unwrap());
            touch_all(&chunk);
        }
        assert_eq!(before, buffers(&chunk));
        assert_eq!(sections_ptr, chunk.sections.as_ptr());
        assert_eq!(sections_cap, chunk.sections.capacity());
        assert_eq!(chunk.block(0, -64, 0), dec.palette.block("minecraft:air"));
        // Local index 257 % 3 == 2 => "minecraft:dirt".
        assert_eq!(chunk.block(1, -63, 0), dec.palette.block("minecraft:dirt"));
    }

    // ---- 26.x palette format regressions ----

    fn byte_array(name: &str, vals: &[u8]) -> Vec<u8> {
        let mut p = (vals.len() as i32).to_be_bytes().to_vec();
        p.extend_from_slice(vals);
        named(7, name, &p)
    }

    /// Section compound with a pre-encoded `palette` entry (any format), optional packed data
    /// and a plains-only biome palette.
    fn section_raw(y: i8, palette: Vec<u8>, block_data: Option<&[u64]>) -> Vec<u8> {
        let mut bs = vec![palette];
        if let Some(d) = block_data {
            bs.push(long_array("data", d));
        }
        comp(vec![
            named(1, "Y", &[y as u8]),
            compound("biomes", vec![list_of_strings("palette", &["minecraft:plains"])]),
            compound("block_states", bs),
        ])
    }

    /// 26.x heterogeneous palette entry for a plain block: `{"": name}`.
    fn wrapped_plain(name: &str) -> Vec<u8> {
        comp(vec![string("", name)])
    }

    /// 26.x heterogeneous palette entry for a stateful block: `{id, properties}`.
    fn stateful(name: &str, props: &[(&str, &str)]) -> Vec<u8> {
        let p: Vec<Vec<u8>> = props.iter().map(|(k, v)| string(k, v)).collect();
        comp(vec![string("id", name), compound("properties", p)])
    }

    #[test]
    fn palette_format_homogeneous_strings_with_state_suffix() {
        let p = shared_palette();
        let stone = p.block("minecraft:stone");
        let oak = p.block("minecraft:oak_log");
        assert_ne!(oak, BlockId::AIR);
        // "[axis=y]" suffix must be stripped before the name lookup.
        let names = ["minecraft:air", "minecraft:stone", "minecraft:oak_log[axis=y]"];
        let mut vals = vec![0u64; BLOCK_ENTRIES];
        vals[block_idx(0, 0, 0)] = 2;
        vals[block_idx(1, 2, 3)] = 1;
        let s = section_raw(0, list_of_strings("palette", &names), Some(&pack(&vals, 4)));
        let doc = chunk_doc("minecraft:full", Some(0), vec![s], None);
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(chunk.section_blocks(0).unwrap().palette.len(), 3);
        assert_eq!(chunk.block(0, 0, 0), oak);
        assert_eq!(chunk.block(1, 2, 3), stone);
        assert_eq!(chunk.block(9, 9, 9), BlockId::AIR);
    }

    #[test]
    fn palette_format_heterogeneous_wrapped_and_stateful() {
        let p = shared_palette();
        let dirt = p.block("minecraft:dirt");
        let oak = p.block("minecraft:oak_log");
        let air = p.block("minecraft:air");
        let palette = list_of_compounds(
            "palette",
            vec![
                wrapped_plain("minecraft:dirt"),
                stateful("minecraft:oak_log", &[("axis", "y")]),
                wrapped_plain("minecraft:air"),
            ],
        );
        // 3 entries => 4 bits.
        let mut vals = vec![0u64; BLOCK_ENTRIES];
        vals[block_idx(2, 0, 0)] = 1;
        vals[block_idx(3, 0, 0)] = 2;
        let s = section_raw(0, palette, Some(&pack(&vals, 4)));
        let doc = chunk_doc("minecraft:full", Some(0), vec![s], None);
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(chunk.section_blocks(0).unwrap().bits, 4);
        assert_eq!(chunk.block(0, 0, 0), dirt);
        assert_eq!(chunk.block(2, 0, 0), oak);
        assert_eq!(chunk.block(3, 0, 0), air);
        assert_eq!(chunk.block(4, 0, 0), dirt);
    }

    #[test]
    fn palette_format_legacy_name_properties() {
        let p = shared_palette();
        let stone = p.block("minecraft:stone");
        let oak = p.block("minecraft:oak_log");
        let legacy = |name: &str, props: &[(&str, &str)]| {
            let mut entries = vec![string("Name", name)];
            if !props.is_empty() {
                let pr: Vec<Vec<u8>> = props.iter().map(|(k, v)| string(k, v)).collect();
                entries.push(compound("Properties", pr));
            }
            comp(entries)
        };
        let palette = list_of_compounds(
            "palette",
            vec![legacy("minecraft:stone", &[]), legacy("minecraft:oak_log", &[("axis", "x")])],
        );
        let mut vals = vec![0u64; BLOCK_ENTRIES];
        vals[block_idx(5, 5, 5)] = 1;
        let s = section_raw(0, palette, Some(&pack(&vals, 4)));
        let doc = chunk_doc("minecraft:full", Some(0), vec![s], None);
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(chunk.block(0, 0, 0), stone);
        assert_eq!(chunk.block(5, 5, 5), oak);
    }

    #[test]
    fn section_without_block_states_is_air() {
        let p = shared_palette();
        let stone = p.block("minecraft:stone");
        // Y=-5 has only Y and light data (no block_states, no biomes).
        let bare = comp(vec![
            named(1, "Y", &[(-5i8) as u8]),
            byte_array("BlockLight", &[0u8; 2048]),
        ]);
        let with_stone = section_raw(-4, list_of_strings("palette", &["minecraft:stone"]), None);
        let doc_entries = vec![
            int("DataVersion", 5023),
            int("xPos", 0),
            int("zPos", 0),
            int("yPos", -5),
            string("Status", "minecraft:full"),
            list_of_compounds("sections", vec![bare, with_stone]),
        ];
        let mut doc = vec![10u8, 0, 0];
        doc.extend(comp(doc_entries));
        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(chunk.min_section, -5);
        assert_eq!(chunk.sections.len(), 2);
        assert_eq!(chunk.section_blocks(0).unwrap().palette, vec![BlockId::AIR]);
        assert_eq!(chunk.block(3, -79, 3), BlockId::AIR);
        assert_eq!(chunk.block(3, -64, 3), stone);
        assert_eq!(chunk.biome(0, -80, 0), BiomeId::PLAINS);
    }

    /// Realistic 26.x chunk: root key order and section layout as written by the game.
    #[test]
    fn realistic_26x_chunk_shape_decodes_and_uses_world_surface() {
        let p = shared_palette();
        let bedrock = p.block("minecraft:bedrock");
        let oak = p.block("minecraft:oak_log");
        let air = p.block("minecraft:air");

        // Y -5..=19 (25 sections). Y=-5 has no block_states; odd Y carry BlockLight.
        let mut sections = Vec::new();
        for y in -5i8..=19 {
            let mut entries = vec![named(1, "Y", &[y as u8])];
            entries.push(compound("biomes", vec![list_of_strings("palette", &["minecraft:plains"])]));
            if y != -5 {
                let bs = match y {
                    -4 => {
                        // Format 1, palette[0] everywhere (no data).
                        let palette = list_of_strings("palette", &["minecraft:bedrock", "minecraft:stone"]);
                        vec![palette]
                    }
                    2 => {
                        // Format 2, heterogeneous, one oak log at local (4, 4, 4).
                        let palette = list_of_compounds(
                            "palette",
                            vec![
                                wrapped_plain("minecraft:air"),
                                stateful("minecraft:oak_log", &[("axis", "y")]),
                            ],
                        );
                        let mut vals = vec![0u64; BLOCK_ENTRIES];
                        vals[block_idx(4, 4, 4)] = 1;
                        vec![palette, long_array("data", &pack(&vals, 4))]
                    }
                    _ => vec![list_of_strings("palette", &["minecraft:air"])],
                };
                entries.push(compound("block_states", bs));
            }
            if y % 2 != 0 {
                entries.push(byte_array("BlockLight", &[0u8; 2048]));
            }
            sections.push(comp(entries));
        }

        // Heightmap: absolute top+1 = 64 + (i % 40), min_y = -80, so raw = 144 + (i % 40).
        let mut ws = [0u64; 256];
        for (i, v) in ws.iter_mut().enumerate() {
            *v = 144 + (i as u64 % 40);
        }
        let other = [1u64; 256];
        let ws_longs = heightmap_longs(&ws);
        let other_longs = heightmap_longs(&other);

        let block_tick = comp(vec![
            string("i", "minecraft:water"),
            int("t", 2),
            int("p", 0),
            int("x", 196),
            int("y", -60),
            int("z", -108),
        ]);
        let post: Vec<Vec<u8>> = (0..25).map(|_| vec![0u8, 0, 0, 0, 0]).collect();
        let mut post_payload = vec![9u8];
        post_payload.extend_from_slice(&(post.len() as i32).to_be_bytes());
        for item in post {
            post_payload.extend_from_slice(&item);
        }

        let entries = vec![
            int("xPos", 12),
            int("yPos", -5),
            list_of_compounds("block_ticks", vec![block_tick]),
            int("zPos", -7),
            named(4, "InhabitedTime", &1_234_567i64.to_be_bytes()),
            named(1, "isLightOn", &[1]),
            named(9, "PostProcessing", &post_payload),
            string("Status", "minecraft:full"),
            int("DataVersion", 5023),
            compound(
                "structures",
                vec![compound("References", vec![]), compound("starts", vec![])],
            ),
            list_of_compounds("fluid_ticks", vec![]),
            named(9, "block_entities", &[0u8, 0, 0, 0, 0]),
            compound(
                "Heightmaps",
                vec![
                    long_array("MOTION_BLOCKING", &other_longs),
                    long_array("MOTION_BLOCKING_NO_LEAVES", &other_longs),
                    long_array("OCEAN_FLOOR", &other_longs),
                    long_array("WORLD_SURFACE", &ws_longs),
                ],
            ),
            int("starlight.light_version", 9),
            named(4, "LastUpdate", &987_654i64.to_be_bytes()),
            list_of_compounds("sections", sections),
        ];
        let mut doc = vec![10u8, 0, 0];
        doc.extend(comp(entries));

        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(chunk.data_version, 5023);
        assert_eq!((chunk.cx, chunk.cz), (12, -7));
        assert_eq!(chunk.min_section, -5);
        assert_eq!(chunk.sections.len(), 25);
        assert_eq!((chunk.min_y(), chunk.max_y()), (-80, 320));

        // Surface comes from WORLD_SURFACE, not from a scan.
        assert!(!chunk.surface_computed);
        for z in 0..16u32 {
            for x in 0..16u32 {
                let i = (x + z * 16) as i32;
                assert_eq!(chunk.surface_y(x, z), 64 + i % 40, "surface at {x},{z}");
            }
        }

        assert_eq!(chunk.block(0, -80, 0), air); // Y=-5, no block_states
        assert_eq!(chunk.block(0, -64, 0), bedrock); // Y=-4, format 1, no data
        assert_eq!(chunk.block(4, 36, 4), oak); // Y=2, format 2, bits 4
        assert_eq!(chunk.block(0, 36, 0), air);
        assert_eq!(chunk.block(0, 320, 0), air);
        assert_eq!(chunk.biome(0, 0, 0), p.biome("minecraft:plains"));
    }

    // ---- lazy resolution ----

    /// Number of names in a palette (ids are dense from 0).
    fn palette_len(p: &Palette) -> usize {
        (0u16..).take_while(|&i| p.block_name(BlockId(i)).is_some()).count()
    }

    /// Three sections with different palette widths, a palette-less block section and biomes,
    /// checked for every block and biome against the source grids (not against another decode).
    #[test]
    fn lazy_resolution_matches_expected_for_every_block() {
        let p = shared_palette();
        let names0: Vec<String> = (0..5).map(|i| format!("minecraft:lazy_a_{i}")).collect();
        let refs0: Vec<&str> = names0.iter().map(String::as_str).collect();
        let names1: Vec<String> = (0..17).map(|i| format!("minecraft:lazy_b_{i}")).collect();
        let refs1: Vec<&str> = names1.iter().map(String::as_str).collect();
        let v0: Vec<u64> = (0..BLOCK_ENTRIES).map(|i| ((i * 3) % 5) as u64).collect();
        let v1: Vec<u64> = (0..BLOCK_ENTRIES).map(|i| ((i * 7 + 1) % 17) as u64).collect();
        let b_names = ["minecraft:plains", "minecraft:desert", "minecraft:ocean"];
        let cells0: Vec<u64> = (0..BIOME_ENTRIES).map(|i| (i % 3) as u64).collect();

        let s_a = section(-1, &refs0, Some(&pack(&v0, 4)), &b_names, Some(&pack(&cells0, 2)));
        let s_b = section(0, &refs1, Some(&pack(&v1, 5)), &["minecraft:plains"], None);
        let s_c = section(1, &["minecraft:stone"], None, &["minecraft:desert", "minecraft:plains"], None);
        let doc = chunk_doc("minecraft:full", Some(-1), vec![s_a, s_b, s_c], None);

        let mut dec = decoder();
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        for y in -16..32i32 {
            let sec = y.div_euclid(16);
            let ly = y.rem_euclid(16) as usize;
            for z in 0..16u32 {
                for x in 0..16u32 {
                    let idx = (ly << 8) | (z as usize) << 4 | x as usize;
                    let want = match sec {
                        -1 => p.block(&names0[v0[idx] as usize]),
                        0 => p.block(&names1[v1[idx] as usize]),
                        _ => p.block("minecraft:stone"),
                    };
                    assert_eq!(chunk.block(x, y, z), want, "block at {x},{y},{z}");
                    let cell = (ly >> 2) << 4 | (z as usize >> 2) << 2 | (x as usize >> 2);
                    let want_b = match sec {
                        -1 => p.biome(b_names[cells0[cell] as usize]),
                        0 => p.biome("minecraft:plains"),
                        _ => p.biome("minecraft:desert"),
                    };
                    assert_eq!(chunk.biome(x, y, z), want_b, "biome at {x},{y},{z}");
                }
            }
        }
    }

    /// Copy decode with sections resolved top-down must equal a `decode_owned` decode resolved
    /// bottom-up. Also a truncated buffer through `decode_owned` is an error, not a panic.
    #[test]
    fn lazy_order_and_decode_owned_match_copy_decode() {
        let names = ["minecraft:air", "minecraft:stone", "minecraft:dirt"];
        let mut v = vec![0u64; BLOCK_ENTRIES];
        for (i, e) in v.iter_mut().enumerate() {
            *e = (i % 3) as u64;
        }
        let secs: Vec<Vec<u8>> = (0..4)
            .map(|y| section(y, &names, Some(&pack(&v, 4)), &["minecraft:plains", "minecraft:desert"], None))
            .collect();
        let doc = chunk_doc("minecraft:full", Some(0), secs, None);

        let mut dec = decoder();
        let mut a = Chunk::default();
        assert!(dec.decode(&doc, &mut a).unwrap());
        let mut b = Chunk::default();
        let mut owned = doc.clone();
        assert!(dec.decode_owned(&mut owned, &mut b).unwrap());
        for i in (0..a.sections.len()).rev() {
            a.section_blocks(i);
            a.section_biomes(i);
        }
        for i in 0..b.sections.len() {
            b.section_blocks(i);
            b.section_biomes(i);
        }
        assert_eq!(a.sections.len(), b.sections.len());
        for i in 0..a.sections.len() {
            assert_eq!(a.section_blocks(i), b.section_blocks(i), "blocks of section {i}");
            assert_eq!(a.section_biomes(i), b.section_biomes(i), "biomes of section {i}");
        }
        assert_eq!(a.surface, b.surface);
        assert_eq!(a.block(1, 17, 0), dec.palette.block("minecraft:dirt"));

        let mut cut = doc[..doc.len() / 2].to_vec();
        assert!(dec.decode_owned(&mut cut, &mut b).is_err());
    }

    /// A section that is never read must not intern its names: checked on a fresh palette, the
    /// id count only grows when a section that uses a new name is first read.
    #[test]
    fn untouched_sections_are_never_interned() {
        let palette = Arc::new(Palette::builtin());
        let stone = palette.block("minecraft:stone");
        let before = palette_len(&palette);

        let s0 = section(0, &["minecraft:stone"], None, &["minecraft:plains"], None);
        let s1 = section(1, &["minecraft:lazy_untouched_probe"], None, &["minecraft:plains"], None);
        // A heightmap keeps the surface scan (which resolves every section) out of the decode.
        let hm = heightmap_longs(&[1u64; 256]);
        let doc = chunk_doc("minecraft:full", Some(0), vec![s0, s1], Some(&hm));
        let mut dec = ChunkDecoder::new(Arc::clone(&palette));
        let mut chunk = Chunk::default();
        assert!(dec.decode(&doc, &mut chunk).unwrap());
        assert_eq!(palette_len(&palette), before, "decode alone must not intern anything");

        assert_eq!(chunk.block(3, 3, 3), stone);
        assert_eq!(palette_len(&palette), before, "reading section 0 must not intern section 1");
        assert!(!chunk.names.borrow().blocks.contains_key(&b"minecraft:lazy_untouched_probe"[..]));

        assert_eq!(chunk.block(0, 16, 0), palette.block("minecraft:lazy_untouched_probe"));
        assert_eq!(palette_len(&palette), before + 1);
    }
}
