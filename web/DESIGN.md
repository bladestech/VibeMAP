# VibeMAP web UI — design system & architecture

A top-down Minecraft map that feels like a native app: spring-physics camera,
crossfading tiles, gliding player markers and glass panels that spring in and out.
Vanilla TypeScript + Vite, WebGL2 renderer, zero runtime dependencies.

---

## 1. Design language

**Concept — "field atlas at night."** The chrome is dark glass cut from the
overworld itself: grass green carries every primary action, water blue carries
information, torch amber carries warning/spawn, redstone red carries danger,
diamond cyan and ender magenta are rare accents. Nothing is default gray.

### Colour tokens (CSS custom properties, `src/style.css`)

| Token | Dark | Light | Role |
|---|---|---|---|
| `--grass` | `#6fd44f` | `#2f9e44` | dominant accent: primary actions, active states, focus |
| `--grass-deep` | `#2f9e44` | `#237a35` | checkbox fills, scrollbar thumb, gradients |
| `--water` | `#4aa8ff` | `#1d6fd6` | links, information, static-mode badge |
| `--amber` | `#ffb224` | `#b45309` | spawn marker, demo badge, highways |
| `--redstone` | `#ff5c5c` | `#dc2626` | health hearts, danger, nether dot |
| `--diamond` | `#3ee6d8` | `#0d9488` | survey stakes, secondary accent |
| `--ender` | `#e879f9` | `#a21caf` | end dimension, rare accent |
| `--success/warning/danger/info` | green/amber/red/blue | darker equivalents | semantic states |
| `--bg0 / --bg1` | `#070b09 / #0c1210` | `#e7efe6 / #f2f6f0` | void behind tiles, page bg |
| `--surface` | `rgba(15,23,19,.82)` | `rgba(255,255,255,.82)` | glass panels (blur 16px, saturate 1.35) |
| `--overlay` | `rgba(20,30,25,.94)` | `rgba(255,255,255,.95)` | popups, tooltips, toasts |
| `--scrim` | `rgba(4,8,6,.55)` | `rgba(30,45,35,.25)` | vignette |
| `--border / --border-strong` | green-tinted 16% / 30% | ink-tinted 14% / 28% | hairlines |
| `--text / --text-dim / --text-faint` | `#e8f2ea / #9db4a4 / #64796c` | `#17251c / #4c6355 / #8ba192` | three-level type hierarchy |

The void behind missing tiles is a **three-stop drifting mesh gradient**
(`--void-a/b/c`, 46 s alternate animation) so even unrendered space feels alive.
Theme follows the system (`system → light → dark` cycle button), persisted in
`localStorage["vibemap.theme"]`, applied pre-paint by an inline script in
`index.html`. Canvas overlays re-read their palette from CSS variables on every
theme change, so map labels/grid stay in the same language as the chrome.

### Type

- UI: `system-ui` stack. Weights 400/500/600/700/800. Sizes 10–20 px.
- Numbers/coordinates: `ui-monospace` stack (Cascadia/SF Mono/Menlo).
- Logo: 800 weight, `Vibe` in text colour + `MAP` in grass, letterspaced tagline.

### Spacing & shape

4 px base grid. Panels 14 px radius, controls 9 px, pills 14 px. Navbar height
52 px, floating 12 px from edges (8 px on mobile). Panel width 302 px.

### Motion

| Constant | Value | Where |
|---|---|---|
| `--spring` | `cubic-bezier(.34,1.56,.64,1)` | buttons, panels, toasts, menus (overshoot) |
| `--ease-out` | `cubic-bezier(.22,1,.36,1)` | progress fills, scale bar |
| panel-in | 420 ms, translateX 26→−3→0 + scale .94→1.012→1 | layer/player panels |
| pop-in | 320 ms, scale .9→1.02→1 | world menu, popups |
| widget-in | 500 ms, scale .86→1.025→1, staggered 70 ms | widget windows |
| toast-in | 420 ms spring from +18 px | toasts |
| zoom spring | k = 130, ζ = 0.82 (slightly bouncy) | camera zoom |
| fly-to spring | k = 70, ζ = 1.0 (critically damped) | home/spawn, world switch |
| pan friction | `exp(−3.4·dt)` on release velocity | momentum |
| follow chase | exponential τ = 0.14 s | player follow |
| player glide | exponential τ = 0.16 s pos, 0.22 s yaw | 500 ms samples |
| tile crossfade | 260 ms; refresh crossfade 420 ms | tile load / SSE invalidation |

Everything collapses to ≤0.01 ms under `prefers-reduced-motion: reduce`
(camera snaps, momentum disabled, CSS animations killed).

### Signature pieces

- **Clock widget** — 74 px SVG dial: sky gradient interpolated through 8
  keyframes across the 24 000-tick day, sun/moon travelling a real arc,
  stars fading in at night, layered ground silhouette. Advances at 20 ticks/s
  between server updates; digital HH:MM + phase chip.
- **Weather widget** — 74×62 scene: breathing sun with rotating rays (clear),
  drifting clouds + 12–16 looping rain streaks (rain), plus a lightning bolt
  and full-scene flash on a 4.2 s cycle (thunder). State changes crossfade the
  sky gradient over 1.2 s.
- **Player markers** — pixel-art avatar (deterministic 8×8 from UUID), grass
  direction wedge rotated by yaw, pulsing ring while followed, labels that
  yield to higher-priority marker labels.

---

## 2. Architecture (`src/`)

```
main.ts        orchestrator: DOM skeleton, state, RAF loop, SSE wiring, hash sync
types.ts       wire model — mirrors crates/vibemap-markers & vibemap-web exactly
api.ts         Backend interface; HttpBackend (SSE → static polling fallback);
               createBackend() = ?mock → api/settings → settings.json → mock
mock.ts        dev demo: 3 worlds, 8 towns + claims/roads/1 200 survey stakes,
               14 wandering players, clock/weather/server/spawn widgets,
               periodic tile invalidations, moving caravan marker
mock.worker.ts procedural terrain tiles (noise → biomes, water, north shading)
noise.ts       shared deterministic terrain field (worker + marker placement)
camera.ts      spring zoom (cursor-anchored), momentum pan, fly-to, follow, bounds
input.ts       pointer drag/pinch, wheel (ctrl = trackpad pinch), dblclick, WASD/arrows
renderer.ts    WebGL2 tiles (canvas-2d fallback): LRU cache, parent-lod stand-in,
               crossfades, mipmap/linear out, nearest magnification past lod 0
overlay.ts     canvas-2d shapes + point icons + grid-hash label collision + hit-test
players.ts     DOM player markers, interpolation, yaw, label collision, follow
widgets.ts     WidgetHost: corner stacks / world anchors, all 8 component types
panels.ts      LayerPanel (tri-state tree, counts, search, localStorage) + PlayerPanel
popup.ts       world-anchored popup (safe RichText) + cursor tooltip
ui.ts          RichText renderer (spans only, http(s) links), toasts, Theme, avatars
icons.ts       24×24 stroke icon set shared by SVG (DOM) and Path2D (canvas)
util.ts        math, PRNG, colour parsing, safe links, storage, formatting
style.css      the whole design system above
```

### Render loop

One `requestAnimationFrame` drives everything; it pauses when the tab is hidden.
Per frame: camera spring integration → overlay redraw **only when dirty**
(camera moved, players moved, hover/visibility changed) → player marker
transforms → tile render **only when dirty** (camera moved, loads pending, or a
fade is still running) → widget clock tick → popup reposition → HUD (throttled
90 ms) → URL hash (throttled 800 ms). Pixel ratio is capped at 2.

### Tiles

`tiles/{world}/{lod}/{tx}_{tz}.{format}` (relative URLs, sub-path safe). Ideal
lod = `max(0, round(−zoom))`; zoom is `log2(px per block)`, so lod 0 = 1 block/px
and negative zoom magnifies. Two parent passes render underneath until children
are fully faded in; a parent is skipped once all four children cover it. 404s
are cached as transparent. SSE `tiles` events bump a per-world version and
crossfade old→new. LRU cap 340 textures, 10 concurrent loads.

### Data & safety

- Settings/markers/widgets: `api/*` with static-file fallbacks, then mock.
- SSE `api/live`; if it never opens, poll `players.json` every second.
  Revision gaps and `resync` events refetch snapshots.
- RichText is rendered as DOM spans — **no HTML is ever parsed from data**;
  links must parse as `http(s)` via `new URL`; colours must parse as hex.
- Layer visibility persists in `localStorage["vibemap.vis"]`; closed widgets in
  `vibemap.closedWidgets`; view state in the URL hash `#world;x;z;zoom`.

### Accessibility

Keyboard: arrows/WASD pan, +/− zoom, Home = spawn, Esc closes. All controls are
real buttons with ARIA labels; tree uses `role=tree/treeitem` + `aria-checked`
(true/false/mixed); world menu is a listbox; focus rings use the grass accent;
player markers are focusable buttons. Contrast: text ≥ 4.5:1 on glass surfaces
in both themes.

### Budget

No runtime dependencies. Build (`npm run build`) emits `web/dist/` for the Rust
binary to embed; JS stays far below the 150 kB gzipped target (≈20 kB).