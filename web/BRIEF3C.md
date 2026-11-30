# VibeMAP UI, round 3c (for Qwen4-Max): 3D near-field + cache thrash

Round 3b fixed a lot: distant terrain loads, the walls are gone, and there are no console errors.
Two problems remain (tested by the architect in a GPU browser, mock mode, 800×805, tilt 55°).
Same rules: only `web/`, **no headless-browser tests** (no GPU there), verify with
`npm run typecheck` and `npm run build`, don't commit.

1. **Near foreground missing.** In 3D the area closest to the camera (bottom of the screen,
   especially bottom-right) is an empty grey wedge, consistently, every frame. Its boundary is a
   straight tile-grid line in perspective. So the nearest tiles are either never selected (check the
   near side of the frustum footprint: rays from the bottom screen corners must intersect the ground
   in front of the camera; also include the area under/behind the target down to the near plane),
   or they're selected at lod 0 but then rejected/evicted. Make sure the near field always draws,
   at minimum with parent-lod placeholders.

2. **Cache thrash (user-reported flicker).** The user saw gaps fill for a split second and then
   vanish again. Root cause found by the architect: `heights.ts` `evict()` evicts strictly by LRU
   and does **not** protect tiles used in the current frame (unlike the colour cache, which skips
   `drawn`). When a frame needs more tiles than `MAX_TILES` (300 heights / 340 colour), tiles
   load, draw once, get evicted, are re-requested: flicker. Fix:
   - never evict tiles used in the current or previous frame (both caches);
   - if a frame genuinely needs more than the cap, prefer coarser lods for the farthest tiles
     instead of exceeding it (the selection must be budgeted: at most about 160 tiles per frame
     including placeholders);
   - cancel in-flight requests for tiles no longer wanted, and prioritise near tiles.

3. **Debug overlay.** Add `?debug` (URL query) that shows a small HUD: tiles wanted / drawn /
   loading / cached (colour + heights) / evicted-this-second / requests-per-second, frame time,
   current mesh quality, and the lod histogram of drawn tiles. Optionally `?debug=tiles` tints
   each drawn tile by lod. This lets the architect diagnose 3D issues from screenshots.

Summarise root causes and fixes, plus typecheck/build results.
