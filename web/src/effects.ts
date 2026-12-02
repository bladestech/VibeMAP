import type { Effect, FieldEffect, EmitterEffect, PathEffect, ParticleLook, Pos } from './types';
import type { Camera } from './camera';
import { parseColor } from './util';

/**
 * Moving-particle effects sent by plugins (vibemap-markers `Effect`): vector fields
 * (windy.com-style streamlines), emitters and paths. Simulated and drawn here on a 2D
 * canvas between the tiles and the marker overlay.
 *
 * Performance: every pool is a typed array sized once per effect; the frame loop does
 * no per-particle allocation in 2D. Trails are kept in world space (so they stay right
 * while panning, zooming and in 3D) and drawn per colour bucket and alpha band, so a
 * frame is a few dozen strokes, not one per particle. A global budget, scaled by the
 * viewer's quality setting, caps the particle count; effects out of view don't step.
 */

export type ParticleQuality = 'off' | 'low' | 'full';

/** Trail history is sampled at this rate, independent of the display's refresh rate. */
const SAMPLE_DT = 1 / 28;
/** Alpha bands a trail is drawn in (older = fainter). */
const BANDS = 4;
/** Colour buckets a ramp is quantised to. */
const BUCKETS = 12;
const FIELD_CAP = 6000;
const EMITTER_CAP = 2500;
const PATH_CAP = 4000;
const TAU = Math.PI * 2;

/** Projects world points into canvas pixels without allocating in 2D. */
class Projector {
  x = 0;
  y = 0;
  private cam!: Camera;
  private s = 1;
  private ox = 0;
  private oz = 0;
  private three = false;

  begin(cam: Camera): void {
    this.cam = cam;
    this.three = cam.mode3d;
    this.s = cam.scale;
    this.ox = cam.width / 2 - cam.cx * this.s;
    this.oz = cam.height / 2 - cam.cz * this.s;
  }

  /** False when the point is behind the camera (3D). */
  to(x: number, z: number): boolean {
    if (!this.three) {
      this.x = x * this.s + this.ox;
      this.y = z * this.s + this.oz;
      return true;
    }
    const p = this.cam.project(x, z);
    this.x = p.x; this.y = p.y;
    return p.depth > 0.001;
  }
}

/** A ramp quantised into style strings, plus how to map a value to a bucket. */
class Palette {
  readonly styles: string[];
  private lo: number;
  private span: number;

  constructor(look: ParticleLook | undefined, fallback: string) {
    const stops = (look?.ramp ?? [])
      .map(s => ({ at: s.at, c: parseColor(s.color) }))
      .filter((s): s is { at: number; c: [number, number, number, number] } => !!s.c);
    if (stops.length < 2) {
      const c = parseColor(stops[0] ? look!.ramp![0].color : look?.color ?? fallback) ?? parseColor(fallback)!;
      this.styles = [rgba(c)];
      this.lo = 0; this.span = 1;
      return;
    }
    this.lo = stops[0].at;
    this.span = Math.max(1e-6, stops[stops.length - 1].at - this.lo);
    this.styles = [];
    for (let b = 0; b < BUCKETS; b++) {
      const t = this.lo + (b / (BUCKETS - 1)) * this.span;
      let i = 1;
      while (i < stops.length - 1 && stops[i].at < t) i++;
      const a = stops[i - 1], z = stops[i];
      const f = z.at > a.at ? Math.min(1, Math.max(0, (t - a.at) / (z.at - a.at))) : 1;
      this.styles.push(rgba([
        a.c[0] + (z.c[0] - a.c[0]) * f, a.c[1] + (z.c[1] - a.c[1]) * f,
        a.c[2] + (z.c[2] - a.c[2]) * f, a.c[3] + (z.c[3] - a.c[3]) * f
      ]));
    }
  }

  get count(): number { return this.styles.length; }

  bucket(v: number): number {
    if (this.styles.length === 1) return 0;
    const b = Math.round(((v - this.lo) / this.span) * (BUCKETS - 1));
    return b < 0 ? 0 : b >= BUCKETS ? BUCKETS - 1 : b;
  }
}

function rgba(c: ArrayLike<number>): string {
  // parseColor gives alpha in 0..1.
  return `rgba(${Math.round(c[0])},${Math.round(c[1])},${Math.round(c[2])},${c[3].toFixed(3)})`;
}

interface Frame {
  cam: Camera;
  bounds: { minX: number; maxX: number; minZ: number; maxZ: number };
  /** Multiplier on particle counts (quality × screen size), 0..2. */
  budget: number;
  /** Field speed factor that keeps on-screen speed the same at every zoom: a 1 block/s
   *  wind at speed_scale 1 moves 2.5 px/s on screen. */
  zoomComp: number;
}

/** Shared particle pool with world-space trail history. */
abstract class Sim {
  readonly palette: Palette;
  readonly size: number;
  readonly opacity: number;
  readonly glow: boolean;
  readonly speedScale: number;
  readonly density: number;
  /** History samples per particle (≥ 1: the head segment). */
  readonly hist: number;
  readonly cap: number;
  // pool
  readonly px: Float32Array;
  readonly pz: Float32Array;
  readonly age: Float32Array;
  readonly life: Float32Array;
  readonly bucket: Uint8Array;
  /** Valid history samples per particle (reset on respawn). */
  readonly filled: Uint8Array;
  readonly hx: Float32Array;
  readonly hz: Float32Array;
  /** Ring index of the newest history sample (shared: all particles sample together). */
  ring = 0;
  private acc = 0;
  /** Live particles are [0, n). */
  n = 0;
  // per-frame scratch for drawing
  private order: Int32Array;
  private starts: Int32Array;

  constructor(readonly effect: Effect, cap: number, fallback: string, defSize: number, defTrail: number) {
    const look = effect.look;
    this.palette = new Palette(look, fallback);
    this.size = look?.size ?? defSize;
    this.opacity = look?.opacity ?? 1;
    this.glow = !!look?.glow;
    this.speedScale = look?.speed_scale ?? 1;
    this.density = look?.density ?? 1;
    this.hist = Math.max(1, Math.min(32, (look?.trail ?? defTrail) + 1));
    this.cap = cap;
    this.px = new Float32Array(cap);
    this.pz = new Float32Array(cap);
    this.age = new Float32Array(cap);
    this.life = new Float32Array(cap);
    this.bucket = new Uint8Array(cap);
    this.filled = new Uint8Array(cap);
    this.hx = new Float32Array(cap * this.hist);
    this.hz = new Float32Array(cap * this.hist);
    this.order = new Int32Array(cap);
    this.starts = new Int32Array(BUCKETS + 1);
  }

  inZoom(cam: Camera): boolean {
    const e = this.effect;
    return !(e.min_zoom != null && cam.zoom < e.min_zoom) && !(e.max_zoom != null && cam.zoom > e.max_zoom);
  }

  /** Advance the simulation; returns false when nothing of it is in view. */
  abstract step(dt: number, f: Frame): boolean;

  /** Records the current positions into the history ring at SAMPLE_DT. */
  protected sample(dt: number): void {
    this.acc += dt;
    if (this.acc < SAMPLE_DT) return;
    this.acc %= SAMPLE_DT;
    const H = this.hist;
    this.ring = (this.ring + 1) % H;
    const r = this.ring;
    for (let i = 0; i < this.n; i++) {
      const k = i * H + r;
      this.hx[k] = this.px[i];
      this.hz[k] = this.pz[i];
      if (this.filled[i] < H) this.filled[i]++;
    }
  }

  /** Resets a particle's trail to its current position. */
  protected resetTrail(i: number): void {
    this.filled[i] = 0;
  }

  /** Moves particle `from` into slot `to` (used when shrinking the live set). */
  protected copy(from: number, to: number): void {
    this.px[to] = this.px[from]; this.pz[to] = this.pz[from];
    this.age[to] = this.age[from]; this.life[to] = this.life[from];
    this.bucket[to] = this.bucket[from]; this.filled[to] = this.filled[from];
    const H = this.hist;
    this.hx.copyWithin(to * H, from * H, from * H + H);
    this.hz.copyWithin(to * H, from * H, from * H + H);
  }

  /** Line width for colour bucket b (emitters grow with age). */
  protected widthOf(_b: number): number { return this.size; }

  /** Alpha multiplier for particle i (emitters fade out with age). */
  protected alphaOf(_i: number): number { return 1; }

  draw(ctx: CanvasRenderingContext2D, P: Projector, dpr: number): void {
    const n = this.n;
    if (n === 0) return;
    // Counting sort by colour bucket.
    const B = this.palette.count;
    const starts = this.starts;
    starts.fill(0);
    for (let i = 0; i < n; i++) if (this.alive(i)) starts[this.bucket[i] + 1]++;
    for (let b = 0; b < B; b++) starts[b + 1] += starts[b];
    const fill = starts.slice(0, B); // write cursors (B ≤ 12, tiny)
    for (let i = 0; i < n; i++) if (this.alive(i)) this.order[fill[this.bucket[i]]++] = i;

    const H = this.hist;
    const bands = Math.min(BANDS, H);
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    ctx.lineWidth = this.size * dpr;
    for (let band = 0; band < bands; band++) {
      // band 0 = oldest. Samples are counted back from the head: age a = 0 is the live
      // position, a = 1..H-1 are history samples (newest first).
      const aHi = Math.round(((bands - band) / bands) * H); // older end (exclusive of drawing past)
      const aLo = Math.round(((bands - band - 1) / bands) * H);
      ctx.globalAlpha = this.opacity * ((band + 1) / bands);
      for (let b = 0; b < B; b++) {
        const s0 = starts[b], s1 = starts[b + 1];
        if (s0 === s1) continue;
        ctx.strokeStyle = this.palette.styles[b];
        ctx.lineWidth = this.widthOf(b) * dpr;
        ctx.beginPath();
        for (let o = s0; o < s1; o++) {
          const i = this.order[o];
          const a = this.alphaOf(i);
          if (a <= 0.02) continue;
          const have = this.filled[i]; // history samples available
          const end = Math.min(aHi, have);
          if (end <= aLo && !(aLo === 0)) continue;
          let started = false;
          for (let age = Math.min(end, have); age >= aLo; age--) {
            let x: number, z: number;
            if (age === 0) { x = this.px[i]; z = this.pz[i]; }
            else {
              const k = i * H + ((this.ring - (age - 1) + H) % H);
              x = this.hx[k]; z = this.hz[k];
            }
            if (!P.to(x, z)) { started = false; continue; }
            if (!started) { ctx.moveTo(P.x, P.y); started = true; }
            else ctx.lineTo(P.x, P.y);
          }
          // A lone head point (no history yet) still shows as a dot.
          if (started && have === 0 && band === bands - 1) ctx.lineTo(P.x + 0.01, P.y);
        }
        ctx.stroke();
      }
    }
    if (this.glow) {
      ctx.globalCompositeOperation = 'lighter';
      ctx.globalAlpha = this.opacity * 0.22;
      for (let b = 0; b < B; b++) {
        const s0 = starts[b], s1 = starts[b + 1];
        if (s0 === s1) continue;
        ctx.strokeStyle = this.palette.styles[b];
        ctx.lineWidth = this.widthOf(b) * dpr * 3.2;
        ctx.beginPath();
        for (let o = s0; o < s1; o++) {
          const i = this.order[o];
          if (!P.to(this.px[i], this.pz[i])) continue;
          ctx.moveTo(P.x, P.y);
          ctx.lineTo(P.x + 0.01, P.y);
        }
        ctx.stroke();
      }
      ctx.globalCompositeOperation = 'source-over';
    }
    ctx.globalAlpha = 1;
  }

  protected alive(_i: number): boolean { return true; }
}

// ---------------------------------------------------------------- field

class FieldSim extends Sim {
  private f: FieldEffect;
  private readonly cw: number;
  private readonly ch: number;
  private readonly u: Float32Array;
  private readonly v: Float32Array;
  // visible part of the field this frame
  private vx0 = 0; private vx1 = 0; private vz0 = 0; private vz1 = 0;

  constructor(e: FieldEffect) {
    super(e, FIELD_CAP, '#e8f5ec', 1.4, 10);
    this.f = e;
    this.cw = (e.max.x - e.min.x) / e.cols;
    this.ch = (e.max.z - e.min.z) / e.rows;
    this.u = Float32Array.from(e.u);
    this.v = Float32Array.from(e.v);
  }

  /** Bilinear velocity at (x, z) into out[0..1]. */
  private vel(x: number, z: number, out: Float32Array): void {
    const f = this.f;
    let gx = (x - f.min.x) / this.cw - 0.5;
    let gz = (z - f.min.z) / this.ch - 0.5;
    gx = gx < 0 ? 0 : gx > f.cols - 1 ? f.cols - 1 : gx;
    gz = gz < 0 ? 0 : gz > f.rows - 1 ? f.rows - 1 : gz;
    const c0 = Math.min(f.cols - 2, gx | 0), r0 = Math.min(f.rows - 2, gz | 0);
    const tx = gx - c0, tz = gz - r0;
    const i00 = r0 * f.cols + c0, i10 = i00 + 1, i01 = i00 + f.cols, i11 = i01 + 1;
    const u = this.u, v = this.v;
    out[0] = (u[i00] * (1 - tx) + u[i10] * tx) * (1 - tz) + (u[i01] * (1 - tx) + u[i11] * tx) * tz;
    out[1] = (v[i00] * (1 - tx) + v[i10] * tx) * (1 - tz) + (v[i01] * (1 - tx) + v[i11] * tx) * tz;
  }

  /** Same grid and look: take the new velocities and keep the particles (live wind updates). */
  tryUpdate(e: Effect): boolean {
    const o = this.f;
    if (e.type !== 'field' || e.cols !== o.cols || e.rows !== o.rows || e.min.x !== o.min.x || e.min.z !== o.min.z
      || e.max.x !== o.max.x || e.max.z !== o.max.z || JSON.stringify(e.look ?? {}) !== JSON.stringify(o.look ?? {})) return false;
    this.u.set(e.u);
    this.v.set(e.v);
    this.f = e;
    return true;
  }

  private spawn(i: number): void {
    this.px[i] = this.vx0 + Math.random() * (this.vx1 - this.vx0);
    this.pz[i] = this.vz0 + Math.random() * (this.vz1 - this.vz0);
    this.age[i] = 0;
    // Staggered lifetimes so particles don't all respawn in step.
    this.life[i] = 1.5 + Math.random() * 3.5;
    this.resetTrail(i);
  }

  private readonly tmp = new Float32Array(2);

  step(dt: number, fr: Frame): boolean {
    const f = this.f, b = fr.bounds;
    this.vx0 = Math.max(f.min.x, b.minX); this.vx1 = Math.min(f.max.x, b.maxX);
    this.vz0 = Math.max(f.min.z, b.minZ); this.vz1 = Math.min(f.max.z, b.maxZ);
    if (this.vx1 <= this.vx0 || this.vz1 <= this.vz0) { this.n = 0; return false; }
    // Particle count follows the on-screen share of the field.
    const share = ((this.vx1 - this.vx0) * (this.vz1 - this.vz0)) /
      Math.max(1, (b.maxX - b.minX) * (b.maxZ - b.minZ));
    const want = Math.min(this.cap, Math.round(1800 * share * this.density * fr.budget));
    if (want > this.n) { for (let i = this.n; i < want; i++) { this.spawn(i); this.age[i] = Math.random() * this.life[i]; } }
    this.n = want;
    const k = dt * this.speedScale * fr.zoomComp;
    const out = this.tmp;
    for (let i = 0; i < this.n; i++) {
      this.vel(this.px[i], this.pz[i], out);
      this.px[i] += out[0] * k;
      this.pz[i] += out[1] * k;
      this.bucket[i] = this.palette.bucket(Math.hypot(out[0], out[1]));
      this.age[i] += dt;
      const x = this.px[i], z = this.pz[i];
      if (this.age[i] > this.life[i] || x < this.vx0 || x > this.vx1 || z < this.vz0 || z > this.vz1) this.spawn(i);
    }
    this.sample(dt);
    return true;
  }
}

// ---------------------------------------------------------------- emitter

class EmitterSim extends Sim {
  private readonly e: EmitterEffect;
  private readonly vx: Float32Array;
  private readonly vz: Float32Array;
  private next = 0;
  private spawnAcc = 0;
  private readonly reach: number;

  constructor(e: EmitterEffect) {
    const life = e.lifetime ?? 2;
    super(e, Math.max(1, Math.min(EMITTER_CAP, Math.ceil(e.rate * life * 1.1) + 1)), '#cfd8d2', 3, 0);
    this.e = e;
    this.vx = new Float32Array(this.cap);
    this.vz = new Float32Array(this.cap);
    const sp = ((e.speed ?? 4) + (e.speed_jitter ?? 0)) * this.speedScale;
    const dr = Math.hypot(e.drift?.[0] ?? 0, e.drift?.[1] ?? 0) * this.speedScale;
    this.reach = (e.radius ?? 0) + sp * life + 0.5 * dr * life * life + 8;
    this.n = this.cap;
    this.age.fill(1e9); // all slots start dead
    this.life.fill(1);
  }

  protected alive(i: number): boolean { return this.age[i] < this.life[i]; }

  /** Particles swell as they age (smoke billows, sparks bloom). Buckets follow age. */
  protected widthOf(b: number): number {
    return this.palette.count > 1 ? this.size * (0.7 + 1.6 * (b / (BUCKETS - 1))) : this.size;
  }

  protected alphaOf(i: number): number {
    // Without a ramp, fade out over the last quarter of life.
    if (this.palette.count > 1) return 1;
    const t = this.age[i] / this.life[i];
    return t > 0.75 ? (1 - t) * 4 : 1;
  }

  step(dt: number, fr: Frame): boolean {
    const e = this.e, b = fr.bounds, p = e.pos;
    if (p.x + this.reach < b.minX || p.x - this.reach > b.maxX || p.z + this.reach < b.minZ || p.z - this.reach > b.maxZ) {
      this.spawnAcc = 0;
      return false;
    }
    const life = e.lifetime ?? 2;
    const rate = e.rate * Math.min(1, this.density * fr.budget);
    this.spawnAcc += rate * dt;
    const dir = ((e.direction ?? 0) * Math.PI) / 180;
    const spread = ((e.spread ?? 360) * Math.PI) / 180;
    const ss = this.speedScale;
    while (this.spawnAcc >= 1) {
      this.spawnAcc -= 1;
      const i = this.next;
      this.next = (this.next + 1) % this.cap;
      const r = (e.radius ?? 0) * Math.sqrt(Math.random());
      const ra = Math.random() * TAU;
      this.px[i] = p.x + Math.cos(ra) * r;
      this.pz[i] = p.z + Math.sin(ra) * r;
      const a = dir + (Math.random() - 0.5) * spread;
      const s = Math.max(0, (e.speed ?? 4) + (Math.random() * 2 - 1) * (e.speed_jitter ?? 0)) * ss;
      this.vx[i] = Math.cos(a) * s;
      this.vz[i] = Math.sin(a) * s;
      this.age[i] = 0;
      this.life[i] = life * (0.85 + Math.random() * 0.3);
      this.resetTrail(i);
    }
    const ax = (e.drift?.[0] ?? 0) * ss, az = (e.drift?.[1] ?? 0) * ss;
    for (let i = 0; i < this.n; i++) {
      if (this.age[i] >= this.life[i]) continue;
      this.vx[i] += ax * dt; this.vz[i] += az * dt;
      this.px[i] += this.vx[i] * dt; this.pz[i] += this.vz[i] * dt;
      this.age[i] += dt;
      this.bucket[i] = this.palette.bucket(this.age[i] / this.life[i]);
    }
    this.sample(dt);
    return true;
  }
}

// ---------------------------------------------------------------- path

class PathSim extends Sim {
  private readonly e: PathEffect;
  private readonly xs: Float64Array;
  private readonly zs: Float64Array;
  /** Cumulative length at each vertex. */
  private readonly cum: Float64Array;
  private readonly len: number;
  private readonly bx0: number; private readonly bx1: number;
  private readonly bz0: number; private readonly bz1: number;
  private offset = 0;
  private readonly lanes: number;
  /** Particle direction per slot: +1 forward, -1 backward. */
  private readonly sign: Int8Array;
  private readonly at: Float64Array;

  constructor(e: PathEffect) {
    super(e, PATH_CAP, '#ffb224', 3, 4);
    this.e = e;
    const pts: Pos[] = e.closed ? [...e.points, e.points[0]] : e.points;
    this.xs = Float64Array.from(pts, p => p.x);
    this.zs = Float64Array.from(pts, p => p.z);
    this.cum = new Float64Array(pts.length);
    for (let i = 1; i < pts.length; i++) {
      this.cum[i] = this.cum[i - 1] + Math.hypot(this.xs[i] - this.xs[i - 1], this.zs[i] - this.zs[i - 1]);
    }
    this.len = this.cum[pts.length - 1];
    let x0 = Infinity, x1 = -Infinity, z0 = Infinity, z1 = -Infinity;
    for (const p of pts) { x0 = Math.min(x0, p.x); x1 = Math.max(x1, p.x); z0 = Math.min(z0, p.z); z1 = Math.max(z1, p.z); }
    this.bx0 = x0; this.bx1 = x1; this.bz0 = z0; this.bz1 = z1;
    this.lanes = e.both_ways ? 2 : 1;
    this.sign = new Int8Array(this.cap);
    this.at = new Float64Array(this.cap);
  }

  /** Position at arc length s (wrapped) into out. */
  private pointAt(s: number, out: Float64Array): void {
    const L = this.len;
    s = ((s % L) + L) % L;
    const cum = this.cum;
    let lo = 0, hi = cum.length - 1;
    while (hi - lo > 1) { const mid = (lo + hi) >> 1; if (cum[mid] <= s) lo = mid; else hi = mid; }
    const seg = cum[hi] - cum[lo];
    const t = seg > 0 ? (s - cum[lo]) / seg : 0;
    out[0] = this.xs[lo] + (this.xs[hi] - this.xs[lo]) * t;
    out[1] = this.zs[lo] + (this.zs[hi] - this.zs[lo]) * t;
  }

  private readonly tmp = new Float64Array(2);

  step(dt: number, fr: Frame): boolean {
    const b = fr.bounds;
    if (this.len <= 0 || this.bx1 < b.minX || this.bx0 > b.maxX || this.bz1 < b.minZ || this.bz0 > b.maxZ) {
      this.n = 0;
      return false;
    }
    const e = this.e;
    const v = (e.speed ?? 4) * this.speedScale * (e.reverse ? -1 : 1);
    this.offset += v * dt;
    const per = Math.max(1, Math.min(Math.floor(this.cap / this.lanes),
      Math.floor((this.len / (e.spacing ?? 24)) * this.density * Math.min(1, fr.budget))));
    const spacing = this.len / per;
    const H = this.hist;
    // Trail samples at least 3 px apart on screen, so trails stay visible when slow or zoomed out.
    const step = Math.max(Math.abs(v) * SAMPLE_DT, 3 / fr.cam.scale);
    const out = this.tmp;
    let n = 0;
    for (let lane = 0; lane < this.lanes; lane++) {
      const sg = lane === 0 ? 1 : -1;
      const base = lane === 0 ? this.offset : -this.offset + spacing / 2;
      for (let k = 0; k < per; k++) {
        const s = base + k * spacing;
        this.pointAt(s, out);
        const x = out[0], z = out[1];
        const m = 4 + step * H;
        if (x < b.minX - m || x > b.maxX + m || z < b.minZ - m || z > b.maxZ + m) continue;
        this.px[n] = x; this.pz[n] = z;
        this.at[n] = s; this.sign[n] = sg;
        const frac = ((((s % this.len) + this.len) % this.len) / this.len);
        this.bucket[n] = this.palette.bucket(frac);
        // History is exact: sample backwards along the path.
        const back = -Math.sign(v || 1) * sg * step;
        for (let a = 1; a < H; a++) {
          this.pointAt(s + back * a, out);
          const kk = n * H + ((this.ring - (a - 1) + H) % H);
          this.hx[kk] = out[0]; this.hz[kk] = out[1];
        }
        this.filled[n] = H - 1;
        n++;
      }
    }
    this.n = n;
    return n > 0;
  }
}

// ---------------------------------------------------------------- layer

const HIDDEN_KEY = 'vibemap.effects.visible';

/** All effects of the current world on one canvas. */
export class ParticleLayer {
  private ctx: CanvasRenderingContext2D;
  private sims = new Map<string, Sim>();
  private effects = new Map<string, Effect>();
  private overrides: Record<string, boolean> = {};
  private P = new Projector();
  private dpr = 1;
  private w = 0;
  private h = 0;
  private drewLast = false;
  quality: ParticleQuality = 'full';
  world = '';
  onListChange: (() => void) | null = null;

  constructor(private canvas: HTMLCanvasElement) {
    this.ctx = canvas.getContext('2d')!;
    try { this.overrides = JSON.parse(localStorage.getItem(HIDDEN_KEY) ?? '{}') ?? {}; } catch { this.overrides = {}; }
  }

  resize(w: number, h: number, dpr: number): void {
    this.w = w; this.h = h; this.dpr = dpr;
    this.canvas.width = Math.round(w * dpr);
    this.canvas.height = Math.round(h * dpr);
  }

  /** Replaces the effect set (world switch / resync). */
  setEffects(list: Effect[]): void {
    this.effects.clear();
    this.sims.clear();
    for (const e of list) if (e.world === this.world) this.effects.set(e.id, e);
    this.onListChange?.();
  }

  upsert(e: Effect): void {
    if (e.world !== this.world) { this.remove(e.id); return; }
    const known = this.effects.has(e.id);
    this.effects.set(e.id, e);
    const sim = this.sims.get(e.id);
    if (!(sim instanceof FieldSim && sim.tryUpdate(e))) this.sims.delete(e.id); // rebuilt lazily
    if (!known) this.onListChange?.();
  }

  remove(id: string): void {
    if (this.effects.delete(id)) { this.sims.delete(id); this.onListChange?.(); }
  }

  list(): Effect[] { return [...this.effects.values()]; }

  isVisible(e: Effect): boolean {
    const o = this.overrides[e.id];
    return o ?? (e.default_visible !== false);
  }

  setVisible(id: string, on: boolean): void {
    const e = this.effects.get(id);
    if (!e) return;
    if (on === (e.default_visible !== false)) delete this.overrides[id]; else this.overrides[id] = on;
    try { localStorage.setItem(HIDDEN_KEY, JSON.stringify(this.overrides)); } catch { /* blocked */ }
    if (!on) this.sims.delete(id);
  }

  private sim(e: Effect): Sim {
    let s = this.sims.get(e.id);
    if (!s) {
      s = e.type === 'field' ? new FieldSim(e) : e.type === 'emitter' ? new EmitterSim(e) : new PathSim(e);
      this.sims.set(e.id, s);
    }
    return s;
  }

  /** Steps and draws every visible effect. Cheap no-op when there is nothing to show. */
  frame(dt: number, cam: Camera): void {
    const ctx = this.ctx;
    const any = this.quality !== 'off' && this.effects.size > 0;
    if (!any) {
      if (this.drewLast) { ctx.setTransform(1, 0, 0, 1, 0, 0); ctx.clearRect(0, 0, this.canvas.width, this.canvas.height); this.drewLast = false; }
      return;
    }
    dt = Math.min(dt, 0.05);
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, this.canvas.width, this.canvas.height);
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    this.P.begin(cam);
    const fr: Frame = {
      cam,
      bounds: cam.groundBounds(16, cam.mode3d ? cam.viewDistance || 0 : 0),
      // Screen area in megapixels keeps density per pixel steady; 3D projects every point
      // through the camera, so it gets a smaller budget.
      budget: (this.quality === 'low' ? 0.45 : 1) * Math.min(1.6, (this.w * this.h) / 1.4e6) * (cam.mode3d ? 0.55 : 1),
      zoomComp: Math.min(160, Math.max(0.02, 2.5 / cam.scale))
    };
    let drew = false;
    for (const e of this.effects.values()) {
      if (!this.isVisible(e)) continue;
      const s = this.sim(e);
      if (!s.inZoom(cam)) continue;
      if (!s.step(dt, fr)) continue;
      // Draw at 1:1 CSS pixels; size is in CSS px so dpr is folded into the transform.
      s.draw(ctx, this.P, 1);
      drew = true;
    }
    this.drewLast = drew;
  }
}
