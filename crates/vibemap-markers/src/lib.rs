//! Layer / marker / widget model (the "module API" data model).
//!
//! These serde types ARE the wire format shared by: the Java plugin API (which emits
//! [`MarkerOp`]s over the daemon protocol), the daemon's [`MarkerStore`], and the web UI
//! (`/api/markers/{world}`, `/api/widgets`, SSE deltas). JSON uses `snake_case` fields and an
//! internally tagged `"type"` for enums. Changing this file changes the public API.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use rustc_hash::FxHashSet;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

mod effects;
pub use effects::{ColorStop, Effect, EffectKind, ParticleLook};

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
    /// Visible only when the map zoom is within range. Zoom is log2(screen pixels per block):
    /// 0 = 1 px per block, positive = zoomed in, negative = zoomed out.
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
    /// Parent layer in the same world (nested layers). Removing a parent removes its subtree.
    #[serde(default)]
    pub parent: Option<Id>,
    /// Layers created through the web editor are editable there; plugin layers are read-only.
    #[serde(default)]
    pub editable: bool,
}

/// Owner stamped on every layer created through the web editor (`apply_editor`).
pub const EDITOR_OWNER: &str = "editor";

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
    /// Create or replace a particle effect (see [`Effect`]).
    UpsertEffect { effect: Effect },
    RemoveEffect { id: Id },
    /// Remove everything owned by a plugin.
    RemoveOwner { owner: String },
}

/// Snapshot served at `/api/markers/{world}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct WorldMarkers {
    pub layers: Vec<Layer>,
    pub markers: Vec<Marker>,
    /// Particle effects in this world.
    #[serde(default)]
    pub effects: Vec<Effect>,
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
    #[serde(default)]
    effects: BTreeMap<Id, Effect>,
    /// Shown/hidden choices made in the editor, by widget id. Widgets without a choice use
    /// [`default_visible`]. Kept for ids that are gone, so a widget keeps its setting when its
    /// plugin or world comes back.
    #[serde(default)]
    widget_shown: BTreeMap<Id, bool>,
}

/// Owner of the plugin's built-in widgets (clock, weather).
pub const BUILTIN_WIDGET_OWNER: &str = "VibeMAP";

/// Whether a widget is on the public map before an admin chooses: built-in widgets start hidden
/// (turned on in the editor), widgets from other plugins start shown.
#[inline]
pub fn default_visible(w: &Widget) -> bool {
    w.owner.as_deref() != Some(BUILTIN_WIDGET_OWNER)
}

/// A widget as the editor lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WidgetInfo {
    pub id: Id,
    pub title: Option<String>,
    pub owner: Option<String>,
    pub visible: bool,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum MarkerError {
    #[error("unknown layer {0}")]
    UnknownLayer(Id),
    #[error("invalid: {0}")]
    Invalid(String),
}

const MAX_ID_CHARS: usize = 128;
const MAX_ICON_CHARS: usize = 256;
const MAX_SHAPE_POINTS: usize = 100_000;
/// Exclusive upper bound for clock ticks (one Minecraft day).
const MAX_TICKS: u32 = 24_000;

type Check = Result<(), MarkerError>;
/// Deltas collected while one `apply` call runs: (world, op), in op order.
type Pending = Vec<(Option<String>, MarkerOp)>;

fn invalid(msg: impl Into<String>) -> MarkerError {
    MarkerError::Invalid(msg.into())
}

fn check_id(id: &str, what: &str) -> Check {
    if id.is_empty() {
        return Err(invalid(format!("{what} id is empty")));
    }
    if id.chars().count() > MAX_ID_CHARS {
        return Err(invalid(format!("{what} id is longer than {MAX_ID_CHARS} chars")));
    }
    Ok(())
}

fn check_finite(v: f64, what: &str) -> Check {
    if v.is_finite() { Ok(()) } else { Err(invalid(format!("{what} is not finite"))) }
}

fn check_pos(p: &Pos) -> Check {
    check_finite(p.x, "x")?;
    check_finite(p.z, "z")
}

/// Optional 0..=1 value (opacity).
fn check_unit(v: Option<f32>, what: &str) -> Check {
    match v {
        Some(v) if !(v.is_finite() && (0.0..=1.0).contains(&v)) => {
            Err(invalid(format!("{what} must be within 0..=1")))
        }
        _ => Ok(()),
    }
}

fn check_color(c: &str) -> Check {
    let b = c.as_bytes();
    let ok = b.first() == Some(&b'#')
        && (b.len() == 7 || b.len() == 9)
        && b[1..].iter().all(|d| d.is_ascii_hexdigit());
    if ok { Ok(()) } else { Err(invalid(format!("colour {c:?} is not #rrggbb or #rrggbbaa"))) }
}

/// The part after `http://` / `https://`, case-insensitively.
fn http_rest(s: &str) -> Option<&str> {
    if s.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://")) {
        Some(&s[8..])
    } else if s.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("http://")) {
        Some(&s[7..])
    } else {
        None
    }
}

fn check_link(link: &str) -> Check {
    if http_rest(link).is_some_and(|rest| !rest.is_empty()) {
        Ok(())
    } else {
        Err(invalid(format!("link {link:?} is not an http(s) URL")))
    }
}

/// Builtin icon name (`[a-z0-9_:-]+`) or an http(s) URL, at most 256 chars.
fn check_icon(icon: &str) -> Check {
    if icon.chars().count() > MAX_ICON_CHARS {
        return Err(invalid(format!("icon is longer than {MAX_ICON_CHARS} chars")));
    }
    if let Some(rest) = http_rest(icon) {
        return if rest.is_empty() { Err(invalid("icon URL has no host")) } else { Ok(()) };
    }
    let builtin = !icon.is_empty()
        && icon.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b':' | b'-'));
    if builtin {
        Ok(())
    } else {
        Err(invalid(format!("icon {icon:?} is neither a builtin name nor an http(s) URL")))
    }
}

fn check_style(style: &Style) -> Check {
    for c in [&style.stroke, &style.fill].into_iter().flatten() {
        check_color(c)?;
    }
    if style.stroke_width.is_some_and(|w| !(w.is_finite() && w >= 0.0)) {
        return Err(invalid("stroke_width must be finite and >= 0"));
    }
    check_unit(style.stroke_opacity, "stroke_opacity")?;
    check_unit(style.fill_opacity, "fill_opacity")?;
    if [style.min_zoom, style.max_zoom].into_iter().flatten().any(|z| !z.is_finite()) {
        return Err(invalid("zoom bounds must be finite"));
    }
    Ok(())
}

fn check_rich_text(text: &RichText) -> Check {
    for span in &text.0 {
        if let Some(c) = &span.color {
            check_color(c)?;
        }
        if let Some(l) = &span.link {
            check_link(l)?;
        }
    }
    Ok(())
}

fn check_ring(points: &[Pos], min: usize, what: &str) -> Check {
    if points.len() < min {
        return Err(invalid(format!("{what} needs at least {min} points")));
    }
    points.iter().try_for_each(check_pos)
}

fn check_shape(shape: &Shape) -> Check {
    let total = match shape {
        Shape::Polygon { points, holes } => points.len() + holes.iter().map(Vec::len).sum::<usize>(),
        Shape::Polyline { points } => points.len(),
        _ => 0,
    };
    if total > MAX_SHAPE_POINTS {
        return Err(invalid(format!("shape has more than {MAX_SHAPE_POINTS} points")));
    }
    match shape {
        Shape::Point { pos, icon } => {
            check_pos(pos)?;
            icon.as_deref().map_or(Ok(()), check_icon)
        }
        Shape::Polygon { points, holes } => {
            check_ring(points, 3, "polygon")?;
            holes.iter().try_for_each(|h| check_ring(h, 3, "polygon hole"))
        }
        Shape::Polyline { points } => check_ring(points, 2, "polyline"),
        Shape::Circle { center, radius } => {
            check_pos(center)?;
            if radius.is_finite() && *radius > 0.0 {
                Ok(())
            } else {
                Err(invalid("circle radius must be finite and > 0"))
            }
        }
        Shape::Rect { min, max } => {
            check_pos(min)?;
            check_pos(max)
        }
    }
}

/// Checks everything about a marker except its layer / category references.
fn check_marker(marker: &Marker) -> Check {
    check_id(&marker.id, "marker")?;
    check_id(&marker.layer, "marker layer")?;
    check_shape(&marker.shape)?;
    if let Some(popup) = &marker.popup {
        check_rich_text(popup)?;
    }
    check_style(&marker.style)
}

fn check_categories(cats: &[Category]) -> Check {
    let mut seen: FxHashSet<&str> = FxHashSet::default();
    for c in cats {
        check_id(&c.id, "category")?;
        if c.id.contains('/') {
            return Err(invalid(format!("category id {:?} contains '/'", c.id)));
        }
        if !seen.insert(c.id.as_str()) {
            return Err(invalid(format!("duplicate category id {:?}", c.id)));
        }
        if let Some(icon) = &c.icon {
            check_icon(icon)?;
        }
        check_categories(&c.children)?;
    }
    Ok(())
}

fn check_layer(layer: &Layer) -> Check {
    check_id(&layer.id, "layer")?;
    check_id(&layer.world, "layer world")?;
    if let Some(owner) = &layer.owner {
        check_id(owner, "owner")?;
    }
    if let Some(parent) = &layer.parent {
        check_id(parent, "parent layer")?;
    }
    check_categories(&layer.categories)
}

fn check_component(c: &Component) -> Check {
    match c {
        Component::Text { text } => check_rich_text(text),
        Component::KeyValue { .. } | Component::Divider => Ok(()),
        Component::Progress { value, color, .. } => {
            if !(value.is_finite() && (0.0..=1.0).contains(value)) {
                return Err(invalid("progress value must be within 0..=1"));
            }
            color.as_deref().map_or(Ok(()), check_color)
        }
        Component::Icon { icon, .. } => check_icon(icon),
        Component::Clock { world, ticks, .. } => {
            check_id(world, "clock world")?;
            if *ticks < MAX_TICKS {
                Ok(())
            } else {
                Err(invalid(format!("clock ticks must be < {MAX_TICKS}")))
            }
        }
        Component::Weather { world, .. } => check_id(world, "weather world"),
        Component::List { items } => items.iter().try_for_each(check_rich_text),
    }
}

fn check_widget(w: &Widget) -> Check {
    check_id(&w.id, "widget")?;
    if let Some(owner) = &w.owner {
        check_id(owner, "owner")?;
    }
    if let Anchor::World { world, pos } = &w.anchor {
        check_id(world, "anchor world")?;
        check_pos(pos)?;
    }
    w.components.iter().try_for_each(check_component)
}

/// True when `path` ("towns/capitals") names a node in the category tree.
fn category_exists(cats: &[Category], path: &str) -> bool {
    let mut level = cats;
    for seg in path.split('/') {
        match level.iter().find(|c| c.id == seg) {
            Some(c) => level = &c.children,
            None => return false,
        }
    }
    true
}

impl MarkerStore {
    pub fn new() -> Self { Self::default() }

    fn apply_one(&mut self, op: MarkerOp, out: &mut Pending) -> Check {
        match op {
            MarkerOp::UpsertLayer { layer } => self.upsert_layer(layer, out),
            MarkerOp::RemoveLayer { id } => {
                self.remove_layer(&id, out);
                Ok(())
            }
            MarkerOp::UpsertMarker { marker } => self.upsert_marker(marker, out),
            MarkerOp::RemoveMarker { layer, id } => self.remove_marker(&layer, &id, out),
            MarkerOp::SetMarkers { layer, markers } => self.set_markers(layer, markers, out),
            MarkerOp::UpsertWidget { widget } => {
                check_widget(&widget)?;
                // Hidden widgets are stored (the editor can show them later) but never sent out.
                if self.widget_visible(&widget) {
                    out.push((None, MarkerOp::UpsertWidget { widget: widget.clone() }));
                }
                self.widgets.insert(widget.id.clone(), widget);
                Ok(())
            }
            MarkerOp::RemoveWidget { id } => {
                if self.widgets.remove(&id).is_some() {
                    out.push((None, MarkerOp::RemoveWidget { id }));
                }
                Ok(())
            }
            MarkerOp::UpsertEffect { effect } => {
                effects::check_effect(&effect)?;
                if let Some(old) = self.effects.get(&effect.id)
                    && old.world != effect.world
                {
                    // Tell the old world's clients it is gone; the new world gets the upsert.
                    out.push((Some(old.world.clone()), MarkerOp::RemoveEffect { id: effect.id.clone() }));
                }
                out.push((Some(effect.world.clone()), MarkerOp::UpsertEffect { effect: effect.clone() }));
                self.effects.insert(effect.id.clone(), effect);
                Ok(())
            }
            MarkerOp::RemoveEffect { id } => {
                if let Some(e) = self.effects.remove(&id) {
                    out.push((Some(e.world), MarkerOp::RemoveEffect { id }));
                }
                Ok(())
            }
            MarkerOp::RemoveOwner { owner } => {
                check_id(&owner, "owner")?;
                self.remove_owner(&owner, out);
                Ok(())
            }
        }
    }

    fn upsert_layer(&mut self, layer: Layer, out: &mut Pending) -> Check {
        check_layer(&layer)?;
        if self.layers.get(&layer.id).is_some_and(|old| old.world != layer.world) {
            return Err(invalid(format!("layer {:?} cannot move to another world", layer.id)));
        }
        self.check_parent(&layer)?;
        // Markers whose category disappears from the tree fall back to the layer root.
        let mut cleared = Vec::new();
        if let Some(markers) = self.markers.get_mut(&layer.id) {
            for m in markers.values_mut() {
                let stale = m.category.as_deref().is_some_and(|p| !category_exists(&layer.categories, p));
                if stale {
                    m.category = None;
                    cleared.push(m.clone());
                }
            }
        }
        out.push((Some(layer.world.clone()), MarkerOp::UpsertLayer { layer: layer.clone() }));
        for marker in cleared {
            out.push((Some(layer.world.clone()), MarkerOp::UpsertMarker { marker }));
        }
        self.layers.insert(layer.id.clone(), layer);
        Ok(())
    }

    /// Parent must exist in the same world and must not make the layer its own ancestor.
    fn check_parent(&self, layer: &Layer) -> Check {
        let Some(parent) = layer.parent.as_deref() else { return Ok(()) };
        if parent == layer.id.as_str() {
            return Err(invalid(format!("layer {:?} cannot be its own parent", layer.id)));
        }
        let Some(p) = self.layers.get(parent) else {
            return Err(invalid(format!("parent layer {parent:?} does not exist")));
        };
        if p.world != layer.world {
            return Err(invalid(format!("parent layer {parent:?} is in another world")));
        }
        // Walk up from the parent. Meeting this layer again would close a cycle. The step bound
        // keeps the walk finite even if the stored links were already cyclic.
        let mut cur = Some(parent);
        let mut steps = 0;
        while let Some(id) = cur {
            if id == layer.id.as_str() {
                return Err(invalid(format!("parent {parent:?} would create a cycle")));
            }
            steps += 1;
            if steps > self.layers.len() {
                break;
            }
            cur = self.layers.get(id).and_then(|l| l.parent.as_deref());
        }
        Ok(())
    }

    /// Ids of `root` and all its descendants, deepest first, so removing in this order always
    /// removes children before their parent.
    fn subtree_ids(&self, root: &str) -> Vec<Id> {
        let mut seen: FxHashSet<String> = FxHashSet::default();
        seen.insert(root.to_owned());
        let mut order = vec![root.to_owned()];
        let mut next = 0;
        while next < order.len() {
            let parent = order[next].clone();
            next += 1;
            for layer in self.layers.values() {
                if layer.parent.as_deref() == Some(parent.as_str()) && seen.insert(layer.id.clone()) {
                    order.push(layer.id.clone());
                }
            }
        }
        order.reverse();
        order
    }

    /// Removes a layer, its markers and all its descendants (each gets its own `RemoveLayer`).
    fn remove_layer(&mut self, id: &str, out: &mut Pending) {
        if !self.layers.contains_key(id) {
            return;
        }
        for gone in self.subtree_ids(id) {
            self.markers.remove(&gone);
            if let Some(layer) = self.layers.remove(&gone) {
                out.push((Some(layer.world), MarkerOp::RemoveLayer { id: layer.id }));
            }
        }
    }

    fn upsert_marker(&mut self, marker: Marker, out: &mut Pending) -> Check {
        check_marker(&marker)?;
        let layer = self
            .layers
            .get(&marker.layer)
            .ok_or_else(|| MarkerError::UnknownLayer(marker.layer.clone()))?;
        if let Some(path) = &marker.category
            && !category_exists(&layer.categories, path)
        {
            return Err(invalid(format!("category {path:?} does not exist in layer {:?}", layer.id)));
        }
        out.push((Some(layer.world.clone()), MarkerOp::UpsertMarker { marker: marker.clone() }));
        self.markers.entry(marker.layer.clone()).or_default().insert(marker.id.clone(), marker);
        Ok(())
    }

    fn remove_marker(&mut self, layer: &str, id: &str, out: &mut Pending) -> Check {
        let Some(l) = self.layers.get(layer) else {
            return Err(MarkerError::UnknownLayer(layer.to_owned()));
        };
        let world = l.world.clone();
        let removed = self.markers.get_mut(layer).is_some_and(|m| m.remove(id).is_some());
        if removed {
            out.push((Some(world), MarkerOp::RemoveMarker { layer: layer.to_owned(), id: id.to_owned() }));
        }
        Ok(())
    }

    fn set_markers(&mut self, layer: Id, markers: Vec<Marker>, out: &mut Pending) -> Check {
        let Some(l) = self.layers.get(&layer) else {
            return Err(MarkerError::UnknownLayer(layer));
        };
        // Validate everything first: one bad marker rejects the whole op.
        let mut seen: FxHashSet<&str> = FxHashSet::default();
        for m in &markers {
            check_marker(m)?;
            if m.layer != layer {
                return Err(invalid(format!("marker {:?} belongs to layer {:?}, not {layer:?}", m.id, m.layer)));
            }
            if let Some(path) = &m.category
                && !category_exists(&l.categories, path)
            {
                return Err(invalid(format!("category {path:?} does not exist in layer {layer:?}")));
            }
            if !seen.insert(m.id.as_str()) {
                return Err(invalid(format!("duplicate marker id {:?}", m.id)));
            }
        }
        let world = l.world.clone();
        let op_markers = markers.clone();
        let map: BTreeMap<Id, Marker> = markers.into_iter().map(|m| (m.id.clone(), m)).collect();
        self.markers.insert(layer.clone(), map);
        out.push((Some(world), MarkerOp::SetMarkers { layer, markers: op_markers }));
        Ok(())
    }

    fn remove_owner(&mut self, owner: &str, out: &mut Pending) {
        let layers: Vec<Id> = self
            .layers
            .values()
            .filter(|l| l.owner.as_deref() == Some(owner))
            .map(|l| l.id.clone())
            .collect();
        for id in &layers {
            self.remove_layer(id, out);
        }
        let widgets: Vec<Id> = self
            .widgets
            .values()
            .filter(|w| w.owner.as_deref() == Some(owner))
            .map(|w| w.id.clone())
            .collect();
        for id in widgets {
            self.widgets.remove(&id);
            out.push((None, MarkerOp::RemoveWidget { id }));
        }
        let effects: Vec<Id> = self
            .effects
            .values()
            .filter(|e| e.owner.as_deref() == Some(owner))
            .map(|e| e.id.clone())
            .collect();
        for id in effects {
            if let Some(e) = self.effects.remove(&id) {
                out.push((Some(e.world), MarkerOp::RemoveEffect { id }));
            }
        }
    }
    pub fn rev(&self) -> u64 { self.rev }
    /// Validate and apply ops (bad ops are rejected individually; good ones still apply).
    /// Returns deltas grouped per world (widgets → world None), plus per-op errors.
    /// Validation: ids non-empty ≤ 128 chars, colours parse, finite coords, polygons ≥ 3
    /// points, ≤ 100k points per shape, links http(s) only.
    pub fn apply(&mut self, ops: Vec<MarkerOp>) -> (Vec<Delta>, Vec<MarkerError>) {
        let mut pending: Pending = Vec::with_capacity(ops.len());
        let mut errors = Vec::new();
        for op in ops {
            if let Err(e) = self.apply_one(op, &mut pending) {
                errors.push(e);
            }
        }
        (self.finish(pending), errors)
    }

    /// Applies ops from the web editor: the same validation as [`apply`](Self::apply) plus the
    /// editor rules. Only layers with `owner == "editor"` (and `editable`) can be changed. Saved
    /// layers are stamped `owner = "editor"` and `editable = true`. Widget ops and `remove_owner`
    /// are rejected. Errors carry the index of the op they belong to.
    pub fn apply_editor(&mut self, ops: Vec<MarkerOp>) -> (Vec<Delta>, Vec<(usize, MarkerError)>) {
        let mut pending: Pending = Vec::with_capacity(ops.len());
        let mut errors = Vec::new();
        for (index, op) in ops.into_iter().enumerate() {
            let result = match self.editor_gate(op) {
                Ok(op) => self.apply_one(op, &mut pending),
                Err(e) => Err(e),
            };
            if let Err(e) = result {
                errors.push((index, e));
            }
        }
        (self.finish(pending), errors)
    }

    /// Bumps the revision and groups the collected changes per world (widgets: world None).
    fn finish(&mut self, pending: Pending) -> Vec<Delta> {
        if pending.is_empty() {
            return Vec::new();
        }
        self.rev += 1;
        let mut groups: BTreeMap<Option<String>, Vec<MarkerOp>> = BTreeMap::new();
        for (world, op) in pending {
            groups.entry(world).or_default().push(op);
        }
        let rev = self.rev;
        groups.into_iter().map(|(world, ops)| Delta { rev, world, ops }).collect()
    }

    fn is_editor_layer(layer: &Layer) -> bool {
        layer.owner.as_deref() == Some(EDITOR_OWNER) && layer.editable
    }

    /// The layer if the editor may change it. Unknown layers keep their usual error.
    fn editor_layer(&self, id: &str) -> Result<&Layer, MarkerError> {
        match self.layers.get(id) {
            None => Err(MarkerError::UnknownLayer(id.to_owned())),
            Some(layer) if Self::is_editor_layer(layer) => Ok(layer),
            Some(_) => Err(invalid(format!("layer {id:?} is read-only in the editor"))),
        }
    }

    /// Enforces the editor rules on one op, rewriting layer upserts to editor ownership.
    fn editor_gate(&self, op: MarkerOp) -> Result<MarkerOp, MarkerError> {
        match op {
            MarkerOp::UpsertLayer { mut layer } => {
                if self.layers.get(&layer.id).is_some_and(|old| !Self::is_editor_layer(old)) {
                    return Err(invalid(format!("layer {:?} is not an editor layer", layer.id)));
                }
                layer.owner = Some(EDITOR_OWNER.to_owned());
                layer.editable = true;
                Ok(MarkerOp::UpsertLayer { layer })
            }
            MarkerOp::RemoveLayer { id } => {
                for gone in self.subtree_ids(&id) {
                    self.editor_layer(&gone).map_err(|e| match e {
                        MarkerError::Invalid(_) if gone != id => invalid(format!(
                            "cannot remove {id:?}: descendant {gone:?} is not an editor layer"
                        )),
                        other => other,
                    })?;
                }
                Ok(MarkerOp::RemoveLayer { id })
            }
            MarkerOp::UpsertMarker { marker } => {
                self.editor_layer(&marker.layer)?;
                Ok(MarkerOp::UpsertMarker { marker })
            }
            MarkerOp::RemoveMarker { layer, id } => {
                self.editor_layer(&layer)?;
                Ok(MarkerOp::RemoveMarker { layer, id })
            }
            MarkerOp::SetMarkers { layer, markers } => {
                self.editor_layer(&layer)?;
                Ok(MarkerOp::SetMarkers { layer, markers })
            }
            MarkerOp::UpsertWidget { .. } | MarkerOp::RemoveWidget { .. } => {
                Err(invalid("widgets cannot be changed in the editor"))
            }
            MarkerOp::UpsertEffect { .. } | MarkerOp::RemoveEffect { .. } => {
                Err(invalid("effects cannot be changed in the editor"))
            }
            MarkerOp::RemoveOwner { .. } => Err(invalid("remove_owner is not allowed in the editor")),
        }
    }

    pub fn world_snapshot(&self, world: &str) -> WorldMarkers {
        // Priority desc, then id, with every layer placed after its ancestors.
        let mut base: Vec<&Layer> = self.layers.values().filter(|l| l.world == world).collect();
        base.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));
        let mut placed: FxHashSet<&str> = FxHashSet::default();
        let mut layers: Vec<Layer> = Vec::with_capacity(base.len());
        for layer in base {
            self.place_layer(layer, &mut placed, &mut layers);
        }
        let mut markers: Vec<Marker> = layers
            .iter()
            .filter_map(|l| self.markers.get(&l.id))
            .flat_map(|m| m.values().cloned())
            .collect();
        markers.sort_by(|a, b| {
            a.layer
                .cmp(&b.layer)
                .then(a.style.z_index.cmp(&b.style.z_index))
                .then_with(|| a.id.cmp(&b.id))
        });
        let effects = self.effects.values().filter(|e| e.world == world).cloned().collect();
        WorldMarkers { layers, markers, effects }
    }

    /// Appends `layer` to `out` after its ancestors. `placed` also stops the recursion on cycles.
    fn place_layer<'a>(&'a self, layer: &'a Layer, placed: &mut FxHashSet<&'a str>, out: &mut Vec<Layer>) {
        if !placed.insert(layer.id.as_str()) {
            return;
        }
        if let Some(parent) = layer.parent.as_deref().and_then(|p| self.layers.get(p))
            && parent.world == layer.world
        {
            self.place_layer(parent, placed, out);
        }
        out.push(layer.clone());
    }

    /// Drops parent links that dangle, cross worlds or close a cycle (only possible in hand-edited
    /// files). Each layer is checked against the links as they stand after earlier repairs.
    fn repair_parents(&mut self) {
        let ids: Vec<Id> = self.layers.keys().cloned().collect();
        for id in ids {
            let Some(layer) = self.layers.get(&id).cloned() else { continue };
            if layer.parent.is_some()
                && self.check_parent(&layer).is_err()
                && let Some(l) = self.layers.get_mut(&id)
            {
                l.parent = None;
            }
        }
    }

    /// Every effect, all worlds.
    pub fn effects(&self) -> impl Iterator<Item = &Effect> {
        self.effects.values()
    }

    /// Every widget, shown or hidden.
    pub fn widgets(&self) -> Vec<Widget> {
        self.widgets.values().cloned().collect()
    }

    /// The widgets on the public map (hidden ones left out).
    pub fn public_widgets(&self) -> Vec<Widget> {
        self.widgets.values().filter(|w| self.widget_visible(w)).cloned().collect()
    }

    #[inline]
    fn widget_visible(&self, w: &Widget) -> bool {
        self.widget_shown.get(&w.id).copied().unwrap_or_else(|| default_visible(w))
    }

    /// Every widget with whether it is shown, for the editor.
    pub fn widget_infos(&self) -> Vec<WidgetInfo> {
        self.widgets
            .values()
            .map(|w| WidgetInfo { id: w.id.clone(), title: w.title.clone(), owner: w.owner.clone(), visible: self.widget_visible(w) })
            .collect()
    }

    /// Shows or hides a widget on the public map (an editor choice that sticks). Returns the
    /// delta that adds or removes it for viewers, `Ok(None)` when nothing changed for them, or an
    /// error for an unknown widget.
    pub fn set_widget_visible(&mut self, id: &str, visible: bool) -> Result<Option<Delta>, MarkerError> {
        let Some(widget) = self.widgets.get(id) else {
            return Err(invalid(format!("unknown widget {id}")));
        };
        let was = self.widget_visible(widget);
        let op = match (was, visible) {
            (false, true) => Some(MarkerOp::UpsertWidget { widget: widget.clone() }),
            (true, false) => Some(MarkerOp::RemoveWidget { id: id.into() }),
            _ => None,
        };
        self.widget_shown.insert(id.into(), visible);
        Ok(op.and_then(|op| self.finish(vec![(None, op)]).into_iter().next()))
    }

    /// Loads a store; a missing file yields an empty store.
    pub fn load(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => {
                let mut store: Self =
                    serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                store.repair_parents();
                Ok(store)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    /// Atomic save: writes `<path>.tmp`, then renames it over `path`.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let mut tmp_name = path.as_os_str().to_owned();
        tmp_name.push(".tmp");
        let tmp = PathBuf::from(tmp_name);
        {
            let mut file = fs::File::create(&tmp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        let result = fs::rename(&tmp, path).or_else(|_| {
            // Windows: rename may fail while the destination exists; remove it and retry.
            if path.exists() {
                fs::remove_file(path)?;
            }
            fs::rename(&tmp, path)
        });
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn p(x: f64, z: f64) -> Pos {
        Pos { x, z }
    }

    fn span(text: &str) -> Span {
        Span { text: text.into(), bold: false, italic: false, color: None, link: None, newline: false }
    }

    fn layer(id: &str, world: &str) -> Layer {
        Layer {
            id: id.into(),
            label: id.into(),
            world: world.into(),
            priority: 0,
            default_visible: true,
            categories: Vec::new(),
            owner: None,
            parent: None,
            editable: false,
        }
    }

    /// A plain layer in `world` whose parent is `parent`.
    fn child_layer(id: &str, world: &str, parent: &str) -> Layer {
        Layer { parent: Some(parent.into()), ..layer(id, world) }
    }

    /// Store with a plugin-owned layer "p" (world "w") holding one marker "pm".
    fn plugin_store() -> MarkerStore {
        let mut s = MarkerStore::new();
        let mut p = layer("p", "w");
        p.owner = Some("plug".into());
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: p });
        let _ = accepted(&mut s, MarkerOp::UpsertMarker { marker: Marker { layer: "p".into(), ..point("pm", "p") } });
        s
    }

    /// Applies editor ops that must all succeed and returns the deltas.
    fn editor_ok(s: &mut MarkerStore, ops: Vec<MarkerOp>) -> Vec<Delta> {
        let (deltas, errors) = s.apply_editor(ops);
        assert!(errors.is_empty(), "unexpected editor errors: {errors:?}");
        deltas
    }

    /// Applies one editor op that must be rejected, checks nothing changed, returns the error.
    fn editor_err(s: &mut MarkerStore, op: MarkerOp) -> MarkerError {
        let rev = s.rev();
        let (deltas, mut errors) = s.apply_editor(vec![op]);
        assert!(deltas.is_empty(), "rejected editor op produced deltas");
        assert_eq!(s.rev(), rev, "rejected editor op bumped rev");
        assert_eq!(errors.len(), 1, "expected one error, got {errors:?}");
        let (index, e) = errors.remove(0);
        assert_eq!(index, 0);
        e
    }

    /// Layer "l"-style fixture with category tree: towns -> capitals.
    fn towns_layer(id: &str, world: &str) -> Layer {
        let mut l = layer(id, world);
        l.categories = vec![Category {
            id: "towns".into(),
            label: "Towns".into(),
            icon: None,
            default_visible: true,
            children: vec![Category {
                id: "capitals".into(),
                label: "Capitals".into(),
                icon: None,
                default_visible: true,
                children: Vec::new(),
            }],
        }];
        l
    }

    fn point(id: &str, layer: &str) -> Marker {
        Marker {
            id: id.into(),
            layer: layer.into(),
            category: None,
            shape: Shape::Point { pos: p(1.0, 2.0), icon: None },
            label: None,
            tooltip: None,
            popup: None,
            style: Style::default(),
        }
    }

    fn widget(id: &str) -> Widget {
        Widget {
            id: id.into(),
            title: None,
            anchor: Anchor::Screen { corner: Corner::TopLeft, offset: [0, 0] },
            components: Vec::new(),
            closable: true,
            owner: None,
        }
    }

    /// An UpsertMarker op for marker "m" in layer "l", customised by `f`.
    fn upsert_with(f: impl FnOnce(&mut Marker)) -> MarkerOp {
        let mut m = point("m", "l");
        f(&mut m);
        MarkerOp::UpsertMarker { marker: m }
    }

    fn shape_op(shape: Shape) -> MarkerOp {
        upsert_with(|m| m.shape = shape)
    }

    fn widget_with(c: Component) -> MarkerOp {
        let mut w = widget("w");
        w.components = vec![c];
        MarkerOp::UpsertWidget { widget: w }
    }

    fn base() -> MarkerStore {
        let mut s = MarkerStore::new();
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: towns_layer("l", "w") });
        s
    }

    fn accepted(store: &mut MarkerStore, op: MarkerOp) -> Vec<Delta> {
        let (deltas, errors) = store.apply(vec![op]);
        assert!(errors.is_empty(), "unexpected errors: {errors:?}");
        assert!(!deltas.is_empty());
        deltas
    }

    /// Applies one op that must be rejected, checks nothing changed, and returns the error.
    fn rejected(store: &mut MarkerStore, op: MarkerOp) -> MarkerError {
        let rev = store.rev();
        let (deltas, mut errors) = store.apply(vec![op]);
        assert!(deltas.is_empty(), "rejected op produced deltas");
        assert_eq!(store.rev(), rev, "rejected op bumped rev");
        assert_eq!(errors.len(), 1, "expected exactly one error, got {errors:?}");
        errors.remove(0)
    }

    fn is_invalid(e: MarkerError) -> bool {
        matches!(e, MarkerError::Invalid(_))
    }

    fn delta<'a>(deltas: &'a [Delta], world: Option<&str>) -> &'a Delta {
        deltas.iter().find(|d| d.world.as_deref() == world).expect("delta for world")
    }

    fn ids(markers: &[Marker]) -> Vec<&str> {
        markers.iter().map(|m| m.id.as_str()).collect()
    }

    fn json_of(s: &MarkerStore) -> serde_json::Value {
        serde_json::to_value(s).unwrap()
    }

    /// A store with one of every shape, a categorised marker with full style and popup, and
    /// widgets using every component and both anchor kinds.
    fn full_store() -> MarkerStore {
        let mut s = MarkerStore::new();
        let mut capital = point("p1", "towns");
        capital.category = Some("towns/capitals".into());
        capital.label = Some("Capital".into());
        capital.tooltip = Some("tip".into());
        capital.shape = Shape::Point { pos: p(10.5, -3.0), icon: Some("minecraft:town".into()) };
        let mut sp = span("Hi");
        sp.bold = true;
        sp.italic = true;
        sp.color = Some("#ff8800".into());
        sp.link = Some("https://example.com".into());
        sp.newline = true;
        capital.popup = Some(RichText(vec![sp, span("again")]));
        capital.style = Style {
            stroke: Some("#00000080".into()),
            stroke_width: Some(1.5),
            stroke_opacity: Some(0.5),
            fill: Some("#112233".into()),
            fill_opacity: Some(0.25),
            z_index: 3,
            min_zoom: Some(-1.0),
            max_zoom: Some(4.0),
        };
        let polygon = Marker {
            shape: Shape::Polygon {
                points: vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0)],
                holes: vec![vec![p(2.0, 2.0), p(3.0, 2.0), p(3.0, 3.0)]],
            },
            ..point("poly", "towns")
        };
        let polyline = Marker {
            shape: Shape::Polyline { points: vec![p(-5.0, -5.0), p(5.0, 5.0)] },
            ..point("line", "towns")
        };
        let circle = Marker {
            shape: Shape::Circle { center: p(-100.0, 50.5), radius: 5.5 },
            ..point("circle", "towns")
        };
        let rect = Marker { shape: Shape::Rect { min: p(-1.0, -1.0), max: p(1.0, 1.0) }, ..point("rect", "towns") };

        let mut owned = widget("clock");
        owned.title = Some("Time".into());
        owned.anchor = Anchor::World { world: "overworld".into(), pos: p(0.0, 64.0) };
        owned.components = vec![
            Component::Text { text: RichText(vec![span("hello")]) },
            Component::KeyValue { key: "k".into(), value: "v".into() },
            Component::Progress { value: 0.5, label: Some("half".into()), color: Some("#00ff00".into()) },
            Component::Icon { icon: "https://example.com/i.png".into(), size: Some(16) },
            Component::Clock { world: "overworld".into(), ticks: 6000, ticking: true },
            Component::Weather { world: "overworld".into(), state: WeatherState::Rain },
            Component::List { items: vec![RichText(vec![span("a")]), RichText::default()] },
            Component::Divider,
        ];
        owned.owner = Some("plug".into());
        let mut screen = widget("screen");
        screen.anchor = Anchor::Screen { corner: Corner::BottomRight, offset: [-8, -8] };

        let ops = vec![
            MarkerOp::UpsertLayer { layer: towns_layer("towns", "overworld") },
            MarkerOp::UpsertMarker { marker: capital },
            MarkerOp::UpsertMarker { marker: polygon },
            MarkerOp::UpsertMarker { marker: polyline },
            MarkerOp::UpsertMarker { marker: circle },
            MarkerOp::UpsertMarker { marker: rect },
            MarkerOp::UpsertWidget { widget: owned },
            MarkerOp::UpsertWidget { widget: screen },
        ];
        let (_, errors) = s.apply(ops);
        assert!(errors.is_empty(), "{errors:?}");
        s
    }

    #[test]
    fn point_marker_exact_json() {
        let mut m = point("m1", "l1");
        m.category = Some("towns/capitals".into());
        m.shape = Shape::Point { pos: p(1.5, -2.0), icon: Some("minecraft:town".into()) };
        m.style.z_index = 2;
        let v = serde_json::to_value(&m).unwrap();
        assert_eq!(
            v,
            json!({
                "id": "m1",
                "layer": "l1",
                "category": "towns/capitals",
                "type": "point",
                "pos": {"x": 1.5, "z": -2.0},
                "icon": "minecraft:town",
                "label": null,
                "tooltip": null,
                "popup": null,
                "style": {
                    "stroke": null, "stroke_width": null, "stroke_opacity": null,
                    "fill": null, "fill_opacity": null, "z_index": 2,
                    "min_zoom": null, "max_zoom": null
                }
            })
        );
        let back: Marker = serde_json::from_value(v).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn minimal_json_uses_defaults() {
        let m: Marker = serde_json::from_value(json!({
            "id": "m", "layer": "l", "type": "point", "pos": {"x": 0, "z": 0}
        }))
        .unwrap();
        assert_eq!(m.category, None);
        assert_eq!(m.style, Style::default());
        assert_eq!(m.shape, Shape::Point { pos: p(0.0, 0.0), icon: None });

        let c: Component = serde_json::from_value(json!({"type": "clock", "world": "w", "ticks": 1})).unwrap();
        assert_eq!(c, Component::Clock { world: "w".into(), ticks: 1, ticking: true });
        let l: Layer = serde_json::from_value(json!({"id": "l", "label": "L", "world": "w"})).unwrap();
        assert!(l.default_visible);
        assert_eq!(l.priority, 0);
    }

    #[test]
    fn exact_json_for_other_variants() {
        let v = serde_json::to_value(MarkerOp::RemoveMarker { layer: "l1".into(), id: "m1".into() }).unwrap();
        assert_eq!(v, json!({"op": "remove_marker", "layer": "l1", "id": "m1"}));

        let clock = Component::Clock { world: "overworld".into(), ticks: 6000, ticking: true };
        assert_eq!(
            serde_json::to_value(&clock).unwrap(),
            json!({"type": "clock", "world": "overworld", "ticks": 6000, "ticking": true})
        );

        let world_anchor = Anchor::World { world: "overworld".into(), pos: p(10.0, -4.5) };
        assert_eq!(
            serde_json::to_value(&world_anchor).unwrap(),
            json!({"type": "world", "world": "overworld", "pos": {"x": 10.0, "z": -4.5}})
        );

        let screen = Anchor::Screen { corner: Corner::BottomRight, offset: [-8, -8] };
        assert_eq!(
            serde_json::to_value(&screen).unwrap(),
            json!({"type": "screen", "corner": "bottom_right", "offset": [-8, -8]})
        );

        let weather = Component::Weather { world: "nether".into(), state: WeatherState::Thunder };
        assert_eq!(
            serde_json::to_value(&weather).unwrap(),
            json!({"type": "weather", "world": "nether", "state": "thunder"})
        );

        let poly = Shape::Polygon { points: vec![p(0.0, 0.0)], holes: Vec::new() };
        assert_eq!(
            serde_json::to_value(&poly).unwrap(),
            json!({"type": "polygon", "points": [{"x": 0.0, "z": 0.0}], "holes": []})
        );
    }

    #[test]
    fn every_variant_round_trips() {
        let s = full_store();
        let v = json_of(&s);
        let back: MarkerStore = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(json_of(&back), v);
        assert_eq!(back.world_snapshot("overworld"), s.world_snapshot("overworld"));
        assert_eq!(back.widgets(), s.widgets());

        // Every shape type tag appears in the fixture.
        let snap = s.world_snapshot("overworld");
        let mut tags: Vec<String> = snap
            .markers
            .iter()
            .map(|m| serde_json::to_value(&m.shape).unwrap()["type"].as_str().unwrap().to_owned())
            .collect();
        tags.sort();
        assert_eq!(tags, ["circle", "point", "polygon", "polyline", "rect"]);

        for c in [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight] {
            let a = Anchor::Screen { corner: c, offset: [1, 2] };
            let back: Anchor = serde_json::from_value(serde_json::to_value(&a).unwrap()).unwrap();
            assert_eq!(back, a);
        }
        for st in [WeatherState::Clear, WeatherState::Rain, WeatherState::Thunder] {
            let c = Component::Weather { world: "w".into(), state: st };
            let back: Component = serde_json::from_value(serde_json::to_value(&c).unwrap()).unwrap();
            assert_eq!(back, c);
        }
        let mut divider_widget = widget("d");
        divider_widget.components = vec![Component::Divider];
        let v = serde_json::to_value(&divider_widget).unwrap();
        assert_eq!(v["components"], json!([{"type": "divider"}]));
        let back: Widget = serde_json::from_value(v).unwrap();
        assert_eq!(back, divider_widget);
    }

    #[test]
    fn rejects_invalid_ids() {
        let mut s = base();
        assert!(is_invalid(rejected(&mut s, MarkerOp::UpsertLayer { layer: layer("", "w") })));
        assert!(is_invalid(rejected(&mut s, MarkerOp::UpsertLayer { layer: layer(&"x".repeat(129), "w") })));
        assert!(is_invalid(rejected(&mut s, MarkerOp::UpsertWidget { widget: widget("") })));
        assert!(is_invalid(rejected(&mut s, MarkerOp::RemoveOwner { owner: String::new() })));
        assert!(is_invalid(rejected(&mut s, upsert_with(|m| m.id = String::new()))));
        assert!(is_invalid(rejected(&mut s, upsert_with(|m| m.id = "y".repeat(129)))));
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: layer(&"y".repeat(128), "w") });
    }

    #[test]
    fn rejects_unknown_layer_and_bad_categories() {
        let mut s = base();
        assert_eq!(
            rejected(&mut s, MarkerOp::UpsertMarker { marker: Marker { layer: "nope".into(), ..point("m", "l") } }),
            MarkerError::UnknownLayer("nope".into())
        );
        assert_eq!(
            rejected(&mut s, MarkerOp::RemoveMarker { layer: "nope".into(), id: "m".into() }),
            MarkerError::UnknownLayer("nope".into())
        );
        assert_eq!(
            rejected(&mut s, MarkerOp::SetMarkers { layer: "nope".into(), markers: Vec::new() }),
            MarkerError::UnknownLayer("nope".into())
        );

        // Category paths must resolve in the layer's tree.
        for bad in ["", "capitals", "towns/none", "towns/capitals/x", "towns//capitals"] {
            assert!(is_invalid(rejected(&mut s, upsert_with(|m| m.category = Some(bad.into())))), "{bad:?}");
        }
        let _ = accepted(&mut s, upsert_with(|m| m.category = Some("towns".into())));
        let _ = accepted(&mut s, upsert_with(|m| m.category = Some("towns/capitals".into())));
    }

    #[test]
    fn rejects_bad_colours_and_opacity() {
        let mut s = base();
        for bad in ["red", "#12345", "#1234567", "#gg0000", "ff0000", "#ff00000", "#ff00ff0"] {
            assert!(is_invalid(rejected(&mut s, upsert_with(|m| m.style.stroke = Some(bad.into())))), "{bad}");
            assert!(is_invalid(rejected(&mut s, upsert_with(|m| m.style.fill = Some(bad.into())))), "{bad}");
        }
        for good in ["#ff0000", "#FF00AA", "#00000080"] {
            let _ = accepted(&mut s, upsert_with(|m| m.style.fill = Some(good.into())));
        }
        for bad in [1.5_f32, -0.1, f32::NAN] {
            assert!(is_invalid(rejected(&mut s, upsert_with(|m| m.style.fill_opacity = Some(bad)))));
            assert!(is_invalid(rejected(&mut s, upsert_with(|m| m.style.stroke_opacity = Some(bad)))));
        }
        assert!(is_invalid(rejected(&mut s, upsert_with(|m| m.style.stroke_width = Some(-1.0)))));
        assert!(is_invalid(rejected(&mut s, upsert_with(|m| m.style.min_zoom = Some(f32::INFINITY)))));
        let _ = accepted(&mut s, upsert_with(|m| m.style.fill_opacity = Some(0.0)));
        let _ = accepted(&mut s, upsert_with(|m| m.style.stroke_opacity = Some(1.0)));
    }

    #[test]
    fn rejects_bad_shapes() {
        let mut s = base();
        let nan = f64::NAN;
        let bad = [
            Shape::Point { pos: p(nan, 0.0), icon: None },
            Shape::Polygon { points: vec![p(0.0, 0.0), p(1.0, 0.0)], holes: Vec::new() },
            Shape::Polygon {
                points: vec![p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0)],
                holes: vec![vec![p(0.0, 0.0), p(1.0, 0.0)]],
            },
            Shape::Polygon { points: vec![p(0.0, 0.0), p(1.0, 0.0), p(f64::INFINITY, 1.0)], holes: Vec::new() },
            Shape::Polygon { points: vec![p(0.0, 0.0); MAX_SHAPE_POINTS + 1], holes: Vec::new() },
            Shape::Polyline { points: vec![p(0.0, 0.0)] },
            Shape::Polyline { points: vec![p(0.0, 0.0); MAX_SHAPE_POINTS + 1] },
            Shape::Circle { center: p(0.0, 0.0), radius: 0.0 },
            Shape::Circle { center: p(0.0, 0.0), radius: -1.0 },
            Shape::Circle { center: p(0.0, 0.0), radius: nan },
            Shape::Circle { center: p(nan, 0.0), radius: 1.0 },
            Shape::Rect { min: p(f64::INFINITY, 0.0), max: p(1.0, 1.0) },
        ];
        for shape in bad {
            assert!(is_invalid(rejected(&mut s, shape_op(shape))));
        }
        // Boundaries that must pass.
        let _ = accepted(&mut s, shape_op(Shape::Polygon { points: vec![p(0.0, 0.0); MAX_SHAPE_POINTS], holes: Vec::new() }));
        let _ = accepted(&mut s, shape_op(Shape::Polyline { points: vec![p(0.0, 0.0), p(1.0, 1.0)] }));
        let _ = accepted(&mut s, shape_op(Shape::Circle { center: p(0.0, 0.0), radius: 0.5 }));
        let _ = accepted(&mut s, shape_op(Shape::Rect { min: p(-1.0, -1.0), max: p(-2.0, -2.0) }));
    }

    #[test]
    fn rejects_bad_links_and_icons() {
        let mut s = base();
        let with_link = |link: &str| {
            upsert_with(|m| {
                let mut sp = span("x");
                sp.link = Some(link.into());
                m.popup = Some(RichText(vec![sp]));
            })
        };
        for bad in ["javascript:alert(1)", "https://", "ftp://example.com", "example.com"] {
            assert!(is_invalid(rejected(&mut s, with_link(bad))), "{bad}");
        }
        let _ = accepted(&mut s, with_link("https://example.com"));
        let _ = accepted(&mut s, with_link("HTTP://example.com/x"));

        let with_span_colour = upsert_with(|m| {
            let mut sp = span("x");
            sp.color = Some("orange".into());
            m.popup = Some(RichText(vec![sp]));
        });
        assert!(is_invalid(rejected(&mut s, with_span_colour)));

        let with_icon = |icon: String| upsert_with(|m| m.shape = Shape::Point { pos: p(0.0, 0.0), icon: Some(icon) });
        for bad in ["", "Town", "a b", "https://", "ftp://example.com", &"x".repeat(257)] {
            assert!(is_invalid(rejected(&mut s, with_icon(bad.into()))), "{bad:?}");
        }
        let _ = accepted(&mut s, with_icon("x".repeat(256)));
        let _ = accepted(&mut s, with_icon("minecraft:town_1-a".into()));
        let _ = accepted(&mut s, with_icon("https://example.com/i.png".into()));
    }

    #[test]
    fn rejects_bad_widgets() {
        let mut s = base();
        assert!(is_invalid(rejected(&mut s, widget_with(Component::Progress { value: 1.5, label: None, color: None }))));
        assert!(is_invalid(rejected(&mut s, widget_with(Component::Progress { value: -0.1, label: None, color: None }))));
        assert!(is_invalid(rejected(&mut s, widget_with(Component::Progress { value: f32::NAN, label: None, color: None }))));
        assert!(is_invalid(rejected(
            &mut s,
            widget_with(Component::Progress { value: 0.5, label: None, color: Some("bad".into()) })
        )));
        let _ = accepted(&mut s, widget_with(Component::Progress { value: 0.0, label: None, color: None }));
        let _ = accepted(&mut s, widget_with(Component::Progress { value: 1.0, label: None, color: None }));

        let clock = |ticks| Component::Clock { world: "w".into(), ticks, ticking: false };
        assert!(is_invalid(rejected(&mut s, widget_with(clock(24_000)))));
        let _ = accepted(&mut s, widget_with(clock(23_999)));

        assert!(is_invalid(rejected(
            &mut s,
            widget_with(Component::Icon { icon: "Bad Icon".into(), size: None })
        )));
        let mut bad_span = span("x");
        bad_span.link = Some("javascript:void(0)".into());
        assert!(is_invalid(rejected(&mut s, widget_with(Component::Text { text: RichText(vec![bad_span]) }))));

        let mut w = widget("w");
        w.anchor = Anchor::World { world: "w".into(), pos: p(f64::NAN, 0.0) };
        assert!(is_invalid(rejected(&mut s, MarkerOp::UpsertWidget { widget: w })));
    }

    #[test]
    fn rejects_bad_layers_and_set_markers() {
        let mut s = base();
        // Layers cannot move between worlds.
        assert!(is_invalid(rejected(&mut s, MarkerOp::UpsertLayer { layer: towns_layer("l", "other") })));
        // Duplicate sibling ids and ids containing '/'.
        let mut dup = layer("d", "w");
        dup.categories = vec![
            Category { id: "a".into(), label: "A".into(), icon: None, default_visible: true, children: Vec::new() },
            Category { id: "a".into(), label: "A2".into(), icon: None, default_visible: true, children: Vec::new() },
        ];
        assert!(is_invalid(rejected(&mut s, MarkerOp::UpsertLayer { layer: dup })));
        let mut slash = layer("s", "w");
        slash.categories = vec![Category { id: "a/b".into(), label: "x".into(), icon: None, default_visible: true, children: Vec::new() }];
        assert!(is_invalid(rejected(&mut s, MarkerOp::UpsertLayer { layer: slash })));

        // SetMarkers: one bad marker rejects the whole op.
        let _ = accepted(&mut s, upsert_with(|m| m.id = "keep".into()));
        let mut good = point("g", "l");
        good.category = Some("towns".into());
        let mut bad = point("b", "l");
        bad.style.stroke = Some("nope".into());
        assert!(is_invalid(rejected(&mut s, MarkerOp::SetMarkers { layer: "l".into(), markers: vec![good, bad] })));
        assert_eq!(ids(&s.world_snapshot("w").markers), ["keep"]);

        // Wrong layer and duplicate ids inside one SetMarkers.
        assert!(is_invalid(rejected(
            &mut s,
            MarkerOp::SetMarkers { layer: "l".into(), markers: vec![Marker { layer: "x".into(), ..point("a", "l") }] }
        )));
        assert!(is_invalid(rejected(
            &mut s,
            MarkerOp::SetMarkers { layer: "l".into(), markers: vec![point("a", "l"), point("a", "l")] }
        )));
    }

    #[test]
    fn bad_ops_do_not_block_good_ops_in_same_call() {
        let mut s = MarkerStore::new();
        let (deltas, errors) = s.apply(vec![
            MarkerOp::UpsertLayer { layer: layer("l", "w") },
            upsert_with(|m| m.style.stroke = Some("bad".into())),
            MarkerOp::UpsertMarker { marker: point("ok", "l") },
        ]);
        assert_eq!(errors.len(), 1);
        assert_eq!(deltas.len(), 1);
        assert_eq!(deltas[0].ops.len(), 2);
        assert_eq!(deltas[0].rev, 1);
        assert_eq!(ids(&s.world_snapshot("w").markers), ["ok"]);
    }

    #[test]
    fn rev_increments_once_per_changing_call() {
        let mut s = MarkerStore::new();
        assert_eq!(s.rev(), 0);
        let (d, e) = s.apply(Vec::new());
        assert!(d.is_empty() && e.is_empty());
        assert_eq!(s.rev(), 0);

        let (d, _) = s.apply(vec![
            MarkerOp::UpsertLayer { layer: towns_layer("l", "w") },
            MarkerOp::UpsertMarker { marker: point("m", "l") },
            MarkerOp::UpsertWidget { widget: widget("w") },
        ]);
        assert_eq!(s.rev(), 1);
        assert!(d.iter().all(|d| d.rev == 1));

        // No-op removals change nothing.
        let (d, e) = s.apply(vec![
            MarkerOp::RemoveMarker { layer: "l".into(), id: "missing".into() },
            MarkerOp::RemoveLayer { id: "missing".into() },
            MarkerOp::RemoveWidget { id: "missing".into() },
            MarkerOp::RemoveOwner { owner: "nobody".into() },
        ]);
        assert!(d.is_empty() && e.is_empty());
        assert_eq!(s.rev(), 1);

        let _ = accepted(&mut s, MarkerOp::RemoveMarker { layer: "l".into(), id: "m".into() });
        assert_eq!(s.rev(), 2);

        // A call where every op fails does not bump rev.
        let (d, e) = s.apply(vec![MarkerOp::UpsertMarker { marker: Marker { layer: "nope".into(), ..point("x", "l") } }]);
        assert!(d.is_empty());
        assert_eq!(e.len(), 1);
        assert_eq!(s.rev(), 2);

        // Mixed good and bad ops in one call is one revision.
        let (d, e) = s.apply(vec![
            upsert_with(|m| m.style.stroke = Some("bad".into())),
            MarkerOp::UpsertMarker { marker: point("y", "l") },
        ]);
        assert_eq!(e.len(), 1);
        assert_eq!(s.rev(), 3);
        assert!(d.iter().all(|d| d.rev == 3));
    }

    #[test]
    fn deltas_are_grouped_per_world() {
        let mut s = MarkerStore::new();
        let (d, e) = s.apply(vec![
            MarkerOp::UpsertLayer { layer: layer("a", "over") },
            MarkerOp::UpsertLayer { layer: layer("n", "nether") },
            MarkerOp::UpsertMarker { marker: point("ma", "a") },
            MarkerOp::UpsertMarker { marker: point("mn", "n") },
            MarkerOp::UpsertWidget { widget: widget("w") },
        ]);
        assert!(e.is_empty());
        assert_eq!(d.len(), 3);
        assert!(d.iter().all(|x| x.rev == 1));

        let widget_delta = delta(&d, None);
        assert_eq!(widget_delta.ops.len(), 1);
        assert!(matches!(widget_delta.ops[0], MarkerOp::UpsertWidget { .. }));

        let nether = delta(&d, Some("nether"));
        assert!(matches!(nether.ops[..], [MarkerOp::UpsertLayer { .. }, MarkerOp::UpsertMarker { .. }]));
        let over = delta(&d, Some("over"));
        assert!(matches!(over.ops[..], [MarkerOp::UpsertLayer { .. }, MarkerOp::UpsertMarker { .. }]));
        if let MarkerOp::UpsertMarker { marker } = &over.ops[1] {
            assert_eq!(marker.id, "ma");
        }
    }

    #[test]
    fn remove_layer_uses_prior_world_and_drops_markers() {
        let mut s = MarkerStore::new();
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: layer("a", "over") });
        let _ = accepted(&mut s, MarkerOp::UpsertMarker { marker: point("m", "a") });
        let d = accepted(&mut s, MarkerOp::RemoveLayer { id: "a".into() });
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].world.as_deref(), Some("over"));
        assert_eq!(d[0].ops, vec![MarkerOp::RemoveLayer { id: "a".into() }]);
        let snap = s.world_snapshot("over");
        assert!(snap.layers.is_empty() && snap.markers.is_empty());
        assert!(json_of(&s)["markers"].as_object().unwrap().is_empty());
    }

    #[test]
    fn remove_owner_removes_layers_and_widgets_it_owns() {
        let mut s = MarkerStore::new();
        let mut owned_over = layer("o1", "over");
        owned_over.owner = Some("plug".into());
        let mut owned_nether = layer("o2", "nether");
        owned_nether.owner = Some("plug".into());
        let mut owned_widget = widget("w_owned");
        owned_widget.owner = Some("plug".into());
        let ops = vec![
            MarkerOp::UpsertLayer { layer: owned_over },
            MarkerOp::UpsertLayer { layer: owned_nether },
            MarkerOp::UpsertLayer { layer: layer("k", "over") },
            MarkerOp::UpsertMarker { marker: point("om", "o1") },
            MarkerOp::UpsertMarker { marker: point("km", "k") },
            MarkerOp::UpsertWidget { widget: owned_widget },
            MarkerOp::UpsertWidget { widget: widget("w_keep") },
        ];
        let (_, e) = s.apply(ops);
        assert!(e.is_empty());

        let (d, e) = s.apply(vec![MarkerOp::RemoveOwner { owner: "plug".into() }]);
        assert!(e.is_empty());
        assert_eq!(d.len(), 3);
        assert!(d.iter().all(|x| x.rev == s.rev()));
        assert_eq!(delta(&d, Some("over")).ops, vec![MarkerOp::RemoveLayer { id: "o1".into() }]);
        assert_eq!(delta(&d, Some("nether")).ops, vec![MarkerOp::RemoveLayer { id: "o2".into() }]);
        assert_eq!(delta(&d, None).ops, vec![MarkerOp::RemoveWidget { id: "w_owned".into() }]);

        let snap = s.world_snapshot("over");
        assert_eq!(snap.layers.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["k"]);
        assert_eq!(ids(&snap.markers), ["km"]);
        assert_eq!(s.widgets().iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["w_keep"]);
    }

    #[test]
    fn upserting_layer_without_category_clears_marker_category() {
        let mut s = base();
        let mut m = point("m", "l");
        m.category = Some("towns/capitals".into());
        let _ = accepted(&mut s, MarkerOp::UpsertMarker { marker: m });

        let d = accepted(&mut s, MarkerOp::UpsertLayer { layer: layer("l", "w") });
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].ops.len(), 2);
        assert!(matches!(d[0].ops[0], MarkerOp::UpsertLayer { .. }));
        match &d[0].ops[1] {
            MarkerOp::UpsertMarker { marker } => assert_eq!(marker.category, None),
            other => panic!("unexpected op {other:?}"),
        }
        assert_eq!(s.world_snapshot("w").markers[0].category, None);
    }

    #[test]
    fn set_markers_replaces_all_markers_of_layer() {
        let mut s = base();
        let _ = accepted(&mut s, MarkerOp::UpsertMarker { marker: point("m1", "l") });
        let _ = accepted(&mut s, MarkerOp::UpsertMarker { marker: point("m2", "l") });
        let _ = accepted(&mut s, MarkerOp::SetMarkers { layer: "l".into(), markers: vec![point("m3", "l")] });
        assert_eq!(ids(&s.world_snapshot("w").markers), ["m3"]);
    }

    #[test]
    fn snapshot_ordering_and_world_filter() {
        let mut s = MarkerStore::new();
        let a = layer("a", "w");
        let mut b = layer("b", "w");
        let mut c = layer("c", "w");
        let mut d = layer("d", "w");
        b.priority = 5;
        c.priority = 5;
        d.priority = -1;
        let mut other = layer("z", "x");
        other.priority = 99;
        let mut ops = vec![
            MarkerOp::UpsertLayer { layer: a },
            MarkerOp::UpsertLayer { layer: b },
            MarkerOp::UpsertLayer { layer: c },
            MarkerOp::UpsertLayer { layer: d },
            MarkerOp::UpsertLayer { layer: other },
            MarkerOp::UpsertMarker { marker: point("z1", "z") },
        ];
        let with_z = |id: &str, layer: &str, z: i32| {
            let mut m = point(id, layer);
            m.style.z_index = z;
            MarkerOp::UpsertMarker { marker: m }
        };
        ops.push(with_z("m_b_2", "b", 2));
        ops.push(with_z("m_b_1", "b", 1));
        ops.push(with_z("m_b_0", "b", 1));
        ops.push(with_z("m_c", "c", 0));
        ops.push(with_z("m_a", "a", 0));
        let (_, e) = s.apply(ops);
        assert!(e.is_empty());

        let snap = s.world_snapshot("w");
        // Priority desc, then id.
        let layer_ids: Vec<&str> = snap.layers.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(layer_ids, ["b", "c", "a", "d"]);
        // Markers sorted by layer id, then z_index, then id.
        assert_eq!(ids(&snap.markers), ["m_a", "m_b_0", "m_b_1", "m_b_2", "m_c"]);

        let other_snap = s.world_snapshot("x");
        assert_eq!(other_snap.layers.len(), 1);
        assert_eq!(ids(&other_snap.markers), ["z1"]);
        let none = s.world_snapshot("missing");
        assert!(none.layers.is_empty() && none.markers.is_empty());
    }

    #[test]
    fn widgets_are_sorted_by_id() {
        let mut s = MarkerStore::new();
        let _ = accepted(&mut s, MarkerOp::UpsertWidget { widget: widget("b") });
        let _ = accepted(&mut s, MarkerOp::UpsertWidget { widget: widget("c") });
        let _ = accepted(&mut s, MarkerOp::UpsertWidget { widget: widget("a") });
        let w: Vec<String> = s.widgets().into_iter().map(|w| w.id).collect();
        assert_eq!(w, ["a", "b", "c"]);
        let _ = accepted(&mut s, MarkerOp::RemoveWidget { id: "b".into() });
        assert_eq!(s.widgets().len(), 2);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vibemap-markers-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("markers.json");
        let store = full_store();
        store.save(&path).unwrap();
        assert!(path.exists());
        assert!(!dir.join("markers.json.tmp").exists());

        let loaded = MarkerStore::load(&path).unwrap();
        assert_eq!(loaded.rev(), store.rev());
        assert_eq!(json_of(&loaded), json_of(&store));

        // Saving again overwrites the destination.
        MarkerStore::new().save(&path).unwrap();
        assert_eq!(MarkerStore::load(&path).unwrap().rev(), 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_missing_is_empty_and_malformed_is_error() {
        let dir = temp_dir("load");
        fs::create_dir_all(&dir).unwrap();
        let missing = MarkerStore::load(&dir.join("nope.json")).unwrap();
        assert_eq!(missing.rev(), 0);
        assert!(missing.widgets().is_empty());

        let bad = dir.join("bad.json");
        fs::write(&bad, "{not json").unwrap();
        let err = MarkerStore::load(&bad).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn layer_json_without_new_fields_loads_with_defaults() {
        let l: Layer = serde_json::from_value(json!({"id": "l", "label": "L", "world": "w"})).unwrap();
        assert_eq!(l.parent, None);
        assert!(!l.editable);
        let v = serde_json::to_value(&l).unwrap();
        assert_eq!(v["parent"], json!(null));
        assert_eq!(v["editable"], json!(false));
    }

    #[test]
    fn parent_must_exist_and_share_the_world() {
        let mut s = MarkerStore::new();
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: layer("p", "w") });
        assert!(is_invalid(rejected(&mut s, MarkerOp::UpsertLayer { layer: child_layer("c", "w", "missing") })));
        assert!(is_invalid(rejected(&mut s, MarkerOp::UpsertLayer { layer: child_layer("c", "other", "p") })));
        assert!(is_invalid(rejected(&mut s, MarkerOp::UpsertLayer { layer: child_layer("c", "w", "c") })));
        assert!(is_invalid(rejected(&mut s, MarkerOp::UpsertLayer { layer: child_layer("c", "w", "") })));
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: child_layer("c", "w", "p") });
        assert_eq!(s.world_snapshot("w").layers.len(), 2);
        assert!(s.world_snapshot("other").layers.is_empty());
    }

    #[test]
    fn reparenting_is_allowed_only_when_acyclic() {
        let mut s = MarkerStore::new();
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: layer("a", "w") });
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: child_layer("b", "w", "a") });
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: child_layer("c", "w", "b") });
        // Putting a under c or under b would close a loop.
        assert!(is_invalid(rejected(&mut s, MarkerOp::UpsertLayer { layer: child_layer("a", "w", "c") })));
        assert!(is_invalid(rejected(&mut s, MarkerOp::UpsertLayer { layer: child_layer("a", "w", "b") })));
        // Move c to the root first; then a under c is acyclic.
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: layer("c", "w") });
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: child_layer("a", "w", "c") });
        let snap = s.world_snapshot("w");
        let parent_of = |id: &str| snap.layers.iter().find(|l| l.id == id).unwrap().parent.clone();
        assert_eq!(parent_of("a").as_deref(), Some("c"));
        assert_eq!(parent_of("b").as_deref(), Some("a"));
        assert_eq!(parent_of("c"), None);
    }

    #[test]
    fn removing_a_layer_removes_descendants_and_their_markers() {
        let mut s = MarkerStore::new();
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: layer("root", "w") });
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: child_layer("mid", "w", "root") });
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: child_layer("leaf", "w", "mid") });
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: layer("other", "w") });
        let _ = accepted(&mut s, MarkerOp::UpsertMarker { marker: Marker { layer: "leaf".into(), ..point("m", "leaf") } });
        let _ = accepted(&mut s, MarkerOp::UpsertMarker { marker: Marker { layer: "other".into(), ..point("keep", "other") } });

        let d = accepted(&mut s, MarkerOp::RemoveLayer { id: "root".into() });
        assert_eq!(d.len(), 1);
        // Children first, the removed layer last.
        assert_eq!(
            d[0].ops,
            vec![
                MarkerOp::RemoveLayer { id: "leaf".into() },
                MarkerOp::RemoveLayer { id: "mid".into() },
                MarkerOp::RemoveLayer { id: "root".into() },
            ]
        );
        let snap = s.world_snapshot("w");
        assert_eq!(snap.layers.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["other"]);
        assert_eq!(ids(&snap.markers), ["keep"]);
        assert!(!json_of(&s)["markers"].as_object().unwrap().contains_key("leaf"));
    }

    #[test]
    fn remove_owner_cascades_into_children_owned_by_others() {
        let mut s = MarkerStore::new();
        let mut owned = layer("po", "w");
        owned.owner = Some("plug".into());
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: owned });
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: child_layer("kid", "w", "po") });
        let d = accepted(&mut s, MarkerOp::RemoveOwner { owner: "plug".into() });
        assert_eq!(
            d[0].ops,
            vec![MarkerOp::RemoveLayer { id: "kid".into() }, MarkerOp::RemoveLayer { id: "po".into() }]
        );
        assert!(s.world_snapshot("w").layers.is_empty());
    }

    #[test]
    fn snapshot_lists_parents_before_children() {
        let mut s = MarkerStore::new();
        let mut root = layer("root", "w");
        root.priority = -5;
        let mut kid = child_layer("kid", "w", "root");
        kid.priority = 10;
        let mut grand = child_layer("grand", "w", "kid");
        grand.priority = 20;
        let mut other = layer("other", "w");
        other.priority = 0;
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: root });
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: kid });
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: grand });
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: other });
        let snap = s.world_snapshot("w");
        let order: Vec<&str> = snap.layers.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(order, ["root", "kid", "grand", "other"]);
    }

    #[test]
    fn load_drops_dangling_and_cyclic_parent_links() {
        let dir = temp_dir("repair");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("markers.json");
        let doc = json!({
            "rev": 3,
            "layers": {
                "a": {"id": "a", "label": "a", "world": "w", "parent": "b"},
                "b": {"id": "b", "label": "b", "world": "w", "parent": "a"},
                "c": {"id": "c", "label": "c", "world": "w", "parent": "nowhere"},
                "d": {"id": "d", "label": "d", "world": "w", "parent": "a"}
            },
            "markers": {},
            "widgets": {}
        });
        fs::write(&path, doc.to_string()).unwrap();
        let s = MarkerStore::load(&path).unwrap();
        let snap = s.world_snapshot("w");
        let parent_of = |id: &str| snap.layers.iter().find(|l| l.id == id).unwrap().parent.clone();
        // a closes the loop, so it loses its link; b keeps its link to a.
        assert_eq!(parent_of("a"), None);
        assert_eq!(parent_of("b").as_deref(), Some("a"));
        assert_eq!(parent_of("c"), None);
        assert_eq!(parent_of("d").as_deref(), Some("a"));
        let pos = |id: &str| snap.layers.iter().position(|l| l.id == id).unwrap();
        assert!(pos("a") < pos("b") && pos("a") < pos("d"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn editor_creates_and_edits_its_own_layers() {
        let mut s = MarkerStore::new();
        let mut l = layer("countries", "w");
        l.owner = Some("someone-else".into());
        let d = editor_ok(&mut s, vec![MarkerOp::UpsertLayer { layer: l }]);
        assert_eq!(d.len(), 1);
        let stored = &s.world_snapshot("w").layers[0];
        assert_eq!(stored.owner.as_deref(), Some(EDITOR_OWNER));
        assert!(stored.editable);

        let _ = editor_ok(
            &mut s,
            vec![
                MarkerOp::UpsertMarker { marker: Marker { layer: "countries".into(), ..point("m1", "countries") } },
                MarkerOp::SetMarkers { layer: "countries".into(), markers: vec![point("m2", "countries")] },
            ],
        );
        assert_eq!(ids(&s.world_snapshot("w").markers), ["m2"]);
        let _ = editor_ok(&mut s, vec![MarkerOp::RemoveMarker { layer: "countries".into(), id: "m2".into() }]);
        assert!(s.world_snapshot("w").markers.is_empty());
    }

    #[test]
    fn editor_cannot_touch_plugin_layers() {
        let mut s = plugin_store();
        let before = json_of(&s);
        let (deltas, errors) = s.apply_editor(vec![
            MarkerOp::UpsertLayer { layer: layer("p", "w") },
            MarkerOp::UpsertMarker { marker: Marker { layer: "p".into(), ..point("x", "p") } },
            MarkerOp::RemoveMarker { layer: "p".into(), id: "pm".into() },
            MarkerOp::SetMarkers { layer: "p".into(), markers: Vec::new() },
            MarkerOp::RemoveLayer { id: "p".into() },
        ]);
        assert!(deltas.is_empty());
        assert_eq!(errors.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
        assert_eq!(json_of(&s), before);
    }

    #[test]
    fn builtin_widgets_start_hidden_and_editor_can_show_them() {
        let mut s = MarkerStore::new();
        let mut clock = widget("vibemap-clock-world");
        clock.owner = Some(BUILTIN_WIDGET_OWNER.into());
        let mut addon = widget("shop");
        addon.owner = Some("ShopPlugin".into());

        // The built-in widget is stored but not sent to viewers; the addon's is.
        let (d, e) = s.apply(vec![MarkerOp::UpsertWidget { widget: clock.clone() }]);
        assert!(e.is_empty() && d.is_empty(), "hidden widget must not produce a delta");
        let _ = accepted(&mut s, MarkerOp::UpsertWidget { widget: addon.clone() });
        let ids = |v: Vec<Widget>| v.into_iter().map(|w| w.id).collect::<Vec<_>>();
        assert_eq!(ids(s.public_widgets()), vec!["shop"]);
        assert_eq!(s.widgets().len(), 2);
        let infos = s.widget_infos();
        assert_eq!(infos.iter().find(|i| i.id == "vibemap-clock-world").map(|i| i.visible), Some(false));

        // Showing it adds it for viewers, and later updates flow again.
        let d = s.set_widget_visible("vibemap-clock-world", true).unwrap().expect("delta");
        assert_eq!(d.ops, vec![MarkerOp::UpsertWidget { widget: clock.clone() }]);
        assert!(!accepted(&mut s, MarkerOp::UpsertWidget { widget: clock.clone() }).is_empty());
        assert_eq!(s.set_widget_visible("vibemap-clock-world", true).unwrap(), None, "no change");

        // Hiding an addon widget removes it and keeps its later updates private.
        let d = s.set_widget_visible("shop", false).unwrap().expect("delta");
        assert_eq!(d.ops, vec![MarkerOp::RemoveWidget { id: "shop".into() }]);
        let (d, _) = s.apply(vec![MarkerOp::UpsertWidget { widget: addon }]);
        assert!(d.is_empty());
        assert_eq!(ids(s.public_widgets()), vec!["vibemap-clock-world"]);

        assert!(s.set_widget_visible("nope", true).is_err());
    }

    #[test]
    fn widget_choices_survive_save_load_and_widget_removal() {
        let dir = std::env::temp_dir().join(format!("vibemap-markers-vis-{}", std::process::id()));
        let path = dir.join("markers.json");
        let mut s = MarkerStore::new();
        let mut clock = widget("c");
        clock.owner = Some(BUILTIN_WIDGET_OWNER.into());
        let _ = s.apply(vec![MarkerOp::UpsertWidget { widget: clock.clone() }]);
        s.set_widget_visible("c", true).unwrap();
        // The widget goes away (world unloaded) and comes back: still shown.
        let _ = s.apply(vec![MarkerOp::RemoveWidget { id: "c".into() }]);
        s.save(&path).unwrap();
        let mut loaded = MarkerStore::load(&path).unwrap();
        let (d, _) = loaded.apply(vec![MarkerOp::UpsertWidget { widget: clock }]);
        assert_eq!(d.len(), 1);
        assert_eq!(loaded.public_widgets().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn editor_rejects_widgets_and_remove_owner() {
        let mut s = plugin_store();
        assert!(matches!(editor_err(&mut s, MarkerOp::UpsertWidget { widget: widget("w") }), MarkerError::Invalid(_)));
        assert!(matches!(editor_err(&mut s, MarkerOp::RemoveWidget { id: "w".into() }), MarkerError::Invalid(_)));
        assert!(matches!(
            editor_err(&mut s, MarkerOp::RemoveOwner { owner: "plug".into() }),
            MarkerError::Invalid(_)
        ));
        assert!(s.widgets().is_empty());
        assert_eq!(s.world_snapshot("w").layers.len(), 1);
    }

    #[test]
    fn editor_unknown_layers_and_owner_without_editable_flag() {
        let mut s = plugin_store();
        assert_eq!(
            editor_err(&mut s, MarkerOp::UpsertMarker { marker: Marker { layer: "nope".into(), ..point("m", "nope") } }),
            MarkerError::UnknownLayer("nope".into())
        );
        // owner "editor" alone does not make a layer editable.
        let mut half = layer("half", "w");
        half.owner = Some(EDITOR_OWNER.into());
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: half });
        assert!(is_invalid(editor_err(&mut s, MarkerOp::UpsertMarker { marker: Marker { layer: "half".into(), ..point("m", "half") } })));
        assert!(is_invalid(editor_err(&mut s, MarkerOp::UpsertLayer { layer: layer("half", "w") })));
    }

    #[test]
    fn editor_layers_may_sit_under_plugin_layers_but_not_the_reverse_removal() {
        let mut s = plugin_store();
        let _ = editor_ok(&mut s, vec![MarkerOp::UpsertLayer { layer: child_layer("e", "w", "p") }]);
        // A plugin layer under an editor layer.
        let _ = accepted(&mut s, MarkerOp::UpsertLayer { layer: child_layer("pk", "w", "e") });

        // Removing the editor layer would also remove a plugin layer: refused.
        assert!(is_invalid(editor_err(&mut s, MarkerOp::RemoveLayer { id: "e".into() })));
        // Removing the plugin root would take editor and plugin children with it: refused.
        assert!(is_invalid(editor_err(&mut s, MarkerOp::RemoveLayer { id: "p".into() })));

        let _ = accepted(&mut s, MarkerOp::RemoveLayer { id: "pk".into() });
        let d = editor_ok(&mut s, vec![MarkerOp::RemoveLayer { id: "e".into() }]);
        assert_eq!(d[0].ops, vec![MarkerOp::RemoveLayer { id: "e".into() }]);
        assert_eq!(s.world_snapshot("w").layers.len(), 1);
    }

    #[test]
    fn editor_cascades_and_refuses_cycles() {
        let mut s = MarkerStore::new();
        let _ = editor_ok(
            &mut s,
            vec![
                MarkerOp::UpsertLayer { layer: layer("a", "w") },
                MarkerOp::UpsertLayer { layer: child_layer("b", "w", "a") },
                MarkerOp::UpsertLayer { layer: child_layer("c", "w", "b") },
            ],
        );
        assert!(is_invalid(editor_err(&mut s, MarkerOp::UpsertLayer { layer: child_layer("a", "w", "c") })));
        let d = editor_ok(&mut s, vec![MarkerOp::RemoveLayer { id: "a".into() }]);
        assert_eq!(
            d[0].ops,
            vec![
                MarkerOp::RemoveLayer { id: "c".into() },
                MarkerOp::RemoveLayer { id: "b".into() },
                MarkerOp::RemoveLayer { id: "a".into() },
            ]
        );
        assert!(s.world_snapshot("w").layers.is_empty());
    }

    #[test]
    fn apply_editor_reports_op_indexes_and_applies_the_rest() {
        let mut s = plugin_store();
        let rev = s.rev();
        let (deltas, errors) = s.apply_editor(vec![
            MarkerOp::UpsertLayer { layer: layer("ed", "w") },
            MarkerOp::UpsertMarker { marker: Marker { layer: "p".into(), ..point("bad", "p") } },
            MarkerOp::UpsertMarker { marker: Marker { layer: "ed".into(), ..point("good", "ed") } },
            MarkerOp::UpsertWidget { widget: widget("w") },
        ]);
        assert_eq!(errors.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(deltas.len(), 1);
        assert_eq!(deltas[0].world.as_deref(), Some("w"));
        assert_eq!(deltas[0].ops.len(), 2);
        assert_eq!(s.rev(), rev + 1, "one revision per call");
        assert_eq!(ids(&s.world_snapshot("w").markers).iter().filter(|id| **id == "good").count(), 1);
    }
}
