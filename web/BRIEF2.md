# VibeMAP UI, round 2 (for Qwen4-Max)

Your first round was excellent. Same quality bar (polished, absurdly smooth and springy, accessible,
small bundle) and the same rules: work only inside `web/`, keep `npm run typecheck` and
`npm run build` passing, keep mock mode working, update `web/DESIGN.md`, don't commit.

Real backend for manual testing: a VibeMAP server may be running at `http://127.0.0.1:8100`
with a real Minecraft world. `VIBEMAP_API=http://127.0.0.1:8100 npm run dev` proxies `/api` and
`/tiles` to it (see vite.config.ts). The editor endpoints won't exist there until the backend agent
finishes, so build them against mock mode (implement the editor API in the mock backend too).

## 1. Admin map editor (the headline feature)
Read `../docs/EDITOR.md` for the data model, auth flow and API. It's the contract.
- Entering edit mode: the `#editor=<token>` hash login (see contract). Show a clear "Editing as
  <player>" state with a way to leave. In mock mode, provide an "Enter editor (demo)" affordance.
- **Nested layers**: the layer panel becomes a true tree of layers (`parent`) and their categories.
  Visibility cascades (a child is visible only if all ancestors are on). In edit mode: create layer,
  create child layer, rename, reorder (priority), set colour/style defaults, delete (with confirm and
  a summary of what cascades).
- **Drawing tools** (editor layers only): polygon (click to add vertices, double-click/Enter to
  finish, Esc to cancel, Backspace removes last vertex), polygon holes, polyline, circle (drag
  radius), rectangle, point marker. **Snapping** to existing vertices and edges of any visible
  shape (so a county can share its country's border exactly), with a snap indicator; hold Alt to
  disable snapping. Coordinates snap to whole blocks by default.
- **Editing**: select a shape, drag vertices, insert a vertex by dragging an edge midpoint, delete a
  vertex, move the whole shape, edit properties in a side sheet: label, tooltip, popup rich text
  (simple editor producing the `RichText` spans: bold, italic, colour, link, newline), style
  (stroke/fill colour + opacity + width), category, min/max zoom, icon for points (a built-in icon
  set; make a nice one).
- **Undo/redo** (Ctrl+Z / Ctrl+Shift+Z) for the session; optimistic UI with rollback if the server
  reports an error for an op; batch ops per gesture.
- Show areas in blocks² and perimeters while drawing.
- Live: other viewers see edits via SSE. If two admins edit, last write wins. Just make sure the UI
  reconciles incoming deltas without flicker.

## 2. Search
A command-palette style search (Ctrl+K and a search button): players, markers (label/tooltip), layers,
categories, and coordinates (`x z`, `x, z`, `x y z`, `/tp`-style). Fuzzy matching, keyboard
navigation, springy fly-to animation to the result, highlight pulse on the target.

## 3. Measure
Ruler tool: click points to measure distance (blocks, with segments), show area for closed shapes,
Esc to clear. Also nether/overworld coordinate conversion in the coords HUD (÷8 / ×8).

## 4. Minimap
Corner overview minimap (collapsible) showing the whole rendered world (use the highest lod tiles)
with the current viewport rectangle; click/drag on it to navigate with the same spring physics.

## 5. Waypoints
Personal waypoints stored in localStorage (name, colour, icon, world, x, z), a waypoint list, and
shareable links: the URL hash can carry pins, e.g. `#world;x;z;zoom;pin=x,z,Name`; opening such a link shows the
pin. Right-click on the map opens a context menu: "Add waypoint here", "Copy coordinates",
"Measure from here", and in edit mode "Add marker here".

## 6. Polish pass
The real world uses tile coordinates spanning negative and positive values; double-check zoomed-out
views look perfect on the real backend (tile seams, crossfades, lod placeholders), and that a
world with ~200 lod-0 tiles feels instant.

When done, summarise what you built and anything unfinished.
