//! Engine integration: render a synthetic world, then check incremental behaviour and the pyramid.

mod common;

use common::{TempDir, chunk, chunk_tall, write_region};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use vibemap::engine::{Engine, PassOptions};
use vibemap::state::RenderState;
use vibemap_palette::Palette;
use vibemap_render::encode::{Format, read_height_tile, read_tile};
use vibemap_render::{HeightImage, RenderOptions, height_tile_path, tile_path};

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
        .render_world("world", region_dir, state, PassOptions { force, regions: None, cancel: &cancel, pause: None, ceiling: None }, |_| {})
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
            PassOptions { force: false, regions: Some(&filter), cancel: &cancel, pause: None, ceiling: None },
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
            PassOptions { force: true, regions: None, cancel: &cancelled, pause: None, ceiling: None },
            |_| {},
        )
        .unwrap();
    assert!(r.cancelled);
    assert_eq!(r.chunks_rendered, 0);
    assert_eq!(state.region_count(), 0);
}

fn heights_at(out: &std::path::Path, lod: u32) -> HeightImage {
    read_height_tile(&height_tile_path(out, "world", lod, 0, 0)).unwrap().expect("height tile exists")
}

/// Height of pixel (x, y) of a tile, and checks that heights are non-zero exactly where colour is visible.
fn check_heights_match_colour(out: &std::path::Path, lod: u32) -> HeightImage {
    let h = heights_at(out, lod);
    let c = read_tile(&tile_path(out, "world", lod, 0, 0, "webp"), Format::WebpLossless).unwrap().unwrap();
    assert_eq!((h.width, h.height), (c.width, c.height));
    for (i, v) in h.data.iter().enumerate() {
        assert_eq!(*v == 0, c.rgba[i * 4 + 3] == 0, "lod {lod} pixel {i}");
    }
    h
}

#[test]
fn height_tiles_follow_colour_tiles_and_partial_renders_patch_them() {
    let t = TempDir::new("heights");
    let region_dir = t.path().join("world").join("region");
    let out = t.path().join("out");
    // Chunk (0,0): one stone section, surface 16 -> height 17. Chunk (1,0): two sections -> 33.
    write_region(&region_dir, 0, 0, &[chunk(0, 0, 100, 0, 0), chunk_tall(1, 0, 100, 0, 0, 2)]);
    let engine = engine(&out);
    let state_path = RenderState::state_path(&out, "world");
    let mut state = RenderState::load_or_empty(state_path.clone());
    let r1 = pass(&engine, &region_dir, &mut state, false);
    assert!(r1.height_bytes > 0);

    // Every lod has a height tile matching its colour tile.
    for lod in 0..=MAX_LOD {
        let h = check_heights_match_colour(&out, lod);
        match lod {
            0 => {
                assert_eq!(h.data[0], 17);
                assert_eq!(h.data[16], 33);
                assert_eq!(h.data[15 * 512 + 31], 33, "far corner of chunk (1,0)");
            }
            1 => {
                assert_eq!(h.data[0], 17);
                assert_eq!(h.data[8], 33);
            }
            _ => {
                assert_eq!(h.data[0], 17);
                assert_eq!(h.data[4], 33);
            }
        }
    }

    // Partial render: chunk (1,0) gets three sections (height 49). Chunk (0,0) keeps 17.
    write_region(&region_dir, 0, 0, &[chunk(0, 0, 100, 0, 0), chunk_tall(1, 0, 200, 0, 0, 3)]);
    let mut state = RenderState::load(state_path).unwrap();
    let r2 = pass(&engine, &region_dir, &mut state, false);
    assert_eq!(r2.regions_rendered, 1);
    let h0 = heights_at(&out, 0);
    assert_eq!(h0.data[0], 17, "untouched chunk keeps its height");
    assert_eq!(h0.data[16], 49, "patched chunk");
    let h1 = check_heights_match_colour(&out, 1);
    assert_eq!(h1.data[8], 49);
    assert_eq!(h1.data[0], 17);
}

#[test]
fn heights_off_writes_no_height_tiles() {
    let t = TempDir::new("noheights");
    let region_dir = t.path().join("world").join("region");
    let out = t.path().join("out");
    write_region(&region_dir, 0, 0, &[chunk(0, 0, 100, 0, 0)]);
    let off = Engine::new(
        Arc::new(Palette::builtin()),
        RenderOptions { heights: false, ..RenderOptions::default() },
        Format::WebpLossless,
        MAX_LOD,
        out.clone(),
        2,
    )
    .unwrap();
    let mut state = RenderState::empty(RenderState::state_path(&out, "world"));
    let r = pass(&off, &region_dir, &mut state, true);
    assert_eq!(r.height_bytes, 0);
    assert!(r.bytes_written > 0);
    for lod in 0..=MAX_LOD {
        assert!(tile_path(&out, "world", lod, 0, 0, "webp").exists());
        assert!(!height_tile_path(&out, "world", lod, 0, 0).exists(), "lod {lod}");
    }
}

/// `/vibemap pause` during a render: the pass holds while the flag is set and finishes the
/// moment it is cleared, without restarting or losing work.
#[test]
fn paused_pass_holds_until_resumed() {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    let t = TempDir::new("pause");
    let region_dir = t.path().join("world").join("region");
    let out = t.path().join("out");
    write_region(&region_dir, 0, 0, &[chunk(0, 0, 1, 0, 0), chunk(1, 0, 1, 0, 0)]);
    let engine = engine(&out);
    let paused = Arc::new(AtomicBool::new(true));
    let done = Arc::new(AtomicBool::new(false));

    let report = std::thread::scope(|s| {
        let handle = s.spawn(|| {
            let cancel = AtomicBool::new(false);
            let mut state = RenderState::empty(RenderState::state_path(&out, "world"));
            let r = engine
                .render_world(
                    "world",
                    &region_dir,
                    &mut state,
                    PassOptions { force: true, regions: None, cancel: &cancel, pause: Some(&paused), ceiling: None },
                    |_| {},
                )
                .unwrap();
            done.store(true, Ordering::SeqCst);
            r
        });
        std::thread::sleep(Duration::from_millis(400));
        assert!(!done.load(Ordering::SeqCst), "a paused pass must not finish");
        paused.store(false, Ordering::SeqCst);
        let start = Instant::now();
        let r = handle.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(10), "resumes promptly");
        r
    });
    assert!(!report.cancelled);
    assert_eq!(report.chunks_rendered, 2);
    assert!(tile_path(&out, "world", 0, 0, 0, "webp").exists());
}

/// Collects relative path -> exact file bytes for every file under `root`.
fn snapshot_dir(root: &std::path::Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.is_file() {
                let rel = p.strip_prefix(root).unwrap().to_path_buf();
                out.insert(rel, std::fs::read(&p).unwrap());
            }
        }
    }
    out
}

/// Full and incremental multi-region renders (including negative coords, cross-region shading and
/// empty regions) must produce byte-identical colour and height tiles across thread counts and
/// match the disk-based reference pyramid (`rebuild_ancestors`).
#[test]
fn full_render_is_byte_identical_across_threads_and_reference_pyramid() {
    let t = TempDir::new("byte-ident");
    let region_dir = t.path().join("world").join("region");

    // 9 regions spanning negative and positive coords, with north-south neighbours for shading.
    let specs: [(i32, i32, i32); 9] = [
        (-2, -2, 1), (-1, -2, 2), (0, -2, 3),
        (-2, -1, 2), (-1, -1, 1), (0, -1, 4),
        (0, 0, 2),   (1, 0, 3),   (2, 1, 1),
    ];
    for &(rx, rz, height_secs) in &specs {
        let mut chunks = Vec::new();
        for lz in [0u32, 1, 15, 31] {
            for lx in [0u32, 1, 16, 31] {
                let secs = ((lx as i32 + lz as i32 + height_secs) % 4) + 1;
                chunks.push(chunk_tall(lx, lz, 100, rx, rz, secs));
            }
        }
        write_region(&region_dir, rx, rz, &chunks);
    }
    // Also an empty region file (present in directory, zero chunks).
    write_region(&region_dir, -3, 0, &[]);

    let max_lod = 3;
    let out_1t = t.path().join("out-1t");
    let out_4t = t.path().join("out-4t");
    let out_ref = t.path().join("out-ref");
    let pal = Arc::new(Palette::builtin());

    let e1 = Engine::new(pal.clone(), RenderOptions::default(), Format::WebpLossless, max_lod, out_1t.clone(), 1).unwrap();
    let e4 = Engine::new(pal.clone(), RenderOptions::default(), Format::WebpLossless, max_lod, out_4t.clone(), 4).unwrap();

    let mut s1 = RenderState::empty(RenderState::state_path(&out_1t, "world"));
    let mut s4 = RenderState::empty(RenderState::state_path(&out_4t, "world"));
    let r1 = pass(&e1, &region_dir, &mut s1, true);
    let r4 = pass(&e4, &region_dir, &mut s4, true);

    assert_eq!(r1.regions_total, r4.regions_total);
    assert_eq!(r1.regions_rendered, r4.regions_rendered);
    assert_eq!(r1.chunks_rendered, r4.chunks_rendered);
    assert_eq!(r1.bytes_written, r4.bytes_written);
    assert_eq!(r1.height_bytes, r4.height_bytes);

    let snap_1t = snapshot_dir(&out_1t.join("tiles"));
    let snap_4t = snapshot_dir(&out_4t.join("tiles"));
    assert!(!snap_1t.is_empty());
    assert_eq!(snap_1t.keys().collect::<Vec<_>>(), snap_4t.keys().collect::<Vec<_>>());
    for (k, v1) in &snap_1t {
        assert_eq!(v1, &snap_4t[k], "tile bytes differ between 1t and 4t at {}", k.display());
    }

    // Build reference pyramid from lod-0 tiles using disk-based `rebuild_ancestors`.
    let lod0_src = out_1t.join("tiles").join("world").join("0");
    let lod0_dst = out_ref.join("tiles").join("world").join("0");
    std::fs::create_dir_all(&lod0_dst).unwrap();
    for entry in std::fs::read_dir(&lod0_src).unwrap().flatten() {
        std::fs::copy(entry.path(), lod0_dst.join(entry.file_name())).unwrap();
    }
    let all_coords: Vec<(i32, i32)> = specs.iter().map(|&(rx, rz, _)| (rx, rz)).chain(std::iter::once((-3, 0))).collect();
    vibemap_render::pyramid::rebuild_ancestors(&out_ref, "world", &all_coords, max_lod, Format::WebpLossless).unwrap();

    let snap_ref = snapshot_dir(&out_ref.join("tiles"));
    assert_eq!(snap_1t.keys().collect::<Vec<_>>(), snap_ref.keys().collect::<Vec<_>>());
    for (k, v1) in &snap_1t {
        assert_eq!(v1, &snap_ref[k], "tile bytes differ from disk reference at {}", k.display());
    }

    // Incremental update: modify one chunk in two regions and verify 1t == 4t byte-for-byte.
    write_region(&region_dir, -1, -1, &[chunk_tall(0, 0, 200, -1, -1, 5), chunk_tall(1, 0, 100, -1, -1, 2)]);
    write_region(&region_dir, 1, 0, &[chunk_tall(16, 15, 200, 1, 0, 6)]);
    let r1_inc = pass(&e1, &region_dir, &mut s1, false);
    let r4_inc = pass(&e4, &region_dir, &mut s4, false);
    assert_eq!(r1_inc.chunks_rendered, r4_inc.chunks_rendered);
    assert_eq!(snapshot_dir(&out_1t.join("tiles")), snapshot_dir(&out_4t.join("tiles")));
}
