//! Daemon mode: the plugin protocol (protocol.rs, ARCHITECTURE.md §5) over stdin/stdout.
//!
//! Threads:
//! - tokio: stdin reader task, stdout writer task, the main select loop (messages, debounced
//!   saves, static export) and the web server.
//! - `vibemap-scheduler` std thread: owns the [`Engine`] and the per-world [`RenderState`]s and
//!   runs render passes. It is fed by a std channel of [`Job`]s.
//!
//! Logs go to stderr through tracing; plugin-visible warnings are also sent as `log` messages.

use crate::engine::{self, Engine, PassOptions, Progress, RenderReport, load_palette, lod0_bounds};
use crate::protocol::{CommandKind, DaemonMsg, HelloWeb, PROTOCOL_VERSION, PluginMsg};
use crate::state::RenderState;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc as std_mpsc};
use tokio::task::JoinHandle;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};
use vibemap_markers::{MarkerOp, MarkerStore};
use vibemap_palette::Palette;
use vibemap_render::encode::Format;
use vibemap_render::{RenderOptions, TILE_SIZE};
use vibemap_web::editor::now_secs;
use vibemap_web::static_export::{write_all, write_players};
use vibemap_web::{AppState, LiveEvent, Player, Settings, WebConfig, WorldInfo, serve};

/// How often hinted regions are re-checked.
const RECHECK_INTERVAL: Duration = Duration::from_secs(5);
/// Minimum spacing between markers.json / static-export writes.
const SAVE_DEBOUNCE: Duration = Duration::from_secs(2);
const TICK: Duration = Duration::from_millis(500);
const MAX_LOD: u32 = 6;
/// Regions per forced radius render, to bound the work a single command can queue.
const MAX_FORCED_REGIONS: i64 = 65_536;
const REGION_BLOCKS: f64 = 512.0;

/// Messages read from stdin by the reader task.
#[derive(Debug)]
enum Inbound {
    /// Boxed: a `hello` is large, and the other variants are small.
    Msg(Box<PluginMsg>),
    Bad(String),
    Eof,
}

/// Work for the scheduler thread.
enum Job {
    /// Chunk hints, already mapped to region coords.
    Dirty { world: String, regions: Vec<(i32, i32)> },
    /// Autosave finished: re-check hinted regions now.
    Saved { world: String },
    /// Re-render regions (None = all) ignoring the render state. `job` is the plugin's command
    /// id, echoed in progress and `render_done` so the plugin can report back to whoever asked.
    Force { world: String, regions: Option<HashSet<(i32, i32)>>, job: Option<u64> },
}

#[derive(Default)]
struct Status {
    busy: Option<String>,
    done: u64,
    total: u64,
    rate: f64,
}

/// Flags and status shared between the async side and the scheduler thread.
#[derive(Default)]
struct Shared {
    paused: AtomicBool,
    stop: AtomicBool,
    status: Mutex<Status>,
}

impl Shared {
    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    fn paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }
}

/// Owned by the scheduler thread.
struct Scheduler {
    engine: Engine,
    app: Arc<AppState>,
    out: mpsc::UnboundedSender<DaemonMsg>,
    shared: Arc<Shared>,
    regions_dir: HashMap<String, PathBuf>,
    /// Render ceiling per world, from its dimension (the Nether's roof).
    ceilings: HashMap<String, Option<i32>>,
    states: HashMap<String, RenderState>,
    /// Dirty regions per world, waiting for the next recheck.
    hints: HashMap<String, HashSet<(i32, i32)>>,
    forced: VecDeque<ForcedJob>,
    version: u64,
}

/// A queued forced render: world, the region filter (None = all regions) and the job id.
type ForcedJob = (String, Option<HashSet<(i32, i32)>>, Option<u64>);

impl Scheduler {
    fn run(mut self, rx: std_mpsc::Receiver<Job>) {
        let mut names: Vec<String> = self.regions_dir.keys().cloned().collect();
        names.sort();
        // Startup: staleness scan of every world against its region headers. A world whose tiles
        // were made with other render options (e.g. the Nether before its roof was skipped) gets
        // one full re-render instead.
        for name in &names {
            if self.shared.stopping() {
                break;
            }
            let ceiling = self.ceiling(name);
            if engine::options_changed(self.engine.out_dir(), name, ceiling) {
                plugin_log(&self.out, "info", format!("render settings for {name} changed; re-rendering it once"));
                if self.pass(name, true, None, None)
                    && let Err(e) = engine::record_options(self.engine.out_dir(), name, ceiling)
                {
                    tracing::warn!(world = %name, error = %e, "could not record render options");
                }
            } else {
                self.pass(name, false, None, None);
            }
        }

        let mut next_recheck = Instant::now() + RECHECK_INTERVAL;
        while !self.shared.stopping() {
            if !self.shared.paused() {
                while let Some((world, regions, job)) = self.forced.pop_front() {
                    if self.shared.stopping() {
                        break;
                    }
                    self.pass(&world, true, regions.as_ref(), job);
                }
                if Instant::now() >= next_recheck {
                    self.recheck_hints();
                    next_recheck = Instant::now() + RECHECK_INTERVAL;
                }
            }
            let wait = next_recheck.saturating_duration_since(Instant::now()).min(Duration::from_millis(200));
            match rx.recv_timeout(wait) {
                Ok(job) => {
                    self.handle(job);
                    while let Ok(job) = rx.try_recv() {
                        self.handle(job);
                    }
                }
                Err(std_mpsc::RecvTimeoutError::Timeout) => {}
                Err(std_mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        for (world, state) in self.states.iter_mut() {
            if let Err(e) = state.save() {
                tracing::error!(world = %world, error = %e, "saving render state failed");
            }
        }
        tracing::info!("scheduler stopped");
    }

    fn handle(&mut self, job: Job) {
        match job {
            Job::Dirty { world, regions } => self.hints.entry(world).or_default().extend(regions),
            Job::Saved { world } => {
                if !self.shared.paused() {
                    self.recheck_world(&world);
                }
            }
            Job::Force { world, regions, job } => self.forced.push_back((world, regions, job)),
        }
    }

    fn recheck_hints(&mut self) {
        let worlds: Vec<String> = self.hints.keys().cloned().collect();
        for world in worlds {
            if self.shared.stopping() {
                break;
            }
            self.recheck_world(&world);
        }
    }

    fn recheck_world(&mut self, world: &str) {
        if let Some(set) = self.hints.remove(world)
            && !set.is_empty()
        {
            self.pass(world, false, Some(&set), None);
        }
    }

    /// Run one render pass for `world`, reporting progress and publishing changed tiles.
    fn ceiling(&self, world: &str) -> Option<i32> {
        self.ceilings.get(world).copied().flatten()
    }

    /// Returns true when the pass ran to the end (not failed or cancelled).
    fn pass(&mut self, world: &str, force: bool, regions: Option<&HashSet<(i32, i32)>>, job: Option<u64>) -> bool {
        let Some(dir) = self.regions_dir.get(world).cloned() else { return false };
        let Some(mut state) = self.states.remove(world) else { return false };
        let ceiling = self.ceiling(world);
        *self.shared.status.lock() = Status { busy: Some(world.to_owned()), ..Status::default() };

        let out = self.out.clone();
        let shared = self.shared.clone();
        let name = world.to_owned();
        let opts = PassOptions { force, regions, cancel: &self.shared.stop, pause: Some(&self.shared.paused), ceiling };
        let result = self.engine.render_world(world, &dir, &mut state, opts, |p: Progress| {
            {
                let mut st = shared.status.lock();
                st.done = p.done;
                st.total = p.total;
                st.rate = p.rate;
            }
            let _ = out.send(DaemonMsg::Progress { world: name.clone(), done: p.done, total: p.total, rate: p.rate, job });
        });
        self.states.insert(world.to_owned(), state);
        self.shared.status.lock().busy = None;

        match result {
            Ok(report) => {
                self.finish_pass(world, force, &report, job);
                !report.cancelled
            }
            Err(e) => {
                plugin_log(&self.out, "error", format!("render pass for {world} failed: {e:#}"));
                if let Some(job) = job {
                    let _ = self.out.send(DaemonMsg::RenderDone {
                        job,
                        world: world.to_owned(),
                        regions: 0,
                        rendered: 0,
                        chunks: 0,
                        secs: 0.0,
                        cancelled: false,
                        error: Some(format!("{e:#}")),
                    });
                }
                false
            }
        }
    }

    fn finish_pass(&mut self, world: &str, force: bool, report: &RenderReport, job: Option<u64>) {
        tracing::info!(
            world,
            force,
            regions = report.regions_total,
            rendered = report.regions_rendered,
            chunks = report.chunks_rendered,
            secs = report.elapsed.as_secs_f64(),
            cancelled = report.cancelled,
            "render pass done"
        );
        if !report.changed.is_empty() {
            self.publish_tiles(world, &report.changed);
        }
        let _ = self.out.send(DaemonMsg::Progress {
            world: world.to_owned(),
            done: report.regions_total,
            total: report.regions_total,
            rate: report.chunks_per_sec(),
            job,
        });
        if let Some(job) = job {
            let _ = self.out.send(DaemonMsg::RenderDone {
                job,
                world: world.to_owned(),
                regions: report.regions_total,
                rendered: report.regions_rendered,
                chunks: report.chunks_rendered,
                secs: report.elapsed.as_secs_f64(),
                cancelled: report.cancelled,
                error: None,
            });
        }
    }

    /// Grow the world's tile bounds and announce every changed tile at every lod.
    fn publish_tiles(&mut self, world: &str, changed: &[(i32, i32)]) {
        {
            let mut settings = self.app.settings.write();
            if let Some(info) = settings.worlds.iter_mut().find(|w| w.name == world) {
                info.tile_bounds = engine::extend_bounds(info.tile_bounds, changed.iter().copied());
            }
        }
        self.version += 1;
        let tiles = engine::tiles_for_lods(changed, self.engine.max_lod());
        self.app.publish(LiveEvent::Tiles { world: world.to_owned(), tiles, version: self.version });
    }
}

/// Queue a `log` message to the plugin and mirror it to the tracing output.
fn plugin_log(out: &mpsc::UnboundedSender<DaemonMsg>, level: &str, msg: String) {
    match level {
        "error" => tracing::error!("{msg}"),
        "warn" => tracing::warn!("{msg}"),
        _ => tracing::info!("{msg}"),
    }
    let _ = out.send(DaemonMsg::Log { level: level.to_owned(), msg });
}

enum Flow {
    Continue,
    Shutdown,
}

/// Message handling on the async side. Cheap work only: anything that renders goes to the
/// scheduler through `jobs`.
struct Ctx {
    app: Arc<AppState>,
    jobs: std_mpsc::Sender<Job>,
    out: mpsc::UnboundedSender<DaemonMsg>,
    shared: Arc<Shared>,
    worlds: HashSet<String>,
    /// Whether the web server, and so the editor API, runs in this process.
    serve_web: bool,
    /// Whether static files (settings.json, ...) are written into the output directory.
    serve_static: bool,
    /// Base of editor login links: web.public-url when set, else the ready URL.
    link_base: String,
}

impl Ctx {
    fn handle(&self, msg: PluginMsg) -> Flow {
        match msg {
            PluginMsg::Hello { .. } => plugin_log(&self.out, "warn", "duplicate hello ignored".to_owned()),
            PluginMsg::Dirty { world, chunks } => {
                if self.worlds.contains(&world) {
                    let regions: HashSet<(i32, i32)> = chunks.iter().map(|c| (c[0].div_euclid(32), c[1].div_euclid(32))).collect();
                    if !regions.is_empty() {
                        self.send_job(Job::Dirty { world, regions: regions.into_iter().collect() });
                    }
                } else {
                    tracing::debug!(world = %world, "dirty hint for unknown world");
                }
            }
            PluginMsg::Saved { world } => {
                if self.worlds.contains(&world) {
                    self.send_job(Job::Saved { world });
                }
            }
            PluginMsg::Players { players } => self.set_players(players),
            PluginMsg::WorldInfo { world, time, weather } => {
                tracing::trace!(world = %world, time, ?weather, "world info");
            }
            PluginMsg::Markers { ops } => self.apply_markers(ops),
            PluginMsg::Ui { ui } => self.set_ui(ui),
            PluginMsg::Command { id, cmd, args } => self.command(id, cmd, &args),
            PluginMsg::Shutdown => return Flow::Shutdown,
        }
        Flow::Continue
    }

    fn send_job(&self, job: Job) {
        if self.jobs.send(job).is_err() {
            tracing::warn!("scheduler is gone; dropping job");
        }
    }

    fn set_players(&self, players: Vec<Player>) {
        *self.app.players.write() = players.clone();
        self.app.publish(LiveEvent::Players(players));
    }

    fn apply_markers(&self, ops: Vec<MarkerOp>) {
        let (deltas, errors) = self.app.markers.write().apply(ops);
        for e in errors {
            plugin_log(&self.out, "warn", format!("marker op rejected: {e}"));
        }
        if !deltas.is_empty() {
            self.app.mark_markers_dirty();
        }
        for delta in deltas {
            if delta.world.is_some() {
                self.app.publish(LiveEvent::Markers(delta));
            } else {
                self.app.publish(LiveEvent::Widgets(delta));
            }
        }
    }

    /// Branding and other UI options changed (`/vibemap reload`): new page loads get them, and
    /// the static settings.json is rewritten when static output is on.
    fn set_ui(&self, ui: Value) {
        self.app.settings.write().ui = ui;
        if self.serve_static {
            let app = self.app.clone();
            let out = self.out.clone();
            tokio::spawn(async move {
                if let Err(e) = write_static(app).await {
                    plugin_log(&out, "error", format!("writing static settings failed: {e}"));
                }
            });
        }
        tracing::info!("UI options updated");
    }

    fn command(&self, id: u64, cmd: CommandKind, args: &Value) {
        let result: Result<String, String> = match cmd {
            CommandKind::RenderFull => self.render_full(id, args),
            CommandKind::RenderRadius => self.render_radius(id, args),
            CommandKind::Pause => {
                self.shared.paused.store(true, Ordering::Relaxed);
                Ok("paused".to_owned())
            }
            CommandKind::Resume => {
                self.shared.paused.store(false, Ordering::Relaxed);
                Ok("resumed".to_owned())
            }
            CommandKind::Status => Ok(self.status_json()),
            CommandKind::EditorLink => self.editor_link(args),
        };
        let (ok, message) = match result {
            Ok(m) => (true, m),
            Err(m) => (false, m),
        };
        let _ = self.out.send(DaemonMsg::Reply { id, ok, message });
    }

    fn known_world(&self, args: &Value) -> Result<String, String> {
        let world = args.get("world").and_then(Value::as_str).ok_or("missing args.world")?;
        if self.worlds.contains(world) { Ok(world.to_owned()) } else { Err(format!("unknown world {world}")) }
    }

    /// Reply for a queued render, noting when updates are paused.
    fn queued(&self, what: String) -> String {
        if self.shared.paused() {
            format!("{what}; tile updates are paused, so it starts after /vibemap resume")
        } else {
            what
        }
    }

    fn render_full(&self, id: u64, args: &Value) -> Result<String, String> {
        let world = self.known_world(args)?;
        self.send_job(Job::Force { world, regions: None, job: Some(id) });
        Ok(self.queued("queued".to_owned()))
    }

    fn render_radius(&self, id: u64, args: &Value) -> Result<String, String> {
        let world = self.known_world(args)?;
        let num = |k: &str| args.get(k).and_then(Value::as_f64).ok_or_else(|| format!("missing args.{k}"));
        let (x, z, radius) = (num("x")?, num("z")?, num("radius")?);
        let regions = radius_regions(x, z, radius)?;
        let count = regions.len();
        self.send_job(Job::Force { world, regions: Some(regions), job: Some(id) });
        Ok(self.queued(format!("queued {count} regions")))
    }

    /// Creates a one-time editor login token and returns the URL that carries it in the fragment.
    fn editor_link(&self, args: &Value) -> Result<String, String> {
        if !self.serve_web {
            return Err("the editor needs web mode server or both".to_owned());
        }
        let player = args
            .get("player")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .ok_or("missing args.player")?;
        if player.chars().count() > 32 || player.chars().any(char::is_control) {
            return Err("invalid player name".to_owned());
        }
        let uuid = args.get("uuid").and_then(Value::as_str).unwrap_or("console");
        let code = self.app.editor.issue_token(player, now_secs());
        tracing::info!(player, uuid, "editor login code issued");
        Ok(json!({
            "url": editor_url(&self.link_base, &code),
            "code": code,
            "minutes": self.app.editor.token_ttl() / 60,
        })
        .to_string())
    }

    fn status_json(&self) -> String {
        let st = self.shared.status.lock();
        json!({
            "paused": self.shared.paused(),
            "busy": st.busy,
            "done": st.done,
            "total": st.total,
            "rate": st.rate,
        })
        .to_string()
    }
}

/// Base for editor links: the configured public URL without any fragment, or the ready URL.
fn link_base(public_url: Option<&str>, ready: &str) -> String {
    match public_url.map(str::trim).filter(|u| !u.is_empty()) {
        Some(url) => url.split('#').next().unwrap_or(url).to_owned(),
        None => ready.to_owned(),
    }
}

/// The editor login URL: the `editor` page next to the map, with the code in the fragment, which
/// browsers never send to the server.
fn editor_url(base: &str, code: &str) -> String {
    let base = base.split(['?', '#']).next().unwrap_or(base);
    let sep = if base.ends_with('/') { "" } else { "/" };
    format!("{base}{sep}editor#login={code}")
}

/// Regions intersecting the square of half-side `radius` (blocks) around (x, z).
fn radius_regions(x: f64, z: f64, radius: f64) -> Result<HashSet<(i32, i32)>, String> {
    if !(x.is_finite() && z.is_finite() && radius.is_finite()) || radius < 0.0 {
        return Err("invalid center or radius".to_owned());
    }
    let region = |v: f64| (v / REGION_BLOCKS).floor() as i64;
    let (x0, x1) = (region(x - radius), region(x + radius));
    let (z0, z1) = (region(z - radius), region(z + radius));
    let count = (x1 - x0 + 1).saturating_mul(z1 - z0 + 1);
    if count > MAX_FORCED_REGIONS {
        return Err(format!("radius covers {count} regions (max {MAX_FORCED_REGIONS})"));
    }
    Ok((x0..=x1).flat_map(|rx| (z0..=z1).map(move |rz| (rx as i32, rz as i32))).collect())
}

async fn read_input(tx: mpsc::UnboundedSender<Inbound>) {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    loop {
        match lines.next_line().await {
            Ok(Some(line)) => {
                if line.trim().is_empty() {
                    continue;
                }
                let msg = match serde_json::from_str::<PluginMsg>(&line) {
                    Ok(m) => Inbound::Msg(Box::new(m)),
                    Err(e) => Inbound::Bad(format!("{e} (line starts: {})", line.chars().take(80).collect::<String>())),
                };
                if tx.send(msg).is_err() {
                    return;
                }
            }
            Ok(None) => {
                let _ = tx.send(Inbound::Eof);
                return;
            }
            Err(e) => {
                tracing::error!(error = %e, "reading stdin failed");
                let _ = tx.send(Inbound::Eof);
                return;
            }
        }
    }
}

async fn write_output(mut rx: mpsc::UnboundedReceiver<DaemonMsg>) {
    let mut out = tokio::io::stdout();
    while let Some(msg) = rx.recv().await {
        let mut line = match serde_json::to_vec(&msg) {
            Ok(l) => l,
            Err(e) => {
                tracing::warn!(error = %e, "could not encode daemon message");
                continue;
            }
        };
        line.push(b'\n');
        if out.write_all(&line).await.is_err() || out.flush().await.is_err() {
            tracing::error!("stdout closed; plugin is gone");
            break;
        }
    }
}

/// Log, notify the plugin, flush, and return the exit code.
async fn fail(out_tx: mpsc::UnboundedSender<DaemonMsg>, writer: JoinHandle<()>, code: i32, msg: String) -> Result<i32, anyhow::Error> {
    plugin_log(&out_tx, "error", msg);
    drop(out_tx);
    let _ = tokio::time::timeout(Duration::from_secs(1), writer).await;
    Ok(code)
}

fn parse_bind(web: &HelloWeb) -> Result<SocketAddr, String> {
    let host = web.bind.trim();
    let text = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{}", web.port)
    } else {
        format!("{host}:{}", web.port)
    };
    text.parse().map_err(|e| format!("bad web bind {text}: {e}"))
}

/// URL the plugin shows players; wildcard binds are reported as loopback.
fn ready_url(bind: SocketAddr) -> String {
    let ip = if bind.ip().is_unspecified() {
        match bind.ip() {
            IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::LOCALHOST),
        }
    } else {
        bind.ip()
    };
    match ip {
        IpAddr::V4(v) => format!("http://{v}:{}/", bind.port()),
        IpAddr::V6(v) => format!("http://[{v}]:{}/", bind.port()),
    }
}

/// Load `markers.json`. A corrupt file is moved aside (`markers.json.bad`) and an empty store is used.
fn load_markers(path: &Path) -> MarkerStore {
    match MarkerStore::load(path) {
        Ok(store) => store,
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "markers.json unreadable, starting empty");
            let _ = std::fs::rename(path, path.with_extension("json.bad"));
            MarkerStore::default()
        }
    }
}

/// Saves markers.json and, in static mode, the static export. A failed save marks the store dirty
/// again so that the next tick retries.
async fn save_markers(app: &Arc<AppState>, path: &Path, serve_static: bool, out: &mpsc::UnboundedSender<DaemonMsg>) {
    if let Err(e) = app.markers.read().save(path) {
        app.mark_markers_dirty();
        plugin_log(out, "error", format!("saving markers failed: {e}"));
    }
    if serve_static && let Err(e) = write_static(app.clone()).await {
        plugin_log(out, "error", format!("static export failed: {e}"));
    }
}

async fn write_static(app: Arc<AppState>) -> Result<(), String> {
    match tokio::task::spawn_blocking(move || write_all(&app)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(e.to_string()),
        Err(e) => Err(e.to_string()),
    }
}

/// Run the daemon until `shutdown` or stdin EOF. Returns the process exit code.
pub async fn run() -> anyhow::Result<i32> {
    let (in_tx, mut in_rx) = mpsc::unbounded_channel::<Inbound>();
    tokio::spawn(read_input(in_tx));
    let (out_tx, out_rx) = mpsc::unbounded_channel::<DaemonMsg>();
    let writer = tokio::spawn(write_output(out_rx));

    let Some(Inbound::Msg(first)) = in_rx.recv().await else {
        return fail(out_tx, writer, 2, "first message must be hello".to_owned()).await;
    };
    let PluginMsg::Hello {
        protocol,
        plugin_version,
        out_dir,
        web,
        palette_path,
        worlds,
        ui,
        render_threads,
        paused,
    } = *first
    else {
        return fail(out_tx, writer, 2, "first message must be hello".to_owned()).await;
    };
    if protocol != PROTOCOL_VERSION {
        let msg = format!("unsupported protocol {protocol}, expected {PROTOCOL_VERSION}");
        return fail(out_tx, writer, 2, msg).await;
    }
    tracing::info!(plugin_version = %plugin_version, worlds = worlds.len(), "hello received");
    for w in &worlds {
        tracing::debug!(world = %w.name, dimension = %w.dimension, min_y = w.min_y, height = w.height, region_dir = %w.region_dir, "world registered");
    }

    let serve_web = matches!(web.mode.as_str(), "server" | "both");
    let serve_static = matches!(web.mode.as_str(), "static" | "both");
    if !serve_web && !serve_static {
        let msg = format!("unknown web mode {:?}", web.mode);
        return fail(out_tx, writer, 2, msg).await;
    }
    let bind = match parse_bind(&web) {
        Ok(b) => b,
        Err(msg) => return fail(out_tx, writer, 2, msg).await,
    };

    let out_dir = PathBuf::from(&out_dir);
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        let msg = format!("cannot create out dir {}: {e}", out_dir.display());
        return fail(out_tx, writer, 1, msg).await;
    }
    let palette: Arc<Palette> = match load_palette(palette_path.as_deref().map(Path::new)) {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(error = %format!("{e:#}"), "palette unusable, using built-in palette");
            Arc::new(Palette::builtin())
        }
    };
    let engine = match Engine::new(
        palette,
        RenderOptions::default(),
        Format::WebpLossless,
        MAX_LOD,
        out_dir.clone(),
        render_threads.unwrap_or(0),
    ) {
        Ok(e) => e,
        Err(e) => return fail(out_tx, writer, 1, format!("engine: {e:#}")).await,
    };

    let world_infos: Vec<WorldInfo> = worlds
        .iter()
        .map(|w| WorldInfo {
            name: w.name.clone(),
            dimension: w.dimension.clone(),
            spawn: w.spawn,
            tile_bounds: lod0_bounds(&out_dir, &w.name),
            min_y: w.min_y,
        })
        .collect();
    let settings = Settings {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        tile_size: TILE_SIZE,
        max_lod: MAX_LOD,
        format: "webp".to_owned(),
        worlds: world_infos,
        ui,
        editor: serve_web,
        heights: RenderOptions::default().heights,
    };
    let markers_path = out_dir.join("markers.json");
    let app = AppState::new(out_dir.clone(), settings, load_markers(&markers_path));
    if let Some(m) = web.editor_login_minutes {
        app.editor.set_token_ttl(u64::from(m) * 60);
    }

    let mut web_stop: Option<oneshot::Sender<()>> = None;
    let mut web_task: Option<JoinHandle<()>> = None;
    if serve_web {
        if let Err(e) = std::net::TcpListener::bind(bind) {
            return fail(out_tx, writer, 1, format!("cannot bind {bind}: {e}")).await;
        }
        let (tx, rx) = oneshot::channel::<()>();
        let (app2, log) = (app.clone(), out_tx.clone());
        web_task = Some(tokio::spawn(async move {
            let shutdown = async move {
                let _ = rx.await;
            };
            if let Err(e) = serve(app2, WebConfig { bind, cors_any: false }, shutdown).await {
                plugin_log(&log, "error", format!("web server stopped: {e:#}"));
            }
        }));
        web_stop = Some(tx);
    }

    let shared = Arc::new(Shared::default());
    if paused {
        shared.paused.store(true, Ordering::Relaxed);
        plugin_log(&out_tx, "info", "tile updates start paused (/vibemap resume to continue)".to_owned());
    }
    let (job_tx, job_rx) = std_mpsc::channel::<Job>();
    let scheduler = Scheduler {
        engine,
        app: app.clone(),
        out: out_tx.clone(),
        shared: shared.clone(),
        regions_dir: worlds.iter().map(|w| (w.name.clone(), PathBuf::from(&w.region_dir))).collect(),
        ceilings: worlds.iter().map(|w| (w.name.clone(), crate::worldpath::dimension_ceiling(&w.dimension))).collect(),
        states: worlds
            .iter()
            .map(|w| (w.name.clone(), RenderState::load_or_empty(RenderState::state_path(&out_dir, &w.name))))
            .collect(),
        hints: HashMap::new(),
        forced: VecDeque::new(),
        version: 0,
    };
    let sched_thread = match std::thread::Builder::new().name("vibemap-scheduler".into()).spawn(move || scheduler.run(job_rx)) {
        Ok(h) => h,
        Err(e) => return fail(out_tx, writer, 1, format!("cannot start scheduler: {e}")).await,
    };

    let url = ready_url(bind);
    let _ = out_tx.send(DaemonMsg::Ready {
        protocol: PROTOCOL_VERSION,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        url: url.clone(),
    });
    tracing::info!(url = %url, mode = %web.mode, "ready");
    if serve_static && let Err(e) = write_static(app.clone()).await {
        plugin_log(&out_tx, "error", format!("static export failed: {e}"));
    }

    let ctx = Ctx {
        app: app.clone(),
        jobs: job_tx,
        out: out_tx.clone(),
        shared: shared.clone(),
        worlds: worlds.iter().map(|w| w.name.clone()).collect(),
        serve_web,
        serve_static,
        link_base: link_base(web.public_url.as_deref(), &url),
    };
    let mut last_save = Instant::now();
    let mut ticks: u64 = 0;
    let mut tick = tokio::time::interval(TICK);
    loop {
        tokio::select! {
            inbound = in_rx.recv() => match inbound {
                None | Some(Inbound::Eof) => {
                    tracing::info!("stdin closed, shutting down");
                    break;
                }
                Some(Inbound::Bad(err)) => plugin_log(&out_tx, "warn", format!("bad message ignored: {err}")),
                Some(Inbound::Msg(msg)) => {
                    if let Flow::Shutdown = ctx.handle(*msg) {
                        tracing::info!("shutdown requested");
                        break;
                    }
                }
            },
            _ = tick.tick() => {
                ticks += 1;
                if last_save.elapsed() >= SAVE_DEBOUNCE && app.take_markers_dirty() {
                    last_save = Instant::now();
                    save_markers(&app, &markers_path, serve_static, &out_tx).await;
                }
                if serve_static && ticks.is_multiple_of(2) {
                    let app2 = app.clone();
                    let _ = tokio::task::spawn_blocking(move || write_players(&app2)).await;
                }
            }
            _ = tokio::signal::ctrl_c() => {
                tracing::info!("interrupted, shutting down");
                break;
            }
        }
    }

    // Shutdown: stop the scheduler (it finishes the current region batch and saves state),
    // stop the web server, save markers, then flush stdout. Everything is bounded by ~10 s.
    shared.stop.store(true, Ordering::Relaxed);
    if let Some(tx) = web_stop.take() {
        let _ = tx.send(());
    }
    drop(ctx);
    let joined = tokio::time::timeout(Duration::from_secs(6), tokio::task::spawn_blocking(move || sched_thread.join())).await;
    match joined {
        Ok(Ok(Ok(()))) => {}
        Ok(_) => tracing::error!("scheduler thread panicked"),
        Err(_) => tracing::error!("scheduler did not stop in time"),
    }
    if let Some(task) = web_task {
        let _ = tokio::time::timeout(Duration::from_secs(2), task).await;
    }
    if app.take_markers_dirty() {
        save_markers(&app, &markers_path, serve_static, &out_tx).await;
    }
    drop(out_tx);
    let _ = tokio::time::timeout(Duration::from_secs(1), writer).await;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_parsing() {
        let mk = |bind: &str, port| HelloWeb {
            bind: bind.to_owned(),
            port,
            mode: "server".to_owned(),
            public_url: None,
            editor_login_minutes: None,
        };
        assert_eq!(parse_bind(&mk("127.0.0.1", 38100)).unwrap(), "127.0.0.1:38100".parse().unwrap());
        assert_eq!(parse_bind(&mk("::1", 8100)).unwrap(), "[::1]:8100".parse().unwrap());
        assert_eq!(parse_bind(&mk("[::1]", 8100)).unwrap(), "[::1]:8100".parse().unwrap());
        assert!(parse_bind(&mk("not a host", 1)).is_err());
    }

    #[test]
    fn ready_url_uses_loopback_for_wildcards() {
        assert_eq!(ready_url("0.0.0.0:8100".parse().unwrap()), "http://127.0.0.1:8100/");
        assert_eq!(ready_url("192.168.1.5:9000".parse().unwrap()), "http://192.168.1.5:9000/");
        assert_eq!(ready_url("[::]:8100".parse().unwrap()), "http://[::1]:8100/");
    }

    #[test]
    fn radius_square_covers_neighbouring_regions() {
        // Centre at the origin, radius 600 blocks: regions -2..=1 on each axis would be
        // floor(-600/512)=-2 .. floor(600/512)=1, so 4x4 = 16 regions.
        let set = radius_regions(0.0, 0.0, 600.0).unwrap();
        assert_eq!(set.len(), 16);
        assert!(set.contains(&(-2, -2)) && set.contains(&(1, 1)));
        assert_eq!(radius_regions(10.0, 10.0, 0.0).unwrap(), HashSet::from([(0, 0)]));
    }

    #[test]
    fn editor_links_use_public_url_or_ready_url() {
        assert_eq!(link_base(None, "http://127.0.0.1:8100/"), "http://127.0.0.1:8100/");
        assert_eq!(link_base(Some("  "), "http://127.0.0.1:8100/"), "http://127.0.0.1:8100/");
        assert_eq!(link_base(Some("https://map.example.net/"), "http://127.0.0.1:8100/"), "https://map.example.net/");
        // A fragment in the configured value would hide the token, so it is dropped.
        assert_eq!(link_base(Some("https://map.example.net/#old"), "x"), "https://map.example.net/");
        assert_eq!(editor_url("https://map.example.net/", "AB12-CD34-EF56"), "https://map.example.net/editor#login=AB12-CD34-EF56");
        assert_eq!(editor_url("https://example.net/map", "X"), "https://example.net/map/editor#login=X");
        assert_eq!(editor_url("http://10.0.0.5:8100/?a=1", "X"), "http://10.0.0.5:8100/editor#login=X");
    }

    #[test]
    fn radius_rejects_bad_input() {
        assert!(radius_regions(f64::NAN, 0.0, 10.0).is_err());
        assert!(radius_regions(0.0, 0.0, -1.0).is_err());
        assert!(radius_regions(0.0, 0.0, 1.0e9).is_err());
    }
}
