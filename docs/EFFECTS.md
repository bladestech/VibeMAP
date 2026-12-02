# Particle effects

Plugins can put moving particles on the map. VibeMAP ships no effects of its own, only
three generic building blocks. What they mean is up to the plugin: the demo map uses wind,
chimney smoke and caravans to show them off, but they work just as well for pollution, an
economy, mob migration or trade traffic.

| Kind | What moves | Good for |
| --- | --- | --- |
| **Field** | Particles stream through a grid of velocities over an area | Wind, currents, pollution spread, market flow between regions, mob migration |
| **Emitter** | Particles spray from a point and fade | Smoke from factories, spawner activity, portals, events, a market's "heat" |
| **Path** | Particles travel along a line | Trade routes, rail and road traffic, shipments, player flows between towns |

The server only sends the description. Viewers' browsers run the particles, so an effect
costs nothing per tick once sent. Send it again whenever the data changes (for example
every few seconds for live wind or prices). Repeated updates of one effect within a tick are
merged, and a field update with the same grid keeps its particles moving smoothly.

## Java API

Setup (JitPack dependency, `paper-plugin.yml`) is in the [API guide](API.md#setup).

```java
VibeMapAPI api = VibeMapAPI.get().forPlugin(this);

// A field from your own data: pollution drifting away from factories.
api.field("smog", "world")
    .label("Pollution")
    .bounds(-3000, -3000, 3000, 3000)
    .sample(32, 32, (x, z, out) -> {
        Vector v = pollutionGradient(x, z);   // your model
        out[0] = (float) v.getX();            // blocks/s towards east
        out[1] = (float) v.getZ();            // blocks/s towards south
    })
    .colorStop(0, "#9aa39e40").colorStop(4, "#c9a25a").colorStop(8, "#7a3b1d")
    .speedScale(4).trail(12)
    .update();

// An emitter: a factory chimney.
api.emitter("factory-12", "world")
    .label("Ironworks")
    .at(812, -140).radius(4)
    .rate(10).lifetime(5)
    .direction(270).spread(60).speed(1.5f, 0.5f)
    .drift(1.2f, 0)                          // bent by the breeze
    .colorStop(0, "#5b5f5ce0").colorStop(1, "#5b5f5c00")
    .size(4)
    .update();

// A path: goods moving between two shops, busier = denser.
api.path("trade-north", "world")
    .label("North trade route")
    .points(List.of(new Pos(0, 0), new Pos(400, -900), new Pos(1200, -1400)))
    .speed(16).spacing(60 / tradeVolume)
    .bothWays(true)
    .color("#ffb224").size(4).trail(6).glow(true)
    .update();

api.removeEffect("trade-north");
```

Effect ids are unique across all kinds. Everything a plugin creates is removed when it
disables, as with layers and widgets.

### Shared settings

| Method | Meaning |
| --- | --- |
| `label(text)` | Name in the map's Effects panel |
| `defaultVisible(bool)` | Whether it starts on for viewers (they can switch each effect) |
| `zoomRange(min, max)` | Only drawn within this zoom. Zoom is log2(pixels per block): 0 = 1 px per block, 2 = zoomed in 4×, -2 = zoomed out 4× |
| `color(hex)` | One colour, `#rrggbb` or `#rrggbbaa` |
| `colorStop(at, hex)` | Colour ramp: fields by speed (blocks/s), emitters by age (0 to 1), paths by position along the path (0 to 1). Up to 16 stops, ascending |
| `size(px)` | Particle width in screen pixels |
| `opacity(0..1)` | Overall opacity |
| `trail(0..32)` | Trail length (0 draws dots) |
| `density(0..4)` | Multiplier on particle count |
| `speedScale(0..20)` | How fast particles appear to move. Field speeds stay constant on screen at every zoom |
| `glow(bool)` | Soft additive glow |

Directions use map axes: +x is east, +z is south, and angles count 0 = east, 90 = south.

## Wire format

Effects travel as `upsert_effect` / `remove_effect` ops in the normal `markers` protocol
message and SSE deltas, and are part of `/api/markers/{world}` (`effects`) and static exports.
See `crates/vibemap-markers/src/effects.rs` for the exact JSON and its limits:
- Fields: at most 65,536 cells, and `u`/`v` need `cols × rows` values each, row-major from the north-west corner.
- Emitters: at most 2,000 particles per second, and a lifetime of at most 120 s.
- Paths: at most 10,000 points.

## Viewer controls

The Effects tab in the sidebar appears when a world has effects and lists them with a
switch each. Settings → Particles chooses Off, Low or Full; viewers who prefer reduced
motion start with Off. The browser keeps a fixed particle budget scaled to screen size, so a
busy map stays smooth.
