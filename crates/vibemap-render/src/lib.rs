//! Top-down rendering: column walk, biome tinting, height shading, tile pyramid, encoding.
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use thiserror::Error;
use vibemap_anvil::{Decompressor, Region};
use vibemap_palette::{BlockColor, BlockId, Palette, Tint};
use vibemap_world::{Chunk, ChunkDecoder};

pub mod encode;
pub mod pyramid;

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("anvil: {0}")]
    Anvil(#[from] vibemap_anvil::AnvilError),
    #[error("encode: {0}")]
    Encode(String),
    #[error("decode: {0}")]
    Decode(String),
}

pub type Result<T> = std::result::Result<T, RenderError>;

pub const TILE_SIZE: u32 = 512;

/// RGBA8 image, row-major, `width * height * 4` bytes. Fully transparent = never rendered.
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, rgba: vec![0; (width * height * 4) as usize] }
    }
    pub fn tile() -> Self { Self::new(TILE_SIZE, TILE_SIZE) }
}

#[derive(Debug, Clone)]
pub struct RenderOptions {
    /// Enable north-neighbour height shading.
    pub shading: bool,
    /// Max water depth considered for darkening (blocks).
    pub max_water_depth: u8,
    /// Max translucent layers blended before giving up.
    pub max_translucent: u8,
    pub biome_tint: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self { shading: true, max_water_depth: 24, max_translucent: 8, biome_tint: true }
    }
}

/// Per-column result of the walk, kept so shading can compare heights.
#[derive(Clone, Copy, Default)]
pub struct Column {
    pub rgba: [u8; 4],
    /// Height used for shading (top of the first non-invisible block).
    pub height: i32,
    /// True when the column's result is water (shaded with a fixed factor).
    water: bool,
}

/// `a * b / 255` with rounding, for 0..=255 operands.
#[inline]
fn mul255(a: u32, b: u32) -> u32 {
    (a * b + 127) / 255
}

/// Scales one channel by `f / 255` with rounding.
#[inline]
fn scale(v: u8, f: u32) -> u8 {
    ((u32::from(v) * f + 127) / 255) as u8
}

#[inline]
fn is_water(id: BlockId, c: &BlockColor) -> bool {
    id == BlockId::WATER || c.tint == Tint::Water
}

/// Walk all 256 columns of a chunk, producing colours and heights (no shading yet).
pub fn walk_chunk(chunk: &Chunk, palette: &Palette, opts: &RenderOptions, out: &mut [Column; 256]) {
    for z in 0..16u32 {
        for x in 0..16u32 {
            out[(x + z * 16) as usize] = walk_column(chunk, palette, opts, x, z);
        }
    }
}

/// Walks one column from the surface down. See ARCHITECTURE.md §4.5 for the rules.
fn walk_column(chunk: &Chunk, palette: &Palette, opts: &RenderOptions, x: u32, z: u32) -> Column {
    let min_y = chunk.min_y();
    let top = chunk.surface_y(x, z).clamp(min_y, chunk.max_y());
    let mut y = top - 1;
    let mut height: Option<i32> = None;
    // Premultiplied front-to-back accumulator of translucent layers, 0..=255 scale.
    let mut acc = [0u32; 3];
    let mut acc_a = 0u32;
    let mut layers = 0u8;
    while y >= min_y {
        let id = chunk.block(x, y, z);
        let c = palette.color(id);
        if c.is_invisible() {
            y -= 1;
            continue;
        }
        let h = *height.get_or_insert(y + 1);
        if is_water(id, &c) {
            let rgb = water_rgb(chunk, palette, opts, x, y, z, &c);
            return opaque_column(acc, acc_a, rgb, h, true);
        }
        let rgb = tinted_rgb(chunk, palette, opts, x, y, z, &c);
        if c.is_opaque() {
            return opaque_column(acc, acc_a, rgb, h, false);
        }
        // Translucent: accumulate; layers beyond the cap are passed through unblended.
        if layers < opts.max_translucent {
            let w = mul255(u32::from(c.rgba[3]), 255 - acc_a);
            for (a, b) in acc.iter_mut().zip(rgb) {
                *a += mul255(b, w);
            }
            acc_a += w;
            layers += 1;
        }
        y -= 1;
    }
    match height {
        // Only translucent layers: output them with their accumulated alpha.
        Some(h) if acc_a > 0 => {
            let rgb: [u8; 3] = std::array::from_fn(|i| ((acc[i] * 255 + acc_a / 2) / acc_a).min(255) as u8);
            Column { rgba: [rgb[0], rgb[1], rgb[2], acc_a.min(255) as u8], height: h, water: false }
        }
        Some(h) => Column { rgba: [0; 4], height: h, water: false },
        None => Column { rgba: [0; 4], height: min_y, water: false },
    }
}

/// Completes a column with an opaque base colour, compositing the translucent layers above it.
#[inline]
fn opaque_column(acc: [u32; 3], acc_a: u32, base: [u32; 3], height: i32, water: bool) -> Column {
    let rgb: [u8; 3] = std::array::from_fn(|i| (acc[i] + mul255(base[i], 255 - acc_a)).min(255) as u8);
    Column { rgba: [rgb[0], rgb[1], rgb[2], 255], height, water }
}

/// Block colour as RGB with grass/foliage biome tint applied when enabled.
#[inline]
fn tinted_rgb(chunk: &Chunk, palette: &Palette, opts: &RenderOptions, x: u32, y: i32, z: u32, c: &BlockColor) -> [u32; 3] {
    let base = [u32::from(c.rgba[0]), u32::from(c.rgba[1]), u32::from(c.rgba[2])];
    if !opts.biome_tint || !matches!(c.tint, Tint::Grass | Tint::Foliage) {
        return base;
    }
    let colors = palette.biome_colors(chunk.biome(x, y, z));
    let tint = if c.tint == Tint::Grass { colors.grass } else { colors.foliage };
    std::array::from_fn(|i| mul255(base[i], u32::from(tint[i])))
}

/// Colour of a water column whose top water block is at `top`: the floor colour blended towards
/// the biome water colour by depth. Without a floor, the water colour alone.
fn water_rgb(chunk: &Chunk, palette: &Palette, opts: &RenderOptions, x: u32, top: i32, z: u32, c: &BlockColor) -> [u32; 3] {
    let water: [u32; 3] = if opts.biome_tint {
        let w = palette.biome_colors(chunk.biome(x, top + 1, z)).water;
        std::array::from_fn(|i| u32::from(w[i]))
    } else {
        std::array::from_fn(|i| u32::from(c.rgba[i]))
    };
    let min_y = chunk.min_y();
    let mut y = top;
    let mut depth = 0u32;
    while y >= min_y {
        let id = chunk.block(x, y, z);
        if !is_water(id, &palette.color(id)) {
            break;
        }
        depth += 1;
        y -= 1;
    }
    let depth = depth.min(u32::from(opts.max_water_depth));
    // Floor: the first block below the water that is neither invisible nor water.
    let mut floor: Option<[u32; 3]> = None;
    while y >= min_y {
        let id = chunk.block(x, y, z);
        let fc = palette.color(id);
        if fc.is_invisible() || is_water(id, &fc) {
            y -= 1;
            continue;
        }
        floor = Some(tinted_rgb(chunk, palette, opts, x, y, z, &fc));
        break;
    }
    let Some(floor) = floor else { return water };
    // Water weight in per mille: 0.55 + depth * 0.03, clamped to 0.92.
    let a = (550 + depth * 30).min(920);
    std::array::from_fn(|i| (floor[i] * (1000 - a) + water[i] * a + 500) / 1000)
}

/// Apply north-neighbour shading to a chunk's columns and write them into `tile` at the
/// chunk's position within its region (`lx, lz` in 0..32). `north` is the row of heights of the
/// 16 columns directly north (z = -1), or None to compare the top row with itself.
pub fn shade_and_blit(
    cols: &[Column; 256],
    north: Option<&[i32; 16]>,
    opts: &RenderOptions,
    lx: u32,
    lz: u32,
    tile: &mut Image,
) {
    let Some((start, stride)) = chunk_rows(tile, lx, lz) else { return };
    for z in 0..16usize {
        let row = start + z * stride;
        let out = &mut tile.rgba[row..row + 64];
        for x in 0..16usize {
            let c = cols[x + z * 16];
            let px = &mut out[x * 4..x * 4 + 4];
            if c.rgba[3] == 0 {
                px.fill(0);
                continue;
            }
            let factor = if !opts.shading {
                255
            } else if c.water {
                220
            } else {
                let hn = if z == 0 { north.map(|n| n[x]) } else { Some(cols[x + (z - 1) * 16].height) };
                match hn {
                    None => 220,
                    Some(hn) if c.height > hn => 255,
                    Some(hn) if c.height == hn => 220,
                    Some(_) => 180,
                }
            };
            px[0] = scale(c.rgba[0], factor);
            px[1] = scale(c.rgba[1], factor);
            px[2] = scale(c.rgba[2], factor);
            px[3] = c.rgba[3];
        }
    }
}

/// Byte offset of the chunk's first pixel and the byte stride between its rows, or None when
/// the chunk does not fit in the tile.
#[inline]
fn chunk_rows(tile: &Image, lx: u32, lz: u32) -> Option<(usize, usize)> {
    let w = tile.width as usize;
    let h = tile.height as usize;
    let x0 = lx as usize * 16;
    let z0 = lz as usize * 16;
    if lx >= 32 || lz >= 32 || x0 + 16 > w || z0 + 16 > h || tile.rgba.len() < w * h * 4 {
        return None;
    }
    Some(((z0 * w + x0) * 4, w * 4))
}

fn clear_chunk(tile: &mut Image, lx: u32, lz: u32) {
    let Some((start, stride)) = chunk_rows(tile, lx, lz) else { return };
    for z in 0..16usize {
        let row = start + z * stride;
        tile.rgba[row..row + 64].fill(0);
    }
}

/// Bottom row (z = 15) heights of a walked chunk.
#[inline]
fn bottom_row(cols: &[Column; 256]) -> [i32; 16] {
    std::array::from_fn(|x| cols[x + 15 * 16].height)
}

/// Opens `r.<rx>.<rz>.mca` if it exists. A missing file is `Ok(None)`.
fn open_region(region_dir: &Path, rx: i32, rz: i32) -> Result<Option<Region>> {
    let path = region_dir.join(format!("r.{rx}.{rz}.mca"));
    if !path.is_file() {
        return Ok(None);
    }
    Ok(Some(Region::open(&path)?))
}

/// Renders one region at a time. One per worker thread; not shared.
///
/// Holds the palette used for both decoding and colour lookup (palette ids are per instance),
/// plus reusable decoder, decompressor, NBT buffer, chunk, column and row-buffers.
pub struct RegionRenderer {
    palette: Arc<Palette>,
    opts: RenderOptions,
    decoder: ChunkDecoder,
    decompressor: Decompressor,
    nbt: Vec<u8>,
    chunk: Chunk,
    cols: [Column; 256],
    /// Bottom-row heights of each local column's most recent rendered chunk. During a full
    /// render this is the chunk row above (lz - 1) while row lz is being processed.
    bottom: [[i32; 16]; 32],
    bottom_valid: [bool; 32],
    errors: usize,
}

impl RegionRenderer {
    pub fn new(palette: Arc<Palette>, opts: RenderOptions) -> Self {
        Self {
            decoder: ChunkDecoder::new(Arc::clone(&palette)),
            palette,
            opts,
            decompressor: Decompressor::new(),
            nbt: Vec::new(),
            chunk: Chunk::default(),
            cols: [Column::default(); 256],
            bottom: [[0; 16]; 32],
            bottom_valid: [false; 32],
            errors: 0,
        }
    }

    /// Number of corrupt chunks (failed decompression or NBT decoding) seen by the last
    /// `render_region` call.
    pub fn last_errors(&self) -> usize {
        self.errors
    }

    /// Render (or patch) one region's lod-0 tile.
    ///
    /// `only`: if Some, re-render only these local chunks (lx, lz) into the existing `tile`,
    /// clearing those that are absent; else render the whole region into a cleared tile.
    /// Returns the number of chunks blitted. Corrupt chunks are skipped and counted in
    /// `last_errors`.
    pub fn render_region(
        &mut self,
        region_dir: &Path,
        rx: i32,
        rz: i32,
        only: Option<&[(u32, u32)]>,
        tile: &mut Image,
    ) -> Result<usize> {
        self.errors = 0;
        let region = open_region(region_dir, rx, rz)?;
        match only {
            None => self.render_full(region_dir, rx, rz, region.as_ref(), tile),
            Some(list) => self.render_partial(region_dir, rx, rz, region.as_ref(), list, tile),
        }
    }

    fn render_full(
        &mut self,
        region_dir: &Path,
        rx: i32,
        rz: i32,
        region: Option<&Region>,
        tile: &mut Image,
    ) -> Result<usize> {
        tile.rgba.fill(0);
        let Some(region) = region else { return Ok(0) };
        self.bottom_valid = [false; 32];

        // Row 0 shades against the bottom row of the region to the north (not blitted).
        if let Some(north) = self.open_or_count(region_dir, rx, rz - 1) {
            for lx in 0..32u32 {
                if self.load(&north, lx, 31) {
                    walk_chunk(&self.chunk, &self.palette, &self.opts, &mut self.cols);
                    self.bottom[lx as usize] = bottom_row(&self.cols);
                    self.bottom_valid[lx as usize] = true;
                }
            }
        }

        let mut rendered = 0;
        for lz in 0..32u32 {
            for lx in 0..32u32 {
                let i = lx as usize;
                if !self.load(region, lx, lz) {
                    self.bottom_valid[i] = false;
                    continue;
                }
                walk_chunk(&self.chunk, &self.palette, &self.opts, &mut self.cols);
                let north = self.bottom_valid[i].then_some(self.bottom[i]);
                shade_and_blit(&self.cols, north.as_ref(), &self.opts, lx, lz, tile);
                self.bottom[i] = bottom_row(&self.cols);
                self.bottom_valid[i] = true;
                rendered += 1;
            }
        }
        Ok(rendered)
    }

    fn render_partial(
        &mut self,
        region_dir: &Path,
        rx: i32,
        rz: i32,
        region: Option<&Region>,
        list: &[(u32, u32)],
        tile: &mut Image,
    ) -> Result<usize> {
        // Each requested chunk also re-renders its south neighbour in the same region, because
        // that neighbour's top row shades against this chunk. A south neighbour in the region
        // below (lz = 31) is NOT re-rendered: its top row keeps the old shading until that
        // region is patched itself. Accepted inaccuracy.
        let mut want = [false; 1024];
        for &(lx, lz) in list {
            if lx >= 32 || lz >= 32 {
                continue;
            }
            want[(lz * 32 + lx) as usize] = true;
            if lz + 1 < 32 {
                want[((lz + 1) * 32 + lx) as usize] = true;
            }
        }
        let north_region = if want[..32].iter().any(|&w| w) {
            self.open_or_count(region_dir, rx, rz - 1)
        } else {
            None
        };

        let mut rendered = 0;
        // Index order is row-major (lz outer, lx inner), i.e. sorted by lz then lx.
        for idx in (0..1024usize).filter(|&i| want[i]) {
            let lz = (idx / 32) as u32;
            let lx = (idx % 32) as u32;
            let Some(cur) = region.filter(|r| r.chunk_present(lx, lz)) else {
                clear_chunk(tile, lx, lz);
                continue;
            };
            let north = self.north_row(region, north_region.as_ref(), lx, lz);
            if !self.load(cur, lx, lz) {
                clear_chunk(tile, lx, lz);
                continue;
            }
            walk_chunk(&self.chunk, &self.palette, &self.opts, &mut self.cols);
            shade_and_blit(&self.cols, north.as_ref(), &self.opts, lx, lz, tile);
            rendered += 1;
        }
        Ok(rendered)
    }

    /// Bottom row of the chunk directly north of (lx, lz): same region, or the north region
    /// for lz = 0. None when that chunk is absent, not full, or corrupt.
    fn north_row(&mut self, same: Option<&Region>, north: Option<&Region>, lx: u32, lz: u32) -> Option<[i32; 16]> {
        let (src, nlz) = if lz == 0 { (north?, 31) } else { (same?, lz - 1) };
        if !self.load(src, lx, nlz) {
            return None;
        }
        walk_chunk(&self.chunk, &self.palette, &self.opts, &mut self.cols);
        Some(bottom_row(&self.cols))
    }

    fn open_or_count(&mut self, region_dir: &Path, rx: i32, rz: i32) -> Option<Region> {
        match open_region(region_dir, rx, rz) {
            Ok(r) => r,
            Err(_) => {
                self.errors += 1;
                None
            }
        }
    }

    /// Reads and decodes a full chunk into `self.chunk`. Returns false when the chunk is absent,
    /// not fully generated, or corrupt (corrupt ones are counted in `self.errors`).
    fn load(&mut self, region: &Region, lx: u32, lz: u32) -> bool {
        match region.read_chunk(lx, lz, &mut self.decompressor, &mut self.nbt) {
            Ok(true) => {}
            Ok(false) => return false,
            Err(_) => {
                self.errors += 1;
                return false;
            }
        }
        match self.decoder.decode(&self.nbt, &mut self.chunk) {
            Ok(full) => full,
            Err(_) => {
                self.errors += 1;
                false
            }
        }
    }
}

/// `<out>/tiles/<world>/<lod>/<tx>_<tz>.<ext>`
pub fn tile_path(out: &Path, world: &str, lod: u32, tx: i32, tz: i32, ext: &str) -> PathBuf {
    out.join("tiles").join(world).join(lod.to_string()).join(format!("{tx}_{tz}.{ext}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;
    use std::sync::OnceLock;
    use vibemap_palette::BiomeId;
    use vibemap_world::Section;

    // ---- shared fixtures ----

    /// One palette instance for the whole test run: ids are per instance.
    fn palette() -> Arc<Palette> {
        static P: OnceLock<Arc<Palette>> = OnceLock::new();
        P.get_or_init(|| Arc::new(Palette::builtin())).clone()
    }

    fn walk(chunk: &Chunk, opts: &RenderOptions) -> [Column; 256] {
        let mut cols = [Column::default(); 256];
        walk_chunk(chunk, &palette(), opts, &mut cols);
        cols
    }

    fn col(chunk: &Chunk, x: u32, z: u32) -> Column {
        walk(chunk, &RenderOptions::default())[(x + z * 16) as usize]
    }

    /// Bits per entry for a palette of `len` entries, at least 4 for block data.
    fn bits_for(len: usize) -> u32 {
        if len <= 1 {
            return 0;
        }
        (usize::BITS - (len - 1).leading_zeros()).max(4)
    }

    /// Packs one raw value per entry, `bits` wide, never spanning longs.
    fn pack(raw: &[u64], bits: u32) -> Vec<u64> {
        let epl = (64 / bits) as usize;
        let mut out = vec![0u64; raw.len().div_ceil(epl)];
        for (i, &v) in raw.iter().enumerate() {
            out[i / epl] |= v << ((i % epl) as u32 * bits);
        }
        out
    }

    /// Section from a 4096-entry block grid indexed `(y & 15) << 8 | z << 4 | x`. Plains biome.
    fn section(y: i32, grid: &[BlockId]) -> Section {
        let mut ids: Vec<BlockId> = Vec::new();
        let mut raw = Vec::with_capacity(grid.len());
        for &id in grid {
            let idx = match ids.iter().position(|&p| p == id) {
                Some(i) => i,
                None => {
                    ids.push(id);
                    ids.len() - 1
                }
            };
            raw.push(idx as u64);
        }
        let bits = bits_for(ids.len());
        let data = if bits == 0 { Vec::new() } else { pack(&raw, bits) };
        Section {
            y: y as i8,
            blocks_palette: ids,
            blocks_bits: bits as u8,
            blocks_data: data,
            biomes_palette: vec![BiomeId::PLAINS],
            biomes_bits: 0,
            biomes_data: Vec::new(),
        }
    }

    /// Chunk with `nsec` sections starting at section `min_section`. Surface is computed from
    /// the non-air blocks (as a WORLD_SURFACE heightmap would).
    fn build_chunk(min_section: i32, nsec: usize, block: impl Fn(u32, i32, u32) -> BlockId) -> Chunk {
        let mut chunk = Chunk {
            data_version: 0,
            cx: 0,
            cz: 0,
            min_section,
            sections: Vec::new(),
            surface: [min_section * 16; 256],
            surface_computed: false,
        };
        for s in 0..nsec {
            let y0 = (min_section + s as i32) * 16;
            let mut grid = vec![BlockId::AIR; 4096];
            for ly in 0..16usize {
                for z in 0..16usize {
                    for x in 0..16usize {
                        grid[(ly << 8) | (z << 4) | x] = block(x as u32, y0 + ly as i32, z as u32);
                    }
                }
            }
            chunk.sections.push(section(min_section + s as i32, &grid));
        }
        for z in 0..16u32 {
            for x in 0..16u32 {
                let top = (chunk.min_y()..chunk.max_y())
                    .rev()
                    .find(|&y| chunk.block(x, y, z) != BlockId::AIR)
                    .map_or(chunk.min_y(), |y| y + 1);
                chunk.surface[(x + z * 16) as usize] = top;
            }
        }
        chunk
    }

    /// Replaces the biome of every 4x4x4 cell with `biome(x, y, z)` (cell corner coordinates).
    fn set_biomes(chunk: &mut Chunk, biome: impl Fn(u32, i32, u32) -> BiomeId) {
        for sec in &mut chunk.sections {
            let y0 = i32::from(sec.y) * 16;
            let mut cells = Vec::with_capacity(64);
            for cell in 0..64usize {
                let cx = (cell & 3) as u32;
                let cz = ((cell >> 2) & 3) as u32;
                let cy = ((cell >> 4) & 3) as i32;
                cells.push(biome(cx * 4, y0 + cy * 4, cz * 4));
            }
            let mut palette_ids: Vec<BiomeId> = Vec::new();
            let mut raw = Vec::with_capacity(64);
            for &b in &cells {
                let idx = match palette_ids.iter().position(|&p| p == b) {
                    Some(i) => i,
                    None => {
                        palette_ids.push(b);
                        palette_ids.len() - 1
                    }
                };
                raw.push(idx as u64);
            }
            let bits = if palette_ids.len() <= 1 { 0 } else { bits_for(palette_ids.len()).min(16) };
            sec.biomes_palette = palette_ids;
            sec.biomes_bits = bits as u8;
            sec.biomes_data = if bits == 0 { Vec::new() } else { pack(&raw, bits) };
        }
    }

    fn px(img: &Image, x: u32, z: u32) -> [u8; 4] {
        let i = ((z * img.width + x) * 4) as usize;
        [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2], img.rgba[i + 3]]
    }

    fn mul(a: u8, b: u8) -> u8 {
        mul255(u32::from(a), u32::from(b)) as u8
    }

    // ---- column walk ----

    #[test]
    fn opaque_stone_column_colour_and_height() {
        let p = palette();
        let stone = p.block("minecraft:stone");
        let chunk = build_chunk(-4, 2, |_, y, _| if y <= -61 { stone } else { BlockId::AIR });
        let s = p.color(stone).rgba;
        let c = col(&chunk, 3, 4);
        assert_eq!(c.rgba, [s[0], s[1], s[2], 255]);
        assert_eq!(c.height, -60);
        // Every column of the chunk is the same.
        assert!(walk(&chunk, &RenderOptions::default()).iter().all(|c| c.height == -60 && c.rgba[3] == 255));
    }

    #[test]
    fn grass_tint_differs_between_plains_and_desert() {
        let p = palette();
        let grass = p.block("minecraft:grass_block");
        let stone = p.block("minecraft:stone");
        let make = || build_chunk(-4, 1, |_, y, _| if y == -61 { grass } else if y < -61 { stone } else { BlockId::AIR });
        let base = p.color(grass).rgba;
        let plains_tint = p.biome_colors(BiomeId::PLAINS).grass;
        let desert_tint = p.biome_colors(p.biome("minecraft:desert")).grass;
        assert_ne!(plains_tint, desert_tint);

        let plains = make();
        let mut desert = make();
        set_biomes(&mut desert, |_, _, _| p.biome("minecraft:desert"));

        let expect = |t: [u8; 3]| [mul(base[0], t[0]), mul(base[1], t[1]), mul(base[2], t[2])];
        let got_plains = col(&plains, 5, 5).rgba;
        let got_desert = col(&desert, 5, 5).rgba;
        assert_eq!(got_plains[..3], expect(plains_tint));
        assert_eq!(got_desert[..3], expect(desert_tint));
        assert_ne!(got_plains, got_desert);

        // Tinting disabled: palette colour as is.
        let opts = RenderOptions { biome_tint: false, ..RenderOptions::default() };
        let untinted = walk(&desert, &opts)[5 + 5 * 16];
        assert_eq!(untinted.rgba[..3], base[..3]);
    }

    #[test]
    fn water_darkens_with_depth_over_stone() {
        let p = palette();
        let stone = p.block("minecraft:stone");
        let s = p.color(stone).rgba;
        let water_rgb = p.biome_colors(BiomeId::PLAINS).water;
        let mut reds = Vec::new();
        for d in [1i32, 3, 6, 10] {
            let chunk = build_chunk(-4, 3, |_, y, _| {
                if y < -40 {
                    stone
                } else if y < -40 + d {
                    BlockId::WATER
                } else {
                    BlockId::AIR
                }
            });
            let c = col(&chunk, 2, 2);
            assert_eq!(c.height, -40 + d, "water surface height");
            assert_eq!(c.rgba[3], 255);
            // Expected: floor blended towards water by weight 0.55 + depth * 0.03.
            let a = (550 + d as u32 * 30).min(920);
            let exp_r = (u32::from(s[0]) * (1000 - a) + u32::from(water_rgb[0]) * a + 500) / 1000;
            assert_eq!(u32::from(c.rgba[0]), exp_r);
            reds.push(c.rgba[0]);
        }
        assert!(reds.windows(2).all(|w| w[1] < w[0]), "darkening must grow with depth: {reds:?}");

        // The depth cap limits darkening: depth 10 with a cap of 4 equals depth 4.
        let deep = build_chunk(-4, 3, |_, y, _| if y < -40 { stone } else if y < -30 { BlockId::WATER } else { BlockId::AIR });
        let shallow = build_chunk(-4, 3, |_, y, _| if y < -40 { stone } else if y < -36 { BlockId::WATER } else { BlockId::AIR });
        let capped = RenderOptions { max_water_depth: 4, ..RenderOptions::default() };
        assert_eq!(walk(&deep, &capped)[0].rgba, walk(&shallow, &RenderOptions::default())[0].rgba);
    }

    #[test]
    fn water_without_floor_uses_water_colour() {
        let p = palette();
        let chunk = build_chunk(-4, 2, |_, y, _| if y < -45 { BlockId::WATER } else { BlockId::AIR });
        let c = col(&chunk, 5, 5);
        let w = p.biome_colors(BiomeId::PLAINS).water;
        assert_eq!(c.rgba, [w[0], w[1], w[2], 255]);
        assert_eq!(c.height, -45);
    }

    #[test]
    fn translucent_glass_blends_over_stone() {
        let p = palette();
        let glass = p.block("minecraft:glass");
        let stone = p.block("minecraft:stone");
        let chunk = build_chunk(-4, 1, |_, y, _| if y == -61 { glass } else if y < -61 { stone } else { BlockId::AIR });
        let g = p.color(glass).rgba;
        let s = p.color(stone).rgba;
        let a = u32::from(g[3]);
        assert!(a > 0 && a < 255, "glass must be translucent for this test");
        // Front-to-back: the glass weight is a (its accumulator alpha), the stone gets the rest.
        let exp: [u8; 3] = std::array::from_fn(|i| {
            (mul255(u32::from(g[i]), a) + mul255(u32::from(s[i]), 255 - a)) as u8
        });
        let c = col(&chunk, 1, 1);
        assert_eq!(c.rgba, [exp[0], exp[1], exp[2], 255]);
        assert_eq!(c.height, -60, "height is the glass top");
    }

    #[test]
    fn invisible_torch_is_skipped() {
        let p = palette();
        let stone = p.block("minecraft:stone");
        let torch = p.block("minecraft:torch");
        assert!(p.color(torch).is_invisible());
        let chunk = build_chunk(-4, 2, |_, y, _| {
            if y <= -61 {
                stone
            } else if y == -60 {
                torch
            } else {
                BlockId::AIR
            }
        });
        let s = p.color(stone).rgba;
        let c = col(&chunk, 7, 7);
        assert_eq!(c.rgba, [s[0], s[1], s[2], 255]);
        assert_eq!(c.height, -60, "height is the top of the stone, not the torch");
    }

    #[test]
    fn empty_column_is_transparent_at_min_y() {
        let chunk = build_chunk(-4, 2, |_, _, _| BlockId::AIR);
        let c = col(&chunk, 0, 0);
        assert_eq!(c.rgba, [0, 0, 0, 0]);
        assert_eq!(c.height, -64);
    }

    // ---- shading and blit ----

    fn flat_cols(h: i32) -> [Column; 256] {
        [Column { rgba: [100, 100, 100, 255], height: h, water: false }; 256]
    }

    #[test]
    fn shading_higher_equal_lower_and_north_row() {
        let opts = RenderOptions::default();
        let mut cols = flat_cols(10);
        cols[3 + 5 * 16].height = 11; // higher than z=4
        cols[7 + 6 * 16].height = 9; // lower than z=5
        let mut tile = Image::tile();
        shade_and_blit(&cols, None, &opts, 1, 2, &mut tile);
        // Chunk (1, 2) occupies pixels x 16..32, z 32..48.
        assert_eq!(px(&tile, 16 + 3, 32 + 5)[0], 100, "higher -> full brightness");
        assert_eq!(px(&tile, 16 + 3, 32 + 4)[0], 86, "equal -> 220/255");
        assert_eq!(px(&tile, 16 + 7, 32 + 6)[0], 71, "lower -> 180/255");
        assert_eq!(px(&tile, 16, 32), [86, 86, 86, 255], "top row without north is neutral");
        assert_eq!(px(&tile, 0, 0), [0, 0, 0, 0], "other chunks untouched");
    }

    #[test]
    fn north_row_decides_top_row_shading() {
        let opts = RenderOptions::default();
        let cols = flat_cols(10);
        let mut tile = Image::tile();
        shade_and_blit(&cols, Some(&[11; 16]), &opts, 0, 0, &mut tile);
        assert_eq!(px(&tile, 0, 0)[0], 71, "north is higher -> lower shade");
        shade_and_blit(&cols, Some(&[9; 16]), &opts, 0, 0, &mut tile);
        assert_eq!(px(&tile, 0, 0)[0], 100, "north is lower -> full brightness");
        shade_and_blit(&cols, Some(&[10; 16]), &opts, 0, 0, &mut tile);
        assert_eq!(px(&tile, 0, 0)[0], 86, "north equal -> neutral");
    }

    #[test]
    fn transparent_and_water_columns_and_shading_off() {
        let opts = RenderOptions::default();
        let mut cols = flat_cols(10);
        cols[0].rgba[3] = 0;
        cols[5] = Column { rgba: [50, 60, 200, 255], height: 20, water: true };
        let mut tile = Image::tile();
        tile.rgba.fill(9);
        shade_and_blit(&cols, None, &opts, 0, 0, &mut tile);
        assert_eq!(px(&tile, 0, 0), [0, 0, 0, 0], "transparent column is written as zero");
        // Water: fixed 220/255 factor regardless of height.
        assert_eq!(px(&tile, 5, 0), [scale(50, 220), scale(60, 220), scale(200, 220), 255]);

        let off = RenderOptions { shading: false, ..RenderOptions::default() };
        shade_and_blit(&flat_cols(10), Some(&[20; 16]), &off, 0, 0, &mut tile);
        assert_eq!(px(&tile, 1, 1), [100, 100, 100, 255]);
    }

    // ---- region rendering ----

    fn zlib(data: &[u8]) -> Vec<u8> {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    fn named(tag: u8, name: &str, payload: &[u8]) -> Vec<u8> {
        let mut v = vec![tag];
        v.extend_from_slice(&(name.len() as u16).to_be_bytes());
        v.extend_from_slice(name.as_bytes());
        v.extend_from_slice(payload);
        v
    }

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

    /// Chunk NBT (uncompressed): one section Y=-4 with `layers` full layers of `floor` from the
    /// bottom (air above), plains biomes, status full, no heightmap (surface is scanned).
    fn chunk_nbt(cx: i32, cz: i32, layers: u32, floor: &str) -> Vec<u8> {
        let mut raw = vec![0u64; 4096];
        for (i, v) in raw.iter_mut().enumerate() {
            if (i >> 8) < layers as usize {
                *v = 1;
            }
        }
        let data = pack(&raw, 4);
        let block_states = compound(
            "block_states",
            vec![
                list_of_compounds(
                    "palette",
                    vec![comp(vec![string("Name", "minecraft:air")]), comp(vec![string("Name", floor)])],
                ),
                long_array("data", &data),
            ],
        );
        let biomes = compound("biomes", vec![list_of_strings("palette", &["minecraft:plains"])]);
        let section = comp(vec![named(1, "Y", &[(-4i8) as u8]), block_states, biomes]);
        let mut doc = vec![10u8, 0, 0];
        doc.extend(comp(vec![
            int("DataVersion", 4325),
            int("xPos", cx),
            int("zPos", cz),
            int("yPos", -4),
            string("Status", "minecraft:full"),
            list_of_compounds("sections", vec![section]),
        ]));
        doc
    }

    /// Writes `r.<rx>.<rz>.mca` with the given `(lx, lz, compressed record payload)` entries.
    fn write_region(dir: &Path, rx: i32, rz: i32, records: &[(u32, u32, Vec<u8>)]) {
        let mut header = vec![0u8; 8192];
        let mut body = Vec::new();
        let mut next_sector = 2u32;
        for (lx, lz, payload) in records {
            let mut rec = ((payload.len() + 1) as u32).to_be_bytes().to_vec();
            rec.push(2); // zlib
            rec.extend_from_slice(payload);
            let sectors = rec.len().div_ceil(4096);
            rec.resize(sectors * 4096, 0);
            let idx = (lx + lz * 32) as usize;
            let loc = (next_sector << 8) | sectors as u32;
            header[idx * 4..idx * 4 + 4].copy_from_slice(&loc.to_be_bytes());
            header[4096 + idx * 4..4096 + idx * 4 + 4].copy_from_slice(&1u32.to_be_bytes());
            body.extend_from_slice(&rec);
            next_sector += sectors as u32;
        }
        header.extend(body);
        std::fs::write(dir.join(format!("r.{rx}.{rz}.mca")), header).unwrap();
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vibemap-render-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn assert_chunk_eq(a: &Image, b: &Image, lx: u32, lz: u32) {
        for z in 0..16 {
            for x in 0..16 {
                let (px_x, px_z) = (lx * 16 + x, lz * 16 + z);
                assert_eq!(px(a, px_x, px_z), px(b, px_x, px_z), "pixel {px_x},{px_z}");
            }
        }
    }

    #[test]
    fn region_full_and_partial_render() {
        let dir = temp_dir("full");
        let stone = "minecraft:stone";
        write_region(
            &dir,
            0,
            0,
            &[
                (0, 0, zlib(&chunk_nbt(0, 0, 4, stone))),
                (1, 0, zlib(&chunk_nbt(1, 0, 4, "minecraft:grass_block"))),
                (0, 1, zlib(&chunk_nbt(0, 1, 4, stone))),
            ],
        );
        let p = palette();
        let mut r = RegionRenderer::new(p.clone(), RenderOptions::default());
        let mut full = Image::tile();
        assert_eq!(r.render_region(&dir, 0, 0, None, &mut full).unwrap(), 3);
        assert_eq!(r.last_errors(), 0);

        // Flat terrain: interior and top-row (no north region) both use 220/255.
        let s = p.color(p.block(stone)).rgba;
        assert_eq!(px(&full, 0, 0), [scale(s[0], 220), scale(s[1], 220), scale(s[2], 220), 255]);
        assert_eq!(px(&full, 16, 0)[3], 255, "grass chunk is opaque");
        assert_eq!(px(&full, 32, 0), [0, 0, 0, 0], "absent chunk is transparent");

        // Partial: (1,0) plus its south neighbour (1,1), which is absent.
        let mut part = Image::tile();
        assert_eq!(r.render_region(&dir, 0, 0, Some(&[(1, 0)]), &mut part).unwrap(), 1);
        assert_chunk_eq(&part, &full, 1, 0);
        assert_eq!(px(&part, 0, 0), [0, 0, 0, 0], "untouched chunk stays empty");

        // Partial: (0,1) reads its north neighbour (0,0) from the same region.
        let mut part2 = Image::tile();
        assert_eq!(r.render_region(&dir, 0, 0, Some(&[(0, 1)]), &mut part2).unwrap(), 1);
        assert_chunk_eq(&part2, &full, 0, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn north_region_bottom_row_shades_row_zero() {
        // Region (0,0) chunk (0,31) has its floor one block lower than region (0,1) chunk (0,0).
        let with_north = temp_dir("north");
        write_region(&with_north, 0, 0, &[(0, 31, zlib(&chunk_nbt(0, 31, 3, "minecraft:stone")))]);
        write_region(&with_north, 0, 1, &[(0, 0, zlib(&chunk_nbt(0, 32, 4, "minecraft:stone")))]);
        let without_north = temp_dir("north-missing");
        write_region(&without_north, 0, 1, &[(0, 0, zlib(&chunk_nbt(0, 32, 4, "minecraft:stone")))]);

        let p = palette();
        let s = p.color(p.block("minecraft:stone")).rgba;
        let mut r = RegionRenderer::new(p.clone(), RenderOptions::default());
        let mut tile = Image::tile();
        assert_eq!(r.render_region(&with_north, 0, 1, None, &mut tile).unwrap(), 1);
        assert_eq!(px(&tile, 0, 0), [s[0], s[1], s[2], 255], "higher than north -> full brightness");

        let mut tile2 = Image::tile();
        assert_eq!(r.render_region(&without_north, 0, 1, None, &mut tile2).unwrap(), 1);
        assert_eq!(px(&tile2, 0, 0), [scale(s[0], 220), scale(s[1], 220), scale(s[2], 220), 255]);

        let _ = std::fs::remove_dir_all(&with_north);
        let _ = std::fs::remove_dir_all(&without_north);
    }

    #[test]
    fn corrupt_chunks_are_skipped_and_counted() {
        let dir = temp_dir("corrupt");
        write_region(
            &dir,
            0,
            0,
            &[(0, 0, zlib(&chunk_nbt(0, 0, 4, "minecraft:stone"))), (1, 0, vec![1, 2, 3])],
        );
        let mut r = RegionRenderer::new(palette(), RenderOptions::default());
        let mut tile = Image::tile();
        assert_eq!(r.render_region(&dir, 0, 0, None, &mut tile).unwrap(), 1);
        assert_eq!(r.last_errors(), 1);
        assert_eq!(px(&tile, 16, 0), [0, 0, 0, 0]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_region_clears_tile_or_chunk_areas() {
        let dir = temp_dir("missing");
        let mut r = RegionRenderer::new(palette(), RenderOptions::default());
        let mut tile = Image::tile();
        tile.rgba.fill(9);
        assert_eq!(r.render_region(&dir, 5, 5, None, &mut tile).unwrap(), 0);
        assert!(tile.rgba.iter().all(|&b| b == 0));

        tile.rgba.fill(9);
        assert_eq!(r.render_region(&dir, 5, 5, Some(&[(2, 3)]), &mut tile).unwrap(), 0);
        assert_eq!(px(&tile, 2 * 16, 3 * 16), [0, 0, 0, 0]);
        assert_eq!(px(&tile, 0, 0), [9, 9, 9, 9]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Renders the real region `r.0.0` from `VIBEMAP_TEST_REGION_DIR` when set; skipped otherwise.
    #[test]
    fn real_region_renders_mostly_opaque() {
        let Some(dir) = std::env::var_os("VIBEMAP_TEST_REGION_DIR") else {
            eprintln!("VIBEMAP_TEST_REGION_DIR not set, skipping");
            return;
        };
        let dir = PathBuf::from(dir);
        let mut r = RegionRenderer::new(palette(), RenderOptions::default());
        let mut tile = Image::tile();
        let chunks = r.render_region(&dir, 0, 0, None, &mut tile).unwrap();
        let opaque = tile.rgba.chunks(4).filter(|p| p[3] == 255).count();
        let ratio = opaque as f64 / f64::from(TILE_SIZE * TILE_SIZE);
        let out = std::env::temp_dir().join("vibemap-real-r.0.0.png");
        encode::write_tile(&out, &tile, encode::Format::Png).unwrap();
        eprintln!("real r.0.0: {chunks} chunks, {:.2}% opaque, errors {}, wrote {}", ratio * 100.0, r.last_errors(), out.display());
        assert!(ratio > 0.9, "opaque ratio {ratio:.3}");
    }
}
