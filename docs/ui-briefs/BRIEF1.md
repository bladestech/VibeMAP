# VibeMAP web UI brief (for Qwen4-Max)

You are designing **and** building the web UI for VibeMAP, a top-down Minecraft web map (like
squaremap / Pl3xMap / BlueMap's flat view) whose backend is an absurdly efficient Rust daemon.
Read `../ARCHITECTURE.md` (§4.6 and §4.7 especially), `../crates/vibemap-markers/src/lib.rs`
(marker/widget JSON model) and `../crates/vibemap-web/src/lib.rs` (settings, players, SSE events).
These define the API you consume. Do not modify anything outside `web/`.

## The feeling we want
Polished, **absurdly smooth and springy**, with delightful but tasteful animations. Think of the
nicest map apps and the iOS/Arc browser level of motion design, applied to a Minecraft map:
- Pan with real inertia/momentum; zoom with spring physics (critically-damped or slightly bouncy),
  fractional zoom, zoom anchored at cursor/pinch centre. Trackpad pinch, wheel, double-click,
  keyboard (+/−/arrows/WASD) and touch gestures all feel native.
- Tiles never pop in: crossfade on load, show the parent lod (scaled) as a placeholder until the
  child arrives, and crossfade refreshed tiles when a `tiles` SSE event invalidates them.
- Player markers glide (interpolate between 500 ms updates, rotate by yaw smoothly), with
  name labels that avoid collisions. Clicking a player follows them with a smooth camera.
- Panels, popups, the layer tree and widgets spring in and out (scale + opacity + slight
  overshoot), respect `prefers-reduced-motion`.
- 60–120 fps target on a mid-range laptop and a phone. No jank when 1000+ markers are on screen.

## Technical requirements
- Vite + TypeScript, no heavy framework (vanilla TS or a tiny one such as Preact/Solid if it
  really helps). Bundle should stay small (target < 150 kB gzipped JS excluding fonts).
- **Map renderer: WebGL2** (canvas 2D fallback optional). Tiles: lod 0 = 1 block per pixel,
  512×512 px per tile. lod k covers 2^k × 512 blocks per side. URL:
  `tiles/{world}/{lod}/{tx}_{tz}.{format}` (relative URL so static hosting under a sub-path works).
  Zooming in past lod 0 is client-side magnification with nearest-neighbour (pixel-crisp) sampling;
  zoomed-out uses mipmapped/linear sampling. Missing tiles (404) render as transparent background.
- Coordinates: x grows east, z grows south (screen down). Show cursor block coords in a HUD.
- Settings from `api/settings` (fallback `settings.json`), markers from `api/markers/{world}`
  (fallback `markers/{world}.json`), widgets from `api/widgets` (fallback `widgets.json`),
  live updates from SSE `api/live` (events: `players`, `tiles`, `markers`, `widgets`, `resync`).
  If SSE fails, poll `players.json` every second (static hosting mode).
- Markers: point (icon + label), polygon with holes, polyline, circle, rect, with `Style`
  (stroke/fill/opacity/z_index/min_zoom/max_zoom). Render shapes in WebGL or a canvas overlay —
  your call, but it must stay smooth.
- **Layer panel** with the nested **category tree** (tri-state checkboxes, counts, search filter),
  remembering visibility in localStorage.
- **Popups/tooltips** from `RichText` spans. Never interpret HTML. Only allow http(s) links.
- **Widgets** are floating windows declared by plugins (see `Widget`, `Component`, `Anchor`):
  screen-corner anchored (stacking per corner) or world-anchored (moving with the map).
  Components: Text, KeyValue, Progress, Icon, Clock (animated Minecraft day clock: advance ticks at
  20 ticks/s between updates, show day/night), Weather (animated clear/rain/thunder), List,
  Divider. Widgets are collapsible/closable when `closable`. Design these to look great: the
  clock and weather widgets are showcase pieces.
- World switcher, player list (click to follow), coordinates HUD, "copy link to this view"
  (URL hash `#world;x;z;zoom`), light/dark theme following the system preference.
- Accessible: keyboard navigable, focus rings, ARIA labels, good contrast.

## Mock mode (important: the backend isn't finished)
Build a dev-only mock (`npm run dev` with `?mock` or by default when the API is unreachable) that:
- Generates plausible fake terrain tiles procedurally in a worker (noise → biome-ish colours,
  water, shading) for every lod, served through the same tile-loading path.
- Simulates 5–20 players walking around, a few marker layers with nested categories
  (towns/capitals, claims as polygons, roads as polylines, circles), a clock widget, a weather
  widget that cycles states, and periodic `tiles` invalidations.

## Deliverables
- `web/` Vite project: `package.json` (scripts: `dev`, `build`, `typecheck`), `src/`, `index.html`.
- `npm run build` outputs to `web/dist/` (the Rust binary embeds this folder).
- `web/DESIGN.md`: your design system (colours, type, spacing, motion curves/spring constants,
  component specs) and a short architecture overview of the UI code.
- Run `npm run typecheck` and `npm run build` and make sure both pass before you finish.
- Do not commit to git. Summarise what you built and anything you couldn't finish at the end.
