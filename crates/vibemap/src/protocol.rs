//! Plugin ⇄ daemon protocol v1 (ARCHITECTURE.md §5). Newline-delimited JSON, tag field "t".
//! The Java plugin mirrors these types exactly; change both together.

use serde::{Deserialize, Serialize};
use vibemap_markers::MarkerOp;
use vibemap_web::Player;

pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelloWorld {
    pub name: String,
    pub dimension: String,
    pub region_dir: String,
    pub min_y: i32,
    pub height: i32,
    pub spawn: [i32; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelloWeb {
    pub bind: String,
    pub port: u16,
    /// "server" | "static" | "both"
    pub mode: String,
    /// Public base URL for links handed to players (`web.public-url`). None = the ready URL.
    #[serde(default)]
    pub public_url: Option<String>,
    /// Lifetime of editor login codes in minutes (`web.editor-login-minutes`). None = 5.
    #[serde(default)]
    pub editor_login_minutes: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandKind {
    RenderFull,
    RenderRadius,
    Pause,
    Resume,
    Status,
    /// Creates a one-time editor login code. args: `{player, uuid?}`. Reply: JSON
    /// `{url, code, minutes}` as the message.
    EditorLink,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum PluginMsg {
    Hello {
        protocol: u32,
        plugin_version: String,
        out_dir: String,
        web: HelloWeb,
        palette_path: Option<String>,
        worlds: Vec<HelloWorld>,
        /// Free-form UI options from config.yml, forwarded to /api/settings.
        #[serde(default)]
        ui: serde_json::Value,
        #[serde(default)]
        render_threads: Option<usize>,
        /// Start with tile updates paused (the plugin remembers /vibemap pause across restarts).
        #[serde(default)]
        paused: bool,
    },
    Dirty { world: String, chunks: Vec<[i32; 2]> },
    Saved { world: String },
    Players { players: Vec<Player> },
    WorldInfo { world: String, time: u32, weather: vibemap_markers::WeatherState },
    Markers { ops: Vec<MarkerOp> },
    /// New UI options (branding) after `/vibemap reload`; replaces the hello `ui`.
    Ui { ui: serde_json::Value },
    Command {
        id: u64,
        cmd: CommandKind,
        #[serde(default)]
        args: serde_json::Value,
    },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum DaemonMsg {
    Ready { protocol: u32, version: String, url: String },
    /// Render progress. `job` is the plugin's command id for forced renders (`render_full`,
    /// `render_radius`) and absent for routine passes (startup scan, live updates).
    Progress {
        world: String,
        done: u64,
        total: u64,
        rate: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        job: Option<u64>,
    },
    /// A forced render finished (or was cancelled or failed).
    RenderDone {
        job: u64,
        world: String,
        regions: u64,
        rendered: u64,
        chunks: u64,
        secs: f64,
        cancelled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    Reply { id: u64, ok: bool, message: String },
    Log { level: String, msg: String },
}
