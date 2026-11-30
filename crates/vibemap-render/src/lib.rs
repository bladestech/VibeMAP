//! Top-down rendering: column walk, biome tinting, height shading, tile pyramid, encoding.
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use thiserror::Error;
use vibemap_palette::Palette;
use vibemap_world::Chunk;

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
    /// Height used for shading (top of the first opaque-or-water block).
    pub height: i32,
}

/// Walk all 256 columns of a chunk, producing colours and heights (no shading yet).
pub fn walk_chunk(chunk: &Chunk, palette: &Palette, opts: &RenderOptions, out: &mut [Column; 256]) {
    todo!()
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
    todo!()
}

/// Render (or patch) one region's lod-0 tile.
/// `only`: if Some, re-render only these local chunks (lx, lz) into the existing `tile`; else all.
/// Opens neighbouring north region from `region_dir` when needed for shading overscan.
/// Returns the number of chunks rendered.
pub struct RegionRenderer {
    palette: Arc<Palette>,
    opts: RenderOptions,
    // per-thread decoder, decompressor and buffers — implementation-defined
}

impl RegionRenderer {
    pub fn new(palette: Arc<Palette>, opts: RenderOptions) -> Self { todo!() }
    pub fn render_region(
        &mut self,
        region_dir: &Path,
        rx: i32,
        rz: i32,
        only: Option<&[(u32, u32)]>,
        tile: &mut Image,
    ) -> Result<usize> {
        todo!()
    }
}

/// `<out>/tiles/<world>/<lod>/<tx>_<tz>.<ext>`
pub fn tile_path(out: &Path, world: &str, lod: u32, tx: i32, tz: i32, ext: &str) -> PathBuf {
    out.join("tiles").join(world).join(lod.to_string()).join(format!("{tx}_{tz}.{ext}"))
}
