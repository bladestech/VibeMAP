//! Block and biome colour tables.
//!
//! Block names are interned to dense [`BlockId`]s so the render hot path is an array index.
//! Unknown names get a heuristic colour (by name patterns) and are interned on first sight;
//! interning takes a write lock only on a miss, and callers are expected to cache per-section
//! palette → BlockId maps, so misses are rare.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::path::Path;
use thiserror::Error;

pub mod colorgen;
pub mod fallback;

#[derive(Debug, Error)]
pub enum PaletteError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("zip: {0}")]
    Zip(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, PaletteError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BiomeId(pub u16);

/// Well-known ids, guaranteed by every palette.
impl BlockId {
    pub const AIR: BlockId = BlockId(0);
    pub const WATER: BlockId = BlockId(1);
}
impl BiomeId {
    pub const PLAINS: BiomeId = BiomeId(0);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Tint {
    #[default]
    None,
    Grass,
    Foliage,
    Water,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockColor {
    pub rgba: [u8; 4],
    pub tint: Tint,
}

impl BlockColor {
    pub fn is_invisible(&self) -> bool { self.rgba[3] == 0 }
    pub fn is_opaque(&self) -> bool { self.rgba[3] == 255 }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BiomeColors {
    pub grass: [u8; 3],
    pub foliage: [u8; 3],
    pub water: [u8; 3],
}

/// On-disk palette format (ARCHITECTURE.md §4.3).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PaletteFile {
    pub version: u32,
    pub blocks: std::collections::BTreeMap<String, BlockEntry>,
    pub biomes: std::collections::BTreeMap<String, BiomeColors>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct BlockEntry {
    pub rgba: [u8; 4],
    #[serde(default)]
    pub tint: Tint,
}

/// Loaded, interned palette. `Sync`; share via `Arc`.
///
/// Performance contract:
/// - `color()` / `biome_colors()` must be lock-free (e.g. a fixed `Box<[OnceLock<BlockColor>]>`
///   of capacity 65536 written once per id at intern time).
/// - `block()` / `biome()` may take a lock on miss; hot callers (vibemap-world's ChunkDecoder)
///   keep a per-thread name → id cache in front of it.
pub struct Palette {
    // implementation-defined
}

impl Palette {
    /// Build from a palette file. Air variants (air, cave_air, void_air) map to BlockId::AIR,
    /// water to BlockId::WATER, plains to BiomeId::PLAINS, regardless of file content.
    pub fn from_file(file: PaletteFile) -> Self { todo!() }
    pub fn load(path: &Path) -> Result<Self> { todo!() }
    /// The compiled-in fallback palette.
    pub fn builtin() -> Self { Self::from_file(fallback::builtin_palette_file()) }
    /// Merge: entries from `overlay` win.
    pub fn merged(base: PaletteFile, overlay: PaletteFile) -> Self { todo!() }

    /// Intern a namespaced block name ("minecraft:stone"). Names without namespace get "minecraft:".
    pub fn block(&self, name: &str) -> BlockId { todo!() }
    pub fn biome(&self, name: &str) -> BiomeId { todo!() }
    #[inline]
    pub fn color(&self, id: BlockId) -> BlockColor { todo!() }
    #[inline]
    pub fn biome_colors(&self, id: BiomeId) -> BiomeColors { todo!() }
    pub fn block_name(&self, id: BlockId) -> Option<String> { todo!() }
}
