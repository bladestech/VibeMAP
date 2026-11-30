//! Decode and decode + top-down walk benchmark on real region files (single thread).
//!
//! Usage: cargo run --release -p vibemap-world --example decode_bench -- <region-dir> [max-regions] [rounds]
//!
//! Per region: all present chunks are read and decompressed first (not timed). Each round then
//! times every chunk through four paths: `decode` (copies the NBT into the chunk), `decode_owned`
//! (swaps the buffer; the clone that feeds it is made outside the timer), `decode` followed by a
//! walk of all 256 columns from `surface_y - 1` down to the first non-air block (decode and walk
//! timed separately). Each round gives one per-chunk mean; the report shows min and median rounds.
use std::hint::black_box;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use vibemap_anvil::{Decompressor, Region, list_regions};
use vibemap_palette::{BlockId, Palette};
use vibemap_world::{Chunk, ChunkDecoder, Result as DecodeResult};

/// Top-down walk the way the renderer starts it: each column from `surface_y - 1` down to the
/// first non-air block. Returns a checksum so the work cannot be optimised away.
fn walk(chunk: &Chunk) -> u64 {
    let min_y = chunk.min_y();
    let mut sum = 0u64;
    for z in 0..16u32 {
        for x in 0..16u32 {
            let mut y = chunk.surface_y(x, z) - 1;
            while y >= min_y {
                let id = chunk.block(x, y, z);
                if id != BlockId::AIR {
                    sum = sum.wrapping_add(u64::from(id.0) + (y as u64 & 0xFFFF));
                    break;
                }
                y -= 1;
            }
        }
    }
    sum
}

/// Totals for one round across all regions.
#[derive(Default, Clone)]
struct Round {
    chunks: u64,
    full: u64,
    not_full: u64,
    errors: u64,
    copy: Duration,
    owned: Duration,
    walk_decode: Duration,
    walk: Duration,
    walk_hot: Duration,
    checksum: u64,
}

impl Round {
    fn count(&mut self, r: &DecodeResult<bool>) {
        match r {
            Ok(true) => self.full += 1,
            Ok(false) => self.not_full += 1,
            Err(_) => self.errors += 1,
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(args.get(1).expect("usage: decode_bench <region-dir> [max-regions] [rounds]"));
    let max_regions: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(24);
    let rounds: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(3).max(1);

    let palette = Arc::new(Palette::builtin());
    let mut regions = list_regions(&dir).expect("list regions");
    regions.sort();
    regions.truncate(max_regions);

    let mut per_round = vec![Round::default(); rounds];
    let mut scratch = Decompressor::new();
    let mut tmp = Vec::new();
    let mut decoder = ChunkDecoder::new(Arc::clone(&palette));
    let mut chunk = Chunk::default();

    for (_, path) in &regions {
        let region = Region::open(path).expect("open region");
        let mut nbt: Vec<Vec<u8>> = Vec::new();
        for lz in 0..32 {
            for lx in 0..32 {
                if region.read_chunk(lx, lz, &mut scratch, &mut tmp).unwrap_or(false) {
                    nbt.push(tmp.clone());
                }
            }
        }

        for rd in per_round.iter_mut() {
            rd.chunks += nbt.len() as u64;
            for buf in &nbt {
                let s = Instant::now();
                let r = decoder.decode(buf, &mut chunk);
                rd.copy += s.elapsed();
                rd.count(&r);
            }
            for buf in &nbt {
                let mut owned = buf.clone();
                let s = Instant::now();
                let r = decoder.decode_owned(&mut owned, &mut chunk);
                rd.owned += s.elapsed();
                black_box(&r);
            }
            for buf in &nbt {
                let s = Instant::now();
                let r = decoder.decode(buf, &mut chunk);
                rd.walk_decode += s.elapsed();
                if !matches!(r, Ok(true)) {
                    continue;
                }
                let s = Instant::now();
                rd.checksum = rd.checksum.wrapping_add(walk(&chunk));
                rd.walk += s.elapsed();
                let s = Instant::now();
                black_box(walk(&chunk));
                rd.walk_hot += s.elapsed();
            }
        }
    }

    let first = &per_round[0];
    println!(
        "regions {}  chunks/round {}  full {}  not-full {}  errors {}  rounds {}",
        regions.len(), first.chunks, first.full, first.not_full, first.errors, rounds
    );
    let report = |name: &str, f: &dyn Fn(&Round) -> Duration| {
        let mut v: Vec<f64> = per_round
            .iter()
            .map(|r| f(r).as_secs_f64() * 1e6 / r.chunks.max(1) as f64)
            .collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let med = v[v.len() / 2];
        println!("{name:<22} min {:7.2}  median {:7.2} us/chunk", v[0], med);
    };
    report("decode (copy)", &|r| r.copy);
    report("decode_owned (swap)", &|r| r.owned);
    report("decode (for walk)", &|r| r.walk_decode);
    report("top-down walk", &|r| r.walk);
    report("walk, resolved", &|r| r.walk_hot);
    report("decode + walk", &|r| r.walk_decode + r.walk);
    println!("walk checksum {}", first.checksum);
}
