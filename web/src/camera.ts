import { clamp, prefersReducedMotion } from './util';

export interface Bounds { minX: number; maxX: number; minZ: number; maxZ: number }

/**
 * Spring-physics camera. Zoom is a slightly-underdamped spring anchored at the
 * cursor/pinch point; panning carries real momentum; follow/fly-to are critically
 * damped. One update(dt) per animation frame.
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

  private zv = 0;                 // zoom spring velocity
  private vx = 0; private vz = 0; // pan momentum (screen px/s)
  private anchor: { sx: number; sy: number; wx: number; wz: number } | null = null;
  private fly: { x: number; z: number; vx: number; vz: number } | null = null;

  get scale(): number { return Math.pow(2, this.zoom); }

  screenToWorld(sx: number, sy: number): { x: number; z: number } {
    const s = this.scale;
    return { x: this.cx + (sx - this.width / 2) / s, z: this.cz + (sy - this.height / 2) / s };
  }
  worldToScreenX(x: number): number { return (x - this.cx) * this.scale + this.width / 2; }
  worldToScreenY(z: number): number { return (z - this.cz) * this.scale + this.height / 2; }

  resize(w: number, h: number): void { this.width = w; this.height = h; this.dirty = true; }

  /** Animate zoom by dz stops, keeping the world point under (sx, sy) fixed. */
  zoomBy(dz: number, sx = this.width / 2, sy = this.height / 2): void {
    const w = this.screenToWorld(sx, sy);
    this.targetZoom = clamp(this.targetZoom + dz, this.minZoom, this.maxZoom);
    this.anchor = { sx, sy, wx: w.x, wz: w.z };
    if (this.reduced) { this.zoom = this.targetZoom; this.zv = 0; this.applyAnchor(); this.dirty = true; }
  }

  /** Immediate zoom (pinch): no spring, exact anchoring. */
  zoomImmediate(dz: number, sx: number, sy: number): void {
    const w = this.screenToWorld(sx, sy);
    this.zoom = clamp(this.zoom + dz, this.minZoom, this.maxZoom);
    this.targetZoom = this.zoom; this.zv = 0;
    this.anchor = null;
    const s = this.scale;
    this.cx = w.x - (sx - this.width / 2) / s;
    this.cz = w.z - (sy - this.height / 2) / s;
    this.dirty = true;
  }

  panBy(dxPx: number, dyPx: number): void {
    const s = this.scale;
    this.cx -= dxPx / s; this.cz -= dyPx / s;
    this.fly = null;
    if (this.follow) this.follow = null;
    this.dirty = true;
  }

  fling(vxPx: number, vyPx: number): void {
    if (this.reduced) return;
    this.vx = clamp(vxPx, -4000, 4000);
    this.vz = clamp(vyPx, -4000, 4000);
  }

  panImpulse(vxPx: number, vyPx: number): void {
    if (this.follow) this.follow = null;
    this.fly = null;
    if (this.reduced) { this.panBy(-vxPx * 0.09, -vyPx * 0.09); return; }
    this.vx = clamp(this.vx + vxPx, -3000, 3000);
    this.vz = clamp(this.vz + vyPx, -3000, 3000);
  }

  stopMotion(): void { this.vx = 0; this.vz = 0; this.fly = null; }

  flyTo(x: number, z: number, zoom?: number): void {
    this.follow = null;
    this.vx = 0; this.vz = 0;
    if (zoom !== undefined) {
      this.targetZoom = clamp(zoom, this.minZoom, this.maxZoom);
      this.anchor = null;
      if (this.reduced) this.zoom = this.targetZoom;
    }
    if (this.reduced) { this.cx = x; this.cz = z; this.dirty = true; return; }
    this.fly = { x, z, vx: 0, vz: 0 };
  }

  snapTo(x: number, z: number, zoom: number): void {
    this.cx = x; this.cz = z;
    this.zoom = this.targetZoom = clamp(zoom, this.minZoom, this.maxZoom);
    this.zv = 0; this.vx = 0; this.vz = 0; this.anchor = null; this.fly = null;
    this.dirty = true;
  }

  private applyAnchor(): void {
    if (!this.anchor) return;
    const s = this.scale;
    this.cx = this.anchor.wx - (this.anchor.sx - this.width / 2) / s;
    this.cz = this.anchor.wz - (this.anchor.sy - this.height / 2) / s;
  }

  update(dt: number): void {
    dt = Math.min(dt, 1 / 30);
    const prevZoom = this.zoom, prevX = this.cx, prevZ = this.cz;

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
      const s = this.scale;
      this.cx -= this.vx * dt / s;
      this.cz -= this.vz * dt / s;
      const f = Math.exp(-3.4 * dt);
      this.vx *= f; this.vz *= f;
      this.anchor = null;
    } else { this.vx = 0; this.vz = 0; }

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

    // Soft world bounds.
    if (this.bounds) {
      const s = this.scale;
      const padX = this.width / s * 0.35, padZ = this.height / s * 0.35;
      const nx = clamp(this.cx, this.bounds.minX - padX, this.bounds.maxX + padX);
      const nz = clamp(this.cz, this.bounds.minZ - padZ, this.bounds.maxZ + padZ);
      if (nx !== this.cx) { this.cx = nx; this.vx = 0; if (this.fly) this.fly.vx = 0; }
      if (nz !== this.cz) { this.cz = nz; this.vz = 0; if (this.fly) this.fly.vz = 0; }
    }

    if (this.zoom !== prevZoom || this.cx !== prevX || this.cz !== prevZ) this.dirty = true;
  }

  consumeDirty(): boolean { const d = this.dirty; this.dirty = false; return d; }

  settled(): boolean {
    return !this.anchor && !this.fly && Math.abs(this.zv) < 0.001 &&
      Math.abs(this.vx) < 2 && Math.abs(this.vz) < 2;
  }
}