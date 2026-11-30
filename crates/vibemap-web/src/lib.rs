//! HTTP server: embedded UI, tiles from disk, settings, markers/widgets snapshots and an SSE
//! live feed. See ARCHITECTURE.md §4.7 for routes. Also implements static-mode file export.
#![forbid(unsafe_code)]

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::broadcast;
use vibemap_markers::{Delta, MarkerStore};

pub mod static_export;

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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldInfo {
    pub name: String,
    pub dimension: String,
    pub spawn: [i32; 3],
    /// Bounding box of rendered lod-0 tiles: [min_tx, min_tz, max_tx, max_tz], None if empty.
    pub tile_bounds: Option<[i32; 4]>,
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
}

impl AppState {
    pub fn new(out_dir: PathBuf, settings: Settings, markers: MarkerStore) -> Arc<Self> { todo!() }
    /// Broadcast an event (ignores "no receivers").
    pub fn publish(&self, ev: LiveEvent) { todo!() }
}

#[derive(Debug, Clone)]
pub struct WebConfig {
    pub bind: SocketAddr,
    /// Extra response headers, CORS origin, etc. may come later.
    pub cors_any: bool,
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
    todo!()
}
