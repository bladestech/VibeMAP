# VibeMAP UI, round 3b (for Qwen4-Max): fix the 3D mode

Great progress on round 3: the swing-in, the auto-orbit and stop-on-grab, the dock, and the
hillshade controls work. The architect tested it in a real GPU-accelerated browser and found these
bugs. Fix them all. Work only inside `web/`, don't commit.

**IMPORTANT: do not run headless-browser tests this time.** Headless Chrome has no GPU, so WebGL
is software-rendered: your suite timed out on every 3D screenshot and used ~8 CPU cores for 15
minutes. Verify with `npm run typecheck` and `npm run build` only. The architect tests visually.
Delete `web/probe.mjs` and `web/r3test.mjs` if you no longer need them.

## Bugs (observed in mock mode, 800×805 viewport, tilt 55°)

1. **Distant terrain never loads: big flat grey void.** Only tiles around the screen centre
   render. The far half of the view is a flat grey plane with markers floating on it. It looks like
   tile selection still uses the 2D top-down viewport rectangle. In 3D, compute the visible ground
   footprint from the camera frustum (intersect the 4 frustum corner rays, plus sample points
   along the edges, with the ground plane at min/max terrain height; clip the far side at a max
   view distance tied to the fog end), then choose lod per tile by distance to the camera (screen-
   space error): near tiles lod 0/1, far tiles progressively coarser (up to max_lod). Request
   tiles in priority order (near first). Use parent lod colour + heights as placeholders.
2. **Walls at tile edges.** Tall vertical stretched texture strips at the far edge of the loaded
   area and between some tiles (a green "cliff" on the left). Causes to check: skirts too tall or
   textured with stretched edge texels (skirts should drop only a little below the edge, about the max
   height delta of the neighbourhood, and reuse the edge texel colour darkened); adjacent tiles
   at different lods must sample heights in the *same* world units (verify the height scale and
   min_y offset are identical across lods; lod k tiles cover 2^k × 512 blocks, so texel-to-world
   mapping must use that); no wall should ever be visible at any tilt.
3. **Pan in 3D is mis-scaled.** A 60 px drag moved the camera ~1,700 blocks (with inertia). In 3D,
   dragging must keep the grabbed ground point under the cursor: raycast the pointer into the
   terrain (or the plane at the target's height) at drag start and on every move, and pan by the
   difference. Inertia must use the same world-space velocity, capped.
4. **Markers in the void.** Markers, labels and players should sit on the terrain and be hidden
   (or faded) when beyond the view distance or occluded by terrain. Never draw them floating on the
   grey area.
5. Verify the zoom wheel in 3D zooms toward the ground point under the cursor (same raycast).

When done, summarise the root causes you found and the fixes, plus typecheck/build results.
