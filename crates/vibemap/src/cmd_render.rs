//! `vibemap render`: render a world directory into an output directory, without a server.

use crate::cli::RenderArgs;
use crate::engine::{Engine, PassOptions, load_palette};
use crate::state::RenderState;
use crate::worldpath::{default_world_name, resolve_render_dir, valid_world_name};
use anyhow::{Result, bail};
use std::io::Write;
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use vibemap_render::RenderOptions;

pub fn run(args: RenderArgs) -> Result<()> {
    if args.max_lod > 16 {
        bail!("--max-lod {} is too large (max 16)", args.max_lod);
    }
    let region_dir = resolve_render_dir(&args.world_dir, &args.dimension)?;
    let world = args.world_name.clone().unwrap_or_else(|| default_world_name(&args.world_dir));
    if !valid_world_name(&world) {
        bail!("invalid world name {world:?}: use letters, digits, '_', '-' and '.'");
    }
    let palette = load_palette(args.palette.as_deref())?;
    let opts = RenderOptions { heights: !args.no_heights, ..RenderOptions::default() };
    let engine = Engine::new(
        palette,
        opts,
        args.format.into(),
        args.max_lod,
        args.out.clone(),
        args.threads,
    )?;
    let mut state = RenderState::load_or_empty(RenderState::state_path(&args.out, &world));
    let ceiling = crate::worldpath::dimension_ceiling(&args.dimension);
    if !args.force && crate::engine::options_changed(&args.out, &world, ceiling) {
        tracing::warn!(world = %world, "tiles were rendered with other options; run with --force to redo them all");
    }
    let cancel = AtomicBool::new(false);

    tracing::info!(
        world = %world,
        region_dir = %region_dir.display(),
        threads = engine.threads(),
        force = args.force,
        "rendering"
    );
    let started = Instant::now();
    let report = engine.render_world(
        &world,
        &region_dir,
        &mut state,
        PassOptions { force: args.force, regions: None, cancel: &cancel, pause: None, ceiling },
        |p| {
            let mut err = std::io::stderr();
            let _ = write!(
                err,
                "\r  regions {}/{}  chunks {}  {:.0} chunks/s   ",
                p.done, p.total, p.chunks, p.rate
            );
            let _ = err.flush();
        },
    )?;
    eprintln!();
    if args.force
        && !report.cancelled
        && let Err(e) = crate::engine::record_options(&args.out, &world, ceiling)
    {
        tracing::warn!(error = %e, "could not record render options");
    }
    println!(
        "rendered {world}: {} of {} regions changed, {} chunks, {:.2} s ({:.0} chunks/s), {:.1} MB lod-0 written, {:.1} MB heights",
        report.regions_rendered,
        report.regions_total,
        report.chunks_rendered,
        started.elapsed().as_secs_f64(),
        report.chunks_per_sec(),
        report.bytes_written as f64 / 1_048_576.0,
        report.height_bytes as f64 / 1_048_576.0,
    );
    Ok(())
}
