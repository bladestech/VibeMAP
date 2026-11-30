//! Single-threaded per-stage profile of the render pipeline on real region files.
//! Usage: cargo run --release -p vibemap --example profile -- <region-dir> [max-regions]
use std::sync::Arc;
use std::time::{Duration, Instant};
use vibemap_anvil::{Decompressor, Region, list_regions};
use vibemap_palette::Palette;
use vibemap_render::{Column, Image, RenderOptions, encode, shade_and_blit, walk_chunk};
use vibemap_world::{Chunk, ChunkDecoder};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = std::path::PathBuf::from(&args[1]);
    let max: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(16);
    let palette = Arc::new(Palette::builtin());
    let opts = RenderOptions::default();
    let mut regions = list_regions(&dir).unwrap();
    regions.sort();
    regions.truncate(max);

    let (mut t_read, mut t_decode, mut t_walk, mut t_blit, mut t_webp, mut t_png) =
        (Duration::ZERO, Duration::ZERO, Duration::ZERO, Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let (mut chunks, mut raw_bytes, mut nbt_bytes) = (0u64, 0u64, 0u64);
    let mut dec = Decompressor::new();
    let mut decoder = ChunkDecoder::new(palette.clone());
    let mut chunk = Chunk::default();
    let mut nbt = Vec::new();
    let mut cols = [Column::default(); 256];
    let mut tile = Image::tile();
    let mut out = Vec::new();

    for (_, path) in &regions {
        raw_bytes += std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let region = Region::open(path).unwrap();
        for lz in 0..32 {
            for lx in 0..32 {
                let t = Instant::now();
                if !region.read_chunk(lx, lz, &mut dec, &mut nbt).unwrap_or(false) {
                    continue;
                }
                t_read += t.elapsed();
                nbt_bytes += nbt.len() as u64;
                let t = Instant::now();
                let ok = decoder.decode(&nbt, &mut chunk).unwrap_or(false);
                t_decode += t.elapsed();
                if !ok {
                    continue;
                }
                let t = Instant::now();
                walk_chunk(&chunk, &palette, &opts, &mut cols);
                t_walk += t.elapsed();
                let t = Instant::now();
                shade_and_blit(&cols, None, &opts, lx, lz, &mut tile);
                t_blit += t.elapsed();
                chunks += 1;
            }
        }
        let t = Instant::now();
        encode::encode(&tile, encode::Format::WebpLossless, &mut out).unwrap();
        t_webp += t.elapsed();
        let t = Instant::now();
        encode::encode(&tile, encode::Format::Png, &mut out).unwrap();
        t_png += t.elapsed();
    }

    let total = t_read + t_decode + t_walk + t_blit + t_webp;
    let us = |d: Duration| d.as_secs_f64() * 1e6 / chunks as f64;
    println!("regions {}  chunks {}  region MB {:.1}  nbt MB {:.1}", regions.len(), chunks, raw_bytes as f64 / 1e6, nbt_bytes as f64 / 1e6);
    for (name, d) in [
        ("read+decompress", t_read),
        ("nbt+decode", t_decode),
        ("column walk", t_walk),
        ("shade+blit", t_blit),
        ("webp encode", t_webp),
    ] {
        println!("{name:16} {:8.2} us/chunk  {:5.1}%", us(d), 100.0 * d.as_secs_f64() / total.as_secs_f64());
    }
    println!("{:16} {:8.2} us/chunk  (not in total)", "png encode", us(t_png));
    println!("{:16} {:8.2} us/chunk  => {:.0} chunks/s/core", "TOTAL", us(total), 1e6 / us(total));
}
