//! Engine integration: render a synthetic world, then check incremental behaviour and the pyramid.

mod common;

use common::{TempDir, chunk, write_region};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use vibemap::engine::{Engine, PassOptions};
use vibemap::state::RenderState;
use vibemap_palette::Palette;
use vibemap_render::encode::Format;
use vibemap_render::{RenderOptions, tile_path};

const MAX_LOD: u32 = 2;

fn engine(out: &std::path::Path) -> Engine {
    Engine::new(Arc::new(Palette::builtin()), RenderOptions::default(), Format::WebpLossless, MAX_LOD, out.to_path_buf(), 2)
        .unwrap()
}

fn pass(
    engine: &Engine,
    region_dir: &std::path::Path,
    state: &mut RenderState,
    force: bool,
) -> vibemap::engine::RenderReport {
    let cancel = AtomicBool::new(false);
    engine
        .render_world("world", region_dir, state, PassOptions { force, regions: None, cancel: &cancel }, |_| {})
        .unwrap()
}

#[test]
fn render_is_incremental_and_builds_pyramid() {
    let t = TempDir::new("render");
    let region_dir = t.path().join("world").join("region");
    let out = t.path().join("out");
    let base = [(0u32, 0u32, 100u32), (1, 0, 100), (0, 1, 100), (5, 7, 100)];
    let make = |ts_of_00: u32| -> Vec<common::Chunk> {
        base.iter()
            .map(|&(lx, lz, ts)| chunk(lx, lz, if (lx, lz) == (0, 0) { ts_of_00 } else { ts }, 0, 0))
            .collect()
    };
    write_region(&region_dir, 0, 0, &make(100));

    let engine = engine(&out);
    let state_path = RenderState::state_path(&out, "world");

    // First pass: every present chunk is new.
    let mut state = RenderState::load_or_empty(state_path.clone());
    let r1 = pass(&engine, &region_dir, &mut state, false);
    assert_eq!(r1.chunks_rendered, 4);
    assert_eq!(r1.regions_rendered, 1);
    assert_eq!(r1.changed, vec![(0, 0)]);
    assert!(r1.bytes_written > 0);
    for lod in 0..=MAX_LOD {
        let p = tile_path(&out, "world", lod, 0, 0, "webp");
        assert!(p.exists(), "missing tile at lod {lod}: {}", p.display());
    }
    assert!(state_path.exists());

    // Second pass with state reloaded from disk: nothing is stale.
    let mut state = RenderState::load(state_path.clone()).unwrap();
    let r2 = pass(&engine, &region_dir, &mut state, false);
    assert_eq!(r2.chunks_rendered, 0);
    assert_eq!(r2.regions_rendered, 0);
    assert!(r2.changed.is_empty());

    // One chunk advanced: a partial render re-draws that chunk and its south neighbour (0,1),
    // whose shading depends on it. Only the advanced chunk is recorded as new in the state.
    write_region(&region_dir, 0, 0, &make(200));
    let r3 = pass(&engine, &region_dir, &mut state, false);
    assert_eq!(r3.chunks_rendered, 2);
    assert_eq!(r3.regions_rendered, 1);

    // Force re-renders everything.
    let r4 = pass(&engine, &region_dir, &mut state, true);
    assert_eq!(r4.chunks_rendered, 4);
}

#[test]
fn region_filter_and_cancellation() {
    let t = TempDir::new("filter");
    let region_dir = t.path().join("world").join("region");
    let out = t.path().join("out");
    write_region(&region_dir, 0, 0, &[chunk(0, 0, 1, 0, 0)]);
    write_region(&region_dir, -1, 2, &[chunk(3, 3, 1, -1, 2)]);
    let engine = engine(&out);

    // Only region (-1, 2) is selected.
    let mut state = RenderState::empty(RenderState::state_path(&out, "world"));
    let filter: HashSet<(i32, i32)> = HashSet::from([(-1, 2)]);
    let cancel = AtomicBool::new(false);
    let r = engine
        .render_world(
            "world",
            &region_dir,
            &mut state,
            PassOptions { force: false, regions: Some(&filter), cancel: &cancel },
            |_| {},
        )
        .unwrap();
    assert_eq!(r.regions_total, 1);
    assert_eq!(r.changed, vec![(-1, 2)]);
    assert!(tile_path(&out, "world", 0, -1, 2, "webp").exists());
    assert!(!tile_path(&out, "world", 0, 0, 0, "webp").exists());

    // A pre-set cancel flag renders nothing and reports it.
    let mut state = RenderState::empty(RenderState::state_path(&out, "world"));
    let cancelled = AtomicBool::new(true);
    let r = engine
        .render_world(
            "world",
            &region_dir,
            &mut state,
            PassOptions { force: true, regions: None, cancel: &cancelled },
            |_| {},
        )
        .unwrap();
    assert!(r.cancelled);
    assert_eq!(r.chunks_rendered, 0);
    assert_eq!(state.region_count(), 0);
}
