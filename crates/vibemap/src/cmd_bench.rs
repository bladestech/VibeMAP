//! `vibemap bench`: render a world into a temporary directory and report throughput.

use crate::cli::BenchArgs;
use crate::engine::{Engine, PassOptions, load_palette};
use crate::state::RenderState;
use crate::worldpath::resolve_render_dir;
use anyhow::Result;
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};
use vibemap_render::RenderOptions;

const BENCH_WORLD: &str = "bench";
const MAX_LOD: u32 = 6;

pub fn run(args: BenchArgs) -> Result<()> {
    let region_dir = resolve_render_dir(&args.world_dir, &args.dimension)?;
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("vibemap-bench-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&tmp)?;

    let result = bench_into(&args, &region_dir, &tmp);
    if let Err(e) = std::fs::remove_dir_all(&tmp) {
        tracing::warn!(dir = %tmp.display(), error = %e, "could not delete bench output");
    }
    result
}

fn bench_into(args: &BenchArgs, region_dir: &std::path::Path, out: &std::path::Path) -> Result<()> {
    let opts = RenderOptions { heights: !args.no_heights, ..RenderOptions::default() };
    let engine = Engine::new(
        load_palette(None)?,
        opts,
        args.format.into(),
        MAX_LOD,
        out.to_path_buf(),
        args.threads,
    )?;
    let mut state = RenderState::empty(RenderState::state_path(out, BENCH_WORLD));
    let cancel = AtomicBool::new(false);
    let report = engine.render_world(
        BENCH_WORLD,
        region_dir,
        &mut state,
        PassOptions { force: true, regions: None, cancel: &cancel, pause: None, ceiling: None },
        |_| {},
    )?;

    let tiles = report.changed.len();
    let mb = report.bytes_written as f64 / 1_048_576.0;
    let avg_kb = if tiles > 0 { report.bytes_written as f64 / tiles as f64 / 1024.0 } else { 0.0 };
    let avg_height_kb = if tiles > 0 { report.height_bytes as f64 / tiles as f64 / 1024.0 } else { 0.0 };
    println!("{:<16}{}", "format", format!("{:?}", args.format).to_lowercase());
    println!("{:<16}{}", "heights", if args.no_heights { "off" } else { "on" });
    println!("{:<16}{}", "threads", engine.threads());
    println!("{:<16}{}", "regions", report.regions_total);
    println!("{:<16}{}", "chunks", report.chunks_rendered);
    println!("{:<16}{:.3}", "seconds", report.elapsed.as_secs_f64());
    println!("{:<16}{:.0}", "chunks/s", report.chunks_per_sec());
    println!("{:<16}{:.2}", "MB (lod 0)", mb);
    println!("{:<16}{:.1}", "avg tile KB", avg_kb);
    println!("{:<16}{:.2}", "MB heights", report.height_bytes as f64 / 1_048_576.0);
    println!("{:<16}{:.1}", "avg height KB", avg_height_kb);
    Ok(())
}
