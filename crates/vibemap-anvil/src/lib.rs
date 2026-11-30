//! Anvil region file (`r.<x>.<z>.mca`) access.
//!
//! Layout: 4 KiB sector-based file. Bytes 0..4096 hold 1024 big-endian u32 location entries
//! (`offset_sectors << 8 | sector_count`), bytes 4096..8192 hold 1024 big-endian u32 timestamps.
//! Chunk index = `(cx & 31) + (cz & 31) * 32`. A chunk record is a u32 BE length (including the
//! compression byte), a compression byte, then the payload. Compression ids: 1 gzip, 2 zlib,
//! 3 none, 4 LZ4 (lz4-java `LZ4Block` stream framing), 127 custom (unsupported). If bit 128 is set
//! the payload lives in an external file `c.<cx>.<cz>.mcc` next to the region file (absolute
//! chunk coords), compressed with `id & 127`.
// mmap requires unsafe; it is confined to `Region::open`.
#![deny(unsafe_op_in_unsafe_fn)]

use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AnvilError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("region header truncated")]
    TruncatedHeader,
    #[error("chunk record out of bounds")]
    OutOfBounds,
    #[error("unsupported compression {0}")]
    UnsupportedCompression(u8),
    #[error("decompression failed: {0}")]
    Decompress(String),
    #[error("bad region file name")]
    BadName,
}

pub type Result<T> = std::result::Result<T, AnvilError>;

/// Region coordinates parsed from a file name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RegionPos {
    pub x: i32,
    pub z: i32,
}

impl RegionPos {
    /// Parse `r.<x>.<z>.mca`.
    pub fn from_file_name(name: &str) -> Result<Self> { todo!() }
    pub fn file_name(&self) -> String { format!("r.{}.{}.mca", self.x, self.z) }
}

/// List all region files in a directory (unsorted). Ignores non-matching names.
pub fn list_regions(dir: &Path) -> Result<Vec<(RegionPos, PathBuf)>> {
    todo!()
}

/// A memory-mapped region file. Cheap to open; header parsed eagerly (8 KiB).
pub struct Region {
    pos: RegionPos,
    path: PathBuf,
    // mmap is None for empty (0 byte) files, which are valid and contain no chunks.
    map: Option<memmap2::Mmap>,
    locations: [u32; 1024],
    timestamps: [u32; 1024],
}

impl Region {
    pub fn open(path: &Path) -> Result<Self> { todo!() }
    pub fn pos(&self) -> RegionPos { self.pos }
    /// Local chunk coords 0..32.
    pub fn chunk_present(&self, lx: u32, lz: u32) -> bool { todo!() }
    /// Unix seconds of last save, 0 if absent.
    pub fn timestamp(&self, lx: u32, lz: u32) -> u32 { todo!() }
    pub fn timestamps(&self) -> &[u32; 1024] { &self.timestamps }

    /// Decompress the chunk at local coords into `out` (cleared first). Returns Ok(false) if the
    /// chunk is absent. `dec` holds reusable decompressor state.
    pub fn read_chunk(&self, lx: u32, lz: u32, dec: &mut Decompressor, out: &mut Vec<u8>) -> Result<bool> {
        todo!()
    }
}

/// Reusable decompression state (zlib/gzip inflaters, scratch buffers). One per thread.
#[derive(Default)]
pub struct Decompressor {
    scratch: Vec<u8>,
}

impl Decompressor {
    pub fn new() -> Self { Self::default() }
    /// Decompress `data` with compression id `kind` (1..=4) into `out` (cleared first).
    pub fn decompress(&mut self, kind: u8, data: &[u8], out: &mut Vec<u8>) -> Result<()> { todo!() }
}
