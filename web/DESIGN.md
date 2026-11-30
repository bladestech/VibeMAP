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
| pulse rings | 1 100 ms, two staggered expanding rings + dot | fly-to / search highlight |
| modal / search-in | 320 ms spring scale .92→1.02→1 | dialogs, command palette |
| context menu | 160 ms spring from −6 px | right-click menu |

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
main.ts        orchestrator: DOM skeleton, state, RAF loop, SSE wiring, hash sync,
               gesture dispatch (editor ▸ measure), composite overlay extra-pass,
               context menu, navbar (search/measure/waypoints), HUD dimension conversion
types.ts       wire model — mirrors crates/vibemap-markers & vibemap-web exactly;
               editor contract types (EditorLogin/Me/OpsResult), Waypoint, HashPin
api.ts         Backend interface; HttpBackend (SSE → static polling fallback);
               EditorApi (login/me/logout/ops, Bearer session); createBackend()
mock.ts        dev demo: 3 worlds, 8 towns + claims/roads/1 200 survey stakes,
               14 wandering players, clock/weather/server/spawn widgets,
               periodic tile invalidations, moving caravan marker; nested editor
               layers (Regions ▸ Counties) + a full in-memory editor API
mock.worker.ts procedural terrain tiles (noise → biomes, water, north shading)
noise.ts       shared deterministic terrain field (worker + marker placement)
camera.ts      spring zoom (cursor-anchored), momentum pan, fly-to, follow, bounds
input.ts       pointer drag/pinch, wheel (ctrl = trackpad pinch), dblclick, WASD/arrows,
               space/middle-drag pan, right-click context menu, GestureInterceptor slot
renderer.ts    WebGL2 tiles (canvas-2d fallback): LRU cache, parent-lod stand-in,
               crossfades, mipmap/linear out, nearest magnification past lod 0
overlay.ts     canvas-2d shapes + point icons + grid-hash label collision + hit-test;
               extraDraw hook for editor handles/drafts, measure, waypoint pins, pulse
players.ts     DOM player markers, interpolation, yaw, label collision, follow
widgets.ts     WidgetHost: corner stacks / world anchors, all 8 component types
panels.ts      LayerPanel (nested layer forest + category tree, tri-state, cascading
               ancestor visibility, editor badge, counts, search) + PlayerPanel
popup.ts       world-anchored popup (safe RichText) + cursor tooltip
ui.ts          RichText renderer (spans only, http(s) links), toasts, Theme, avatars
icons.ts       24×24 stroke icon set shared by SVG (DOM) and Path2D (canvas)
util.ts        math, PRNG, colour parsing, safe links, storage, formatting, fuzzy
               match, coordinate parsing
geometry.ts    areas/perimeters/centroids, vertex+edge snapping, shape interrogation
editor.ts      EditorController: session auth, drawing tools, vertex/edge editing,
               snapping, per-session undo/redo, optimistic ops + snapshot rollback
editui.ts      editor chrome: toolbar, login, layer manager, property sheet,
               span-based RichText editor, style/category/zoom controls, dialogs
search.ts      Ctrl+K command palette: players, places, layers, categories,
               coordinates, worlds — fuzzy ranked, keyboard nav, springy fly-to
measure.ts     ruler: click points, segment lengths, double-click closes an area
minimap.ts     collapsible corner overview (highest-lod tiles) + live viewport rect,
               click/drag to navigate
waypoints.ts   personal waypoints (localStorage): list, editor, share links, map pins
pulse.ts       expanding amber highlight rings marking a fly-to target
style.css      the whole design system above
```

### Render loop

One `requestAnimationFrame` drives everything; it pauses when the tab is hidden.
Per frame: camera spring integration → overlay redraw **only when dirty**
(camera moved, players moved, hover/visibility changed, or a pulse is animating)
→ player marker transforms → tile render **only when dirty** (camera moved, loads
pending, or a fade is still running) → widget clock tick → popup reposition →
minimap viewport rect → HUD (throttled 90 ms) → URL hash (throttled 800 ms). Pixel
ratio is capped at 2.

The overlay's `extraDraw` composite pass paints, in order: editor handles/drafts,
the measure ruler, waypoint pins (personal + shared hash pin) and pulse rings —
all in CSS-pixel space after the marker labels, so they share one canvas and one
dirty flag. While dragging, the editor swaps a fresh preview clone into
`overlay.items` (via `previewFor`) so the cached per-marker bbox/centroid never
goes stale; the original marker is untouched until the gesture commits.

### Tiles

`tiles/{world}/{lod}/{tx}_{tz}.{format}` (relative URLs, sub-path safe). Ideal
lod = `max(0, round(−zoom))`; zoom is `log2(px per block)`, so lod 0 = 1 block/px
and negative zoom magnifies. Two parent passes render underneath until children
are fully faded in; a parent is skipped once all four children cover it. 404s
are cached as transparent. SSE `tiles` events bump a per-world version and
crossfade old→new. LRU cap 340 textures, 10 concurrent loads.

### Round 2 — editor & navigation

**Admin map editor** (`editor.ts` + `editui.ts`, contract in `docs/EDITOR.md`).
Sign in with a one-time token via `#editor=<token>` (stripped from the URL after
login) or the floating "Enter editor" affordance (labelled "Enter editor (demo)"
in mock mode, where any token works). The session is validated against
`api/editor/me`, kept in `sessionStorage["vibemap.editor"]` and sent as a Bearer
token; "Editing as <player>" + Leave live in the toolbar.

- **Layers** nest through `Layer.parent`; the layer panel builds a forest and a
  marker is visible only when its layer *and every ancestor* are on. Editor-owned
  layers carry an edit badge; plugin layers are read-only but may be parents. The
  layer manager renames, reorders (priority), reparents (cycle-checked) and deletes
  with a cascade summary; delete is undoable.
- **Drawing tools** (editor layers only): polygon, polygon hole, polyline, circle
  (drag radius), rectangle, point marker. Ring tools click vertices, finish on
  double-click/Enter, cancel on Esc, Backspace removes the last vertex; consecutive
  duplicates and the closing vertex are deduped. Areas (blocks²) and perimeters
  show live while drawing and on the selected shape.
- **Editing**: select, drag vertices, insert a vertex by dragging an edge midpoint,
  delete a hovered vertex, move whole shapes. The property sheet edits label,
  tooltip, a span-based RichText popup (bold/italic/colour/http(s) link/newline),
  stroke/fill colour + opacity + width, category, min/max zoom and point icon.
- **Snapping** to vertices/edges/circle rims of visible shapes with a crosshair
  indicator; coords snap to whole blocks; Alt bypasses snapping.
- **Undo/redo** (Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y) is per-session, batched per gesture.
  Ops apply optimistically and roll back from a snapshot if the server rejects them;
  SSE echoes are idempotent so live reconciliation never flickers (last-write-wins).
- The editor consumes single-pointer gestures through `input.ts`'s
  `GestureInterceptor` slot (dispatched editor-first, then measure); wheel zoom,
  WASD/arrows and space/middle-drag pan still work, and a two-finger pinch cancels
  the intercept. Tool shortcuts: V/P/H/L/C/R/M.

**Search** (`search.ts`) — Ctrl+K (or the navbar button) opens a command palette
over players, markers (label/tooltip), layers, categories, worlds and coordinates
(`x z`, `x, z`, `x y z`, `/tp …`). Subsequence fuzzy ranking, full keyboard nav,
springy fly-to with a highlight pulse; players start a follow, places open a popup.

**Measure** (`measure.ts`) — a ruler toggled from the navbar or "Measure from here"
in the context menu: click points for segment lengths, double-click closes a loop
for area + perimeter, Esc clears. The HUD also shows live Nether↔Overworld
conversion (÷8 / ×8) for the cursor position.

**Minimap** (`minimap.ts`) — a collapsible corner overview composited from the
highest-lod tiles covering the world bounds, with a live viewport rectangle;
click/drag navigates with the camera's spring physics.

**Waypoints** (`waypoints.ts`) — personal pins in `localStorage["vibemap.waypoints"]`
(name, colour, icon, world, x, z): list, edit, delete, go-to and share. Share links
carry a pin in the hash (`#world;x;z;zoom;pin=x,z,Name`); opening one drops an amber
pin. The right-click context menu offers "Add waypoint here", "Copy coordinates",
"Measure from here" and, in edit mode, "Add marker here".

**Pulse** (`pulse.ts`) — two staggered expanding amber rings + centre dot
(1 100 ms) mark every fly-to target, drawn in the overlay extra-pass.

### Data & safety

- Settings/markers/widgets: `api/*` with static-file fallbacks, then mock.
- SSE `api/live`; if it never opens, poll `players.json` every second.
  Revision gaps and `resync` events refetch snapshots.
- RichText is rendered as DOM spans — **no HTML is ever parsed from data**;
  links must parse as `http(s)` via `new URL`; colours must parse as hex.
- Layer visibility persists in `localStorage["vibemap.vis"]`; closed widgets in
  `vibemap.closedWidgets`; personal waypoints in `vibemap.waypoints`; the editor
  session in `sessionStorage["vibemap.editor"]`; view state in the URL hash
  `#world;x;z;zoom` (optionally `;pin=x,z,Name`).
- Editor ops post to `api/editor/ops` with a Bearer session; only editor-owned
  layers/markers are mutable, parent cycles are rejected and layer removal cascades.
  The mock implements the same contract in memory so the whole flow works offline.

### Accessibility

Keyboard: arrows/WASD pan, +/− zoom, Home = spawn, Esc closes (context menu →
search → editor dialog → measure → popup → panel), Ctrl+K search, space/middle-drag
pan. In the editor: V/P/H/L/C/R/M tools, Enter finishes a ring, Backspace/Delete
removes a vertex or shape, Ctrl+Z/Ctrl+Shift+Z undo/redo, Alt bypasses snapping.
All controls are real buttons with ARIA labels; tree uses `role=tree/treeitem` +
`aria-checked` (true/false/mixed); world menu and search results are listboxes;
the toolbar is `role=toolbar` with `aria-pressed` tool states; dialogs are
`role=dialog aria-modal`; focus rings use the grass accent; player markers are
focusable buttons. Contrast: text ≥ 4.5:1 on glass surfaces in both themes.

### Budget

No runtime dependencies. Build (`npm run build`) emits `web/dist/` for the Rust
binary to embed; JS stays far below the 150 kB gzipped target (≈20 kB).