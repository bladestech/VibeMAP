//! Moving-particle effects: vector fields (wind, currents), emitters (smoke, sparks) and
//! paths (traffic along a route). Plugins describe *what* moves; the web UI simulates and
//! draws the particles, so an effect costs nothing on the server once sent.
//!
//! Directions are in map space: +x is east, +z is south (Minecraft's axes). Speeds are in
//! blocks per second of real time.

use crate::{check_color, check_finite, check_id, check_pos, check_unit, invalid, yes, Check, Color, Id, Pos};
use serde::{Deserialize, Serialize};

/// A particle effect on one world's map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub id: Id,
    pub world: String,
    /// Name shown in the map's effects list.
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default = "yes")]
    pub default_visible: bool,
    /// Plugin that owns the effect (removed when it disables).
    #[serde(default)]
    pub owner: Option<String>,
    /// Drawn only while the zoom (same scale as marker styles) is within range.
    #[serde(default)]
    pub min_zoom: Option<f32>,
    #[serde(default)]
    pub max_zoom: Option<f32>,
    #[serde(flatten)]
    pub kind: EffectKind,
    #[serde(default)]
    pub look: ParticleLook,
}

/// What moves, and how.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EffectKind {
    /// A grid of velocities over the rectangle `min..max`. Cell `(col, row)` is at index
    /// `row * cols + col`; rows run north to south (+z), columns west to east (+x). Values are
    /// sampled bilinearly between cell centres. Particles are seeded over the visible part of
    /// the rectangle and respawn when they leave it or age out.
    Field {
        min: Pos,
        max: Pos,
        cols: u32,
        rows: u32,
        /// East-west velocity per cell (+x = east), blocks/s.
        u: Vec<f32>,
        /// North-south velocity per cell (+z = south), blocks/s.
        v: Vec<f32>,
    },
    /// Particles spawn around `pos` and fly off in a direction.
    Emitter {
        pos: Pos,
        /// Particles per second.
        rate: f32,
        /// Particle lifetime in seconds.
        #[serde(default = "default_lifetime")]
        lifetime: f32,
        /// Launch direction in degrees: 0 = east (+x), 90 = south (+z).
        #[serde(default)]
        direction: f32,
        /// Spread around `direction` in degrees (360 = every direction).
        #[serde(default = "full_circle")]
        spread: f32,
        /// Launch speed, blocks/s; each particle gets `speed ± speed_jitter`.
        #[serde(default = "default_speed")]
        speed: f32,
        #[serde(default)]
        speed_jitter: f32,
        /// Constant acceleration `[x, z]` in blocks/s² (a breeze bending smoke).
        #[serde(default)]
        drift: [f32; 2],
        /// Spawn within this many blocks of `pos`.
        #[serde(default)]
        radius: f32,
    },
    /// Particles travel along a polyline, evenly spaced.
    Path {
        points: Vec<Pos>,
        /// Blocks/s along the path.
        #[serde(default = "default_speed")]
        speed: f32,
        /// Blocks between consecutive particles.
        #[serde(default = "default_spacing")]
        spacing: f32,
        /// Travel from the last point to the first.
        #[serde(default)]
        reverse: bool,
        /// Particles in both directions (two lanes).
        #[serde(default)]
        both_ways: bool,
        /// Join the last point back to the first.
        #[serde(default)]
        closed: bool,
    },
}

/// How particles look. Everything is optional; the UI picks sensible defaults per kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ParticleLook {
    /// Single colour. Ignored when `ramp` is set.
    pub color: Option<Color>,
    /// Colour by value: fields use speed (blocks/s), emitters use age (0 = born, 1 = dies),
    /// paths use position along the path (0..1). Stops must be in ascending `at` order.
    pub ramp: Vec<ColorStop>,
    /// Particle width in screen pixels.
    pub size: Option<f32>,
    pub opacity: Option<f32>,
    /// Trail length in samples (0 = dots, up to 32 = long streaks).
    pub trail: Option<u8>,
    /// Multiplier on the number of particles (fields: per screen area). 0..=4.
    pub density: Option<f32>,
    /// Multiplier on how fast particles appear to move. 0..=20.
    pub speed_scale: Option<f32>,
    /// Soft additive glow (for sparks, magic, portals).
    pub glow: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorStop {
    pub at: f32,
    pub color: Color,
}

fn default_lifetime() -> f32 { 2.0 }
fn full_circle() -> f32 { 360.0 }
fn default_speed() -> f32 { 4.0 }
fn default_spacing() -> f32 { 24.0 }

/// Largest field grid (cells). 256×256 is far more than wind needs; 64×64 is typical.
pub const MAX_FIELD_CELLS: u64 = 65_536;
pub const MAX_PATH_POINTS: usize = 10_000;
pub const MAX_RAMP_STOPS: usize = 16;
pub const MAX_EMITTER_RATE: f32 = 2_000.0;
pub const MAX_LIFETIME: f32 = 120.0;
pub const MAX_SPEED: f32 = 10_000.0;
pub const MAX_TRAIL: u8 = 32;

fn check_range(v: f32, lo: f32, hi: f32, what: &str) -> Check {
    if v.is_finite() && (lo..=hi).contains(&v) {
        Ok(())
    } else {
        Err(invalid(format!("{what} must be within {lo}..={hi}")))
    }
}

fn check_look(look: &ParticleLook) -> Check {
    if let Some(c) = &look.color {
        check_color(c)?;
    }
    if look.ramp.len() > MAX_RAMP_STOPS {
        return Err(invalid(format!("ramp has more than {MAX_RAMP_STOPS} stops")));
    }
    let mut prev = f32::NEG_INFINITY;
    for stop in &look.ramp {
        check_color(&stop.color)?;
        if !stop.at.is_finite() || stop.at < prev {
            return Err(invalid("ramp stops must be finite and ascending"));
        }
        prev = stop.at;
    }
    if let Some(s) = look.size {
        check_range(s, 0.25, 32.0, "size")?;
    }
    check_unit(look.opacity, "opacity")?;
    if look.trail.is_some_and(|t| t > MAX_TRAIL) {
        return Err(invalid(format!("trail must be at most {MAX_TRAIL}")));
    }
    if let Some(d) = look.density {
        check_range(d, 0.0, 4.0, "density")?;
    }
    if let Some(s) = look.speed_scale {
        check_range(s, 0.0, 20.0, "speed_scale")?;
    }
    Ok(())
}

fn check_kind(kind: &EffectKind) -> Check {
    match kind {
        EffectKind::Field { min, max, cols, rows, u, v } => {
            check_pos(min)?;
            check_pos(max)?;
            if !(max.x > min.x && max.z > min.z) {
                return Err(invalid("field max must be east and south of min"));
            }
            if *cols < 2 || *rows < 2 {
                return Err(invalid("field needs at least 2×2 cells"));
            }
            let cells = u64::from(*cols) * u64::from(*rows);
            if cells > MAX_FIELD_CELLS {
                return Err(invalid(format!("field has more than {MAX_FIELD_CELLS} cells")));
            }
            if u.len() as u64 != cells || v.len() as u64 != cells {
                return Err(invalid(format!("field u and v need cols×rows = {cells} values each")));
            }
            if u.iter().chain(v).any(|s| !(s.is_finite() && s.abs() <= MAX_SPEED)) {
                return Err(invalid(format!("field velocities must be finite and within ±{MAX_SPEED}")));
            }
            Ok(())
        }
        EffectKind::Emitter { pos, rate, lifetime, direction, spread, speed, speed_jitter, drift, radius } => {
            check_pos(pos)?;
            check_range(*rate, 0.0, MAX_EMITTER_RATE, "rate")?;
            check_range(*lifetime, 0.05, MAX_LIFETIME, "lifetime")?;
            check_finite(f64::from(*direction), "direction")?;
            check_range(*spread, 0.0, 360.0, "spread")?;
            check_range(*speed, 0.0, MAX_SPEED, "speed")?;
            check_range(*speed_jitter, 0.0, MAX_SPEED, "speed_jitter")?;
            for d in drift {
                check_range(*d, -MAX_SPEED, MAX_SPEED, "drift")?;
            }
            check_range(*radius, 0.0, 100_000.0, "radius")
        }
        EffectKind::Path { points, speed, spacing, .. } => {
            if points.len() < 2 {
                return Err(invalid("path needs at least 2 points"));
            }
            if points.len() > MAX_PATH_POINTS {
                return Err(invalid(format!("path has more than {MAX_PATH_POINTS} points")));
            }
            points.iter().try_for_each(check_pos)?;
            check_range(*speed, -MAX_SPEED, MAX_SPEED, "speed")?;
            check_range(*spacing, 0.5, 100_000.0, "spacing")
        }
    }
}

/// Everything about an effect that can be checked on its own.
pub(crate) fn check_effect(e: &Effect) -> Check {
    check_id(&e.id, "effect")?;
    check_id(&e.world, "effect world")?;
    if let Some(owner) = &e.owner {
        check_id(owner, "owner")?;
    }
    if let Some(label) = &e.label
        && label.chars().count() > 256
    {
        return Err(invalid("effect label is longer than 256 chars"));
    }
    if [e.min_zoom, e.max_zoom].into_iter().flatten().any(|z| !z.is_finite()) {
        return Err(invalid("zoom bounds must be finite"));
    }
    check_kind(&e.kind)?;
    check_look(&e.look)
}

#[cfg(test)]
mod tests {
    use crate::{MarkerOp, MarkerStore};
    use serde_json::json;

    fn op(v: serde_json::Value) -> MarkerOp {
        serde_json::from_value(v).expect("op parses")
    }

    fn wind(id: &str, world: &str) -> serde_json::Value {
        json!({ "op": "upsert_effect", "effect": {
            "id": id, "world": world, "label": "Wind", "owner": "weatherplug",
            "type": "field", "min": { "x": -100.0, "z": -100.0 }, "max": { "x": 100.0, "z": 100.0 },
            "cols": 2, "rows": 2, "u": [1.0, 2.0, 3.0, 4.0], "v": [0.0, -1.0, 0.5, 0.0],
            "look": { "ramp": [{ "at": 0.0, "color": "#ffffff" }, { "at": 5.0, "color": "#34d562" }], "trail": 12 }
        }})
    }

    fn err_of(v: serde_json::Value) -> String {
        let mut s = MarkerStore::new();
        let (_, errs) = s.apply(vec![op(v)]);
        assert_eq!(errs.len(), 1, "expected one error");
        errs[0].to_string()
    }

    #[test]
    fn field_round_trips_and_lands_in_its_world() {
        let mut s = MarkerStore::new();
        let (deltas, errs) = s.apply(vec![op(wind("wind", "world"))]);
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(deltas.len(), 1);
        assert_eq!(deltas[0].world.as_deref(), Some("world"));
        let snap = s.world_snapshot("world");
        assert_eq!(snap.effects.len(), 1);
        assert_eq!(snap.effects[0].look.trail, Some(12));
        assert!(s.world_snapshot("world_nether").effects.is_empty());
        // Wire format survives a JSON round trip.
        let text = serde_json::to_string(&snap).unwrap();
        let back: crate::WorldMarkers = serde_json::from_str(&text).unwrap();
        assert_eq!(back, snap);
    }

    #[test]
    fn emitter_and_path_defaults() {
        let mut s = MarkerStore::new();
        let (_, errs) = s.apply(vec![
            op(json!({ "op": "upsert_effect", "effect": { "id": "smoke", "world": "w", "type": "emitter",
                "pos": { "x": 5.0, "z": -7.0 }, "rate": 20.0 } })),
            op(json!({ "op": "upsert_effect", "effect": { "id": "road", "world": "w", "type": "path",
                "points": [{ "x": 0.0, "z": 0.0 }, { "x": 100.0, "z": 0.0 }] } })),
        ]);
        assert!(errs.is_empty(), "{errs:?}");
        let snap = s.world_snapshot("w");
        assert_eq!(snap.effects.len(), 2);
        let emitter = snap.effects.iter().find(|e| e.id == "smoke").unwrap();
        match &emitter.kind {
            crate::EffectKind::Emitter { lifetime, spread, speed, .. } => {
                assert_eq!((*lifetime, *spread, *speed), (2.0, 360.0, 4.0));
            }
            other => panic!("not an emitter: {other:?}"),
        }
        assert!(emitter.default_visible);
    }

    #[test]
    fn moving_an_effect_to_another_world_removes_it_from_the_old_one() {
        let mut s = MarkerStore::new();
        s.apply(vec![op(wind("wind", "a"))]);
        let (deltas, errs) = s.apply(vec![op(wind("wind", "b"))]);
        assert!(errs.is_empty());
        let worlds: Vec<_> = deltas.iter().map(|d| d.world.clone().unwrap()).collect();
        assert_eq!(worlds, ["a", "b"]);
        assert!(matches!(deltas[0].ops[0], MarkerOp::RemoveEffect { .. }));
        assert!(s.world_snapshot("a").effects.is_empty());
        assert_eq!(s.world_snapshot("b").effects.len(), 1);
    }

    #[test]
    fn remove_effect_and_remove_owner() {
        let mut s = MarkerStore::new();
        s.apply(vec![op(wind("w1", "world")), op(wind("w2", "world"))]);
        let (deltas, _) = s.apply(vec![op(json!({ "op": "remove_effect", "id": "w1" }))]);
        assert_eq!(deltas.len(), 1);
        // Removing an unknown effect is a no-op without a delta.
        let (deltas, errs) = s.apply(vec![op(json!({ "op": "remove_effect", "id": "nope" }))]);
        assert!(deltas.is_empty() && errs.is_empty());
        let (deltas, _) = s.apply(vec![op(json!({ "op": "remove_owner", "owner": "weatherplug" }))]);
        assert!(matches!(deltas[0].ops[0], MarkerOp::RemoveEffect { ref id } if id == "w2"));
        assert!(s.world_snapshot("world").effects.is_empty());
    }

    #[test]
    fn editor_cannot_touch_effects() {
        let mut s = MarkerStore::new();
        let (_, errs) = s.apply_editor(vec![op(wind("wind", "world"))]);
        assert_eq!(errs.len(), 1);
        assert!(s.world_snapshot("world").effects.is_empty());
    }

    #[test]
    fn rejects_malformed_fields() {
        let mut bad = wind("x", "w");
        bad["effect"]["u"] = json!([1.0, 2.0, 3.0]);
        assert!(err_of(bad).contains("cols×rows"));
        let mut bad = wind("x", "w");
        bad["effect"]["cols"] = json!(1);
        assert!(err_of(bad).contains("2×2"));
        let mut bad = wind("x", "w");
        bad["effect"]["cols"] = json!(70_000);
        bad["effect"]["rows"] = json!(70_000);
        assert!(err_of(bad).contains("cells"));
        let mut bad = wind("x", "w");
        bad["effect"]["max"] = json!({ "x": -200.0, "z": 100.0 });
        assert!(err_of(bad).contains("east and south"));
        let mut bad = wind("x", "w");
        bad["effect"]["u"] = json!([1.0, 2.0, 3.0, 1e9]);
        assert!(err_of(bad).contains("velocities"));
    }

    #[test]
    fn rejects_bad_looks_and_kinds() {
        let mut bad = wind("x", "w");
        bad["effect"]["look"]["ramp"] = json!([{ "at": 5.0, "color": "#fff" }]);
        assert!(err_of(bad).contains("colour"));
        let mut bad = wind("x", "w");
        bad["effect"]["look"]["ramp"] = json!([{ "at": 5.0, "color": "#ffffff" }, { "at": 1.0, "color": "#000000" }]);
        assert!(err_of(bad).contains("ascending"));
        let mut bad = wind("x", "w");
        bad["effect"]["look"]["trail"] = json!(33);
        assert!(err_of(bad).contains("trail"));
        let mut bad = wind("x", "w");
        bad["effect"]["look"]["density"] = json!(9.0);
        assert!(err_of(bad).contains("density"));
        assert!(err_of(json!({ "op": "upsert_effect", "effect": { "id": "e", "world": "w", "type": "emitter",
            "pos": { "x": 0.0, "z": 0.0 }, "rate": 99999.0 } })).contains("rate"));
        assert!(err_of(json!({ "op": "upsert_effect", "effect": { "id": "e", "world": "w", "type": "emitter",
            "pos": { "x": 0.0, "z": 0.0 }, "rate": 1.0, "spread": 400.0 } })).contains("spread"));
        assert!(err_of(json!({ "op": "upsert_effect", "effect": { "id": "e", "world": "w", "type": "path",
            "points": [{ "x": 0.0, "z": 0.0 }] } })).contains("2 points"));
        assert!(err_of(json!({ "op": "upsert_effect", "effect": { "id": "e", "world": "w", "type": "path",
            "points": [{ "x": 0.0, "z": 0.0 }, { "x": 1.0, "z": 0.0 }], "spacing": 0.0 } })).contains("spacing"));
        assert!(err_of(json!({ "op": "upsert_effect", "effect": { "id": "", "world": "w", "type": "path",
            "points": [{ "x": 0.0, "z": 0.0 }, { "x": 1.0, "z": 0.0 }] } })).contains("empty"));
    }

    #[test]
    fn old_stores_without_effects_still_load() {
        let s: MarkerStore = serde_json::from_value(json!({ "rev": 3, "layers": {}, "markers": {}, "widgets": {} })).unwrap();
        assert_eq!(s.effects().count(), 0);
    }

    /// The JSON the Java builders emit (plugin EffectJsonTest) must parse and validate here.
    #[test]
    fn java_wire_format_parses() {
        let java = include_str!("../../../plugin/api/src/test/java/dev/vibemap/api/EffectJsonTest.java");
        let mut found = 0;
        for name in ["FIELD", "EMITTER", "PATH"] {
            let start = java.find(&format!("static final String {name} = \"\"\"")).expect("constant") ;
            let body = &java[start..];
            let open = body.find("\"\"\"").unwrap() + 3;
            let close = open + body[open..].find("\"\"\"").unwrap();
            let text = &body[open..close];
            let parsed: MarkerOp = serde_json::from_str(text).unwrap_or_else(|e| panic!("{name}: {e}"));
            let mut s = MarkerStore::new();
            let (_, errs) = s.apply(vec![parsed]);
            assert!(errs.is_empty(), "{name}: {errs:?}");
            found += 1;
        }
        assert_eq!(found, 3);
    }
}
