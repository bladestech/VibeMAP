//! Compare zlib inflate backends on real chunk payloads, isolated from file IO.
use std::io::Read;
use std::time::Instant;
fn main() {
    let dir = std::env::args().nth(1).unwrap();
    let mut payloads: Vec<Vec<u8>> = Vec::new();
    let mut paths: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    let t = Instant::now();
    for p in paths.iter().take(24) {
        let f = std::fs::read(p).unwrap();
        for i in 0..1024 {
            let loc = u32::from_be_bytes(f[i * 4..i * 4 + 4].try_into().unwrap());
            let off = (loc >> 8) as usize * 4096;
            if off == 0 { continue; }
            let len = u32::from_be_bytes(f[off..off + 4].try_into().unwrap()) as usize;
            assert_eq!(f[off + 4], 2);
            payloads.push(f[off + 5..off + 4 + len].to_vec());
        }
    }
    println!("whole-file read of 24 regions + extract: {:?} ({} chunks)", t.elapsed(), payloads.len());
    let mut out = Vec::with_capacity(1 << 20);
    let t = Instant::now();
    let mut total = 0;
    for p in &payloads {
        out.clear();
        flate2::read::ZlibDecoder::new(&p[..]).read_to_end(&mut out).unwrap();
        total += out.len();
    }
    let e = t.elapsed();
    println!("flate2 zlib-rs : {:?}  {:.0} MB/s out  {:.1} us/chunk", e, total as f64 / e.as_secs_f64() / 1e6, e.as_secs_f64() * 1e6 / payloads.len() as f64);
    let mut d = libdeflater::Decompressor::new();
    out.resize(4 << 20, 0);
    let t = Instant::now();
    let mut total = 0;
    for p in &payloads {
        let n = d.zlib_decompress(p, &mut out).unwrap();
        total += n;
    }
    let e = t.elapsed();
    println!("libdeflate     : {:?}  {:.0} MB/s out  {:.1} us/chunk", e, total as f64 / e.as_secs_f64() / 1e6, e.as_secs_f64() * 1e6 / payloads.len() as f64);
    let t = Instant::now();
    let mut total = 0;
    for p in &payloads {
        let mut d = zune_inflate::DeflateDecoder::new_with_options(p, zune_inflate::DeflateOptions::default().set_size_hint(1 << 17));
        total += d.decode_zlib().unwrap().len();
    }
    let e = t.elapsed();
    println!("zune-inflate   : {:?}  {:.0} MB/s out  {:.1} us/chunk", e, total as f64 / e.as_secs_f64() / 1e6, e.as_secs_f64() * 1e6 / payloads.len() as f64);
    // Intel ISA-L (isal-rs) was also measured on 2026-12-01: 31.3 us/chunk vs libdeflate's
    // 23.3 us/chunk, so it was dropped (it also needs nasm + the MSVC environment to build).
}
