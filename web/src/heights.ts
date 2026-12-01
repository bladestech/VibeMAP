// Height-tile pyramid: 16-bit samples (v = height − min_y + 1, 0 = no data).
// Full-resolution data feeds the GPU (R16UI); a 64² CPU copy serves bilinear
// sampling for the camera, marker placement and occlusion tests.

export type HeightLoader = (world: string, lod: number, tx: number, tz: number) => Promise<Uint16Array | null>;

export interface HeightTile {
  key: string;
  world: string; lod: number; tx: number; tz: number;
  state: 'loading' | 'ready' | 'missing';
  full: Uint16Array | null;
  small: Uint16Array | null;
  size: number;
  tex: WebGLTexture | null;
  lastUsed: number;
}

const SMALL = 64;
const MAX_TILES = 300;
const MAX_CONCURRENT = 8;
const DEFAULT_HEIGHT = 62;

export class HeightField {
  private loader: HeightLoader;
  private cache = new Map<string, HeightTile>();
  private queue: { world: string; lod: number; tx: number; tz: number; key: string; prio: number }[] = [];
  private active = 0;
  private minYs = new Map<string, number>();
  // Tiles touched this frame / last frame are never evicted (live-frame protection).
  private usedNow = new Set<string>();
  private usedPrev = new Set<string>();
  private evictCount = 0;
  private reqCount = 0;
  private statWindow = 0;
  evictedPerSec = 0;
  requestsPerSec = 0;
  gl: WebGL2RenderingContext | null = null;
  tileSize = 512;
  maxLod = 6;
  pending = 0;
  lastChange = 0;

  constructor(loader: HeightLoader) { this.loader = loader; }

  setMinY(world: string, minY: number): void { this.minYs.set(world, minY); }
  minY(world: string): number { return this.minYs.get(world) ?? -64; }

  private key(world: string, lod: number, tx: number, tz: number): string {
    return `${world}/${lod}/${tx}/${tz}`;
  }

  peek(world: string, lod: number, tx: number, tz: number): HeightTile | null {
    return this.cache.get(this.key(world, lod, tx, tz)) ?? null;
  }

  /** Start a new frame: rotate the live-tile protection window. */
  beginFrame(): void {
    const old = this.usedPrev;
    this.usedPrev = this.usedNow;
    this.usedNow = old;
    this.usedNow.clear();
  }

  request(world: string, lod: number, tx: number, tz: number, now: number, prio = 0): HeightTile | null {
    if (lod < 0 || lod > this.maxLod) return null;
    const key = this.key(world, lod, tx, tz);
    this.usedNow.add(key);
    let e = this.cache.get(key);
    if (e) { e.lastUsed = now; return e; }
    e = { key, world, lod, tx, tz, state: 'loading', full: null, small: null, size: this.tileSize, tex: null, lastUsed: now };
    this.cache.set(key, e);
    this.queue.push({ world, lod, tx, tz, key, prio });
    this.pending++;
    this.pump();
    return e;
  }

  /** Drop queued/in-flight jobs for tiles no longer wanted this frame. */
  cancelUnwanted(): void {
    const keep = (k: string): boolean => this.usedNow.has(k) || this.usedPrev.has(k);
    const dropped = new Set<string>();
    if (this.queue.length) {
      this.queue = this.queue.filter(j => {
        if (keep(j.key)) return true;
        dropped.add(j.key);
        return false;
      });
    }
    for (const [key, t] of this.cache) {
      if (t.state !== 'loading' || keep(key)) continue;
      this.dispose(t);
      this.cache.delete(key);
      // Queued jobs never run their finally; in-flight ones still decrement pending.
      if (dropped.has(key)) this.pending--;
    }
  }

  private pump(): void {
    while (this.active < MAX_CONCURRENT && this.queue.length > 0) {
      // Near-first: pick the lowest-priority-value job (distance to camera).
      let bi = 0;
      for (let i = 1; i < this.queue.length; i++) {
        if (this.queue[i].prio < this.queue[bi].prio) bi = i;
      }
      const job = this.queue.splice(bi, 1)[0];
      this.active++;
      this.reqCount++;
      this.loader(job.world, job.lod, job.tx, job.tz)
        .then(data => this.arrive(job.key, data))
        .catch(() => this.arrive(job.key, null))
        .finally(() => { this.active--; this.pending--; this.pump(); });
    }
  }

  private arrive(key: string, data: Uint16Array | null): void {
    const e = this.cache.get(key);
    if (!e) return;
    if (!data || data.length !== e.size * e.size) { e.state = 'missing'; return; }
    e.full = data;
    e.small = downsample(data, e.size);
    e.state = 'ready';
    this.lastChange = performance.now();
    this.evict();
  }

  /** Nearest ready ancestor with the UV quadrant transform to reach the child.
   *  Higher lod is coarser: the parent of (lod,tx,tz) is (lod+1, tx>>1, tz>>1). */
  ancestor(world: string, lod: number, tx: number, tz: number): { tile: HeightTile; u: number; v: number; s: number } | null {
    let l = lod + 1, x = tx >> 1, z = tz >> 1;
    let u = (tx & 1) * 0.5, v = (tz & 1) * 0.5, s = 0.5;
    while (l <= this.maxLod) {
      const t = this.peek(world, l, x, z);
      if (t && t.state === 'ready') { this.usedNow.add(t.key); return { tile: t, u, v, s }; }
      // Ascend one level: the child region shrinks into this tile's quadrant.
      u = (x & 1) * 0.5 + u * 0.5; v = (z & 1) * 0.5 + v * 0.5; s *= 0.5;
      l++; x >>= 1; z >>= 1;
    }
    return null;
  }

  /** Bilinear terrain height in blocks at a world column; finest ready lod wins. */
  sample(world: string, x: number, z: number): number {
    const minY = this.minY(world);
    for (let lod = 0; lod <= this.maxLod; lod++) {
      const span = this.tileSize * (1 << lod);
      const tx = Math.floor(x / span), tz = Math.floor(z / span);
      const t = this.peek(world, lod, tx, tz);
      if (!t || t.state !== 'ready' || !t.small) continue;
      this.usedNow.add(t.key);
      const u = ((x - tx * span) / span) * SMALL - 0.5;
      const v = ((z - tz * span) / span) * SMALL - 0.5;
      const x0 = Math.floor(u), y0 = Math.floor(v);
      const fx = u - x0, fy = v - y0;
      const at = (ix: number, iy: number): number => {
        const cx = Math.min(SMALL - 1, Math.max(0, ix));
        const cy = Math.min(SMALL - 1, Math.max(0, iy));
        const s = t.small![cy * SMALL + cx];
        return s > 0 ? s - 1 + minY : minY - 1;
      };
      const a = at(x0, y0), b = at(x0 + 1, y0), c = at(x0, y0 + 1), d = at(x0 + 1, y0 + 1);
      return (a + (b - a) * fx) + ((c + (d - c) * fx) - (a + (b - a) * fx)) * fy;
    }
    return DEFAULT_HEIGHT;
  }

  /** True once any height tile of the world is decoded. */
  ready(world: string): boolean {
    for (const t of this.cache.values()) if (t.world === world && t.state === 'ready') return true;
    return false;
  }

  /** Upload full-res samples as R16UI (NEAREST; shaders do manual bilinear). */
  upload(tile: HeightTile): WebGLTexture | null {
    const gl = this.gl;
    if (!gl || !tile.full) return tile.tex;
    if (tile.tex) return tile.tex;
    const tex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 2);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.R16UI, tile.size, tile.size, 0, gl.RED_INTEGER, gl.UNSIGNED_SHORT, tile.full);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 4);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    tile.tex = tex;
    tile.full = null;
    return tex;
  }

  clearWorld(world: string): void {
    for (const [key, t] of this.cache) {
      if (t.world === world) { this.dispose(t); this.cache.delete(key); }
    }
  }

  private dispose(t: HeightTile): void {
    if (t.tex && this.gl) this.gl.deleteTexture(t.tex);
    t.tex = null; t.full = null; t.small = null;
  }

  private evict(): void {
    if (this.cache.size <= MAX_TILES) return;
    const candidates = [...this.cache.values()]
      .filter(t => t.state !== 'loading' && !this.usedNow.has(t.key) && !this.usedPrev.has(t.key))
      .sort((a, b) => a.lastUsed - b.lastUsed);
    let excess = this.cache.size - MAX_TILES;
    for (const t of candidates) {
      if (excess <= 0) break;
      this.dispose(t);
      this.cache.delete(t.key);
      this.evictCount++;
      excess--;
    }
  }

  loadingCount(): number {
    let n = 0;
    for (const t of this.cache.values()) if (t.state === 'loading') n++;
    return n;
  }

  get cachedCount(): number { return this.cache.size; }

  /** Roll the per-second rate window (called by the debug HUD). */
  sampleRates(now: number): void {
    const dt = now - this.statWindow;
    if (dt >= 1000) {
      this.evictedPerSec = Math.round(this.evictCount * 1000 / dt);
      this.requestsPerSec = Math.round(this.reqCount * 1000 / dt);
      this.evictCount = 0;
      this.reqCount = 0;
      this.statWindow = now;
    }
  }
}

function downsample(full: Uint16Array, size: number): Uint16Array {
  const f = size / SMALL;
  const out = new Uint16Array(SMALL * SMALL);
  for (let sy = 0; sy < SMALL; sy++) {
    for (let sx = 0; sx < SMALL; sx++) {
      let sum = 0, n = 0;
      for (let y = sy * f; y < (sy + 1) * f; y += 2) {
        for (let x = sx * f; x < (sx + 1) * f; x += 2) {
          const v = full[y * size + x];
          if (v > 0) { sum += v; n++; }
        }
      }
      out[sy * SMALL + sx] = n ? Math.round(sum / n) : 0;
    }
  }
  return out;
}