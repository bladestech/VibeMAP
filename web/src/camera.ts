import { clamp, prefersReducedMotion } from './util';

export interface Bounds { minX: number; maxX: number; minZ: number; maxZ: number }

const FOV = 50 * Math.PI / 180;
const TAN_HALF = Math.tan(FOV / 2);
export const MAX_PITCH = 72 * Math.PI / 180;
export const DEFAULT_PITCH = 55 * Math.PI / 180;
const ORBIT_SPEED = 8 * Math.PI / 180; // rad/s, eased in

interface Rig {
  ex: number; ey: number; ez: number;   // eye
  rx: number; ry: number; rz: number;   // screen right
  ux: number; uy: number; uz: number;   // screen up
  fx: number; fy: number; fz: number;   // forward (into screen)
  d: number; focal: number;
}

/**
 * Spring-physics camera. Zoom is a slightly-underdamped spring anchored at the
 * cursor/pinch point; panning carries real momentum; follow/fly-to are critically
 * damped. In 3D the same centre becomes an orbit target: pitch/yaw springs, a
 * terrain-following target height, perspective projection and raycast picking.
 * One update(dt) per animation frame.
 */
export class Camera {
  cx = 0; cz = 0;
  zoom = -2.2;
  targetZoom = -2.2;
  width = 1; height = 1;
  minZoom = -4; maxZoom = 8;
  bounds: Bounds | null = null;
  follow: (() => { x: number; z: number } | null) | null = null;
  reduced = prefersReducedMotion();
  /** True whenever the view changed since last consume. */
  dirty = true;

  // ---- 3D state ----
  mode3d = false;
  pitch = 0; targetPitch = 0;
  yaw = 0;
  exaggeration = 1.6;
  /** Raw terrain height (blocks) at a world column; null = flat. */
  heightFn: ((x: number, z: number) => number) | null = null;
  orbiting = false;
  /** 3D view distance (fog end) in blocks; set by the renderer each frame. */
  viewDistance = 0;

  private zv = 0;                 // zoom spring velocity
  private vx = 0; private vz = 0; // pan momentum (screen px/s)
  private wvx = 0; private wvz = 0; // 3D pan momentum (blocks/s)
  private grab: { x: number; z: number } | null = null;
  private anchor: { sx: number; sy: number; wx: number; wz: number; wy: number } | null = null;
  private fly: { x: number; z: number; vx: number; vz: number } | null = null;
  private pv = 0;                 // pitch spring velocity
  private yawVel = 0;             // yaw inertia (rad/s)
  private yawTarget: number | null = null; // compass/reset spring
  private orbitSpeed = 0;
  private ty = 64;                // damped orbit-target height (exaggerated)
  private pendingExit = false;
  private rigDirty = true;
  private rigCache: Rig | null = null;
  private gbCache: Bounds | null = null;
  private gbLim = 0;

  get scale(): number { return Math.pow(2, this.zoom); }

  private mark(): void { this.rigDirty = true; this.gbCache = null; this.dirty = true; }

  private rig(): Rig {
    if (!this.rigDirty && this.rigCache) return this.rigCache;
    const sp = Math.sin(this.pitch), cp = Math.cos(this.pitch);
    const sy = Math.sin(this.yaw), cy = Math.cos(this.yaw);
    const focal = (this.height / 2) / TAN_HALF;
    const d = focal / this.scale;
    const ex = this.cx + d * sy * sp;
    const ey = this.ty + d * cp;
    const ez = this.cz + d * cy * sp;
    this.rigCache = {
      ex, ey, ez,
      rx: cy, ry: 0, rz: -sy,
      ux: -sy * cp, uy: sp, uz: -cy * cp,
      fx: -sy * sp, fy: -cp, fz: -cy * sp,
      d, focal
    };
    this.rigDirty = false;
    return this.rigCache;
  }

  /** Terrain height in render units (exaggerated). */
  groundY(x: number, z: number): number {
    return this.heightFn ? this.heightFn(x, z) * this.exaggeration : this.ty;
  }

  /** Eye position in world/render units (3D). */
  eyePos(): [number, number, number] {
    const r = this.rig();
    return [r.ex, r.ey, r.ez];
  }

  /** Eye→target distance and perspective focal length (CSS px). */
  eyeDist(): number { return this.rig().d; }
  focalLen(): number { return this.rig().focal; }

  /** Column-major view-projection matrix for the displaced tile meshes. */
  viewProj(): Float32Array {
    const r = this.rig();
    const fx = r.focal / (this.width / 2), fy = r.focal / (this.height / 2);
    const near = r.d * 0.02, far = r.d * 16;
    const A = (far + near) / (far - near), B = -2 * far * near / (far - near);
    const er = r.ex * r.rx + r.ey * r.ry + r.ez * r.rz;
    const eu = r.ex * r.ux + r.ey * r.uy + r.ez * r.uz;
    const ef = r.ex * r.fx + r.ey * r.fy + r.ez * r.fz;
    return new Float32Array([
      fx * r.rx, fy * r.ux, A * r.fx, r.fx,
      fx * r.ry, fy * r.uy, A * r.fy, r.fy,
      fx * r.rz, fy * r.uz, A * r.fz, r.fz,
      -fx * er, -fy * eu, B - A * ef, -ef
    ]);
  }

  /** Project a world column to CSS pixels. y defaults to the terrain surface. */
  project(x: number, z: number, y?: number): { x: number; y: number; depth: number } {
    if (!this.mode3d) {
      const s = this.scale;
      return { x: (x - this.cx) * s + this.width / 2, y: (z - this.cz) * s + this.height / 2, depth: 1 };
    }
    const r = this.rig();
    const wy = y ?? this.groundY(x, z);
    const vx = x - r.ex, vy = wy - r.ey, vz = z - r.ez;
    const depth = vx * r.fx + vy * r.fy + vz * r.fz;
    if (depth < 0.001) return { x: -99999, y: -99999, depth };
    const sx = this.width / 2 + (vx * r.rx + vy * r.ry + vz * r.rz) * r.focal / depth;
    const sy = this.height / 2 - (vx * r.ux + vy * r.uy + vz * r.uz) * r.focal / depth;
    return { x: sx, y: sy, depth };
  }

  /** 2D-linear helpers (editor chrome, minimap). Use project() for terrain-aware draws. */
  screenToWorld(sx: number, sy: number): { x: number; z: number } {
    if (!this.mode3d) {
      const s = this.scale;
      return { x: this.cx + (sx - this.width / 2) / s, z: this.cz + (sy - this.height / 2) / s };
    }
    return this.raycast(sx, sy);
  }
  worldToScreenX(x: number): number { return (x - this.cx) * this.scale + this.width / 2; }
  worldToScreenY(z: number): number { return (z - this.cz) * this.scale + this.height / 2; }

  /** Ray-march the heightfield; bisect the first crossing. Sky rays hit the target plane. */
  private raycast(sx: number, sy: number): { x: number; z: number } {
    const r = this.rig();
    let dx = r.fx + r.rx * ((sx - this.width / 2) / r.focal) + r.ux * ((this.height / 2 - sy) / r.focal);
    let dy = r.fy + r.ry * ((sx - this.width / 2) / r.focal) + r.uy * ((this.height / 2 - sy) / r.focal);
    let dz = r.fz + r.rz * ((sx - this.width / 2) / r.focal) + r.uz * ((this.height / 2 - sy) / r.focal);
    const il = 1 / Math.hypot(dx, dy, dz);
    dx *= il; dy *= il; dz *= il;
    const plane = (t: number) => ({ x: r.ex + dx * t, z: r.ez + dz * t });
    if (dy >= -0.015) {
      // Looking at the sky: fall back to a far ground point so pans stay sane.
      return plane(r.d * 6);
    }
    const hAt = (t: number): number => {
      const p = plane(t);
      return this.groundY(p.x, p.z);
    };
    const yMax = this.ty + 420 * this.exaggeration;
    let t = Math.max(0.5, (yMax - r.ey) / dy);
    const tMax = r.d * 12;
    const step = r.d * 0.07;
    let prev = t;
    while (t < tMax) {
      const y = r.ey + dy * t;
      if (y <= hAt(t)) {
        let lo = prev, hi = t;
        for (let i = 0; i < 14; i++) {
          const mid = (lo + hi) / 2;
          if (r.ey + dy * mid <= hAt(mid)) hi = mid; else lo = mid;
        }
        return plane(hi);
      }
      prev = t;
      t += step;
    }
    const tp = (this.ty - r.ey) / dy;
    return plane(clamp(tp, 0, tMax));
  }

  /** Approximate ground footprint of the viewport (for culling), with a block margin.
   *  In 3D the frustum perimeter rays are intersected with a low ground plane and
   *  clipped at maxDist (the fog end), so the far half of a tilted view is covered. */
  groundBounds(margin = 0, maxDist = 0): Bounds {
    if (!this.mode3d) {
      const s = this.scale;
      const hw = this.width / 2 / s + margin, hh = this.height / 2 / s + margin;
      return { minX: this.cx - hw, maxX: this.cx + hw, minZ: this.cz - hh, maxZ: this.cz + hh };
    }
    const r = this.rig();
    const lim = maxDist > 0 ? maxDist : r.d * 6;
    if (!this.gbCache || this.gbLim !== lim) {
      const yLo = this.ty - 320 * this.exaggeration;
      // Seed with the eye–target segment padded out to the near plane: the ground
      // under and behind the target must stay selected even when the bottom-edge
      // rays graze the horizon and never reach a low ground plane.
      const nearPad = r.d * 0.05;
      let minX = Math.min(r.ex, this.cx) - nearPad, maxX = Math.max(r.ex, this.cx) + nearPad;
      let minZ = Math.min(r.ez, this.cz) - nearPad, maxZ = Math.max(r.ez, this.cz) + nearPad;
      const eat = (sx: number, sy: number): void => {
        const px = (sx - this.width / 2) / r.focal, py = (this.height / 2 - sy) / r.focal;
        const dx = r.fx + r.rx * px + r.ux * py;
        const dy = r.fy + r.ry * px + r.uy * py;
        const dz = r.fz + r.rz * px + r.uz * py;
        const hl = Math.max(1e-6, Math.hypot(dx, dz));
        const t = dy < -0.02 ? clamp((yLo - r.ey) / dy, 0, lim / hl) : lim / hl;
        const x = r.ex + dx * t, z = r.ez + dz * t;
        if (x < minX) minX = x; if (x > maxX) maxX = x;
        if (z < minZ) minZ = z; if (z > maxZ) maxZ = z;
      };
      const w = this.width, h = this.height;
      eat(0, 0); eat(w / 2, 0); eat(w, 0);
      eat(0, h / 2); eat(w, h / 2);
      eat(0, h); eat(w * 0.25, h); eat(w / 2, h); eat(w * 0.75, h); eat(w, h);
      this.gbCache = { minX, maxX, minZ, maxZ };
      this.gbLim = lim;
    }
    const c = this.gbCache;
    return { minX: c.minX - margin, maxX: c.maxX + margin, minZ: c.minZ - margin, maxZ: c.maxZ + margin };
  }

  /** 1 near the eye, fading to 0 at the 3D view distance (fog end). */
  visibility(x: number, z: number): number {
    if (!this.mode3d) return 1;
    const r = this.rig();
    const far = this.viewDistance > 0 ? this.viewDistance : r.d * 5.2;
    const dist = Math.hypot(x - r.ex, z - r.ez);
    return clamp((far - dist) / (far * 0.22), 0, 1);
  }

  /** Is the terrain between the eye and this world point? (3D label occlusion.) */
  occluded(x: number, z: number, y?: number): boolean {
    if (!this.mode3d || !this.heightFn || this.pitch < 0.12) return false;
    const r = this.rig();
    const wy = (y ?? this.groundY(x, z)) + 1.5 * this.exaggeration;
    const dx = x - r.ex, dy = wy - r.ey, dz = z - r.ez;
    for (let i = 1; i <= 9; i++) {
      const t = i / 10;
      const px = r.ex + dx * t, pz = r.ez + dz * t, py = r.ey + dy * t;
      if (this.groundY(px, pz) > py + 2 * this.exaggeration) return true;
    }
    return false;
  }

  resize(w: number, h: number): void { this.width = w; this.height = h; this.mark(); }

  /** Screen-px delta → ground shift at the orbit target's depth. */
  private groundShift(dxPx: number, dyPx: number): void {
    const s = this.scale;
    if (!this.mode3d || this.pitch < 0.001) {
      this.cx -= dxPx / s; this.cz -= dyPx / s;
      return;
    }
    const cp = Math.max(0.35, Math.cos(this.pitch));
    const sy = Math.sin(this.yaw), cy = Math.cos(this.yaw);
    const gy = dyPx / cp;
    this.cx -= (dxPx * cy + gy * sy) / s;
    this.cz -= (-dxPx * sy + gy * cy) / s;
  }

  /** Animate zoom by dz stops, keeping the world point under (sx, sy) fixed. */
  zoomBy(dz: number, sx = this.width / 2, sy = this.height / 2): void {
    const w = this.screenToWorld(sx, sy);
    this.targetZoom = clamp(this.targetZoom + dz, this.minZoom, this.maxZoom);
    this.anchor = { sx, sy, wx: w.x, wz: w.z, wy: this.groundY(w.x, w.z) };
    this.catchOrbit();
    if (this.reduced) { this.zoom = this.targetZoom; this.zv = 0; this.applyAnchor(); this.mark(); }
  }

  /** Immediate zoom (pinch): no spring, exact anchoring. */
  zoomImmediate(dz: number, sx: number, sy: number): void {
    const w = this.screenToWorld(sx, sy);
    const wy = this.groundY(w.x, w.z);
    this.zoom = clamp(this.zoom + dz, this.minZoom, this.maxZoom);
    this.targetZoom = this.zoom; this.zv = 0;
    this.anchor = null;
    this.catchOrbit();
    if (!this.mode3d) {
      const s = this.scale;
      this.cx = w.x - (sx - this.width / 2) / s;
      this.cz = w.z - (sy - this.height / 2) / s;
    } else {
      this.correctTo(w.x, w.z, wy, sx, sy, 4);
    }
    this.mark();
  }

  /** Iteratively re-centre so (wx,wz,wy) projects onto (sx,sy). The px→world scale
   *  uses the anchor's actual depth, not the orbit target's, so far points converge. */
  private correctTo(wx: number, wz: number, wy: number, sx: number, sy: number, iters: number): void {
    const syw = Math.sin(this.yaw), cyw = Math.cos(this.yaw);
    const cp = Math.max(0.2, Math.cos(this.pitch));
    for (let i = 0; i < iters; i++) {
      this.rigDirty = true;
      const p = this.project(wx, wz, wy);
      if (p.depth < 0.001) break;
      const ex = p.x - sx, ey = p.y - sy;
      if (Math.abs(ex) < 0.4 && Math.abs(ey) < 0.4) break;
      const k = p.depth / this.rig().focal;
      const gy = ey * k / cp;
      this.cx += ex * k * cyw + gy * syw;
      this.cz += -ex * k * syw + gy * cyw;
    }
  }

  panBy(dxPx: number, dyPx: number): void {
    this.groundShift(dxPx, dyPx);
    this.fly = null;
    if (this.follow) this.follow = null;
    this.catchOrbit();
    this.mark();
  }

  /** Grab the ground point under the cursor (3D drag start). */
  beginDrag(sx: number, sy: number): void {
    this.grab = this.mode3d ? this.raycast(sx, sy) : null;
  }

  /** Keep the grabbed ground point under the cursor; returns the world shift applied. */
  dragTo(sx: number, sy: number): { dx: number; dz: number } | null {
    if (!this.mode3d || !this.grab) return null;
    const hit = this.raycast(sx, sy);
    const dx = this.grab.x - hit.x, dz = this.grab.z - hit.z;
    this.cx += dx; this.cz += dz;
    this.fly = null;
    if (this.follow) this.follow = null;
    this.catchOrbit();
    this.mark();
    return { dx, dz };
  }

  endDrag(): void { this.grab = null; }

  /** 3D fling in blocks/s, magnitude-capped so inertia never crosses the map. */
  flingWorld(vx: number, vz: number): void {
    if (this.reduced) return;
    const m = Math.hypot(vx, vz), cap = 2400;
    const k = m > cap ? cap / m : 1;
    this.wvx = vx * k; this.wvz = vz * k;
  }

  fling(vxPx: number, vyPx: number): void {
    if (this.reduced) return;
    this.vx = clamp(vxPx, -4000, 4000);
    this.vz = clamp(vyPx, -4000, 4000);
  }

  panImpulse(vxPx: number, vyPx: number): void {
    if (this.follow) this.follow = null;
    this.fly = null;
    this.catchOrbit();
    if (this.reduced) { this.panBy(-vxPx * 0.09, -vyPx * 0.09); return; }
    this.vx = clamp(this.vx + vxPx, -3000, 3000);
    this.vz = clamp(this.vz + vyPx, -3000, 3000);
  }

  stopMotion(): void { this.vx = 0; this.vz = 0; this.wvx = 0; this.wvz = 0; this.fly = null; this.grab = null; }

  flyTo(x: number, z: number, zoom?: number): void {
    this.follow = null;
    this.vx = 0; this.vz = 0;
    this.catchOrbit();
    if (zoom !== undefined) {
      this.targetZoom = clamp(zoom, this.minZoom, this.maxZoom);
      this.anchor = null;
      if (this.reduced) this.zoom = this.targetZoom;
    }
    if (this.reduced) { this.cx = x; this.cz = z; this.mark(); return; }
    this.fly = { x, z, vx: 0, vz: 0 };
  }

  snapTo(x: number, z: number, zoom: number): void {
    this.cx = x; this.cz = z;
    this.zoom = this.targetZoom = clamp(zoom, this.minZoom, this.maxZoom);
    this.zv = 0; this.vx = 0; this.vz = 0; this.anchor = null; this.fly = null;
    if (this.heightFn) this.ty = this.heightFn(x, z) * this.exaggeration;
    this.mark();
  }

  // ---- 3D controls ----

  /** Cinematic entry: spring swing to a tilted pitch, then an eased-in auto-orbit. */
  enter3D(): void {
    if (this.mode3d && !this.pendingExit) return;
    this.mode3d = true;
    this.pendingExit = false;
    this.targetPitch = DEFAULT_PITCH;
    if (this.heightFn) this.ty = this.heightFn(this.cx, this.cz) * this.exaggeration;
    if (this.reduced) {
      this.pitch = this.targetPitch; this.pv = 0;
    } else {
      this.startOrbit();
    }
    this.mark();
  }

  exit3D(): void {
    if (!this.mode3d) return;
    this.orbiting = false; this.orbitSpeed = 0;
    this.targetPitch = 0;
    this.yawTarget = Math.round(this.yaw / (Math.PI * 2)) * Math.PI * 2;
    this.yawVel = 0;
    this.pendingExit = true;
    if (this.reduced) { this.pitch = 0; this.yaw = 0; this.mode3d = false; this.pendingExit = false; }
    this.mark();
  }

  /** Restore a tilted view from a shared link (no orbit). */
  restore3D(pitchDeg: number, yawDeg: number): void {
    this.mode3d = true;
    this.pendingExit = false;
    this.pitch = this.targetPitch = clamp(pitchDeg * Math.PI / 180, 0, MAX_PITCH);
    this.yaw = yawDeg * Math.PI / 180;
    this.pv = 0; this.yawVel = 0; this.yawTarget = null;
    if (this.heightFn) this.ty = this.heightFn(this.cx, this.cz) * this.exaggeration;
    this.mark();
  }

  startOrbit(): void {
    if (!this.mode3d || this.reduced) return;
    this.orbiting = true;
    this.yawTarget = null;
    this.mark();
  }

  /** Hand the orbit's angular velocity to inertia so grabbing never snaps. */
  catchOrbit(): void {
    if (!this.orbiting) return;
    this.orbiting = false;
    this.yawVel = this.orbitSpeed;
    this.orbitSpeed = 0;
  }

  rotateBy(dYaw: number, dPitch: number): void {
    if (!this.mode3d) return;
    this.catchOrbit();
    this.yawTarget = null;
    this.yaw += dYaw;
    this.targetPitch = clamp(this.targetPitch + dPitch, 0, MAX_PITCH);
    this.pitch = clamp(this.pitch + dPitch, 0, MAX_PITCH);
    this.pv = 0;
    this.mark();
  }

  flingRotate(vYaw: number): void {
    if (this.reduced || !this.mode3d) return;
    this.yawVel = clamp(vYaw, -3, 3);
  }

  /** Compass click: spring back to north. */
  resetNorth(): void {
    this.catchOrbit();
    this.yawVel = 0;
    this.yawTarget = Math.round(this.yaw / (Math.PI * 2)) * Math.PI * 2;
    if (this.reduced) { this.yaw = this.yawTarget; this.yawTarget = null; }
    this.mark();
  }

  setExaggeration(v: number): void {
    this.exaggeration = clamp(v, 0.5, 4);
    this.mark();
  }

  private applyAnchor(): void {
    if (!this.anchor) return;
    if (!this.mode3d) {
      const s = this.scale;
      this.cx = this.anchor.wx - (this.anchor.sx - this.width / 2) / s;
      this.cz = this.anchor.wz - (this.anchor.sy - this.height / 2) / s;
    } else {
      this.correctTo(this.anchor.wx, this.anchor.wz, this.anchor.wy, this.anchor.sx, this.anchor.sy, 3);
    }
  }

  update(dt: number): void {
    dt = Math.min(dt, 1 / 30);
    const prevZoom = this.zoom, prevX = this.cx, prevZ = this.cz;
    const prevPitch = this.pitch, prevYaw = this.yaw, prevTy = this.ty;

    // Zoom spring: slightly bouncy (ζ ≈ 0.82).
    if (Math.abs(this.targetZoom - this.zoom) > 0.0004 || Math.abs(this.zv) > 0.0004) {
      const k = 130, dampC = 2 * Math.sqrt(130) * 0.82;
      this.zv += (k * (this.targetZoom - this.zoom) - dampC * this.zv) * dt;
      this.zoom += this.zv * dt;
      if (Math.abs(this.targetZoom - this.zoom) < 0.0004 && Math.abs(this.zv) < 0.004) {
        this.zoom = this.targetZoom; this.zv = 0;
      }
      this.applyAnchor();
    } else {
      this.anchor = null;
    }

    // Pan momentum with exponential friction.
    if (Math.abs(this.vx) > 2 || Math.abs(this.vz) > 2) {
      this.groundShift(this.vx * dt, this.vz * dt);
      const f = Math.exp(-3.4 * dt);
      this.vx *= f; this.vz *= f;
      this.anchor = null;
    } else { this.vx = 0; this.vz = 0; }

    // 3D drag fling: world-space velocity, same friction.
    if (this.mode3d && (Math.abs(this.wvx) > 2 || Math.abs(this.wvz) > 2)) {
      this.cx += this.wvx * dt; this.cz += this.wvz * dt;
      const f = Math.exp(-3.4 * dt);
      this.wvx *= f; this.wvz *= f;
      this.anchor = null;
    } else { this.wvx = 0; this.wvz = 0; }

    // Fly-to: critically damped spring on centre.
    if (this.fly) {
      const k = 70, dampC = 2 * Math.sqrt(70);
      this.fly.vx += (k * (this.fly.x - this.cx) - dampC * this.fly.vx) * dt;
      this.fly.vz += (k * (this.fly.z - this.cz) - dampC * this.fly.vz) * dt;
      this.cx += this.fly.vx * dt;
      this.cz += this.fly.vz * dt;
      if (Math.abs(this.fly.x - this.cx) < 0.02 && Math.abs(this.fly.z - this.cz) < 0.02 &&
          Math.hypot(this.fly.vx, this.fly.vz) < 0.05) {
        this.cx = this.fly.x; this.cz = this.fly.z; this.fly = null;
      }
    }

    // Follow: smooth chase of a moving target.
    if (this.follow) {
      const t = this.follow();
      if (t) {
        const a = 1 - Math.exp(-dt / 0.14);
        this.cx += (t.x - this.cx) * a;
        this.cz += (t.z - this.cz) * a;
      }
    }

    // Pitch spring: ζ ≈ 0.72 gives the entry swing a hint of overshoot.
    if (this.mode3d || this.pitch > 0) {
      if (Math.abs(this.targetPitch - this.pitch) > 0.0005 || Math.abs(this.pv) > 0.0005) {
        const k = 90, dampC = 2 * Math.sqrt(90) * 0.72;
        this.pv += (k * (this.targetPitch - this.pitch) - dampC * this.pv) * dt;
        this.pitch = clamp(this.pitch + this.pv * dt, -0.02, MAX_PITCH + 0.06);
        if (Math.abs(this.targetPitch - this.pitch) < 0.0005 && Math.abs(this.pv) < 0.004) {
          this.pitch = this.targetPitch; this.pv = 0;
        }
      }
      // Yaw: compass spring, else inertia, else auto-orbit.
      if (this.yawTarget !== null) {
        const k = 70, dampC = 2 * Math.sqrt(70) * 0.9;
        const diff = this.yawTarget - this.yaw;
        this.yawVel += (k * diff - dampC * this.yawVel) * dt;
        this.yaw += this.yawVel * dt;
        if (Math.abs(diff) < 0.001 && Math.abs(this.yawVel) < 0.004) {
          this.yaw = this.yawTarget; this.yawVel = 0; this.yawTarget = null;
        }
      } else if (this.orbiting) {
        this.orbitSpeed += (ORBIT_SPEED - this.orbitSpeed) * (1 - Math.exp(-dt / 2.2));
        this.yaw += this.orbitSpeed * dt;
      } else if (Math.abs(this.yawVel) > 0.002) {
        this.yaw += this.yawVel * dt;
        this.yawVel *= Math.exp(-3.0 * dt);
      } else { this.yawVel = 0; }

      // Orbit target rides the terrain under the centre.
      if (this.heightFn) {
        const want = this.heightFn(this.cx, this.cz) * this.exaggeration;
        this.ty += (want - this.ty) * (1 - Math.exp(-dt / 0.25));
      }

      if (this.pendingExit && this.pitch < 0.003 && this.yawTarget === null && Math.abs(this.yawVel) < 0.01) {
        this.pitch = 0; this.yaw = 0; this.pv = 0;
        this.mode3d = false; this.pendingExit = false;
      }
    }

    // Soft world bounds.
    if (this.bounds) {
      const s = this.scale;
      const padX = this.width / s * 0.35, padZ = this.height / s * 0.35;
      const nx = clamp(this.cx, this.bounds.minX - padX, this.bounds.maxX + padX);
      const nz = clamp(this.cz, this.bounds.minZ - padZ, this.bounds.maxZ + padZ);
      if (nx !== this.cx) { this.cx = nx; this.vx = 0; if (this.fly) this.fly.vx = 0; }
      if (nz !== this.cz) { this.cz = nz; this.vz = 0; if (this.fly) this.fly.vz = 0; }
    }

    if (this.zoom !== prevZoom || this.cx !== prevX || this.cz !== prevZ ||
        this.pitch !== prevPitch || this.yaw !== prevYaw || this.ty !== prevTy) this.mark();
  }

  consumeDirty(): boolean { const d = this.dirty; this.dirty = false; return d; }

  settled(): boolean {
    return !this.anchor && !this.fly && Math.abs(this.zv) < 0.001 &&
      Math.abs(this.vx) < 2 && Math.abs(this.vz) < 2 &&
      Math.abs(this.wvx) < 2 && Math.abs(this.wvz) < 2 &&
      !this.orbiting && Math.abs(this.yawVel) < 0.002 && this.yawTarget === null &&
      Math.abs(this.targetPitch - this.pitch) < 0.001;
  }
}