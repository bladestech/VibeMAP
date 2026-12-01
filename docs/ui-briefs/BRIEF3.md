# VibeMAP UI, round 3 (for Qwen4-Max): 3D terrain mode

Same rules and quality bar as before: work only inside `web/`, keep mock mode working, update
`web/DESIGN.md`, don't commit. **Run `npm run typecheck` and `npm run build` yourself and make sure
both pass.** (Last round your shell couldn't run npm; it should work now. If it still doesn't, say so
clearly at the top of your summary.)

## 1. 3D terrain mode + live hillshade (headline)
Implement the "Viewer" section of `../docs/TERRAIN3D.md` completely. It's the contract. Highlights:
- Height tiles `tiles/<world>/<lod>/<tx>_<tz>.h.png` (16-bit greyscale; v = height − min_y + 1,
  0 = no data). `api/settings` has `heights: true` and `worlds[].min_y` when available. Decode 16-bit
  PNG yourself if the browser's image decoding loses precision (it does: canvas is 8-bit). Write a small
  fast PNG decoder for 16-bit greyscale using `DecompressionStream('deflate')` + unfiltering in a
  worker, or another approach that preserves 16 bits. Upload as an `R16UI`/`R32F`/`RG8` texture.
- **3D toggle** with the **cinematic entry orbit** (Google Earth style): spring swing from top-down
  to tilted, then a slow eased-in auto-orbit around the screen centre; grabbing the map stops it
  smoothly by handing the angular velocity to inertia. Reduced motion skips the orbit.
- Tilt/rotate controls (right-drag, two-finger rotate/tilt, Q/E, R/F or Page Up/Down), a compass that
  resets north on click (spring), height exaggeration slider.
- Displaced grid mesh per tile with skirts and lod-based resolution; parent-height fallback while
  loading; distance fog + sky gradient in 3D; markers/players/labels positioned at terrain height and
  occluded sensibly.
- **Live hillshade** (Lambert from height gradients) usable in 2D as a "Relief" toggle and always on
  in 3D; sun azimuth/elevation controls; "sync sun with server time" using the Clock widget's world
  ticks (day/night cycle; at night a dim moonlit look).
- Performance: 60 fps on a mid-range laptop at 1080p. Adapt mesh density to frame time.
- Mock mode: generate height tiles procedurally too (same noise as the mock terrain), served through
  the same code path, so 3D works in demo mode.
- Editor, measure, search and waypoints must keep working in 2D; in 3D, editing tools may be disabled
  (show a hint "Switch to 2D to edit"), but picking/popups/search fly-to must work in 3D.

## 2. Bugs from the round-2 review (fix all)
1. Clicking the Search button opens the palette but doesn't focus the input (Ctrl+K does).
2. The editor login dialog renders *underneath* map labels and world-anchored widgets; modal
   dialogs must be on top of everything, with a proper backdrop.
3. The editor toolbar collides with the top-right widget stack at ~800 px wide windows; make the
   layout responsive (toolbar and widgets must never overlap).
4. The "Editing as …" pill is low contrast and partly hidden at the bottom; make it clearly visible.
5. Double-check the property sheet opens after finishing a shape (it didn't appear in my test after
   pressing Enter to finish a polygon; maybe it requires selecting; make the flow obvious).

When done, summarise what you built, anything unfinished, and the typecheck/build results.
