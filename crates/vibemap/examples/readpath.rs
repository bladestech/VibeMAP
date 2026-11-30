use std::time::{Duration, Instant};
use vibemap_anvil::{Decompressor, Region, list_regions};
fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap());
    let mut regions = list_regions(&dir).unwrap();
    regions.sort();
    regions.truncate(24);
    let mut dec = Decompressor::new();
    let mut out = Vec::new();
    let (mut ok, mut absent, mut err, mut t_open) = (0, 0, 0, Duration::ZERO);
    let mut errs = std::collections::BTreeMap::new();
    let t = Instant::now();
    for (_, p) in &regions {
        let t0 = Instant::now();
        let r = Region::open(p).unwrap();
        t_open += t0.elapsed();
        for lz in 0..32 { for lx in 0..32 {
            match r.read_chunk(lx, lz, &mut dec, &mut out) {
                Ok(true) => ok += 1,
                Ok(false) => absent += 1,
                Err(e) => { err += 1; *errs.entry(e.to_string()).or_insert(0) += 1; }
            }
        }}
    }
    println!("total {:?} open {:?} ok {ok} absent {absent} err {err} {:?}", t.elapsed(), t_open, errs);
}
