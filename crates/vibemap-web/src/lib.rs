//! HTTP server: embedded UI, tiles from disk, settings, markers/widgets snapshots and an SSE
//! live feed. See ARCHITECTURE.md §4.7 for routes. Also implements static-mode file export.
#![forbid(unsafe_code)]

use axum::Router;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Json;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, UNIX_EPOCH};
use tokio::sync::{broadcast, watch};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::{Stream, StreamExt, once};
use tower_http::compression::CompressionLayer;
use tower_http::set_header::SetResponseHeaderLayer;
use vibemap_markers::{Delta, MarkerStore};

pub mod editor;
pub mod static_export;

#[cfg(test)]
mod tests;

/// Served at `/api/settings` (and `settings.json` in static mode).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub version: String,
    pub tile_size: u32,
    pub max_lod: u32,
    /// "webp" | "png"
    pub format: String,
    pub worlds: Vec<WorldInfo>,
    /// Free-form UI options (title, default world, theme...) passed through from config.
    pub ui: serde_json::Value,
    /// True when the admin editor API is served (daemon server mode).
    #[serde(default)]
    pub editor: bool,
    /// True when height tiles (`<x>_<z>.h.png`) are rendered next to colour tiles (3D mode).
    #[serde(default)]
    pub heights: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldInfo {
    pub name: String,
    pub dimension: String,
    pub spawn: [i32; 3],
    /// Bounding box of rendered lod-0 tiles: [min_tx, min_tz, max_tx, max_tz], None if empty.
    pub tile_bounds: Option<[i32; 4]>,
    /// Lowest block Y of the world; height tile value v maps to y = v - 1 + min_y.
    #[serde(default = "default_min_y")]
    pub min_y: i32,
}

fn default_min_y() -> i32 {
    -64
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Player {
    pub uuid: String,
    pub name: String,
    pub world: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    #[serde(default)]
    pub health: f32,
    #[serde(default)]
    pub armor: f32,
}

/// Events broadcast to SSE clients. Serialised as `event: <name>\ndata: <json>`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum LiveEvent {
    Players(Vec<Player>),
    /// Tiles that changed: (world, lod, tx, tz) plus a cache-busting version.
    Tiles { world: String, tiles: Vec<(u32, i32, i32)>, version: u64 },
    Markers(Delta),
    Widgets(Delta),
}

/// Shared state the daemon mutates and the server reads.
pub struct AppState {
    pub out_dir: PathBuf,
    pub settings: RwLock<Settings>,
    pub markers: RwLock<MarkerStore>,
    pub players: RwLock<Vec<Player>>,
    pub live: broadcast::Sender<LiveEvent>,
    /// Editor login tokens and sessions. Sessions are loaded from `out_dir` at construction.
    pub editor: editor::EditorAuth,
    /// Set when markers changed and are not saved yet. The daemon's save loop clears it.
    markers_dirty: AtomicBool,
}

impl AppState {
    pub fn new(out_dir: PathBuf, settings: Settings, markers: MarkerStore) -> Arc<Self> {
        let (live, _) = broadcast::channel(1024);
        let editor = editor::EditorAuth::load(&out_dir);
        Arc::new(Self {
            out_dir,
            settings: RwLock::new(settings),
            markers: RwLock::new(markers),
            players: RwLock::new(Vec::new()),
            live,
            editor,
            markers_dirty: AtomicBool::new(false),
        })
    }

    /// Broadcast an event (ignores "no receivers").
    pub fn publish(&self, ev: LiveEvent) {
        let _ = self.live.send(ev);
    }

    /// Records that markers changed and need saving.
    pub fn mark_markers_dirty(&self) {
        self.markers_dirty.store(true, Ordering::Release);
    }

    /// Clears the dirty flag and returns whether it was set.
    pub fn take_markers_dirty(&self) -> bool {
        self.markers_dirty.swap(false, Ordering::AcqRel)
    }
}

/// Request body limit for every route (editor ops are the largest payload).
pub const BODY_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct WebConfig {
    pub bind: SocketAddr,
    /// Extra response headers, CORS origin, etc. may come later.
    pub cors_any: bool,
}

/// Shared handler context: the app state plus a stop signal that ends open SSE streams on
/// shutdown (otherwise graceful shutdown would wait forever for them).
#[derive(Clone)]
struct Ctx {
    app: Arc<AppState>,
    stop: Arc<watch::Sender<bool>>,
}

/// The full router without CORS headers. Useful for embedding and for tests.
pub fn router(state: Arc<AppState>) -> Router {
    app(state, Arc::new(watch::channel(false).0), false)
}

fn app(state: Arc<AppState>, stop: Arc<watch::Sender<bool>>, cors_any: bool) -> Router {
    let ctx = Ctx { app: state, stop };
    let router = Router::new()
        .route("/api/settings", get(settings_handler))
        .route("/api/markers/{world}", get(markers_handler))
        .route("/api/widgets", get(widgets_handler))
        .route("/api/players", get(players_handler))
        .route("/api/live", get(live_handler))
        .route("/api/editor/login", post(editor::login_handler))
        .route("/api/editor/me", get(editor::me_handler))
        .route("/api/editor/logout", post(editor::logout_handler))
        .route("/api/editor/ops", post(editor::ops_handler))
        .route("/api/editor/widgets", get(editor::widgets_handler).post(editor::widget_visibility_handler))
        .route("/tiles/{world}/{lod}/{file}", get(tile_handler))
        .route("/branding/{file}", get(branding_handler))
        .fallback(ui_handler)
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(CompressionLayer::new())
        // Defence in depth for a public-facing server. Framing stays allowed: server
        // websites commonly embed the map in an iframe.
        .layer(SetResponseHeaderLayer::if_not_present(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::REFERRER_POLICY,
            HeaderValue::from_static("strict-origin-when-cross-origin"),
        ))
        .with_state(ctx);
    if cors_any {
        router.layer(SetResponseHeaderLayer::overriding(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        ))
    } else {
        router
    }
}

/// Run the server until `shutdown` resolves. Tiles: `GET /tiles/{world}/{lod}/{file}` served
/// from `out_dir/tiles/...` with strong ETag (size+mtime) and `Cache-Control: public, max-age=60`
/// (clients bust with `?v=<version>` from Tiles events). SSE: `/api/live` with 15 s keep-alive;
/// lagged receivers get a `resync` event telling the client to refetch snapshots.
pub async fn serve(
    state: Arc<AppState>,
    cfg: WebConfig,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    let stop = Arc::new(watch::channel(false).0);
    let router = app(state, stop.clone(), cfg.cors_any);
    let listener = tokio::net::TcpListener::bind(cfg.bind).await?;
    tracing::info!(addr = %cfg.bind, "web server listening");
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            shutdown.await;
            stop.send_replace(true);
        })
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// JSON endpoints
// ---------------------------------------------------------------------------------------------

async fn settings_handler(State(ctx): State<Ctx>) -> Json<Settings> {
    Json(ctx.app.settings.read().clone())
}

async fn markers_handler(State(ctx): State<Ctx>, Path(world): Path<String>) -> Json<vibemap_markers::WorldMarkers> {
    Json(ctx.app.markers.read().world_snapshot(&world))
}

async fn widgets_handler(State(ctx): State<Ctx>) -> Json<Vec<vibemap_markers::Widget>> {
    Json(ctx.app.markers.read().public_widgets())
}

async fn players_handler(State(ctx): State<Ctx>) -> Json<Vec<Player>> {
    Json(ctx.app.players.read().clone())
}

// ---------------------------------------------------------------------------------------------
// SSE
// ---------------------------------------------------------------------------------------------

#[derive(Serialize)]
struct TilesPayload<'a> {
    world: &'a str,
    tiles: &'a [(u32, i32, i32)],
    version: u64,
}

/// Encode one live event: the event name is the variant name, the data is the payload only.
fn encode_event(ev: &LiveEvent) -> Event {
    let (name, json) = match ev {
        LiveEvent::Players(p) => ("players", serde_json::to_string(p)),
        LiveEvent::Tiles { world, tiles, version } => (
            "tiles",
            serde_json::to_string(&TilesPayload { world: world.as_str(), tiles: tiles.as_slice(), version: *version }),
        ),
        LiveEvent::Markers(d) => ("markers", serde_json::to_string(d)),
        LiveEvent::Widgets(d) => ("widgets", serde_json::to_string(d)),
    };
    Event::default().event(name).data(json.unwrap_or_else(|_| "null".to_owned()))
}

/// Cap on concurrent `/api/live` streams; each holds a socket and a broadcast receiver.
pub const MAX_LIVE_STREAMS: usize = 2048;
static LIVE_STREAMS: AtomicUsize = AtomicUsize::new(0);

/// Decrements the live-stream count when an SSE stream is dropped.
struct LiveSlot;
impl Drop for LiveSlot {
    fn drop(&mut self) {
        LIVE_STREAMS.fetch_sub(1, Ordering::AcqRel);
    }
}

async fn live_handler(State(ctx): State<Ctx>) -> Response {
    if LIVE_STREAMS.fetch_add(1, Ordering::AcqRel) >= MAX_LIVE_STREAMS {
        LIVE_STREAMS.fetch_sub(1, Ordering::AcqRel);
        return (StatusCode::SERVICE_UNAVAILABLE, [(header::RETRY_AFTER, "30")]).into_response();
    }
    let slot = LiveSlot;
    // Subscribe before reading the snapshot so no event falls in between.
    let rx = ctx.app.live.subscribe();
    let players = ctx.app.players.read().clone();
    let first = once(Ok::<Event, Infallible>(encode_event(&LiveEvent::Players(players))));
    let updates = BroadcastStream::new(rx).map(|item| {
        Ok::<Event, Infallible>(match item {
            Ok(ev) => encode_event(&ev),
            Err(_lagged) => Event::default().event("resync").data("{}"),
        })
    });
    let stream = UntilStop {
        inner: Box::pin(first.chain(updates)),
        stop: Box::pin(wait_stop(ctx.stop.subscribe())),
        _slot: slot,
    };
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))).into_response()
}

/// Resolves once the server's stop flag is set (or its sender is gone).
async fn wait_stop(mut rx: watch::Receiver<bool>) {
    loop {
        if *rx.borrow_and_update() {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
}

/// Ends the wrapped stream as soon as `stop` resolves.
struct UntilStop<S> {
    inner: Pin<Box<S>>,
    stop: Pin<Box<dyn Future<Output = ()> + Send>>,
    _slot: LiveSlot,
}

impl<S: Stream> Stream for UntilStop<S> {
    type Item = S::Item;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<S::Item>> {
        if self.stop.as_mut().poll(cx).is_ready() {
            return Poll::Ready(None);
        }
        self.inner.as_mut().poll_next(cx)
    }
}

// ---------------------------------------------------------------------------------------------
// Tiles
// ---------------------------------------------------------------------------------------------

/// World names: `[A-Za-z0-9_.-]+`, and never a path-like `.` / `..`.
fn valid_world(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && !s.contains("..")
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// LOD: plain decimal digits, value at most 32.
fn parse_lod(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 10 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = s.parse().ok()?;
    (n <= 32).then_some(n)
}

/// Tile file name: `-?\d+_-?\d+\.(webp|png)` (colour) or `-?\d+_-?\d+\.h\.png` (heights).
fn valid_tile_file(s: &str) -> bool {
    fn signed_int(s: &str) -> bool {
        let digits = s.strip_prefix('-').unwrap_or(s);
        !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
    }
    let Some((stem, ext)) = s.rsplit_once('.') else { return false };
    if ext != "webp" && ext != "png" {
        return false;
    }
    let stem = if ext == "png" { stem.strip_suffix(".h").unwrap_or(stem) } else { stem };
    let Some((a, b)) = stem.split_once('_') else { return false };
    signed_int(a) && signed_int(b)
}

fn tile_content_type(file: &str) -> &'static str {
    if file.ends_with(".png") { "image/png" } else { "image/webp" }
}

/// True if an `If-None-Match` header (any of its comma-separated tokens) matches `etag`.
fn etag_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .any(|v| {
            v.split(',').map(str::trim).any(|t| t == "*" || t == etag || t.strip_prefix("W/") == Some(etag))
        })
}

fn not_found() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

/// Content type of an allowed branding image, by extension (case-insensitive). The name must be
/// a plain file name: letters, digits, `.`, `_`, `-`, starting with a letter or digit, ≤ 64 chars.
fn branding_content_type(name: &str) -> Option<&'static str> {
    let b = name.as_bytes();
    let plain = !b.is_empty()
        && b.len() <= 64
        && b[0].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        && !name.contains("..");
    if !plain {
        return None;
    }
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        _ => return None,
    })
}

/// `GET /branding/{file}`: the server's own logo and favicon from `out_dir/branding/`
/// (`ui.logo` / `ui.favicon` in config.yml). Images only, and every response carries a
/// sandboxing CSP so an SVG opened directly can't run scripts on the map's origin.
async fn branding_handler(State(ctx): State<Ctx>, Path(file): Path<String>) -> Response {
    let Some(content_type) = branding_content_type(&file) else { return not_found() };
    let path = ctx.app.out_dir.join("branding").join(&file);
    let Ok(meta) = tokio::fs::metadata(&path).await else { return not_found() };
    if !meta.is_file() || meta.len() > 4 * 1024 * 1024 {
        return not_found();
    }
    let Ok(body) = tokio::fs::read(&path).await else { return not_found() };
    (
        [
            (header::CONTENT_TYPE, content_type.to_owned()),
            (header::CACHE_CONTROL, "public, max-age=300".to_owned()),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; sandbox".to_owned(),
            ),
        ],
        body,
    )
        .into_response()
}

async fn tile_handler(
    State(ctx): State<Ctx>,
    Path((world, lod, file)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Response {
    if !valid_world(&world) || !valid_tile_file(&file) {
        return not_found();
    }
    let Some(lod) = parse_lod(&lod) else { return not_found() };
    let known = ctx.app.settings.read().worlds.iter().any(|w| w.name == world);
    if !known {
        return not_found();
    }

    let path = ctx.app.out_dir.join("tiles").join(&world).join(lod.to_string()).join(&file);
    let Ok(meta) = tokio::fs::metadata(&path).await else { return not_found() };
    if !meta.is_file() {
        return not_found();
    }
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let etag = format!("\"{}-{:x}\"", meta.len(), mtime_nanos);
    if etag_matches(&headers, &etag) {
        return (
            StatusCode::NOT_MODIFIED,
            [(header::ETAG, etag), (header::CACHE_CONTROL, "public, max-age=60".to_owned())],
        )
            .into_response();
    }

    let Ok(body) = tokio::fs::read(&path).await else { return not_found() };
    (
        [
            (header::CONTENT_TYPE, tile_content_type(&file).to_owned()),
            (header::ETAG, etag),
            (header::CACHE_CONTROL, "public, max-age=60".to_owned()),
        ],
        body,
    )
        .into_response()
}

// ---------------------------------------------------------------------------------------------
// Embedded UI
// ---------------------------------------------------------------------------------------------

/// Relative to this crate's manifest dir (rust-embed's `$CARGO_MANIFEST_DIR` needs a feature
/// that the workspace does not enable).
#[derive(rust_embed::Embed)]
#[folder = "../../web/dist"]
struct Assets;

/// Paths that belong to the API or tiles and must never fall back to the SPA shell.
fn is_reserved(path: &str) -> bool {
    path == "api" || path.starts_with("api/") || path == "tiles" || path.starts_with("tiles/")
        || path == "branding" || path.starts_with("branding/")
}

fn embedded(key: &str) -> Option<Response> {
    let file = Assets::get(key)?;
    let cache = if key == "index.html" {
        "no-cache"
    } else if key.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let content_type = mime_guess::from_path(key).first_or_octet_stream().to_string();
    Some(
        (
            [(header::CONTENT_TYPE, content_type), (header::CACHE_CONTROL, cache.to_owned())],
            file.data.into_owned(),
        )
            .into_response(),
    )
}

async fn ui_handler(method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let raw = uri.path().trim_start_matches('/');
    if is_reserved(raw) || raw.contains("..") || raw.contains('\\') || raw.contains('\0') {
        return not_found();
    }
    // The editor page is `editor`; with a trailing slash the page's relative asset and API paths
    // would resolve one level too deep.
    if raw == "editor/" {
        return axum::response::Redirect::to("../editor").into_response();
    }
    let key = if raw.is_empty() { "index.html" } else { raw };
    if let Some(resp) = embedded(key) {
        return resp;
    }
    // Missing files with an extension are real 404s; anything else is a client-side route.
    let last = key.rsplit('/').next().unwrap_or(key);
    if last.contains('.') {
        return not_found();
    }
    embedded("index.html").unwrap_or_else(not_found)
}
