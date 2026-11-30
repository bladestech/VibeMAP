//! Synthetic world builders shared by the integration tests. Nothing here reads real world data.

#![allow(dead_code)]

use flate2::{Compression, write::ZlibEncoder};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let p = std::env::temp_dir().join(format!("vibemap-it-{tag}-{}-{nanos}", std::process::id()));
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

/// One chunk to store in a region file.
pub struct Chunk {
    pub lx: u32,
    pub lz: u32,
    pub ts: u32,
    /// Compressed (zlib) NBT payload.
    pub data: Vec<u8>,
}

/// Chunk at local coords `(lx, lz)` of region `(rx, rz)` with a single stone section: a
/// `minecraft:full` chunk that renders as opaque columns.
pub fn chunk(lx: u32, lz: u32, ts: u32, rx: i32, rz: i32) -> Chunk {
    chunk_tall(lx, lz, ts, rx, rz, 1)
}

/// As [`chunk`], with `sections` full stone sections stacked from Y = 0 (surface at `16 * sections`).
pub fn chunk_tall(lx: u32, lz: u32, ts: u32, rx: i32, rz: i32, sections: i32) -> Chunk {
    let x = rx * 32 + lx as i32;
    let z = rz * 32 + lz as i32;
    Chunk { lx, lz, ts, data: zlib(&chunk_nbt(x, z, sections)) }
}

pub fn zlib(bytes: &[u8]) -> Vec<u8> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(bytes).unwrap();
    enc.finish().unwrap()
}

/// Write `r.<rx>.<rz>.mca` holding `chunks` under `dir`.
pub fn write_region(dir: &Path, rx: i32, rz: i32, chunks: &[Chunk]) {
    fs::create_dir_all(dir).unwrap();
    let mut header = vec![0u8; 8192];
    let mut body = Vec::new();
    let mut sector = 2u32;
    for c in chunks {
        let idx = (c.lz * 32 + c.lx) as usize;
        let mut rec = Vec::new();
        rec.extend_from_slice(&(c.data.len() as u32 + 1).to_be_bytes());
        rec.push(2); // zlib
        rec.extend_from_slice(&c.data);
        let sectors = rec.len().div_ceil(4096);
        rec.resize(sectors * 4096, 0);
        header[idx * 4..idx * 4 + 4].copy_from_slice(&((sector << 8) | sectors as u32).to_be_bytes());
        header[4096 + idx * 4..4096 + idx * 4 + 4].copy_from_slice(&c.ts.to_be_bytes());
        sector += sectors as u32;
        body.extend_from_slice(&rec);
    }
    header.extend_from_slice(&body);
    fs::write(dir.join(format!("r.{rx}.{rz}.mca")), header).unwrap();
}

// ---- minimal NBT writer -------------------------------------------------------------------

fn str_payload(s: &str) -> Vec<u8> {
    let mut v = (s.len() as u16).to_be_bytes().to_vec();
    v.extend_from_slice(s.as_bytes());
    v
}

fn named(tag: u8, name: &str, payload: &[u8]) -> Vec<u8> {
    let mut v = vec![tag];
    v.extend(str_payload(name));
    v.extend_from_slice(payload);
    v
}

fn compound(children: &[Vec<u8>]) -> Vec<u8> {
    let mut v: Vec<u8> = children.concat();
    v.push(0);
    v
}

fn list(elem: u8, items: &[Vec<u8>]) -> Vec<u8> {
    let mut v = vec![elem];
    v.extend((items.len() as i32).to_be_bytes());
    for i in items {
        v.extend_from_slice(i);
    }
    v
}

fn chunk_nbt(x: i32, z: i32, sections: i32) -> Vec<u8> {
    let palette = list(
        10,
        &[
            compound(&[named(8, "Name", &str_payload("minecraft:air"))]),
            compound(&[named(8, "Name", &str_payload("minecraft:stone"))]),
        ],
    );
    // 4096 entries at 4 bits each (palette length 2 -> 4 bits), all index 1 = stone.
    let mut data = 256i32.to_be_bytes().to_vec();
    for _ in 0..256 {
        data.extend(0x1111_1111_1111_1111u64.to_be_bytes());
    }
    let block_states = compound(&[named(9, "palette", &palette), named(12, "data", &data)]);
    let sections: Vec<Vec<u8>> = (0..sections)
        .map(|y| compound(&[named(3, "Y", &y.to_be_bytes()), named(10, "block_states", &block_states)]))
        .collect();
    let root = compound(&[
        named(3, "DataVersion", &4189i32.to_be_bytes()),
        named(3, "xPos", &x.to_be_bytes()),
        named(3, "zPos", &z.to_be_bytes()),
        named(8, "Status", &str_payload("minecraft:full")),
        named(9, "sections", &list(10, &sections)),
    ]);
    named(10, "", &root)
}
