# Changelog

## [0.4.0] - 2026-12-03

A new flat-carbon **Lite** theme with zero transparency effects, a reduced-HUD **embed mode** for
putting live maps on server websites and wikis, and UI polish across desktop and mobile. **Most
people only need `VibeMAP-0.4.0.jar`**: replace the old jar in `plugins/` and restart.

### Added
- **Lite theme:** switch between `Default` (glass) and `Lite` (flat matte carbon with emerald
  accents) in the Settings menu. Lite removes all `backdrop-filter` blur, translucent surfaces,
  glow shadows and map vignette, and automatically adapts to your server's `ui.accent` branding
  colour using solid opaque tints. Persisted per browser (`vibemap.style`) and applied before
  first paint.
- **Reduced-HUD embed mode (`?embed`):** built for `<iframe>` integration on server websites and
  wikis. Runs in Lite mode by default without overwriting the viewer's full-map preference,
  condenses controls into a single slim `40 px` top bar (world switcher, floating Layers popover
  and `2D | 3D` toggle) plus a compact bottom-right zoom bar and 3D north compass, skips the
  splash screen, hides corner HUD widgets while keeping world-anchored widgets, and supports
  `?style=default`, `?scroll=ctrl` / `?scroll=off` (so host pages stay scrollable on wheel),
  `?widgets=1` and standard `#world;x;z;zoom;3d=...` links.
- **Click-to-copy coordinates:** clicking the `X / Z` readout in the bottom-left HUD copies the
  current map coordinates.
- **Live embedded hero map on the project website:** `site/index.html` now runs the interactive
  `demo/?embed&scroll=ctrl` map directly inside the hero card when `/demo/` is served (with a
  static canvas fallback offline).

### Changed
- Improved dark-theme contrast for muted labels, coordinates, widget headers and HUD metadata,
  toned down scrollbar thumbs, added a backing pill to the minimap north (`N`) indicator, refined
  HUD scalebar alignment and search list padding, and nested the left rail player-count badge
  cleanly inside its button.

### Fixed
- **World switcher stacking:** raised the navbar above the sidebar rail and docked panels so the
  world dropdown is never hidden behind an open Players or Layers panel.
- Opening the world menu now closes the Settings popover and vice versa.

## [0.3.2] - 2026-12-03

Faster full renders, lower peak daemon memory, and a project website. **Most people only need
`VibeMAP-0.3.2.jar`**: replace the old jar in `plugins/` and restart. Output tiles are
byte-identical to 0.3.1.

### Performance
- **Full-render parallelism:** regions are now scheduled in quad-grouped largest-first order from a
  dynamic work queue, parent pyramid tiles build eagerly in a streaming DAG as soon as their
  children finish (with colour and height tiles built in parallel), and the final tail regions fan
  out across idle threads in 8 chunk-row strips.
- **Much lower daemon memory & better cache locality:** full-region biome blending now streams two
  chunk rows at a time at 4×4 biome-cell resolution (~1.2 MiB per worker instead of ~31 MiB),
  keeping all render threads in L3 cache.
- **Hot-path engine speedups:** cached south-border heights between adjacent regions so south
  neighbours skip re-reading 32 chunks from disk; height-only north-border walks; lazy NBT section
  indexing that skips parsing palettes of untouched underground/sky sections; inlined NBT compound
  skipping; fast-path packed block decoding (4–8 bits); single-open buffered region reads with
  reduced inflate zero-fill; and fewer filesystem syscalls on tile writes.

### Added
- A project website in `site/` (overview, benchmarks, an honest feature comparison) and a
  benchmark harness in `bench/` that times full renders against squaremap, Pl3xMap and BlueMap,
  recording every renderer's version. Results: [bench/README.md](bench/README.md).

### Fixed
- The plugin logged and reported version 0.1.0 whatever its real version was; it now reads its
  version from its own plugin metadata.

## [0.3.1] - 2026-12-02

Sharper icons and relief shading on by default. **Most people only need `VibeMAP-0.3.1.jar`**:
replace the old jar in `plugins/` and restart.

### Changed
- **Relief shading is on by default** in 2D. Viewers who turn it off keep it off (remembered per
  browser). Servers without height tiles grey the Relief button out, like 3D.

### Fixed
- Icons looked jagged on standard-density screens: they now render at even sizes with strokes of
  at least 1.5 px, and the tint only shows on large icons.

## [0.3.0] - 2026-12-02

The editor moves to its own page with a login, admins choose the widgets visitors see, and every
icon is new. **Most people only need `VibeMAP-0.3.0.jar`**: replace the old jar in `plugins/` and
restart. Two things to know when upgrading:
- The editor is now at `<map address>/editor`. Run `/vibemap editor` for a login code; old editor
  links stop working.
- The built-in clock and weather widgets now start hidden. To keep them, log in to the editor and
  switch them on in the Widgets panel (the toolbar button next to the layers button).

### Changed
- **The editor moved to its own page with a login.** The public map no longer shows an Edit
  button. Editors go to `<map>/editor`, which asks for a login code. `/vibemap editor` gives a
  clickable link and the same code to type (`XXXX-XXXX-XXXX`). Old `#editor=` links no longer work.
- Login codes expire after 5 minutes instead of 10, set with `web.editor-login-minutes`, and work
  once. Failed logins are rate-limited.
- **Widgets are chosen in the editor.** The built-in clock and weather widgets now start hidden;
  admins turn them on in the editor's new Widgets panel, which can also hide widgets from other
  plugins. Choices are saved. `widgets.clock` and `widgets.weather` in `config.yml` now only say
  whether those widgets are offered.
- **New icons.** Every icon was redrawn as one consistent set: lighter strokes, softer shapes, a
  faint two-tone fill, and clearer map symbols (castle, tower, sword, pickaxe, portal, fish and
  more). Icon names are unchanged, so plugins keep working.

### Added
- `/vibemap editor [name]` works from the server console: it prints a code and the page to enter
  it on, and edits are credited to `name` (`Console` by default).

## [0.2.2] - 2026-12-02

Your server's branding on the map, progress for full renders, a pause switch, and a working
Nether map. **Most people only need `VibeMAP-0.2.2.jar`**: replace the old jar in `plugins/`
and restart. The separate `vibemap-0.2.2-*` binaries are optional, for rendering without a server.

### Added
- **Branding:** set your server's name, tagline, logo, favicon, accent colour and logo link in
  the `ui:` section of `config.yml`. Logos can be URLs or files in the new `branding/` folder of
  the web output. `/vibemap reload` applies changes without a restart.
- **Render progress:** `/vibemap render` now reports back. Whoever started it gets a boss bar
  with progress, speed and time left, and a summary when it finishes, fails or stops. The console
  logs every 10%, and `/vibemap status` lists running renders.
- **Pause tile updates:** `/vibemap pause` and `/vibemap resume`. While paused, changes are
  remembered and a running render holds where it is. The pause survives restarts.

### Fixed
- The Nether showed only its bedrock roof. Nether worlds are now drawn below the roof, so you
  see the floor, lava lakes and fortresses. Existing Nether tiles are re-rendered once,
  automatically, the first time the new version starts.
- The Relief button did nothing in 3D (3D always lights the terrain); it now hides in 3D.

## [0.2.1] - 2026-12-02

For plugin developers; nothing changes for servers. **Most people only need
`VibeMAP-0.2.1.jar`**: replace the old jar in `plugins/` and restart.

### For plugin developers
- The plugin API is published on JitPack as `com.github.bladestech:VibeMAP:v0.2.1`
  (compile-only). It lives in its own Gradle module
  (`plugin/api`) and is still bundled into the plugin jar, so servers install one jar as before.
- New [API guide](docs/API.md): setup for Gradle and Maven, declaring the dependency,
  ownership, threading and lifecycle, every builder, icons, limits and a complete example.
- Fixed the zoom-range docs: zoom is log2(pixels per block), so positive means zoomed in.

## [0.2.0] - 2026-12-02

A redesigned map UI and particle effects for plugins. **Most people only need
`VibeMAP-0.2.0.jar`**: replace the old jar in `plugins/` and restart. The separate
`vibemap-0.2.0-*` binaries are optional, for rendering without a server.

### New UI
- Layers, Players, Waypoints and Effects live in a left icon rail with one docked panel; on
  phones the rail is a bottom tab bar and panels open as a sheet you can drag closed.
- The navbar has a centred search field, a 2D | 3D switch, a red Edit button and a settings
  menu (theme, particles, and which widgets, overview map and coordinates bar to show).
- A carbon-green theme matching the logo, with lighter, cheaper glass and solid fallbacks
  when the browser or OS asks for less transparency.
- Polished panels (layer tree, live player rows, waypoint actions), widgets that collapse to
  one-line chips (the default on phones), a grouped search palette with recent searches,
  richer marker popups with coordinates and copy, and a slim 3D dock with an Adjust panel.

### Particle effects API
- Plugins can draw moving particles with three generic building blocks: **fields** (particles
  flow across an area along directions the plugin supplies: wind, pollution, economy flow),
  **emitters** (particles from a point: smoke, sparks, activity) and **paths** (particles
  along a line: trade routes, traffic). VibeMAP ships no effects of its own; demo mode shows
  wind, chimney smoke, caravans and a portal. See [docs/EFFECTS.md](docs/EFFECTS.md).
- Viewers switch effects on or off in the Effects tab and choose Off, Low or Full particles
  (Off by default with reduced motion).

### Fixed
- A marker inside a higher-layered area couldn't be clicked: points now always win, and among
  overlapping areas the smallest wins.
- Area and line popups open where you click instead of at the area's centre (which could be
  off-screen). Unlabelled markers show their tooltip as the popup title.
- Leaving 3D left `3d=` in the URL, so reloaded or shared links reopened in 3D.
- Clicking the player you're following now stops following; the waypoint count stays current.

## [0.1.3] - 2026-12-01

3D and popup fixes. **Most people only need `VibeMAP-0.1.3.jar`**: replace the old jar in
`plugins/` and restart. The separate `vibemap-0.1.3-*` binaries are optional, for rendering
without a server.

### Fixed
- Clicking a marker opened its popup in the top-left corner instead of at the marker.
- Zooming in on the 3D view could make tiles blurrier instead of sharper. Tiles are now picked
  with a quadtree, so zooming in only ever sharpens.
- `serve` could pick the wrong tile format when height tiles were newer than colour tiles.

### Changed
- 3D forests are smooth: height tiles drop through leaves and trunks to the ground instead of
  making fields of one-block spikes. Log buildings keep their height. Existing tiles change on
  their next render; run a full render to update the whole map at once.
- Tall building walls take the colour of the block at the top instead of a smear of roof and
  ground, and are shaded by the way they face.

## [0.1.2] - 2026-12-01

Editor update. **Most people only need `VibeMAP-0.1.2.jar`**: replace the old jar in `plugins/`
and restart. The separate `vibemap-0.1.2-*` binaries are optional, for rendering without a server.

### Editor
- Move the map while editing: dragging pans, clicking places a point or corner, and an open
  drawing survives panning. In select mode only an already-selected shape moves when dragged, so
  big areas no longer block panning. The ruler works the same way.
- Big, high-contrast corner handles and "+" edge handles, with a grab cursor and hover highlight.
- Click the first corner to close an area (or the last point again to end a line).
- Hold Shift to lock segments to 45° steps while drawing or dragging a corner.
- Arrow keys nudge the selected shape (Shift: 10 blocks); Ctrl+D duplicates it.
- Shapes land on whole blocks when snapped to an edge or moved.
- A context hint shows what clicks and keys do right now.

### Fixed
- Selecting a shape put the cursor in its name field, so Delete, arrows and Ctrl+Z went to that
  field instead of the shape.
- Mouse hover never reached the editor: the drawing preview didn't follow the cursor, and
  hovering a corner to delete it couldn't work.

## [0.1.1] - 2026-12-01

Bug fixes. **Most people only need `VibeMAP-0.1.1.jar`**: replace the old jar in `plugins/` and
restart. The separate `vibemap-0.1.1-*` binaries are optional, for rendering without a server.

### Fixed
- Widget close and collapse buttons did nothing, and clicking a player on the map didn't follow
  them: the map captured every press, so clicks never reached those controls.
- `/vibemap render <world> <radius>` always failed with "missing args.x". It now renders around
  your position, or the world spawn when run from the console.

### Changed
- README: centred hero with badges, feature grid and docs table; the plugin jar is all most
  people need.

## [0.1.0] - 2026-12-01

First public release.

**Most people only need `VibeMAP-0.1.0.jar`.** Drop it in `plugins/` and restart: both native
daemons (Windows and Linux x86_64) are inside the jar, and the plugin starts the right one. The
separate `vibemap-0.1.0-*` binaries are optional, for rendering a world without a server
(`vibemap render <world> --out <dir>`, then `vibemap serve --out <dir>`).

### Rendering
- Native Rust daemon renders Paper/Purpur 26.x region files directly: texture-realistic colours,
  biome tints and blending, water depth, vanilla-style height shading.
- Incremental renders driven by chunk timestamps; 7-level zoom pyramid built in memory.
- Lossless WebP tiles by default (PNG optional) plus 16-bit height tiles for 3D and relief.
- Full render of a 148k-chunk world in ~2.2 s, about 10× faster than squaremap on the same machine.
- Handles the 26.x world layout and both 26.x block palette formats; corrupt region files and
  chunks are skipped, never fatal.

### Web map
- WebGL2 map with spring camera, crossfading tiles and live players, markers and widgets over SSE.
- 3D terrain mode with cinematic entry orbit, live sun synced to server time, and 2D relief hillshade.
- Admin map editor: one-time login links, nested editor-owned layers, areas, lines, circles,
  rectangles and markers with snapping, undo/redo.
- Search, measure, minimap, waypoints, shareable view links, light/dark themes, phone layout.
- Clear edge styling outside the rendered world.

### Plugin
- Paper plugin bundles both native daemons (Windows and Linux x86_64) and supervises the daemon.
- Module API for other plugins: layers, nested categories, markers, shapes and live widgets.

### Security
- Editor tokens and sessions are 256-bit, compared in constant time, and stored only as SHA-256 hashes.
- `nosniff` and `Referrer-Policy` headers, request body limit, cap on concurrent live streams.
