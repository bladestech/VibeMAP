//! Chunk decoding (Java Edition 1.18+ / 26.x chunk NBT) into a lazily-unpacked view.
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
#![forbid(unsafe_code)]

use rustc_hash::FxHashMap;
use std::sync::Arc;
use thiserror::Error;
use vibemap_nbt::{Compound, List, Value};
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

/// Reusable decoder: holds the palette, per-thread name→id caches and scratch buffers.
/// Create one per worker thread.
pub struct ChunkDecoder {
    palette: Arc<Palette>,
    block_cache: FxHashMap<Box<[u8]>, BlockId>,
    biome_cache: FxHashMap<Box<[u8]>, BiomeId>,
}

impl ChunkDecoder {
    pub fn new(palette: Arc<Palette>) -> Self {
        Self {
            palette,
            block_cache: FxHashMap::default(),
            biome_cache: FxHashMap::default(),
        }
    }

    /// Decode chunk NBT bytes (already decompressed). `chunk` is reused to avoid allocation.
    /// Returns Ok(false) if the chunk is not fully generated (Status != full) — `chunk` is then
    /// unspecified and must not be used.
    pub fn decode(&mut self, nbt: &[u8], chunk: &mut Chunk) -> Result<bool> {
        let root = vibemap_nbt::root(nbt)?;

        // Single pass over the root: capture scalars and borrowed references; everything else
        // (block_entities, entities, structures, ...) is skipped by the iterator.
        let mut full: Option<bool> = None;
        let mut x_pos = None;
        let mut z_pos = None;
        let mut y_pos = None;
        let mut data_version = 0;
        let mut sections: Option<List<'_>> = None;
        let mut heightmaps: Option<Compound<'_>> = None;
        for entry in root.iter() {
            let (name, value) = entry?;
            match name.as_bytes() {
                b"DataVersion" => data_version = int_of(&value).unwrap_or(0),
                b"xPos" => x_pos = int_of(&value),
                b"zPos" => z_pos = int_of(&value),
                b"yPos" => y_pos = int_of(&value),
                b"Status" => full = value.as_str().map(|s| is_full_status(s.as_bytes())),
                b"sections" => sections = value.as_list(),
                b"Heightmaps" => heightmaps = value.as_compound(),
                _ => {}
            }
        }

        if full != Some(true) {
            return Ok(false);
        }
        let (Some(cx), Some(cz)) = (x_pos, z_pos) else {
            return Err(WorldError::Malformed("missing xPos/zPos"));
        };

        // Pass over the section headers only (Y) to find the vertical extent.
        let mut lo: Option<i32> = None;
        let mut hi: Option<i32> = None;
        if let Some(list) = &sections {
            for v in list.iter() {
                let v = v?;
                let Some(comp) = v.as_compound() else { continue };
                let Some(y) = section_y(&comp)? else { continue };
                lo = Some(lo.map_or(y, |l| l.min(y)));
                hi = Some(hi.map_or(y, |h| h.max(y)));
            }
        }
        let min_section = y_pos.or(lo).unwrap_or(-4);
        if !(-128..=127).contains(&min_section) {
            return Err(WorldError::Malformed("yPos out of range"));
        }
        // Section Y is a signed byte, so the span is at most 256 sections.
        let count = match hi {
            Some(hi) if hi >= min_section => (hi - min_section + 1) as usize,
            _ => 0,
        };

        chunk.data_version = data_version;
        chunk.cx = cx;
        chunk.cz = cz;
        chunk.min_section = min_section;
        chunk.sections.resize_with(count, Section::default);
        for (i, sec) in chunk.sections.iter_mut().enumerate() {
            sec.reset((min_section + i as i32) as i8);
        }

        if let Some(list) = &sections {
            for v in list.iter() {
                let v = v?;
                let Some(comp) = v.as_compound() else { continue };
                let Some(y) = section_y(&comp)? else { continue };
                let slot = y - min_section;
                if slot < 0 || slot as usize >= count {
                    continue;
                }
                self.decode_section(&comp, &mut chunk.sections[slot as usize])?;
            }
        }

        let mut surface_ok = false;
        if let Some(hm) = heightmaps {
            let wanted = hm
                .get("WORLD_SURFACE")
                .ok()
                .flatten()
                .and_then(|v| v.as_long_array());
            if let Some(la) = wanted && la.len() == HEIGHTMAP_LONGS {
                let min_y = chunk.min_y();
                for (i, s) in chunk.surface.iter_mut().enumerate() {
                    let raw = (la.get_u64(i / 7) >> ((i % 7) * 9)) & 0x1FF;
                    *s = raw as i32 + min_y;
                }
                surface_ok = true;
            }
        }
        chunk.surface_computed = !surface_ok;
        if !surface_ok {
            chunk.scan_surface();
        }
        Ok(true)
    }

    fn decode_section(&mut self, comp: &Compound<'_>, sec: &mut Section) -> Result<()> {
        // `reset` seeded the default palettes; the real ones replace them.
        sec.blocks_palette.clear();
        sec.biomes_palette.clear();
        if let Some(bs) = comp.get("block_states")?.and_then(|v| v.as_compound()) {
            let palette = bs.get("palette")?.and_then(|v| v.as_list());
            if let Some(list) = palette {
                for v in list.iter() {
                    let v = v?;
                    // Block palette entry formats:
                    // - 26.x homogeneous list: plain strings ("minecraft:stone").
                    // - 26.x heterogeneous list (some entries have properties): every entry is a
                    //   compound; plain ones are wrapped as {"": "minecraft:dirt"}, others are
                    //   {id: "minecraft:oak_log", properties: {...}}.
                    // - Pre-26: {Name, Properties} compounds.
                    // Colours depend only on the name; strip any "[prop=value]" suffix too.
                    let name = match v {
                        Value::String(s) => Some(s),
                        Value::Compound(c) => {
                            let mut found = None;
                            for entry in c.iter() {
                                let (k, val) = entry?;
                                if matches!(k.as_bytes(), b"id" | b"Name" | b"") {
                                    found = val.as_str();
                                    break;
                                }
                            }
                            found
                        }
                        _ => None,
                    };
                    let id = name.map_or(BlockId::AIR, |s| {
                        let b = s.as_bytes();
                        let b = b.iter().position(|&ch| ch == b'[').map_or(b, |i| &b[..i]);
                        self.block_id(b)
                    });
                    sec.blocks_palette.push(id);
                }
            }
            if sec.blocks_palette.is_empty() {
                sec.blocks_palette.push(BlockId::AIR);
            }
            let bits = packed_bits(sec.blocks_palette.len(), 4);
            let data = bs.get("data")?.and_then(|v| v.as_long_array());
            sec.blocks_bits = 0;
            // Missing or corrupt data: every entry is palette[0] (bits stay 0).
            if bits > 0 && let Some(la) = data.filter(|la| la.len() == expected_longs(bits, BLOCK_ENTRIES)) {
                sec.blocks_bits = bits;
                sec.blocks_data.clear();
                sec.blocks_data.extend((0..la.len()).map(|i| la.get_u64(i)));
            }
        }

        if let Some(bi) = comp.get("biomes")?.and_then(|v| v.as_compound()) {
            if let Some(list) = bi.get("palette")?.and_then(|v| v.as_list()) {
                for v in list.iter() {
                    let v = v?;
                    let id = v
                        .as_str()
                        .map_or(BiomeId::PLAINS, |s| self.biome_id(s.as_bytes()));
                    sec.biomes_palette.push(id);
                }
            }
            if sec.biomes_palette.is_empty() {
                sec.biomes_palette.push(BiomeId::PLAINS);
            }
            let bits = packed_bits(sec.biomes_palette.len(), 1);
            let data = bi.get("data")?.and_then(|v| v.as_long_array());
            sec.biomes_bits = 0;
            if bits > 0 && let Some(la) = data.filter(|la| la.len() == expected_longs(bits, BIOME_ENTRIES)) {
                sec.biomes_bits = bits;
                sec.biomes_data.clear();
                sec.biomes_data.extend((0..la.len()).map(|i| la.get_u64(i)));
            }
        }
        // Sections without block_states / biomes stay all-air / plains.
        if sec.blocks_palette.is_empty() {
            sec.blocks_palette.push(BlockId::AIR);
        }
        if sec.biomes_palette.is_empty() {
            sec.biomes_palette.push(BiomeId::PLAINS);
        }
        Ok(())
    }

    #[inline]
    fn block_id(&mut self, name: &[u8]) -> BlockId {
        if let Some(&id) = self.block_cache.get(name) {
            return id;
        }
        let id = match std::str::from_utf8(name) {
            Ok(s) => self.palette.block(s),
            Err(_) => self.palette.block(&String::from_utf8_lossy(name)),
        };
        self.block_cache.insert(name.into(), id);
        id
    }

    #[inline]
    fn biome_id(&mut self, name: &[u8]) -> BiomeId {
        if let Some(&id) = self.biome_cache.get(name) {
            return id;
        }
        let id = match std::str::from_utf8(name) {
            Ok(s) => self.palette.biome(s),
            Err(_) => self.palette.biome(&String::from_utf8_lossy(name)),
        };
        self.biome_cache.insert(name.into(), id);
        id
    }
}

fn is_full_status(s: &[u8]) -> bool {
    matches!(s, b"minecraft:full" | b"full")
}

/// Integer tag (Byte/Short/Int/Long) widened to i32, if it fits.
fn int_of(v: &Value<'_>) -> Option<i32> {
    v.as_i64().and_then(|x| i32::try_from(x).ok())
}

fn section_y(comp: &Compound<'_>) -> Result<Option<i32>> {
    Ok(comp.get("Y")?.and_then(|v| int_of(&v)))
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

/// One section (16×16×16), packed.
#[derive(Default, Clone)]
pub struct Section {
    pub y: i8,
    /// Local palette resolved to global ids.
    pub blocks_palette: Vec<BlockId>,
    pub blocks_bits: u8,
    /// Packed longs (native u64, already byte-swapped).
    pub blocks_data: Vec<u64>,
    pub biomes_palette: Vec<BiomeId>,
    pub biomes_bits: u8,
    pub biomes_data: Vec<u64>,
}

impl Section {
    /// Clear to an all-air section at height `y`, keeping vector capacity.
    fn reset(&mut self, y: i8) {
        self.y = y;
        self.blocks_palette.clear();
        self.blocks_palette.push(BlockId::AIR);
        self.blocks_bits = 0;
        self.blocks_data.clear();
        self.biomes_palette.clear();
        self.biomes_palette.push(BiomeId::PLAINS);
        self.biomes_bits = 0;
        self.biomes_data.clear();
    }

    /// True when the section is known to contain only air (no unpacking needed).
    #[inline]
    fn is_all_air(&self) -> bool {
        self.blocks_bits == 0 && self.blocks_palette.first() == Some(&BlockId::AIR)
    }

    /// Extracts a `bits`-wide field from packed word `li` at bit offset `shift`. Never panics.
    #[inline]
    fn word_field(&self, li: usize, shift: usize, bits: usize) -> usize {
        let word = self.blocks_data.get(li).copied().unwrap_or(0);
        ((word >> shift) & ((1u64 << bits) - 1)) as usize
    }

    /// Block at a flat index (`(y&15)<<8 | z<<4 | x`). Never panics.
    #[inline]
    fn block_at(&self, idx: usize) -> BlockId {
        let bits = self.blocks_bits as usize;
        // Fast paths for the two most common widths avoid a runtime division.
        let raw = match bits {
            0 => 0,
            4 => self.word_field(idx >> 4, (idx & 15) * 4, bits),
            8 => self.word_field(idx >> 3, (idx & 7) * 8, bits),
            _ => {
                let epl = 64 / bits;
                self.word_field(idx / epl, (idx % epl) * bits, bits)
            }
        };
        self.blocks_palette
            .get(raw)
            .copied()
            .unwrap_or(BlockId::AIR)
    }

    /// Biome at a flat 4×4×4 cell index. Never panics.
    #[inline]
    fn biome_at(&self, cell: usize) -> BiomeId {
        let bits = self.biomes_bits as usize;
        let raw = match bits {
            0 => 0,
            _ => {
                let epl = 64 / bits;
                let word = self.biomes_data.get(cell / epl).copied().unwrap_or(0);
                ((word >> ((cell % epl) * bits)) & ((1u64 << bits) - 1)) as usize
            }
        };
        self.biomes_palette
            .get(raw)
            .copied()
            .unwrap_or(BiomeId::PLAINS)
    }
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
        }
    }
}

/// Decoded chunk view. Reused across decodes (vectors keep capacity).
pub struct Chunk {
    pub data_version: i32,
    pub cx: i32,
    pub cz: i32,
    /// Lowest section Y (yPos), e.g. -4 for min_y = -64.
    pub min_section: i32,
    /// Sections ordered by Y ascending, contiguous from `min_section` (gaps filled with empty
    /// all-air sections).
    pub sections: Vec<Section>,
    /// WORLD_SURFACE heightmap decoded to absolute "top y + 1" (i32::MIN-ish sentinel when empty
    /// is NOT used: empty columns store `min_y`).
    pub surface: [i32; 256],
    /// True if the heightmap was missing and `surface` was computed by scanning down.
    pub surface_computed: bool,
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
        sec.block_at(idx)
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
        sec.biome_at(cell)
    }

    /// Recompute `surface` by scanning each column from the top section down.
    fn scan_surface(&mut self) {
        let min_y = self.min_y();
        for z in 0..16u32 {
            for x in 0..16u32 {
                let mut top = min_y;
                'column: for si in (0..self.sections.len()).rev() {
                    if self.sections[si].is_all_air() {
                        continue;
                    }
                    let base = (self.min_section + si as i32) * 16;
                    for ly in (0..16).rev() {
                        let y = base + ly;
                        if self.block(x, y, z) != BlockId::AIR {
                            top = y + 1;
                            break 'column;
                        }
                    }
                }
                self.surface[(x + z * 16) as usize] = top;
            }
        }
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
        assert_eq!(chunk.sections[0].blocks_bits, 4);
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
        assert_eq!(chunk.sections[0].blocks_bits, 5);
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
        assert_eq!(chunk.sections[0].blocks_bits, 8);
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
        assert_eq!(chunk.sections[1].blocks_data.len(), 0);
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
        assert!(dec.block_cache.contains_key(name.as_bytes()));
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
        for _ in 0..2 {
            assert!(dec.decode(&doc, &mut chunk).unwrap());
        }
        let ptrs: Vec<(*const u64, usize, *const BlockId)> = chunk
            .sections
            .iter()
            .map(|s| (s.blocks_data.as_ptr(), s.blocks_data.capacity(), s.blocks_palette.as_ptr()))
            .collect();
        let sections_ptr = chunk.sections.as_ptr();
        let sections_cap = chunk.sections.capacity();
        for _ in 0..1000 {
            assert!(dec.decode(&doc, &mut chunk).unwrap());
        }
        let after: Vec<(*const u64, usize, *const BlockId)> = chunk
            .sections
            .iter()
            .map(|s| (s.blocks_data.as_ptr(), s.blocks_data.capacity(), s.blocks_palette.as_ptr()))
            .collect();
        assert_eq!(ptrs, after);
        assert_eq!(sections_ptr, chunk.sections.as_ptr());
        assert_eq!(sections_cap, chunk.sections.capacity());
        assert_eq!(chunk.block(0, -64, 0), dec.palette.block("minecraft:air"));
        // Local index 257 % 3 == 2 => "minecraft:dirt".
        assert_eq!(chunk.block(1, -63, 0), dec.palette.block("minecraft:dirt"));
    }
}
