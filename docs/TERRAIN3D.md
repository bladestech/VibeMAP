# 3D terrain mode + live hillshade: contract

The renderer already computes a surface height per block column (`Column::height`, the top of
the first visible block, or the water surface). We persist it as **height tiles** next to colour
tiles. The web viewer uses them for (a) a tilted/rotatable 3D terrain view and (b) real-time
hillshade lighting in 2D and 3D, with an adjustable sun (and optionally the server's day time).

## Height tiles
- Path: `tiles/<world>/<lod>/<tx>_<tz>.h.png`, same grid as colour tiles (512×512 per tile).
- Format: **16-bit greyscale PNG**. Value `v = (height - min_y) + 1` where `height` is the absolute
  Y of the column's top surface (exclusive, i.e. block y + 1). `v = 0` means no data (transparent
  colour pixel). With min_y = -64, sea level 63 → v = 128.
- Encoding: png crate, 16-bit Grayscale, `Filter::Up` or adaptive, fast compression. Heights are
  smooth, so they compress well. Target < 30% of colour tile size.
- Pyramid: lod k height = **mean** of the non-zero child samples in each 2×2 block (0 only if all
  four are 0), computed alongside the colour pyramid (in-memory quarters, same as colour).
- Incremental renders patch height tiles exactly like colour tiles. A height tile is written
  whenever its colour tile is written. When the colour tile is deleted (all transparent), delete
  the height tile.
- Enabled by `RenderOptions::heights: bool` (default **true**) and a CLI flag `--no-heights`.
- `GET api/settings` adds `"heights": true` and `"min_y"` per world (`WorldInfo.min_y`).
- Served by the same tile route: file pattern `-?\d+_-?\d+\.h\.png`.

## Viewer (built by Qwen)
- **3D mode toggle.** Smooth spring transition from top-down to a tilted perspective camera
  (pitch up to about 60°, free yaw rotation with right-drag / two-finger rotate / Q-E keys), with
  height exaggeration slider (0.5×–4×).
- Mesh per visible tile: a grid displaced in the vertex shader by sampling the height texture
  (`R16`/`RG8` unpacked); grid resolution chosen by lod and distance (e.g. 64×64 to 256×256
  vertices per tile); skirts at tile edges to hide cracks; use parent lod heights as a fallback
  while children load, just like colour.
- **Cinematic entry orbit (Google Earth style).** Switching to 3D swings the camera on a spring
  from top-down to a tilted view (about 45–55° pitch, slight overshoot), then starts a slow, smooth
  **auto-orbit** around the point at the centre of the screen (about 6–10°/s, eased in from 0 so it
  never starts abruptly; the target point stays fixed and terrain height at the target is respected).
  The moment the user grabs the map (pointer down, touch, wheel, or any camera key), the orbit stops
  without a jolt: hand the current angular velocity to the drag/inertia system, so it feels like
  catching a spinning globe. It never resumes on its own, except an optional "Orbit" button and a
  preference to re-arm after N seconds idle (default off). Respect `prefers-reduced-motion`: jump
  straight to the tilted view and skip the orbit.
- **Live hillshade** in the fragment shader from height gradients (central differences, scaled by
  lod): Lambert lighting with an ambient term; sun azimuth/elevation adjustable; optional
  "sync with server time" using the Clock widget's world time (sunrise in the east, sunset in the west,
  dim moonlit night). Works in 2D (top-down) too, as a toggle ("Relief").
- Distance fog/atmosphere and a subtle sky gradient in 3D mode; markers/players drawn at terrain
  height (sample the height texture CPU-side from a downsampled copy, or GPU picking).
- Must stay 60 fps on a mid-range laptop; degrade grid resolution if frame time exceeds budget.
