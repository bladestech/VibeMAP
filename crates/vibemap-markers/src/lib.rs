//! Layer / marker / widget model (the "module API" data model).
//!
//! These serde types ARE the wire format shared by: the Java plugin API (which emits
//! [`MarkerOp`]s over the daemon protocol), the daemon's [`MarkerStore`], and the web UI
//! (`/api/markers/{world}`, `/api/widgets`, SSE deltas). JSON uses `snake_case` fields and an
//! internally tagged `"type"` for enums. Changing this file changes the public API.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Id = String;

/// World coordinates in blocks (x, z). y is irrelevant for a top-down map.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Pos {
    pub x: f64,
    pub z: f64,
}

/// `#rrggbb` or `#rrggbbaa`.
pub type Color = String;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Style {
    pub stroke: Option<Color>,
    pub stroke_width: Option<f32>,
    pub stroke_opacity: Option<f32>,
    pub fill: Option<Color>,
    pub fill_opacity: Option<f32>,
    pub z_index: i32,
    /// Visible only when the map zoom (lod scale, 0 = 1 block/px, negative = zoomed in) is within range.
    pub min_zoom: Option<f32>,
    pub max_zoom: Option<f32>,
}

/// A node in a layer's category tree. Markers reference categories by path, e.g. "towns/capitals".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Category {
    pub id: Id,
    pub label: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default = "yes")]
    pub default_visible: bool,
    #[serde(default)]
    pub children: Vec<Category>,
}

fn yes() -> bool { true }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: Id,
    pub label: String,
    pub world: String,
    #[serde(default)]
    pub priority: i32,
    #[serde(default = "yes")]
    pub default_visible: bool,
    #[serde(default)]
    pub categories: Vec<Category>,
    /// Plugin that owns the layer (for cleanup when it disables).
    #[serde(default)]
    pub owner: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Shape {
    Point { pos: Pos, #[serde(default)] icon: Option<String> },
    Polygon { points: Vec<Pos>, #[serde(default)] holes: Vec<Vec<Pos>> },
    Polyline { points: Vec<Pos> },
    Circle { center: Pos, radius: f64 },
    Rect { min: Pos, max: Pos },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub id: Id,
    pub layer: Id,
    /// Category path inside the layer ("towns/capitals"), None = layer root.
    #[serde(default)]
    pub category: Option<String>,
    #[serde(flatten)]
    pub shape: Shape,
    #[serde(default)]
    pub label: Option<String>,
    /// Plain text shown on hover.
    #[serde(default)]
    pub tooltip: Option<String>,
    /// Rich text subset shown on click (see [`RichText`]).
    #[serde(default)]
    pub popup: Option<RichText>,
    #[serde(default)]
    pub style: Style,
}

/// Safe rich text: a list of spans. No HTML is ever interpreted by the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct RichText(pub Vec<Span>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub text: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub color: Option<Color>,
    /// http(s) links only; the UI rejects other schemes.
    #[serde(default)]
    pub link: Option<String>,
    #[serde(default)]
    pub newline: bool,
}

/// Where a widget window sits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Anchor {
    /// Screen corner + pixel offset. The UI stacks widgets sharing a corner.
    Screen { corner: Corner, #[serde(default)] offset: [i32; 2] },
    /// Pinned to a world position (moves with the map).
    World { world: String, pos: Pos },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeatherState {
    Clear,
    Rain,
    Thunder,
}

/// Declarative widget building blocks. The UI owns their look and animation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Component {
    Text { text: RichText },
    KeyValue { key: String, value: String },
    /// 0.0..=1.0
    Progress { value: f32, #[serde(default)] label: Option<String>, #[serde(default)] color: Option<Color> },
    Icon { icon: String, #[serde(default)] size: Option<u32> },
    /// Minecraft day time in ticks (0..24000). When `ticking`, the UI advances it smoothly at
    /// 20 ticks/s between updates.
    Clock { world: String, ticks: u32, #[serde(default = "yes")] ticking: bool },
    Weather { world: String, state: WeatherState },
    List { items: Vec<RichText> },
    Divider,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Widget {
    pub id: Id,
    pub title: Option<String>,
    pub anchor: Anchor,
    pub components: Vec<Component>,
    /// Users may collapse/close it in the UI.
    #[serde(default = "yes")]
    pub closable: bool,
    #[serde(default)]
    pub owner: Option<String>,
}

/// Mutations sent by the plugin (protocol message `markers`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum MarkerOp {
    UpsertLayer { layer: Layer },
    RemoveLayer { id: Id },
    UpsertMarker { marker: Marker },
    RemoveMarker { layer: Id, id: Id },
    /// Replace all markers of a layer at once (efficient bulk sync).
    SetMarkers { layer: Id, markers: Vec<Marker> },
    UpsertWidget { widget: Widget },
    RemoveWidget { id: Id },
    /// Remove everything owned by a plugin.
    RemoveOwner { owner: String },
}

/// Snapshot served at `/api/markers/{world}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct WorldMarkers {
    pub layers: Vec<Layer>,
    pub markers: Vec<Marker>,
}

/// Delta event pushed over SSE (`markers` / `widgets` events). Ops are already validated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Delta {
    /// Monotonic revision; clients that miss a revision refetch the snapshot.
    pub rev: u64,
    pub world: Option<String>,
    pub ops: Vec<MarkerOp>,
}

/// In-memory store. Not internally synchronised; wrap in a lock.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct MarkerStore {
    rev: u64,
    layers: BTreeMap<Id, Layer>,
    /// layer id → marker id → marker
    markers: BTreeMap<Id, BTreeMap<Id, Marker>>,
    widgets: BTreeMap<Id, Widget>,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum MarkerError {
    #[error("unknown layer {0}")]
    UnknownLayer(Id),
    #[error("invalid: {0}")]
    Invalid(String),
}

impl MarkerStore {
    pub fn new() -> Self { Self::default() }
    pub fn rev(&self) -> u64 { self.rev }
    /// Validate and apply ops (bad ops are rejected individually; good ones still apply).
    /// Returns deltas grouped per world (widgets → world None), plus per-op errors.
    /// Validation: ids non-empty ≤ 128 chars, colours parse, finite coords, polygons ≥ 3
    /// points, ≤ 100k points per shape, links http(s) only.
    pub fn apply(&mut self, ops: Vec<MarkerOp>) -> (Vec<Delta>, Vec<MarkerError>) { todo!() }
    pub fn world_snapshot(&self, world: &str) -> WorldMarkers { todo!() }
    pub fn widgets(&self) -> Vec<Widget> { todo!() }
    pub fn load(path: &std::path::Path) -> std::io::Result<Self> { todo!() }
    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> { todo!() }
}
