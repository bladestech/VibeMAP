# Changelog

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
