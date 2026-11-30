import type { Camera } from './camera';
import { clamp, prefersReducedMotion } from './util';

export type TileImage = ImageBitmap | HTMLImageElement | HTMLCanvasElement;
export type TileLoader = (world: string, lod: number, tx: number, tz: number, version: number) => Promise<TileImage | null>;
export type BoundsFn = (world: string) => [number, number, number, number] | null;

interface TileEntry {
  key: string;
  world: string; lod: number; tx: number; tz: number;
  state: 'loading' | 'ready' | 'missing';
  tex: WebGLTexture | null;
  img: TileImage | null;
  born: number;
  prevTex: WebGLTexture | null;
  prevImg: TileImage | null;
  prevBorn: number;
  version: number;
  lastUsed: number;
}

const FADE_MS = 260;
const REFRESH_FADE_MS = 420;
const MAX_TILES = 340;
const MAX_CONCURRENT = 10;

const VERT = `#version 300 es
in vec2 aPos;
uniform vec4 uRect;
uniform vec2 uRes;
out vec2 vUv;
void main() {
  vec2 p = uRect.xy + aPos * uRect.zw;
  gl_Position = vec4(p / uRes * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
  vUv = aPos;
}`;

const FRAG = `#version 300 es
precision mediump float;
uniform sampler2D uTex;
uniform float uAlpha;
in vec2 vUv;
out vec4 outColor;
void main() {
  outColor = texture(uTex, vUv) * uAlpha;
}`;

/**
 * WebGL2 tile renderer (canvas-2d fallback). Tiles crossfade in, a scaled parent
 * lod stands in until children arrive, and SSE-invalidated tiles crossfade from
 * the old image to the new one. Zoomed past lod 0, sampling is nearest-neighbour.
 */
export class TileRenderer {
  readonly mode: 'webgl2' | 'canvas2d';
  private canvas: HTMLCanvasElement;
  private gl: WebGL2RenderingContext | null = null;
  private ctx: CanvasRenderingContext2D | null = null;
  private program: WebGLProgram | null = null;
  private uRect: WebGLUniformLocation | null = null;
  private uRes: WebGLUniformLocation | null = null;
  private uAlpha: WebGLUniformLocation | null = null;
  private cache = new Map<string, TileEntry>();
  private queue: { world: string; lod: number; tx: number; tz: number; version: number; key: string }[] = [];
  private active = 0;
  private versions = new Map<string, number>();
  private drawn = new Set<string>();
  private dpr = 1;
  private reduced = prefersReducedMotion();
  private loader: TileLoader;
  private boundsFn: BoundsFn;
  maxLod = 6;
  tileSize = 512;
  onFirstTile: (() => void) | null = null;
  private firstTileFired = false;
  pending = 0;
  /** Timestamp of the last tile arrival/invalidation (drives redraws during fades). */
  lastChange = 0;

  constructor(canvas: HTMLCanvasElement, loader: TileLoader, boundsFn: BoundsFn) {
    this.canvas = canvas;
    this.loader = loader;
    this.boundsFn = boundsFn;
    const gl = canvas.getContext('webgl2', {
      alpha: true, antialias: false, depth: false, stencil: false,
      premultipliedAlpha: true, preserveDrawingBuffer: false, powerPreference: 'high-performance'
    });
    if (gl) {
      this.gl = gl;
      this.mode = 'webgl2';
      this.initGL(gl);
    } else {
      this.ctx = canvas.getContext('2d');
      this.mode = 'canvas2d';
    }
  }

  private initGL(gl: WebGL2RenderingContext): void {
    const compile = (type: number, src: string): WebGLShader => {
      const sh = gl.createShader(type)!;
      gl.shaderSource(sh, src); gl.compileShader(sh);
      if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
        throw new Error('shader: ' + gl.getShaderInfoLog(sh));
      }
      return sh;
    };
    const prog = gl.createProgram()!;
    gl.attachShader(prog, compile(gl.VERTEX_SHADER, VERT));
    gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, FRAG));
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
      throw new Error('link: ' + gl.getProgramInfoLog(prog));
    }
    this.program = prog;
    gl.useProgram(prog);
    const buf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]), gl.STATIC_DRAW);
    const loc = gl.getAttribLocation(prog, 'aPos');
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
    this.uRect = gl.getUniformLocation(prog, 'uRect');
    this.uRes = gl.getUniformLocation(prog, 'uRes');
    this.uAlpha = gl.getUniformLocation(prog, 'uAlpha');
    gl.uniform1i(gl.getUniformLocation(prog, 'uTex'), 0);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
    gl.clearColor(0, 0, 0, 0);
  }

  resize(cssW: number, cssH: number, dpr: number): void {
    this.dpr = dpr;
    const w = Math.max(1, Math.round(cssW * dpr)), h = Math.max(1, Math.round(cssH * dpr));
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w; this.canvas.height = h;
    }
  }

  private inBounds(world: string, lod: number, tx: number, tz: number): boolean {
    const b = this.boundsFn(world);
    if (!b) return true;
    const span = 1 << lod;
    return tx * span <= b[2] && (tx + 1) * span - 1 >= b[0] &&
           tz * span <= b[3] && (tz + 1) * span - 1 >= b[1];
  }

  private key(world: string, lod: number, tx: number, tz: number): string {
    return `${world}/${lod}/${tx}/${tz}`;
  }

  private request(world: string, lod: number, tx: number, tz: number, now: number): TileEntry | null {
    if (lod > this.maxLod || lod < 0) return null;
    const key = this.key(world, lod, tx, tz);
    let e = this.cache.get(key);
    if (e) { e.lastUsed = now; return e; }
    if (!this.inBounds(world, lod, tx, tz)) {
      e = this.blankEntry(key, world, lod, tx, tz, now);
      e.state = 'missing';
      this.cache.set(key, e);
      return e;
    }
    e = this.blankEntry(key, world, lod, tx, tz, now);
    e.state = 'loading';
    this.cache.set(key, e);
    const version = this.versions.get(world) ?? 0;
    e.version = version;
    this.queue.push({ world, lod, tx, tz, version, key });
    this.pending++;
    this.pump();
    return e;
  }

  private blankEntry(key: string, world: string, lod: number, tx: number, tz: number, now: number): TileEntry {
    return {
      key, world, lod, tx, tz, state: 'loading', tex: null, img: null, born: now,
      prevTex: null, prevImg: null, prevBorn: 0, version: 0, lastUsed: now
    };
  }

  private pump(): void {
    while (this.active < MAX_CONCURRENT && this.queue.length > 0) {
      const job = this.queue.shift()!;
      this.active++;
      this.loader(job.world, job.lod, job.tx, job.tz, job.version)
        .then(img => this.arrive(job.key, img, job.version))
        .catch(() => this.arrive(job.key, null, job.version))
        .finally(() => { this.active--; this.pending--; this.pump(); });
    }
  }

  private arrive(key: string, img: TileImage | null, version: number): void {
    const e = this.cache.get(key);
    if (!e) { this.closeImage(img); return; }
    const now = performance.now();
    if (!img) {
      if (e.state !== 'ready') e.state = 'missing';
      return;
    }
    if (e.state === 'ready' && (e.tex || e.img)) {
      // Refresh: keep old image underneath while the new one fades in.
      e.prevTex = e.tex; e.prevImg = e.img; e.prevBorn = now;
    }
    e.version = version;
    e.born = now;
    e.state = 'ready';
    this.lastChange = now;
    if (this.gl) {
      e.tex = this.upload(img);
      this.closeImage(img);
      e.img = null;
    } else {
      e.img = img;
    }
    if (!this.firstTileFired) {
      this.firstTileFired = true;
      this.onFirstTile?.();
    }
  }

  private closeImage(img: TileImage | null): void {
    if (img && typeof (img as ImageBitmap).close === 'function') (img as ImageBitmap).close();
  }

  private upload(img: TileImage): WebGLTexture | null {
    const gl = this.gl!;
    const tex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, img);
    gl.generateMipmap(gl.TEXTURE_2D);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return tex;
  }

  /** SSE `tiles` event: bump version and refresh cached tiles with a crossfade. */
  invalidate(world: string, tiles: [number, number, number][], version: number): void {
    this.versions.set(world, Math.max(version, this.versions.get(world) ?? 0));
    this.lastChange = performance.now();
    const now = performance.now();
    for (const [lod, tx, tz] of tiles) {
      const key = this.key(world, lod, tx, tz);
      const e = this.cache.get(key);
      if (!e || e.state === 'loading') continue;
      if (!this.inBounds(world, lod, tx, tz)) continue;
      e.state = 'loading';
      e.version = version;
      e.lastUsed = now;
      this.queue.push({ world, lod, tx, tz, version, key });
      this.pending++;
    }
    this.pump();
  }

  /** Drop every tile of a world (world switch keeps other worlds warm). */
  clearWorld(world: string): void {
    for (const [key, e] of this.cache) {
      if (e.world === world) { this.disposeEntry(e); this.cache.delete(key); }
    }
  }

  private disposeEntry(e: TileEntry): void {
    if (this.gl) {
      if (e.tex) this.gl.deleteTexture(e.tex);
      if (e.prevTex) this.gl.deleteTexture(e.prevTex);
    }
    this.closeImage(e.img); this.closeImage(e.prevImg);
    e.tex = null; e.prevTex = null; e.img = null; e.prevImg = null;
  }

  private alpha(e: TileEntry, now: number, dur: number): number {
    if (this.reduced) return 1;
    return clamp((now - e.born) / dur, 0, 1);
  }

  render(cam: Camera, now: number): void {
    const lod = clamp(Math.max(0, Math.round(-cam.zoom)), 0, this.maxLod);
    const s = cam.scale;
    const world = this.currentWorld;
    if (!world) return;
    const halfW = cam.width / 2 / s, halfH = cam.height / 2 / s;
    const minX = cam.cx - halfW, maxX = cam.cx + halfW;
    const minZ = cam.cz - halfH, maxZ = cam.cz + halfH;

    this.drawn.clear();
    if (this.gl) {
      const gl = this.gl;
      gl.viewport(0, 0, this.canvas.width, this.canvas.height);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.useProgram(this.program);
      gl.uniform2f(this.uRes, this.canvas.width, this.canvas.height);
    } else if (this.ctx) {
      this.ctx.setTransform(1, 0, 0, 1, 0, 0);
      this.ctx.clearRect(0, 0, this.canvas.width, this.canvas.height);
    }

    // Parent passes first (underneath), then the ideal lod on top.
    for (let L = Math.min(this.maxLod, lod + 2); L >= lod; L--) {
      const size = this.tileSize * (1 << L);
      const tx0 = Math.floor(minX / size), tx1 = Math.floor(maxX / size);
      const tz0 = Math.floor(minZ / size), tz1 = Math.floor(maxZ / size);
      for (let tz = tz0; tz <= tz1; tz++) {
        for (let tx = tx0; tx <= tx1; tx++) {
          const e = this.request(world, L, tx, tz, now);
          if (!e || e.state === 'missing') continue;
          if (L < lod && this.childrenCovered(world, L, tx, tz, now)) continue;
          if (e.state !== 'ready') continue;
          const sx = (tx * size - cam.cx) * s + cam.width / 2;
          const sy = (tz * size - cam.cz) * s + cam.height / 2;
          const sw = size * s, sh = size * s;
          const a = this.alpha(e, now, FADE_MS);
          if (e.prevTex || e.prevImg) {
            const pa = this.reduced ? 1 : clamp((now - e.prevBorn) / REFRESH_FADE_MS, 0, 1);
            this.drawTile(e.prevTex, e.prevImg, sx, sy, sw, sh, 1, s, L);
            this.drawTile(e.tex, e.img, sx, sy, sw, sh, a, s, L);
            if (pa >= 1) {
              if (this.gl && e.prevTex) this.gl.deleteTexture(e.prevTex);
              this.closeImage(e.prevImg);
              e.prevTex = null; e.prevImg = null;
            }
          } else {
            this.drawTile(e.tex, e.img, sx, sy, sw, sh, a, s, L);
          }
          this.drawn.add(e.key);
        }
      }
    }
    this.evict();
  }

  currentWorld: string | null = null;

  private childrenCovered(world: string, lod: number, tx: number, tz: number, now: number): boolean {
    for (let dz = 0; dz < 2; dz++) {
      for (let dx = 0; dx < 2; dx++) {
        const c = this.cache.get(this.key(world, lod + 1, tx * 2 + dx, tz * 2 + dz));
        if (!c || c.state !== 'ready' || this.alpha(c, now, FADE_MS) < 1) return false;
      }
    }
    return true;
  }

  private drawTile(
    tex: WebGLTexture | null, img: TileImage | null,
    sx: number, sy: number, sw: number, sh: number, alpha: number, scale: number, lod: number
  ): void {
    if (alpha <= 0.003) return;
    const d = this.dpr;
    if (this.gl && tex) {
      const gl = this.gl;
      gl.bindTexture(gl.TEXTURE_2D, tex);
      // Pixel-crisp magnification when zoomed past lod 0; smooth otherwise.
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, lod === 0 && scale > 1.02 ? gl.NEAREST : gl.LINEAR);
      gl.uniform4f(this.uRect, sx * d, sy * d, sw * d, sh * d);
      gl.uniform1f(this.uAlpha, alpha);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    } else if (this.ctx && img) {
      const ctx = this.ctx;
      ctx.globalAlpha = alpha;
      ctx.imageSmoothingEnabled = !(lod === 0 && scale > 1.02);
      ctx.drawImage(img, sx * d, sy * d, sw * d, sh * d);
      ctx.globalAlpha = 1;
    }
  }

  private evict(): void {
    if (this.cache.size <= MAX_TILES) return;
    const candidates: TileEntry[] = [];
    for (const e of this.cache.values()) {
      if (!this.drawn.has(e.key) && e.state !== 'loading') candidates.push(e);
    }
    candidates.sort((a, b) => a.lastUsed - b.lastUsed);
    let excess = this.cache.size - MAX_TILES;
    for (const e of candidates) {
      if (excess <= 0) break;
      this.disposeEntry(e);
      this.cache.delete(e.key);
      excess--;
    }
  }

  dispose(): void {
    for (const e of this.cache.values()) this.disposeEntry(e);
    this.cache.clear();
  }
}