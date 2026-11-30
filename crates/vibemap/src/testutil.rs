//! Helpers for unit tests: temporary directories and synthetic region files.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let p = std::env::temp_dir().join(format!("vibemap-test-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// One chunk record: local coords, header timestamp, and the already-compressed payload
/// (the compression byte is always written as 2 = zlib).
pub struct RawChunk {
    pub lx: u32,
    pub lz: u32,
    pub ts: u32,
    pub data: Vec<u8>,
}

/// Build the bytes of an anvil region file holding `chunks`.
pub fn region_bytes(chunks: &[RawChunk]) -> Vec<u8> {
    let mut header = vec![0u8; 8192];
    let mut body = Vec::new();
    let mut sector = 2u32;
    for c in chunks {
        let idx = (c.lz * 32 + c.lx) as usize;
        let mut rec = Vec::with_capacity(5 + c.data.len());
        rec.extend_from_slice(&(c.data.len() as u32 + 1).to_be_bytes());
        rec.push(2);
        rec.extend_from_slice(&c.data);
        let sectors = rec.len().div_ceil(4096);
        rec.resize(sectors * 4096, 0);
        header[idx * 4..idx * 4 + 4].copy_from_slice(&((sector << 8) | sectors as u32).to_be_bytes());
        header[4096 + idx * 4..4096 + idx * 4 + 4].copy_from_slice(&c.ts.to_be_bytes());
        sector += sectors as u32;
        body.extend_from_slice(&rec);
    }
    header.extend_from_slice(&body);
    header
}

/// Write `r.<rx>.<rz>.mca` with `chunks` into `dir` and return its path.
pub fn write_region(dir: &Path, rx: i32, rz: i32, chunks: &[RawChunk]) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let path = dir.join(format!("r.{rx}.{rz}.mca"));
    fs::write(&path, region_bytes(chunks)).unwrap();
    path
}
