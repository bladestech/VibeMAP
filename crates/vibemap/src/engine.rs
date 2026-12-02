//! Render engine shared by `render`, `bench` and `daemon`.
//!
//! One pass over a world: list its region files, decide per region between skip, partial
//! re-render (only stale chunks, patched into the existing lod-0 tile) and full re-render, render
//! in parallel on a rayon pool, write tiles, update the render state and rebuild the pyramid.

use crate::state::{RenderState, Stamps};
use anyhow::{Context, Result};
use parking_lot::Mutex;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use vibemap_anvil::{Region, RegionPos, list_regions};
use vibemap_palette::{Palette, PaletteFile};
use vibemap_render::encode::{Format, read_height_tile, read_tile, remove_tile, write_height_tile, write_tile};
use vibemap_render::pyramid::{
    self, downscale_half, downscale_half_height, has_height, has_visible, rebuild_parent, rebuild_parent_height,
};
use vibemap_render::{HeightImage, Image, RegionRenderer, RenderOptions, TILE_SIZE, height_tile_path, tile_path};

/// Partial renders touching more chunks than this are done as full region renders.
pub const FULL_RERENDER_THRESHOLD: usize = 512;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(500);
/// Maximum regions per in-memory batch. Each region keeps a 256 KB quarter, so this bounds the
/// pyramid's memory at about 1 GB.
pub const IN_MEMORY_REGIONS: usize = 4096;
/// Lod at which large passes split into batches (a lod-6 tile covers at most 64×64 regions).
const BATCH_LOD: u32 = 6;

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
    /// While set, the pass holds between region batches and continues where it was when
    /// cleared (`/vibemap pause` during a long render).
    pub pause: Option<&'a AtomicBool>,
    /// Render as if nothing existed at or above this Y (see `RenderOptions::ceiling`); set for
    /// dimensions with a roof. See [`crate::worldpath::dimension_ceiling`].
    pub ceiling: Option<i32>,
}

/// Path of the file recording the render options a world's tiles were made with.
pub fn options_path(out_dir: &Path, world: &str) -> PathBuf {
    out_dir.join("state").join(format!("{world}.render-opts"))
}

/// Text recorded in [`options_path`] for these options. Tiles made before the file existed were
/// rendered with the defaults, so a missing file reads as `options_fingerprint(None)`.
pub fn options_fingerprint(ceiling: Option<i32>) -> String {
    match ceiling {
        Some(c) => format!("ceiling={c}\n"),
        None => "ceiling=none\n".to_owned(),
    }
}

/// Whether the world's tiles were made with different options and need one full re-render.
pub fn options_changed(out_dir: &Path, world: &str, ceiling: Option<i32>) -> bool {
    let recorded = fs::read_to_string(options_path(out_dir, world)).unwrap_or_else(|_| options_fingerprint(None));
    recorded != options_fingerprint(ceiling)
}

/// Records the options after a complete full render.
pub fn record_options(out_dir: &Path, world: &str, ceiling: Option<i32>) -> std::io::Result<()> {
    let path = options_path(out_dir, world);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, options_fingerprint(ceiling))
}

#[derive(Debug, Clone, Default)]
pub struct RenderReport {
    /// Region files considered (after the region filter).
    pub regions_total: u64,
    /// Regions whose lod-0 tile was written (or removed as empty).
    pub regions_rendered: u64,
    pub chunks_rendered: u64,
    pub elapsed: Duration,
    /// Bytes of lod-0 colour tile files written.
    pub bytes_written: u64,
    /// Bytes of lod-0 height tile files written (0 when heights are off).
    pub height_bytes: u64,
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
    htile: HeightImage,
}

/// What happened to one region.
struct Outcome {
    pos: (i32, i32),
    chunks: u64,
    bytes: u64,
    hbytes: u64,
    rendered: bool,
    cancelled: bool,
    /// New state for this region when it was rendered.
    stamps: Option<Box<Stamps>>,
    /// 256×256 quarter of the rendered lod-0 tile, for the pyramid. None if the tile is empty.
    quarter: Option<Image>,
    /// 256×256 height quarter, for the pyramid. None if heights are off or there is no data.
    hquarter: Option<HeightImage>,
}

/// Summed per-region render (decode + walk) time across threads, for the pass phases log.
static RENDER_NS: AtomicU64 = AtomicU64::new(0);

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
        Worker {
            rr: RegionRenderer::new(self.palette.clone(), self.opts.clone()),
            tile: Image::tile(),
            htile: HeightImage::tile(),
        }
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

        // Large passes are split into batches of whole lod-`batch_lod` ancestors, so each batch's
        // quarters fit in memory (at most IN_MEMORY_REGIONS). Each batch gets its full pyramid up
        // to `batch_lod`; higher levels are rebuilt from disk once at the end.
        let batched = regions.len() > IN_MEMORY_REGIONS && self.max_lod > 0;
        let batch_lod = self.max_lod.min(BATCH_LOD);
        let batches: Vec<Vec<(RegionPos, PathBuf)>> = if batched {
            let mut groups: BTreeMap<(i32, i32), Vec<(RegionPos, PathBuf)>> = BTreeMap::new();
            for (pos, path) in regions {
                groups.entry((pos.x >> batch_lod, pos.z >> batch_lod)).or_default().push((pos, path));
            }
            groups.into_values().collect()
        } else {
            vec![regions]
        };

        let done = AtomicU64::new(0);
        let chunks_done = AtomicU64::new(0);
        let finished = AtomicBool::new(false);
        let mut report = RenderReport { regions_total: total, ..RenderReport::default() };
        let mut t_render = Duration::ZERO;
        let mut t_pyramid = Duration::ZERO;

        std::thread::scope(|scope| {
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

            for batch in &batches {
                while opts.pause.is_some_and(|p| p.load(Ordering::Relaxed)) && !opts.cancel.load(Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                let t = Instant::now();
                let state_ref: &RenderState = state;
                let outcomes: Vec<Outcome> = self.pool.install(|| {
                    batch
                        .par_iter()
                        .map(|(pos, path)| {
                            let mut w = self.take_worker();
                            w.rr.set_ceiling(opts.ceiling);
                            let o = self.process_region(&mut w, state_ref, world, region_dir, *pos, path, opts.force, opts.cancel);
                            self.put_worker(w);
                            done.fetch_add(1, Ordering::Relaxed);
                            chunks_done.fetch_add(o.chunks, Ordering::Relaxed);
                            o
                        })
                        .collect()
                });
                t_render += t.elapsed();

                let mut changed = Vec::new();
                let mut quarters = HashMap::new();
                let mut hquarters = HashMap::new();
                for mut o in outcomes {
                    report.cancelled |= o.cancelled;
                    report.chunks_rendered += o.chunks;
                    report.bytes_written += o.bytes;
                    report.height_bytes += o.hbytes;
                    if let Some(stamps) = &o.stamps {
                        state.mark(o.pos, stamps);
                    }
                    if o.rendered {
                        report.regions_rendered += 1;
                        report.changed.push(o.pos);
                        changed.push(o.pos);
                        if let Some(q) = o.quarter.take() {
                            quarters.insert(o.pos, q);
                        }
                        if let Some(q) = o.hquarter.take() {
                            hquarters.insert(o.pos, q);
                        }
                    }
                }

                let t = Instant::now();
                let target = if batched { batch_lod } else { self.max_lod };
                if let Err(e) = self.rebuild_levels(world, 0, &changed, quarters, hquarters, target) {
                    tracing::warn!(world, error = %e, "rebuilding pyramid failed; lower zoom levels may be stale");
                }
                t_pyramid += t.elapsed();
            }

            // Levels above the batch level, from disk. Only reached for batched passes.
            if batched && self.max_lod > batch_lod {
                let t = Instant::now();
                let upper: BTreeSet<(i32, i32)> =
                    report.changed.iter().map(|&(x, z)| (x >> batch_lod, z >> batch_lod)).collect();
                let upper: Vec<(i32, i32)> = upper.into_iter().collect();
                if let Err(e) = self.rebuild_levels(world, batch_lod, &upper, HashMap::new(), HashMap::new(), self.max_lod) {
                    tracing::warn!(world, error = %e, "rebuilding pyramid failed; lower zoom levels may be stale");
                }
                t_pyramid += t.elapsed();
            }
            finished.store(true, Ordering::Release);
        });

        let t = Instant::now();
        state.save().with_context(|| format!("saving render state {}", state.path().display()))?;
        let (enc_ns, write_ns, files) = vibemap_render::encode::take_io_stats();
        let render_cpu_ns = RENDER_NS.swap(0, Ordering::Relaxed);
        tracing::info!(
            render_cpu_ms = render_cpu_ns / 1_000_000,
            encode_cpu_ms = enc_ns / 1_000_000,
            write_cpu_ms = write_ns / 1_000_000,
            files,
            write_us_per_file = write_ns.checked_div(files).unwrap_or(0) / 1000,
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
        let mut out = Outcome {
            pos: key,
            chunks: 0,
            bytes: 0,
            hbytes: 0,
            rendered: false,
            cancelled: false,
            stamps: None,
            quarter: None,
            hquarter: None,
        };
        let heights = self.opts.heights;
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
            // A partial render patches both tiles, so each must exist; otherwise render in full.
            // A missing height tile (e.g. from before heights existed) is backfilled this way.
            if stale.len() <= FULL_RERENDER_THRESHOLD
                && self.load_base_tile(w, world, key)
                && (!heights || self.load_base_height(w, world, key))
            {
                partial = Some(stale);
            }
        }

        let t_render = Instant::now();
        let result = match &partial {
            Some(stale) => w.rr.render_region_with_heights(
                region_dir,
                pos.x,
                pos.z,
                Some(stale),
                &mut w.tile,
                heights.then_some(&mut w.htile),
            ),
            None => {
                w.tile.rgba.fill(0);
                w.rr.render_region_with_heights(region_dir, pos.x, pos.z, None, &mut w.tile, heights.then_some(&mut w.htile))
            }
        };
        RENDER_NS.fetch_add(t_render.elapsed().as_nanos() as u64, Ordering::Relaxed);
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
        if self.max_lod > 0 {
            let q = downscale_half(&w.tile);
            if has_visible(&q) {
                out.quarter = Some(q);
            }
        }

        // Height tile: written right after the colour tile, with the same deletion rule (no data
        // = no file). With heights off, a leftover height tile is removed, since it would no longer
        // match the colour tile and a later heights-on partial render would patch it.
        let hpath = height_tile_path(&self.out_dir, world, 0, pos.x, pos.z);
        if heights {
            if let Err(e) = write_height_tile(&hpath, &w.htile) {
                tracing::warn!(tile = %hpath.display(), error = %e, "writing height tile failed");
                return out;
            }
            out.hbytes = fs::metadata(&hpath).map(|m| m.len()).unwrap_or(0);
            if self.max_lod > 0 {
                let q = downscale_half_height(&w.htile);
                if has_height(&q) {
                    out.hquarter = Some(q);
                }
            }
        } else if let Err(e) = remove_tile(&hpath) {
            tracing::warn!(tile = %hpath.display(), error = %e, "removing stale height tile failed");
            return out;
        }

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

    /// Load the existing lod-0 height tile into the worker's height buffer. False if it is missing
    /// or the wrong size, in which case the caller falls back to a full render.
    fn load_base_height(&self, w: &mut Worker, world: &str, key: (i32, i32)) -> bool {
        let path = height_tile_path(&self.out_dir, world, 0, key.0, key.1);
        match read_height_tile(&path) {
            Ok(Some(h)) if h.width == TILE_SIZE && h.height == TILE_SIZE => {
                w.htile = h;
                true
            }
            Ok(_) => false,
            Err(e) => {
                tracing::debug!(tile = %path.display(), error = %e, "base height tile unreadable, rendering fully");
                false
            }
        }
    }

    /// Build lods `start+1..=target` above the changed tiles at lod `start`, one level at a time.
    /// Within a level, the changed parents are composed in parallel on the pool.
    ///
    /// `quarters` and `hquarters` hold the in-memory 256×256 colour and height quarters of the
    /// changed tiles at `start` (tiles not in them are read from disk). Each level's quarters feed
    /// the next level, so in-memory tiles are never decoded again. Height levels are only built
    /// when heights are on; a colour and height tile of a parent is always built together.
    fn rebuild_levels(
        &self,
        world: &str,
        start: u32,
        changed: &[(i32, i32)],
        mut quarters: HashMap<(i32, i32), Image>,
        mut hquarters: HashMap<(i32, i32), HeightImage>,
        target: u32,
    ) -> Result<()> {
        let heights = self.opts.heights;
        let mut current: BTreeSet<(i32, i32)> = changed.iter().copied().collect();
        for lod in start + 1..=target {
            if current.is_empty() {
                break;
            }
            let parents: Vec<(i32, i32)> =
                current.iter().map(|&(x, z)| pyramid::parent(x, z)).collect::<BTreeSet<_>>().into_iter().collect();
            let keep = lod < target;
            let children = &quarters;
            let hchildren = &hquarters;
            type Built = ((i32, i32), Option<Image>, Option<HeightImage>);
            let built: Vec<Built> = self.pool.install(|| {
                parents
                    .par_iter()
                    .map(|&(px, pz)| -> vibemap_render::Result<Built> {
                        let c = rebuild_parent(&self.out_dir, world, lod, (px, pz), children, self.format, keep)?;
                        let h = if heights {
                            rebuild_parent_height(&self.out_dir, world, lod, (px, pz), hchildren, keep)?
                        } else {
                            None
                        };
                        Ok(((px, pz), c, h))
                    })
                    .collect::<vibemap_render::Result<Vec<_>>>()
            })?;
            quarters = HashMap::new();
            hquarters = HashMap::new();
            for (p, c, h) in built {
                if let Some(c) = c {
                    quarters.insert(p, c);
                }
                if let Some(h) = h {
                    hquarters.insert(p, h);
                }
            }
            current = parents.into_iter().collect();
        }
        Ok(())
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
    use vibemap_render::pyramid::{self, has_visible, rebuild_ancestors};

    #[test]
    fn render_options_change_is_detected_once() {
        let t = crate::testutil::TempDir::new("render-opts");
        // No record: tiles count as made with the defaults.
        assert!(!options_changed(t.path(), "world", None));
        assert!(options_changed(t.path(), "world_nether", Some(127)));
        record_options(t.path(), "world_nether", Some(127)).unwrap();
        assert!(!options_changed(t.path(), "world_nether", Some(127)));
        assert!(options_changed(t.path(), "world_nether", None));
        assert!(options_changed(t.path(), "world_nether", Some(100)));
    }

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

    /// Deterministic synthetic lod-0 tile: some transparent pixels, varied colours.
    fn synthetic_tile(seed: i32) -> Image {
        let mut img = Image::tile();
        for (i, p) in img.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let v = (i as i64 * 7 + seed as i64 * 31) as u32;
            let visible = (i as i32 + seed).rem_euclid(9) != 0;
            *p = [v as u8, (v >> 8) as u8, seed as u8, if visible { 255 } else { 0 }];
        }
        img
    }

    /// Heights for a synthetic tile: 0 exactly where the colour is transparent, varied elsewhere.
    fn synthetic_heights(img: &Image, seed: u32) -> HeightImage {
        let data = img
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .map(|(i, p)| if p[3] == 0 { 0 } else { ((i as u32 * 97 + seed * 13) % 50_000 + 1) as u16 })
            .collect();
        HeightImage { width: img.width, height: img.height, data }
    }

    /// The in-memory, level-parallel pyramid must produce exactly the tiles of the disk-based
    /// reference (`rebuild_ancestors`), for full and partial sets of changed regions, including
    /// negative coordinates, a fully transparent region and unchanged neighbours on disk.
    #[test]
    fn in_memory_pyramid_matches_disk_rebuild() {
        let max_lod = 3;
        let world = "w";
        let regions: [(i32, i32); 9] = [(-5, -3), (-4, -3), (-3, -3), (-5, -2), (0, 0), (1, 0), (2, 3), (-1, -1), (3, -4)];
        let empty_region = (0, -2);
        let scenarios: [&[(i32, i32)]; 2] = [&[], &[(-3, -3), (2, 3), (0, -2)]];
        for fmt in [Format::Png, Format::WebpLossless] {
            for partial in scenarios {
                let changed: Vec<(i32, i32)> = if partial.is_empty() {
                    regions.iter().copied().chain(std::iter::once(empty_region)).collect()
                } else {
                    partial.to_vec()
                };
                let a = crate::testutil::TempDir::new("pyr-mem");
                let b = crate::testutil::TempDir::new("pyr-disk");
                for (i, &(x, z)) in regions.iter().chain(std::iter::once(&empty_region)).enumerate() {
                    let (img, himg) = if (x, z) == empty_region {
                        (Image::tile(), HeightImage::tile())
                    } else {
                        let img = synthetic_tile(i as i32 + 1);
                        let himg = synthetic_heights(&img, i as u32 + 1);
                        (img, himg)
                    };
                    for dir in [a.path(), b.path()] {
                        write_tile(&tile_path(dir, world, 0, x, z, fmt.ext()), &img, fmt).unwrap();
                        write_height_tile(&height_tile_path(dir, world, 0, x, z), &himg).unwrap();
                    }
                }

                // Quarters the render workers would have produced for the changed tiles.
                let mut quarters = HashMap::new();
                let mut hquarters = HashMap::new();
                for &(x, z) in &changed {
                    let img = read_tile(&tile_path(a.path(), world, 0, x, z, fmt.ext()), fmt).unwrap();
                    if let Some(q) = img.as_ref().map(pyramid::downscale_half).filter(has_visible) {
                        quarters.insert((x, z), q);
                    }
                    let himg = read_height_tile(&height_tile_path(a.path(), world, 0, x, z)).unwrap();
                    if let Some(q) = himg.as_ref().map(downscale_half_height).filter(has_height) {
                        hquarters.insert((x, z), q);
                    }
                }

                let engine = Engine::new(
                    load_palette(None).unwrap(),
                    RenderOptions::default(),
                    fmt,
                    max_lod,
                    a.path().to_path_buf(),
                    2,
                )
                .unwrap();
                engine.rebuild_levels(world, 0, &changed, quarters, hquarters, max_lod).unwrap();
                rebuild_ancestors(b.path(), world, &changed, max_lod, fmt).unwrap();

                let mut compared = 0;
                let mut compared_heights = 0;
                for lod in 0..=max_lod {
                    for tx in -8..=4 {
                        for tz in -6..=4 {
                            let pa = read_tile(&tile_path(a.path(), world, lod, tx, tz, fmt.ext()), fmt).unwrap();
                            let pb = read_tile(&tile_path(b.path(), world, lod, tx, tz, fmt.ext()), fmt).unwrap();
                            match (pa, pb) {
                                (None, None) => {}
                                (Some(x), Some(y)) => {
                                    assert_eq!((x.width, x.height), (y.width, y.height), "lod {lod} ({tx},{tz})");
                                    assert!(x.rgba == y.rgba, "pixels differ at lod {lod} ({tx},{tz}) {fmt:?}");
                                    compared += 1;
                                }
                                (pa, pb) => panic!(
                                    "presence differs at lod {lod} ({tx},{tz}): mem={} disk={}",
                                    pa.is_some(),
                                    pb.is_some()
                                ),
                            }
                            let ha = read_height_tile(&height_tile_path(a.path(), world, lod, tx, tz)).unwrap();
                            let hb = read_height_tile(&height_tile_path(b.path(), world, lod, tx, tz)).unwrap();
                            assert_eq!(ha, hb, "height tile differs at lod {lod} ({tx},{tz}) {fmt:?}");
                            compared_heights += usize::from(ha.is_some());
                            // Heights are present exactly where the colour tile is.
                            let colour = read_tile(&tile_path(a.path(), world, lod, tx, tz, fmt.ext()), fmt).unwrap();
                            assert_eq!(colour.is_some(), ha.is_some(), "lod {lod} ({tx},{tz})");
                        }
                    }
                }
                assert!(compared > 0, "no tiles produced for {fmt:?}");
                assert_eq!(compared, compared_heights, "every colour tile has a height tile");
            }
        }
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
