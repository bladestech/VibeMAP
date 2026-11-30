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

use std::sync::Arc;
use thiserror::Error;
use vibemap_palette::{BiomeId, BlockId, Palette};

#[derive(Debug, Error)]
pub enum WorldError {
    #[error("nbt: {0}")]
    Nbt(#[from] vibemap_nbt::NbtError),
    #[error("malformed chunk: {0}")]
    Malformed(&'static str),
}

pub type Result<T> = std::result::Result<T, WorldError>;

/// Reusable decoder: holds the palette, per-thread name→id caches and scratch buffers.
/// Create one per worker thread.
pub struct ChunkDecoder {
    palette: Arc<Palette>,
    // per-thread caches (FxHashMap<Box<[u8]>, BlockId> etc.) — implementation-defined
}

impl ChunkDecoder {
    pub fn new(palette: Arc<Palette>) -> Self { todo!() }

    /// Decode chunk NBT bytes (already decompressed). `chunk` is reused to avoid allocation.
    /// Returns Ok(false) if the chunk is not fully generated (Status != full) — `chunk` is then
    /// unspecified and must not be used.
    pub fn decode(&mut self, nbt: &[u8], chunk: &mut Chunk) -> Result<bool> { todo!() }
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
    pub fn block(&self, x: u32, y: i32, z: u32) -> BlockId { todo!() }
    #[inline]
    pub fn biome(&self, x: u32, y: i32, z: u32) -> BiomeId { todo!() }
}
