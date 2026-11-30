//! Render engine shared by `render`, `bench` and `daemon`.
//!
//! One pass over a world: list its region files, decide per region between skip, partial
//! re-render (only stale chunks, patched into the existing lod-0 tile) and full re-render, render
//! in parallel on a rayon pool, write tiles, update the render state and rebuild the pyramid.

use crate::state::{RenderState, Stamps};
use anyhow::{Context, Result};
use parking_lot::Mutex;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use vibemap_anvil::{Region, RegionPos, list_regions};
use vibemap_palette::{Palette, PaletteFile};
use vibemap_render::encode::{Format, read_tile, write_tile};
use vibemap_render::pyramid::rebuild_ancestors;
use vibemap_render::{Image, RegionRenderer, RenderOptions, TILE_SIZE, tile_path};

/// Partial renders touching more chunks than this are done as full region renders.
pub const FULL_RERENDER_THRESHOLD: usize = 512;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(500);

/// Snapshot passed to the progress callback.
#[derive(Debug, Clone, Copy)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
    pub chunks: u64,
    pub elapsed: Duration,
    /// Chunks per second since the pass started.
    pub rate: f64,
}

/// Options for one pass over a world.
pub struct PassOptions<'a> {
    /// Re-render every chunk of the selected regions, ignoring the render state.
    pub force: bool,
    /// Restrict the pass to these region coords; None = all regions.
    pub regions: Option<&'a HashSet<(i32, i32)>>,
    /// Set to stop: regions not yet started are skipped, the pass returns early.
    pub cancel: &'a AtomicBool,
}

#[derive(Debug, Clone, Default)]
pub struct RenderReport {
    /// Region files considered (after the region filter).
    pub regions_total: u64,
    /// Regions whose lod-0 tile was written (or removed as empty).
    pub regions_rendered: u64,
    pub chunks_rendered: u64,
    pub elapsed: Duration,
    /// Bytes of lod-0 tile files written.
    pub bytes_written: u64,
    /// Region coords of lod-0 tiles that changed.
    pub changed: Vec<(i32, i32)>,
    pub cancelled: bool,
}

impl RenderReport {
    pub fn chunks_per_sec(&self) -> f64 {
        let secs = self.elapsed.as_secs_f64();
        if secs > 0.0 { self.chunks_rendered as f64 / secs } else { 0.0 }
    }
}

/// Per-thread scratch: the renderer and a reusable tile buffer.
struct Worker {
    rr: RegionRenderer,
    tile: Image,
}

/// What happened to one region.
struct Outcome {
    pos: (i32, i32),
    chunks: u64,
    bytes: u64,
    rendered: bool,
    cancelled: bool,
    /// New state for this region when it was rendered.
    stamps: Option<Box<Stamps>>,
}

pub struct Engine {
    pool: rayon::ThreadPool,
    palette: Arc<Palette>,
    opts: RenderOptions,
    format: Format,
    max_lod: u32,
    out_dir: PathBuf,
    threads: usize,
    workers: Mutex<Vec<Worker>>,
}

impl Engine {
    /// `threads == 0` uses all available cores.
    pub fn new(
        palette: Arc<Palette>,
        opts: RenderOptions,
        format: Format,
        max_lod: u32,
        out_dir: PathBuf,
        threads: usize,
    ) -> Result<Self> {
        let threads = if threads == 0 {
            std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
        } else {
            threads
        };
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("vibemap-render-{i}"))
            .build()
            .context("building render thread pool")?;
        Ok(Self {
            pool,
            palette,
            opts,
            format,
            max_lod,
            out_dir,
            threads,
            workers: Mutex::new(Vec::new()),
        })
    }

    pub fn threads(&self) -> usize {
        self.threads
    }

    pub fn out_dir(&self) -> &Path {
        &self.out_dir
    }

    pub fn max_lod(&self) -> u32 {
        self.max_lod
    }

    pub fn format(&self) -> Format {
        self.format
    }

    fn take_worker(&self) -> Worker {
        if let Some(w) = self.workers.lock().pop() {
            return w;
        }
        Worker { rr: RegionRenderer::new(self.palette.clone(), self.opts.clone()), tile: Image::tile() }
    }

    fn put_worker(&self, w: Worker) {
        self.workers.lock().push(w);
    }

    /// Run one pass over `region_dir`, updating `state` and saving it at the end.
    pub fn render_world(
        &self,
        world: &str,
        region_dir: &Path,
        state: &mut RenderState,
        opts: PassOptions<'_>,
        progress: impl Fn(Progress) + Sync,
    ) -> Result<RenderReport> {
        let start = Instant::now();
        let mut regions = list_regions(region_dir)
            .with_context(|| format!("listing regions in {}", region_dir.display()))?;
        if let Some(filter) = opts.regions {
            regions.retain(|(p, _)| filter.contains(&(p.x, p.z)));
        }
        regions.sort_by_key(|(p, _)| (p.z, p.x));
        let total = regions.len() as u64;

        let done = AtomicU64::new(0);
        let chunks_done = AtomicU64::new(0);
        let finished = AtomicBool::new(false);
        let state_ref: &RenderState = state;

        let outcomes: Vec<Outcome> = std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut last = Instant::now();
                while !finished.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(50));
                    if last.elapsed() < PROGRESS_INTERVAL {
                        continue;
                    }
                    last = Instant::now();
                    let elapsed = start.elapsed();
                    let chunks = chunks_done.load(Ordering::Relaxed);
                    let secs = elapsed.as_secs_f64();
                    progress(Progress {
                        done: done.load(Ordering::Relaxed),
                        total,
                        chunks,
                        elapsed,
                        rate: if secs > 0.0 { chunks as f64 / secs } else { 0.0 },
                    });
                }
            });
            let res = self.pool.install(|| {
                regions
                    .par_iter()
                    .map(|(pos, path)| {
                        let mut w = self.take_worker();
                        let o = self.process_region(&mut w, state_ref, world, region_dir, *pos, path, opts.force, opts.cancel);
                        self.put_worker(w);
                        done.fetch_add(1, Ordering::Relaxed);
                        chunks_done.fetch_add(o.chunks, Ordering::Relaxed);
                        o
                    })
                    .collect()
            });
            finished.store(true, Ordering::Release);
            res
        });

        let mut report = RenderReport { regions_total: total, ..RenderReport::default() };
        for o in outcomes {
            report.cancelled |= o.cancelled;
            report.chunks_rendered += o.chunks;
            report.bytes_written += o.bytes;
            if let Some(stamps) = &o.stamps {
                state.mark(o.pos, stamps);
            }
            if o.rendered {
                report.regions_rendered += 1;
                report.changed.push(o.pos);
            }
        }

        let t_render = start.elapsed();
        let t = Instant::now();
        self.rebuild_pyramid(world, &report.changed);
        let t_pyramid = t.elapsed();
        let t = Instant::now();
        state.save().with_context(|| format!("saving render state {}", state.path().display()))?;
        tracing::info!(
            render_ms = t_render.as_millis() as u64,
            pyramid_ms = t_pyramid.as_millis() as u64,
            state_ms = t.elapsed().as_millis() as u64,
            "pass phases"
        );
        report.elapsed = start.elapsed();
        Ok(report)
    }

    /// Decide and perform the work for one region. Failures are logged and leave the state
    /// untouched, so the region is retried on the next pass.
    #[allow(clippy::too_many_arguments)]
    fn process_region(
        &self,
        w: &mut Worker,
        state: &RenderState,
        world: &str,
        region_dir: &Path,
        pos: RegionPos,
        path: &Path,
        force: bool,
        cancel: &AtomicBool,
    ) -> Outcome {
        let key = (pos.x, pos.z);
        let mut out = Outcome { pos: key, chunks: 0, bytes: 0, rendered: false, cancelled: false, stamps: None };
        if cancel.load(Ordering::Relaxed) {
            out.cancelled = true;
            return out;
        }
        let region = match Region::open(path) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(file = %path.display(), error = %e, "skipping unreadable region");
                return out;
            }
        };

        // `Some(stale)` = partial render of these chunks; `None` = full region render.
        let mut partial: Option<Vec<(u32, u32)>> = None;
        if !force {
            let stale = state.stale_chunks(&region);
            if stale.is_empty() {
                return out;
            }
            if stale.len() <= FULL_RERENDER_THRESHOLD && self.load_base_tile(w, world, key) {
                partial = Some(stale);
            }
        }

        let result = match &partial {
            Some(stale) => w.rr.render_region(region_dir, pos.x, pos.z, Some(stale), &mut w.tile),
            None => {
                w.tile.rgba.fill(0);
                w.rr.render_region(region_dir, pos.x, pos.z, None, &mut w.tile)
            }
        };
        let chunks = match result {
            Ok(n) => n,
            Err(e) => {
                tracing::warn!(file = %path.display(), error = %e, "region render failed");
                return out;
            }
        };

        let tile = tile_path(&self.out_dir, world, 0, pos.x, pos.z, self.format.ext());
        if let Err(e) = write_tile(&tile, &w.tile, self.format) {
            tracing::warn!(tile = %tile.display(), error = %e, "writing tile failed");
            return out;
        }
        out.bytes = fs::metadata(&tile).map(|m| m.len()).unwrap_or(0);

        let stamps = match &partial {
            None => full_stamps(&region),
            Some(stale) => {
                let mut s = state.stored_or_zero(key);
                for &(lx, lz) in stale {
                    s[(lz * 32 + lx) as usize] = if region.chunk_present(lx, lz) { region.timestamp(lx, lz) } else { 0 };
                }
                s
            }
        };
        out.chunks = chunks as u64;
        out.rendered = true;
        out.stamps = Some(stamps);
        out
    }

    /// Load the existing lod-0 tile into the worker's buffer. False if it is missing or the
    /// wrong size, in which case the caller falls back to a full render.
    fn load_base_tile(&self, w: &mut Worker, world: &str, key: (i32, i32)) -> bool {
        let path = tile_path(&self.out_dir, world, 0, key.0, key.1, self.format.ext());
        match read_tile(&path, self.format) {
            Ok(Some(img)) if img.width == TILE_SIZE && img.height == TILE_SIZE => {
                w.tile = img;
                true
            }
            Ok(_) => false,
            Err(e) => {
                tracing::debug!(tile = %path.display(), error = %e, "base tile unreadable, rendering fully");
                false
            }
        }
    }

    /// Rebuild lod 1..=max_lod ancestors of the changed lod-0 tiles. Groups are split by their
    /// top-level ancestor (lod `max_lod`), so groups touch disjoint files and run in parallel.
    fn rebuild_pyramid(&self, world: &str, changed: &[(i32, i32)]) {
        if changed.is_empty() || self.max_lod == 0 {
            return;
        }
        let shift = self.max_lod.min(30);
        let mut groups: BTreeMap<(i32, i32), Vec<(i32, i32)>> = BTreeMap::new();
        for &(x, z) in changed {
            groups.entry((x >> shift, z >> shift)).or_default().push((x, z));
        }
        let groups: Vec<Vec<(i32, i32)>> = groups.into_values().collect();
        let res = self.pool.install(|| {
            groups.par_iter().try_for_each(|g| rebuild_ancestors(&self.out_dir, world, g, self.max_lod, self.format))
        });
        if let Err(e) = res {
            tracing::warn!(world, error = %e, "rebuilding pyramid failed; lower zoom levels may be stale");
        }
    }
}

/// Stamps of every present chunk in a region (absent chunks are 0).
fn full_stamps(region: &Region) -> Box<Stamps> {
    let mut s = Box::new([0u32; 1024]);
    for lz in 0..32u32 {
        for lx in 0..32u32 {
            if region.chunk_present(lx, lz) {
                s[(lz * 32 + lx) as usize] = region.timestamp(lx, lz);
            }
        }
    }
    s
}

/// Load a palette: `path` (if given) merged over the built-in palette.
pub fn load_palette(path: Option<&Path>) -> Result<Arc<Palette>> {
    let Some(path) = path else {
        return Ok(Arc::new(Palette::builtin()));
    };
    let bytes = fs::read(path).with_context(|| format!("reading palette {}", path.display()))?;
    let overlay: PaletteFile =
        serde_json::from_slice(&bytes).with_context(|| format!("parsing palette {}", path.display()))?;
    Ok(Arc::new(Palette::merged(vibemap_palette::fallback::builtin_palette_file(), overlay)))
}

/// Bounding box `[min_tx, min_tz, max_tx, max_tz]` of lod-0 tiles on disk for `world`.
pub fn lod0_bounds(out_dir: &Path, world: &str) -> Option<[i32; 4]> {
    let dir = out_dir.join("tiles").join(world).join("0");
    let entries = fs::read_dir(dir).ok()?;
    let mut bounds: Option<[i32; 4]> = None;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(stem) = name.to_str().and_then(|n| n.rsplit_once('.')).map(|(s, _)| s) else { continue };
        let Some((a, b)) = stem.split_once('_') else { continue };
        let (Ok(tx), Ok(tz)) = (a.parse::<i32>(), b.parse::<i32>()) else { continue };
        bounds = extend_bounds(bounds, std::iter::once((tx, tz)));
    }
    bounds
}

/// Grow  to include all points.  stays  if there are no points.
pub fn extend_bounds(bounds: Option<[i32; 4]>, points: impl Iterator<Item = (i32, i32)>) -> Option<[i32; 4]> {
    let mut b = bounds;
    for (x, z) in points {
        b = Some(match b {
            None => [x, z, x, z],
            Some([a, c, d, e]) => [a.min(x), c.min(z), d.max(x), e.max(z)],
        });
    }
    b
}

/// Tiles to announce for changed lod-0 tiles: `(lod, tx, tz)` for every level 0..=max_lod,
/// deduplicated.
pub fn tiles_for_lods(changed: &[(i32, i32)], max_lod: u32) -> Vec<(u32, i32, i32)> {
    let mut set: HashSet<(u32, i32, i32)> = HashSet::new();
    for &(x, z) in changed {
        for lod in 0..=max_lod.min(30) {
            set.insert((lod, x >> lod, z >> lod));
        }
    }
    let mut v: Vec<(u32, i32, i32)> = set.into_iter().collect();
    v.sort_unstable();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_grow_from_empty() {
        assert_eq!(extend_bounds(None, std::iter::empty()), None);
        assert_eq!(extend_bounds(None, [(3, -2)].into_iter()), Some([3, -2, 3, -2]));
        assert_eq!(extend_bounds(Some([0, 0, 1, 1]), [(-4, 5)].into_iter()), Some([-4, 0, 1, 5]));
    }

    #[test]
    fn lod_tiles_cover_each_level_once() {
        let v = tiles_for_lods(&[(-1, 0), (-2, 0)], 2);
        // lod0: (-1,0), (-2,0); lod1: (-1,0), (-1,0) dedup; lod2: (-1,0) both.
        assert_eq!(v, vec![(0, -2, 0), (0, -1, 0), (1, -1, 0), (2, -1, 0)]);
        assert!(tiles_for_lods(&[], 6).is_empty());
    }

    #[test]
    fn report_rate_handles_zero_elapsed() {
        let r = RenderReport { chunks_rendered: 10, ..RenderReport::default() };
        assert_eq!(r.chunks_per_sec(), 0.0);
    }

    #[test]
    fn lod0_bounds_from_tile_names() {
        let t = crate::testutil::TempDir::new("bounds");
        let dir = t.path().join("tiles").join("w").join("0");
        fs::create_dir_all(&dir).unwrap();
        for name in ["0_0.webp", "-3_4.webp", "2_-1.png", "junk.txt", "x_y.webp"] {
            fs::write(dir.join(name), b"").unwrap();
        }
        assert_eq!(lod0_bounds(t.path(), "w"), Some([-3, -1, 2, 4]));
        assert_eq!(lod0_bounds(t.path(), "missing"), None);
    }
}
