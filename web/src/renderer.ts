import type { Camera } from './camera';
import type { HeightField, HeightTile } from './heights';
import { clamp, prefersReducedMotion } from './util';
import { skyForSun, sunDir } from './sun';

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
const GRIDS = [16, 32, 64, 128, 256];
/** Selection budget per frame, placeholders included; the far field coarsens to fit. */
const FRAME_BUDGET = 160;
const LOD_TINTS: [number, number, number][] = [
  [1.00, 0.32, 0.30], [1.00, 0.62, 0.22], [0.98, 0.92, 0.30], [0.42, 0.88, 0.38],
  [0.30, 0.82, 0.95], [0.42, 0.52, 1.00], [0.82, 0.46, 1.00]
];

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
uniform vec3 uTint;
uniform float uTintOn;
in vec2 vUv;
out vec4 outColor;
void main() {
  outColor = texture(uTex, vUv) * uAlpha;
  outColor.rgb = mix(outColor.rgb, uTint * outColor.a, uTintOn);
}`;

// Manual bilinear on an R16UI height texture (integer textures can't filter).
const HGT_FN = `
uniform highp usampler2D uHeight;
uniform vec4 uHRect;
uniform float uHSize;
float hgt(vec2 uv) {
  vec2 st = (uHRect.xy + uv * uHRect.zw) * uHSize - 0.5;
  vec2 fl = floor(st);
  ivec2 i = ivec2(fl);
  vec2 f = st - fl;
  ivec2 mx = ivec2(int(uHSize) - 1);
  ivec2 z = ivec2(0);
  float a = float(texelFetch(uHeight, clamp(i, z, mx), 0).r);
  float b = float(texelFetch(uHeight, clamp(i + ivec2(1, 0), z, mx), 0).r);
  float c = float(texelFetch(uHeight, clamp(i + ivec2(0, 1), z, mx), 0).r);
  float d = float(texelFetch(uHeight, clamp(i + ivec2(1, 1), z, mx), 0).r);
  return mix(mix(a, b, f.x), mix(c, d, f.y), f.y);
}
vec3 heightNormal(vec2 uv, float exag, float blockSpan) {
  float e = 1.0 / uHSize;
  float hl = hgt(uv - vec2(e, 0.0)), hr = hgt(uv + vec2(e, 0.0));
  float hd = hgt(uv - vec2(0.0, e)), hu = hgt(uv + vec2(0.0, e));
  float k = exag / (2.0 * blockSpan);
  return normalize(vec3((hl - hr) * k, 1.0, (hd - hu) * k));
}`;

const RELIEF_FRAG = `#version 300 es
precision highp float;
uniform sampler2D uTex;
uniform float uAlpha;
uniform float uExag;
uniform float uBlockSpan;
uniform vec3 uSunDir;
uniform vec3 uLight;
uniform float uAmbient;
uniform vec3 uTint;
uniform float uTintOn;
in vec2 vUv;
out vec4 outColor;
${HGT_FN}
void main() {
  vec4 base = texture(uTex, vUv);
  vec3 n = heightNormal(vUv, uExag, uBlockSpan);
  float diff = max(dot(n, uSunDir), 0.0);
  // Hillshade relative to flat ground: flat terrain keeps its exact tile colour, slopes
  // facing the sun brighten and slopes facing away darken. (Multiplying by the raw 3D
  // lighting lifted flat ground ~15% and tinted it: the map looked overexposed.)
  float flatLit = uAmbient + max(uSunDir.y, 0.05);
  float shade = clamp((uAmbient + diff) / flatLit, 0.45, 1.3);
  vec3 lit = base.rgb * shade;
  outColor = vec4(lit * uAlpha, base.a * uAlpha);
  outColor.rgb = mix(outColor.rgb, uTint * outColor.a, uTintOn);
}`;

const MESH_VERT = `#version 300 es
in vec3 aGrid;
uniform mat4 uVP;
uniform vec4 uTile;
uniform vec4 uTexRect;
uniform float uMinY;
uniform float uExag;
uniform float uHasH;
uniform float uFlat;
uniform float uSkirt;
out vec2 vUv;
out vec2 vTexUv;
out vec3 vWorld;
out float vNoData;
out float vSkirt;
${HGT_FN}
void main() {
  vec2 uv = aGrid.xy;
  float v = uHasH > 0.5 ? hgt(uv) : 1.0;
  float y = uHasH > 0.5 ? (v - 1.0 + uMinY) * uExag : uFlat;
  y -= aGrid.z * uSkirt;
  vec3 w = vec3(uTile.x + uv.x * uTile.z, y, uTile.y + uv.y * uTile.w);
  vUv = uv;
  vTexUv = uTexRect.xy + uv * uTexRect.zw;
  vWorld = w;
  vNoData = (uHasH > 0.5 && v < 0.5) ? 1.0 : 0.0;
  vSkirt = aGrid.z;
  gl_Position = uVP * vec4(w, 1.0);
}`;

const MESH_FRAG = `#version 300 es
precision highp float;
uniform sampler2D uTex;
uniform float uAlpha;
uniform float uExag;
uniform float uBlockSpan;
uniform float uHasH;
uniform vec3 uSunDir;
uniform vec3 uLight;
uniform float uAmbient;
uniform vec3 uFog;
uniform vec2 uFogRange;
uniform vec3 uEye;
uniform vec3 uTint;
uniform float uTintOn;
uniform vec4 uTexRect;
uniform float uMinY;
in vec2 vUv;
in vec2 vTexUv;
in vec3 vWorld;
in float vNoData;
in float vSkirt;
out vec4 outColor;
${HGT_FN}
void main() {
  if (vNoData > 0.5) discard;
  vec3 n = uHasH > 0.5 ? heightNormal(vUv, uExag, uBlockSpan) : vec3(0.0, 1.0, 0.0);
  // The drawn triangle's own orientation. On coarse meshes one triangle spans from a ground
  // vertex to a rooftop vertex across several texels, so the per-texel normal sees flat
  // ground under most of a wall; the geometric normal knows it's a wall.
  vec3 gn = normalize(cross(dFdx(vWorld), dFdy(vWorld)));
  if (gn.y < 0.0) gn = -gn;
  // Walls (steep faces between a high and a low column) take the colour of the block at
  // the top of the drop instead of blending roof into ground: step uphill 1, 2, 4, 8, 16
  // texels (distant tiles use coarse meshes whose cells span many texels) and use the first
  // sample at or above this point, i.e. this wall's top edge. (The highest sample would
  // pick up spires or huts standing further in, striping the wall.) Flat ground keeps its
  // own texel.
  float steep = uHasH > 0.5 ? 1.0 - smoothstep(0.25, 0.55, gn.y) : 0.0;
  vec2 tuv = vTexUv;
  if (steep > 0.0) {
    vec2 up = -gn.xz;
    float len = length(up);
    if (len > 1e-4) {
      up /= len;
      float e = 1.0 / uHSize;
      // Compare against this pixel's real height on the wall: ground samples are below it,
      // the wall's top edge is the first sample at or above it.
      float yHere = vWorld.y - 0.5 * uExag;
      float d = 1.0;
      for (int k = 0; k < 5; k++, d *= 2.0) {
        vec2 q = clamp(vUv + up * e * d, vec2(0.0), vec2(1.0));
        if ((hgt(q) - 1.0 + uMinY) * uExag >= yHere) { tuv = uTexRect.xy + q * uTexRect.zw; break; }
      }
    }
  }
  vec4 base = texture(uTex, tuv);
  if (base.a < 0.01) discard;
  // Walls are lit by their face; terrain by the smooth per-texel normal.
  n = normalize(mix(n, gn, steep));
  float diff = max(dot(n, uSunDir), 0.0);
  vec3 lit = base.rgb * (uAmbient + diff * uLight);
  // A touch darker on walls so vertical faces read as faces; sun direction already
  // shades each side differently.
  lit *= mix(1.0, 0.82, steep);
  // Skirts reuse the edge texel; darken so the short drop reads as shadow, not a cliff.
  lit *= mix(1.0, 0.45, vSkirt);
  float dist = length(vWorld - uEye);
  float fog = smoothstep(uFogRange.x, uFogRange.y, dist);
  vec3 col = mix(lit, uFog * base.a, fog);
  outColor = vec4(col * uAlpha, base.a * uAlpha);
  outColor.rgb = mix(outColor.rgb, uTint * outColor.a, uTintOn);
}`;

const SKY_VERT = `#version 300 es
in vec2 aPos;
out vec2 vUv;
void main() {
  gl_Position = vec4(aPos * 2.0 - 1.0, 0.9999, 1.0);
  vUv = vec2(aPos.x, 1.0 - aPos.y);
}`;

const SKY_FRAG = `#version 300 es
precision highp float;
uniform vec3 uTop;
uniform vec3 uHorizon;
uniform float uHorizonY;
uniform vec2 uSunPos;
uniform vec3 uSunColor;
uniform float uNight;
uniform float uTime;
uniform float uAspect;
in vec2 vUv;
out vec4 outColor;
float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
void main() {
  float h = uHorizonY;
  vec3 col;
  if (vUv.y < h) {
    float g = clamp(vUv.y / max(h, 0.02), 0.0, 1.0);
    col = mix(uTop, uHorizon, pow(g, 1.35));
  } else {
    float g = clamp((vUv.y - h) / 0.45, 0.0, 1.0);
    col = mix(uHorizon, uHorizon * 0.82, g);
  }
  vec2 asp = vec2(uAspect, 1.0);
  float d = distance(vUv * asp, uSunPos * asp);
  col += uSunColor * exp(-d * d * 26.0) * 0.6;
  col += uSunColor * exp(-d * d * 3.0) * 0.12;
  if (uNight > 0.04 && vUv.y < h) {
    vec2 cell = floor(vUv * vec2(170.0, 95.0));
    float s = hash(cell);
    if (s > 0.992) {
      float tw = 0.55 + 0.45 * sin(uTime * 1.7 + s * 97.0);
      col += vec3(0.85, 0.92, 1.0) * uNight * tw * 0.75;
    }
  }
  outColor = vec4(col, 1.0);
}`;

interface Prog { p: WebGLProgram; u: Record<string, WebGLUniformLocation | null> }
interface Grid { vao: WebGLVertexArrayObject; count: number }
interface HInfo { tile: HeightTile; u: number; v: number; s: number }

export interface RenderStats {
  wanted: number; drawn: number; loading: number; cached: number;
  evictedPerSec: number; requestsPerSec: number;
  hLoading: number; hCached: number; hEvictedPerSec: number; hRequestsPerSec: number;
  frameMs: number; quality: number; lodHist: number[];
}

/**
 * WebGL2 tile renderer (canvas-2d fallback). Tiles crossfade in, a scaled parent
 * lod stands in until children arrive, and SSE-invalidated tiles crossfade from
 * the old image to the new one. With height tiles: a 2D relief (hillshade) pass
 * and a full 3D displaced-mesh mode with skirts, distance fog, sky and adaptive
 * mesh density.
 */
export class TileRenderer {
  readonly mode: 'webgl2' | 'canvas2d';
  private canvas: HTMLCanvasElement;
  private gl: WebGL2RenderingContext | null = null;
  private ctx: CanvasRenderingContext2D | null = null;
  private progPlain: Prog | null = null;
  private progRelief: Prog | null = null;
  private progMesh: Prog | null = null;
  private progSky: Prog | null = null;
  private quadVao: WebGLVertexArrayObject | null = null;
  private grids = new Map<number, Grid>();
  private cache = new Map<string, TileEntry>();
  private queue: { world: string; lod: number; tx: number; tz: number; version: number; key: string; prio: number }[] = [];
  private active = 0;
  private versions = new Map<string, number>();
  private drawn = new Set<string>();
  // Tiles touched this frame / last frame are never evicted (live-frame protection).
  private usedNow = new Set<string>();
  private usedPrev = new Set<string>();
  private evictCount = 0;
  private reqCount = 0;
  private wantedCount = 0;
  private statWindow = 0;
  private lodHist: number[] = [];
  evictedPerSec = 0;
  requestsPerSec = 0;
  /** ?debug=tiles: tint every drawn tile by the lod actually sampled. */
  debugTint = false;
  private dpr = 1;
  private reduced = prefersReducedMotion();
  private loader: TileLoader;
  private boundsFn: BoundsFn;
  maxLod = 6;
  tileSize = 512;
  onFirstTile: (() => void) | null = null;
  private firstTileFired = false;
  private tilePending = 0;
  private _lastChange = 0;

  heights: HeightField | null = null;
  /** 2D hillshade toggle (always on in 3D). */
  relief = false;
  /** Vertical strength of the 2D relief shading (mirrors the 3D exaggeration). */
  reliefExag = 1.6;
  sunAz = 135; sunEl = 42; night = 0;
  /** Fog density multiplier for the 3D atmosphere (higher = thicker haze). */
  atmosphere = 1;
  qualityMode: 'auto' | 'high' | 'low' = 'auto';
  private q = 1;
  private ema = 16;
  private lastRender = 0;

  currentWorld: string | null = null;

  get pending(): number { return this.tilePending + (this.heights?.pending ?? 0); }
  get lastChange(): number { return Math.max(this._lastChange, this.heights?.lastChange ?? 0); }
  get qualityPct(): number { return Math.round(this.q * 100); }
  get canTerrain(): boolean { return this.gl !== null; }

  constructor(canvas: HTMLCanvasElement, loader: TileLoader, boundsFn: BoundsFn) {
    this.canvas = canvas;
    this.loader = loader;
    this.boundsFn = boundsFn;
    const gl = canvas.getContext('webgl2', {
      alpha: true, antialias: false, depth: true, stencil: false,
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

  attachHeights(hf: HeightField): void {
    this.heights = hf;
    hf.gl = this.gl;
    hf.tileSize = this.tileSize;
    hf.maxLod = this.maxLod;
  }

  private compile(gl: WebGL2RenderingContext, vert: string, frag: string, attrib: string, uniforms: string[]): Prog {
    const sh = (type: number, src: string): WebGLShader => {
      const s = gl.createShader(type)!;
      gl.shaderSource(s, src); gl.compileShader(s);
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error('shader: ' + gl.getShaderInfoLog(s));
      return s;
    };
    const p = gl.createProgram()!;
    gl.attachShader(p, sh(gl.VERTEX_SHADER, vert));
    gl.attachShader(p, sh(gl.FRAGMENT_SHADER, frag));
    gl.bindAttribLocation(p, 0, attrib);
    gl.linkProgram(p);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error('link: ' + gl.getProgramInfoLog(p));
    const u: Record<string, WebGLUniformLocation | null> = {};
    for (const name of uniforms) u[name] = gl.getUniformLocation(p, name);
    return { p, u };
  }

  private initGL(gl: WebGL2RenderingContext): void {
    this.progPlain = this.compile(gl, VERT, FRAG, 'aPos', ['uRect', 'uRes', 'uAlpha', 'uTex', 'uTint', 'uTintOn']);
    this.progRelief = this.compile(gl, VERT, RELIEF_FRAG, 'aPos',
      ['uRect', 'uRes', 'uAlpha', 'uTex', 'uHeight', 'uHRect', 'uHSize', 'uExag', 'uBlockSpan', 'uSunDir', 'uLight', 'uAmbient', 'uTint', 'uTintOn']);
    this.progMesh = this.compile(gl, MESH_VERT, MESH_FRAG, 'aGrid',
      ['uVP', 'uTile', 'uTexRect', 'uMinY', 'uExag', 'uHasH', 'uFlat', 'uSkirt', 'uTex', 'uHeight', 'uHRect', 'uHSize',
       'uBlockSpan', 'uSunDir', 'uLight', 'uAmbient', 'uFog', 'uFogRange', 'uEye', 'uAlpha', 'uTint', 'uTintOn']);
    this.progSky = this.compile(gl, SKY_VERT, SKY_FRAG, 'aPos',
      ['uTop', 'uHorizon', 'uHorizonY', 'uSunPos', 'uSunColor', 'uNight', 'uTime', 'uAspect']);

    this.quadVao = gl.createVertexArray();
    gl.bindVertexArray(this.quadVao);
    const buf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    gl.bindVertexArray(null);

    for (const prog of [this.progPlain, this.progRelief, this.progMesh]) {
      gl.useProgram(prog.p);
      gl.uniform1i(prog.u.uTex, 0);
      if (prog.u.uHeight) gl.uniform1i(prog.u.uHeight, 1);
    }
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
    gl.clearColor(0, 0, 0, 0);
  }

  /** Shared displaced-grid geometry with a skirt ring (hides lod cracks). */
  private grid(n: number): Grid {
    let g = this.grids.get(n);
    if (g) return g;
    const gl = this.gl!;
    const stride = n + 1;
    const base = stride * stride;
    const skirtCount = 4 * stride;
    const verts = new Float32Array((base + skirtCount) * 3);
    let vi = 0;
    for (let y = 0; y <= n; y++) {
      for (let x = 0; x <= n; x++) {
        verts[vi++] = x / n; verts[vi++] = y / n; verts[vi++] = 0;
      }
    }
    const skirtBase = base;
    const pushSkirt = (x: number, y: number) => {
      verts[vi++] = x / n; verts[vi++] = y / n; verts[vi++] = 1;
    };
    for (let x = 0; x <= n; x++) pushSkirt(x, 0);
    for (let x = 0; x <= n; x++) pushSkirt(x, n);
    for (let y = 0; y <= n; y++) pushSkirt(0, y);
    for (let y = 0; y <= n; y++) pushSkirt(n, y);
    const idx = new Uint32Array(n * n * 6 + 4 * n * 6);
    let ii = 0;
    for (let y = 0; y < n; y++) {
      for (let x = 0; x < n; x++) {
        const a = y * stride + x, b = a + 1, c = a + stride, d = c + 1;
        idx[ii++] = a; idx[ii++] = c; idx[ii++] = b;
        idx[ii++] = b; idx[ii++] = c; idx[ii++] = d;
      }
    }
    const edge = (borderStart: number, skirtStart: number, flip: boolean) => {
      for (let i = 0; i < n; i++) {
        const a = borderStart + i, b = a + 1, c = skirtStart + i, d = c + 1;
        if (flip) {
          idx[ii++] = a; idx[ii++] = b; idx[ii++] = c;
          idx[ii++] = b; idx[ii++] = d; idx[ii++] = c;
        } else {
          idx[ii++] = a; idx[ii++] = c; idx[ii++] = b;
          idx[ii++] = b; idx[ii++] = c; idx[ii++] = d;
        }
      }
    };
    edge(0, skirtBase, false);                       // top border row
    edge(n * stride, skirtBase + stride, true);      // bottom border row
    // left/right borders: border indices stride apart
    for (let i = 0; i < n; i++) {
      const a = i * stride, b = a + stride, c = skirtBase + 2 * stride + i, d = c + 1;
      idx[ii++] = a; idx[ii++] = c; idx[ii++] = b;
      idx[ii++] = b; idx[ii++] = c; idx[ii++] = d;
      const a2 = i * stride + n, b2 = a2 + stride, c2 = skirtBase + 3 * stride + i, d2 = c2 + 1;
      idx[ii++] = a2; idx[ii++] = b2; idx[ii++] = c2;
      idx[ii++] = b2; idx[ii++] = d2; idx[ii++] = c2;
    }
    const vao = gl.createVertexArray()!;
    gl.bindVertexArray(vao);
    const vb = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, vb);
    gl.bufferData(gl.ARRAY_BUFFER, verts, gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
    const ib = gl.createBuffer();
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, ib);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, idx, gl.STATIC_DRAW);
    gl.bindVertexArray(null);
    g = { vao, count: ii };
    this.grids.set(n, g);
    return g;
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

  /** Start a new frame: rotate the live-tile protection window. */
  private beginFrame(): void {
    const old = this.usedPrev;
    this.usedPrev = this.usedNow;
    this.usedNow = old;
    this.usedNow.clear();
    this.wantedCount = 0;
  }

  private request(world: string, lod: number, tx: number, tz: number, now: number, prio = 0): TileEntry | null {
    if (lod > this.maxLod || lod < 0) return null;
    const key = this.key(world, lod, tx, tz);
    this.usedNow.add(key);
    this.wantedCount++;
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
    this.queue.push({ world, lod, tx, tz, version, key, prio });
    this.tilePending++;
    this.pump();
    return e;
  }

  /** Drop queued/in-flight jobs for tiles this frame no longer wants. */
  private cancelUnwanted(): void {
    const keep = (k: string): boolean => this.usedNow.has(k) || this.usedPrev.has(k);
    const dropped = new Set<string>();
    if (this.queue.length) {
      this.queue = this.queue.filter(j => {
        if (keep(j.key)) return true;
        dropped.add(j.key);
        return false;
      });
    }
    for (const [key, e] of this.cache) {
      if (e.state !== 'loading' || keep(key)) continue;
      if (dropped.has(key)) this.tilePending--;
      // A refresh of a tile that still has an image keeps showing it; only never-ready
      // entries are thrown away.
      if (e.tex || e.img) { e.state = 'ready'; continue; }
      this.disposeEntry(e);
      this.cache.delete(key);
    }
  }

  private blankEntry(key: string, world: string, lod: number, tx: number, tz: number, now: number): TileEntry {
    return {
      key, world, lod, tx, tz, state: 'loading', tex: null, img: null, born: now,
      prevTex: null, prevImg: null, prevBorn: 0, version: 0, lastUsed: now
    };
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
      this.loader(job.world, job.lod, job.tx, job.tz, job.version)
        .then(img => this.arrive(job.key, img, job.version))
        .catch(() => this.arrive(job.key, null, job.version))
        .finally(() => { this.active--; this.tilePending--; this.pump(); });
    }
  }

  private arrive(key: string, img: TileImage | null, version: number): void {
    const e = this.cache.get(key);
    if (!e) { this.closeImage(img); return; }
    const now = performance.now();
    if (!img) {
      // A failed refresh keeps showing the old image; only never-loaded tiles go missing.
      e.state = e.tex || e.img ? 'ready' : 'missing';
      return;
    }
    // A refresh (invalidate() already set state 'loading') keeps the old image underneath
    // and crossfades; without this the tile faded in from transparent: a visible blink.
    if (e.tex || e.img) {
      if (this.gl && e.prevTex) this.gl.deleteTexture(e.prevTex);
      this.closeImage(e.prevImg);
      e.prevTex = e.tex; e.prevImg = e.img; e.prevBorn = now;
    }
    e.version = version;
    e.born = now;
    e.state = 'ready';
    this._lastChange = now;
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
    this._lastChange = performance.now();
    const now = performance.now();
    for (const [lod, tx, tz] of tiles) {
      const key = this.key(world, lod, tx, tz);
      const e = this.cache.get(key);
      if (!e || e.state === 'loading') continue;
      if (!this.inBounds(world, lod, tx, tz)) continue;
      e.state = 'loading';
      e.version = version;
      e.lastUsed = now;
      this.queue.push({ world, lod, tx, tz, version, key, prio: 0 });
      this.tilePending++;
    }
    this.pump();
  }

  /** Drop every tile of a world (world switch keeps other worlds warm). */
  clearWorld(world: string): void {
    for (const [key, e] of this.cache) {
      if (e.world === world) { this.disposeEntry(e); this.cache.delete(key); }
    }
    this.heights?.clearWorld(world);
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

  /** ?debug=tiles: flat lod colour so placeholders are distinguishable in screenshots. */
  private setTint(prog: Prog, lod: number): void {
    const gl = this.gl!;
    if (!this.debugTint) { gl.uniform1f(prog.u.uTintOn, 0); return; }
    const c = LOD_TINTS[lod] ?? LOD_TINTS[LOD_TINTS.length - 1];
    gl.uniform3f(prog.u.uTint, c[0], c[1], c[2]);
    gl.uniform1f(prog.u.uTintOn, 1);
  }

  /** Has an image to show. A tile being refreshed (state 'loading' after an SSE
   *  invalidate) keeps its old texture and stays drawable until the new one crossfades in. */
  private drawable(e: TileEntry | null | undefined): e is TileEntry {
    return !!e && e.state !== 'missing' && !!(e.tex || e.img);
  }

  /** Nearest ready colour ancestor with the UV quadrant transform to reach the child. */
  private ancestorColor(world: string, lod: number, tx: number, tz: number): { e: TileEntry; u: number; v: number; s: number } | null {
    let l = lod + 1, x = tx >> 1, z = tz >> 1;
    let u = (tx & 1) * 0.5, v = (tz & 1) * 0.5, s = 0.5;
    while (l <= this.maxLod) {
      const e = this.cache.get(this.key(world, l, x, z));
      if (this.drawable(e) && e.tex) { this.usedNow.add(e.key); return { e, u, v, s }; }
      u = (x & 1) * 0.5 + u * 0.5; v = (z & 1) * 0.5 + v * 0.5; s *= 0.5;
      l++; x >>= 1; z >>= 1;
    }
    return null;
  }

  render(cam: Camera, now: number): void {
    if (!this.currentWorld) return;
    if (this.lastRender) {
      const dt = now - this.lastRender;
      if (dt > 0 && dt < 200) this.ema = this.ema * 0.9 + dt * 0.1;
    }
    this.lastRender = now;
    this.heights?.beginFrame();
    this.beginFrame();
    if (this.lodHist.length !== this.maxLod + 1) this.lodHist = new Array(this.maxLod + 1).fill(0);
    else this.lodHist.fill(0);
    if (this.gl && cam.mode3d) this.render3D(cam, now);
    else this.render2D(cam, now);
    this.cancelUnwanted();
    this.heights?.cancelUnwanted();
    this.evict();
    this.sampleRates(now);
    this.heights?.sampleRates(now);
  }

  /** Per-second eviction/request rates for the debug HUD. */
  private sampleRates(now: number): void {
    const dt = now - this.statWindow;
    if (dt >= 1000) {
      this.evictedPerSec = Math.round(this.evictCount * 1000 / dt);
      this.requestsPerSec = Math.round(this.reqCount * 1000 / dt);
      this.evictCount = 0;
      this.reqCount = 0;
      this.statWindow = now;
    }
  }

  private loadingCount(): number {
    let n = 0;
    for (const e of this.cache.values()) if (e.state === 'loading') n++;
    return n;
  }

  /** Snapshot for the ?debug HUD. */
  debugStats(): RenderStats {
    const hf = this.heights;
    return {
      wanted: this.wantedCount,
      drawn: this.drawn.size,
      loading: this.loadingCount(),
      cached: this.cache.size,
      evictedPerSec: this.evictedPerSec,
      requestsPerSec: this.requestsPerSec,
      hLoading: hf?.loadingCount() ?? 0,
      hCached: hf?.cachedCount ?? 0,
      hEvictedPerSec: hf?.evictedPerSec ?? 0,
      hRequestsPerSec: hf?.requestsPerSec ?? 0,
      frameMs: this.ema,
      quality: this.qualityPct,
      lodHist: this.lodHist.slice()
    };
  }

  // ---------- 2D ----------
  private render2D(cam: Camera, now: number): void {
    const lod = clamp(Math.max(0, Math.round(-cam.zoom)), 0, this.maxLod);
    const s = cam.scale;
    const world = this.currentWorld!;
    const halfW = cam.width / 2 / s, halfH = cam.height / 2 / s;
    const minX = cam.cx - halfW, maxX = cam.cx + halfW;
    const minZ = cam.cz - halfH, maxZ = cam.cz + halfH;

    this.drawn.clear();
    if (this.gl) {
      const gl = this.gl;
      gl.disable(gl.DEPTH_TEST);
      gl.depthMask(false);
      gl.clearColor(0, 0, 0, 0);
      gl.viewport(0, 0, this.canvas.width, this.canvas.height);
      gl.clear(gl.COLOR_BUFFER_BIT);
    } else if (this.ctx) {
      this.ctx.setTransform(1, 0, 0, 1, 0, 0);
      this.ctx.clearRect(0, 0, this.canvas.width, this.canvas.height);
    }

    for (let L = Math.min(this.maxLod, lod + 2); L >= lod; L--) {
      const size = this.tileSize * (1 << L);
      const tx0 = Math.floor(minX / size), tx1 = Math.floor(maxX / size);
      const tz0 = Math.floor(minZ / size), tz1 = Math.floor(maxZ / size);
      for (let tz = tz0; tz <= tz1; tz++) {
        for (let tx = tx0; tx <= tx1; tx++) {
          const prio = Math.hypot((tx + 0.5) * size - cam.cx, (tz + 0.5) * size - cam.cz);
          const e = this.request(world, L, tx, tz, now, prio);
          if (!this.drawable(e)) continue;
          const sx = (tx * size - cam.cx) * s + cam.width / 2;
          const sy = (tz * size - cam.cz) * s + cam.height / 2;
          const sw = size * s, sh = size * s;
          const a = this.alpha(e, now, FADE_MS);
          const hInfo = this.relief ? this.heightFor(world, L, tx, tz, now) : null;
          if (e.prevTex || e.prevImg) {
            const pa = this.reduced ? 1 : clamp((now - e.prevBorn) / REFRESH_FADE_MS, 0, 1);
            this.drawTile(e.prevTex, e.prevImg, sx, sy, sw, sh, 1, s, L, hInfo);
            this.drawTile(e.tex, e.img, sx, sy, sw, sh, a, s, L, hInfo);
            if (pa >= 1) {
              if (this.gl && e.prevTex) this.gl.deleteTexture(e.prevTex);
              this.closeImage(e.prevImg);
              e.prevTex = null; e.prevImg = null;
            }
          } else {
            this.drawTile(e.tex, e.img, sx, sy, sw, sh, a, s, L, hInfo);
          }
          this.drawn.add(e.key);
          this.lodHist[L]++;
        }
      }
    }
  }

  /** Ready height tile for a colour tile, or its nearest ready ancestor. */
  private heightFor(world: string, lod: number, tx: number, tz: number, now: number): HInfo | null {
    const hf = this.heights;
    if (!hf) return null;
    const t = hf.request(world, lod, tx, tz, now);
    if (t && t.state === 'ready' && (t.tex || t.full)) return { tile: t, u: 0, v: 0, s: 1 };
    const a = hf.ancestor(world, lod, tx, tz);
    if (a && (a.tile.tex || a.tile.full)) return a;
    return null;
  }

  private drawTile(
    tex: WebGLTexture | null, img: TileImage | null,
    sx: number, sy: number, sw: number, sh: number, alpha: number, scale: number, lod: number,
    hInfo: HInfo | null
  ): void {
    if (alpha <= 0.003) return;
    const d = this.dpr;
    if (this.gl && tex) {
      const gl = this.gl;
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, lod === 0 && scale > 1.02 ? gl.NEAREST : gl.LINEAR);
      const relief = hInfo && this.progRelief ? this.progRelief : null;
      const prog = relief ?? this.progPlain!;
      gl.useProgram(prog.p);
      gl.bindVertexArray(this.quadVao);
      gl.uniform4f(prog.u.uRect, sx * d, sy * d, sw * d, sh * d);
      gl.uniform2f(prog.u.uRes, this.canvas.width, this.canvas.height);
      gl.uniform1f(prog.u.uAlpha, alpha);
      this.setTint(prog, lod);
      if (relief && hInfo) {
        const ht = this.heights!.upload(hInfo.tile);
        if (ht) {
          gl.activeTexture(gl.TEXTURE1);
          gl.bindTexture(gl.TEXTURE_2D, ht);
          const sky = skyForSun(this.sunEl, this.night);
          const sd = sunDir(this.sunAz, this.sunEl);
          gl.uniform4f(relief.u.uHRect, hInfo.u, hInfo.v, hInfo.s, hInfo.s);
          gl.uniform1f(relief.u.uHSize, hInfo.tile.size);
          gl.uniform1f(relief.u.uExag, this.reliefExag);
          gl.uniform1f(relief.u.uBlockSpan, Math.pow(2, lod));
          gl.uniform3f(relief.u.uSunDir, sd[0], sd[1], sd[2]);
          gl.uniform3f(relief.u.uLight, sky.light[0], sky.light[1], sky.light[2]);
          gl.uniform1f(relief.u.uAmbient, sky.ambient);
        }
      }
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    } else if (this.ctx && img) {
      const ctx = this.ctx;
      ctx.globalAlpha = alpha;
      ctx.imageSmoothingEnabled = !(lod === 0 && scale > 1.02);
      ctx.drawImage(img, sx * d, sy * d, sw * d, sh * d);
      ctx.globalAlpha = 1;
    }
  }

  // ---------- 3D ----------
  private render3D(cam: Camera, now: number): void {
    const gl = this.gl!;
    const world = this.currentWorld!;
    const hf = this.heights;

    // Adaptive mesh density from the frame-time EMA (updated in render()).
    if (this.qualityMode === 'high') this.q = 1;
    else if (this.qualityMode === 'low') this.q = 0.5;
    else {
      if (this.ema > 21) this.q = Math.max(0.4, this.q - 0.03);
      else if (this.ema < 15) this.q = Math.min(1, this.q + 0.008);
    }

    const sky = skyForSun(this.sunEl, this.night);
    const sd = sunDir(this.sunAz, this.sunEl);
    const d = cam.eyeDist();
    const focal = cam.focalLen();
    const eye = cam.eyePos();
    const fogNear = d * 1.15 / this.atmosphere, fogFar = d * 5.2 / this.atmosphere;

    gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    gl.clearColor(sky.horizon[0], sky.horizon[1], sky.horizon[2], 1);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);

    // Sky gradient + sun glow + stars (behind everything).
    gl.disable(gl.DEPTH_TEST);
    gl.depthMask(false);
    gl.disable(gl.BLEND);
    const sp = this.progSky!;
    gl.useProgram(sp.p);
    gl.bindVertexArray(this.quadVao);
    const horizonY = clamp(0.5 - Math.tan(Math.PI / 2 - cam.pitch) * (focal / cam.height), -0.6, 0.92);
    const R = d * 6;
    const sunP = cam.project(cam.cx + sd[0] * R, cam.cz + sd[2] * R, cam.groundY(cam.cx, cam.cz) + sd[1] * R);
    const sunUv = sunP.depth > 0 ? [sunP.x / cam.width, sunP.y / cam.height] : [-10, -10];
    gl.uniform3f(sp.u.uTop, sky.top[0], sky.top[1], sky.top[2]);
    gl.uniform3f(sp.u.uHorizon, sky.horizon[0], sky.horizon[1], sky.horizon[2]);
    gl.uniform1f(sp.u.uHorizonY, horizonY);
    gl.uniform2f(sp.u.uSunPos, sunUv[0], sunUv[1]);
    const glow = 1 - sky.night * 0.75;
    gl.uniform3f(sp.u.uSunColor, sky.light[0] * glow, sky.light[1] * glow, sky.light[2] * glow);
    gl.uniform1f(sp.u.uNight, sky.night);
    gl.uniform1f(sp.u.uTime, now / 1000);
    gl.uniform1f(sp.u.uAspect, cam.width / Math.max(1, cam.height));
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);

    gl.enable(gl.DEPTH_TEST);
    gl.depthFunc(gl.LEQUAL);
    gl.depthMask(true);
    gl.enable(gl.BLEND);

    const ideal = clamp(Math.max(0, Math.round(-cam.zoom)), 0, this.maxLod);
    cam.viewDistance = fogFar;
    const gb = cam.groundBounds(48, fogFar * 1.02);
    const vp = cam.viewProj();
    const mesh = this.progMesh!;
    gl.useProgram(mesh.p);
    gl.uniformMatrix4fv(mesh.u.uVP, false, vp);
    gl.uniform3f(mesh.u.uSunDir, sd[0], sd[1], sd[2]);
    gl.uniform3f(mesh.u.uLight, sky.light[0], sky.light[1], sky.light[2]);
    gl.uniform1f(mesh.u.uAmbient, sky.ambient);
    gl.uniform3f(mesh.u.uFog, sky.horizon[0], sky.horizon[1], sky.horizon[2]);
    gl.uniform2f(mesh.u.uFogRange, fogNear, fogFar);
    gl.uniform3f(mesh.u.uEye, eye[0], eye[1], eye[2]);
    gl.uniform1f(mesh.u.uExag, cam.exaggeration);
    gl.uniform1f(mesh.u.uSkirt, 32 * cam.exaggeration);
    gl.uniform1f(mesh.u.uHSize, this.tileSize);
    if (hf) gl.uniform1f(mesh.u.uMinY, hf.minY(world));

    // Screen-space-error lod: a tile should span ~512 px, so the wanted lod grows
    // with log2(distance / focal). Near tiles get lod 0/1, the horizon max_lod.
    const lodFor = (dist: number): number =>
      clamp(Math.round(Math.log2(Math.max(dist, 1) / focal)), 0, this.maxLod);
    const Lmax = Math.min(this.maxLod, ideal + 4);
    // Quadtree selection: start from coarse tiles over the ground footprint and split a
    // tile only where it is in view and finer detail is warranted, so every spot gets
    // exactly one tile. (Selecting every warranted lod and asking coarse tiles to "stand
    // down" left low-res tiles drawing under sharp ones whenever their children were
    // off-screen: zooming in made the picture worse.)
    interface Sel { L: number; tx: number; tz: number; D: number }
    // Eye to the nearest point of a tile: a big tile beside the camera must split even
    // when its centre is far away.
    const nearest = (x0: number, z0: number, size: number): number => {
      const dx = Math.max(x0 - eye[0], 0, eye[0] - (x0 + size));
      const dz = Math.max(z0 - eye[2], 0, eye[2] - (z0 + size));
      return Math.hypot(dx, dz);
    };
    // Budget: past nearR the far field is pushed coarser so a frame stays within
    // FRAME_BUDGET tiles; the near field is exempt.
    let nearR = fogFar;
    const floorLod = (D: number): number =>
      D <= nearR ? 0 : clamp(Math.ceil(Math.log2(D / nearR)), 0, Lmax);
    const selectLeaves = (): Sel[] => {
      const out: Sel[] = [];
      const visit = (L: number, tx: number, tz: number): void => {
        const size = this.tileSize * (1 << L);
        const x0 = tx * size, z0 = tz * size;
        if (x0 + size < gb.minX || x0 > gb.maxX || z0 + size < gb.minZ || z0 > gb.maxZ) return;
        const D = nearest(x0, z0, size);
        if (D > fogFar) return;
        if (L > 0 && L > Math.max(lodFor(D), floorLod(D))) {
          for (let dz = 0; dz < 2; dz++) for (let dx = 0; dx < 2; dx++) visit(L - 1, tx * 2 + dx, tz * 2 + dz);
          return;
        }
        out.push({ L, tx, tz, D });
      };
      const rs = this.tileSize * (1 << Lmax);
      for (let tz = Math.floor(gb.minZ / rs); tz <= Math.floor(gb.maxZ / rs); tz++) {
        for (let tx = Math.floor(gb.minX / rs); tx <= Math.floor(gb.maxX / rs); tx++) visit(Lmax, tx, tz);
      }
      return out;
    };
    let leaves = selectLeaves();
    for (let pass = 0; pass < 12 && leaves.length > FRAME_BUDGET && nearR > focal; pass++) {
      nearR *= 0.65;
      leaves = selectLeaves();
    }

    // Request near-first so the foreground resolves before the horizon. Each leaf also
    // keeps a tile two levels coarser warm: the placeholder while the leaf loads.
    leaves.sort((a, b) => a.D - b.D);
    for (const t of leaves) {
      this.request(world, t.L, t.tx, t.tz, now, t.D);
      hf?.request(world, t.L, t.tx, t.tz, now, t.D);
      const pl = Math.min(this.maxLod, t.L + 2);
      if (pl > t.L) this.request(world, pl, t.tx >> (pl - t.L), t.tz >> (pl - t.L), now, t.D + 1e7);
    }

    this.drawn.clear();
    for (const t of leaves) {
      const L = t.L;
      const size = this.tileSize * (1 << L);
      const own = this.cache.get(this.key(world, L, t.tx, t.tz));
      const ownOk = this.drawable(own) && !!own.tex;
      const a = ownOk ? this.alpha(own!, now, FADE_MS) : 0;
      // Placeholder for a tile that isn't loaded yet or is still fading in (and isn't
      // outside the world): the nearest ready ancestor's quadrant, drawn underneath.
      const needAnc = !ownOk ? !own || own.state !== 'missing' : a < 1 && !own!.prevTex;
      const anc = needAnc ? this.ancestorColor(world, L, t.tx, t.tz) : null;
      if (!ownOk && !anc) continue;
      const hInfo = hf ? this.heightFor(world, L, t.tx, t.tz, now) : null;
      const px = size * focal / Math.max(t.D, size * 0.25);
      const grid = this.grid(this.pickGrid(px / 6 * this.q));
      gl.uniform4f(mesh.u.uTile, t.tx * size, t.tz * size, size, size);
      gl.uniform1f(mesh.u.uBlockSpan, Math.pow(2, L));
      gl.uniform1f(mesh.u.uFlat, cam.groundY((t.tx + 0.5) * size, (t.tz + 0.5) * size));
      this.bindHeight(mesh, hInfo);
      gl.bindVertexArray(grid.vao);
      gl.activeTexture(gl.TEXTURE0);
      // Same geometry for every pass, so LEQUAL lets later passes through at equal depth.
      if (anc && anc.e.tex) {
        gl.uniform4f(mesh.u.uTexRect, anc.u, anc.v, anc.s, anc.s);
        this.setTint(mesh, anc.e.lod);
        gl.bindTexture(gl.TEXTURE_2D, anc.e.tex);
        gl.uniform1f(mesh.u.uAlpha, 1);
        gl.drawElements(gl.TRIANGLES, grid.count, gl.UNSIGNED_INT, 0);
      }
      if (ownOk) {
        const e = own!;
        gl.uniform4f(mesh.u.uTexRect, 0, 0, 1, 1);
        this.setTint(mesh, e.lod);
        if (e.prevTex) {
          // Live refresh: old image underneath, new one crossfades over it.
          const pa = this.reduced ? 1 : clamp((now - e.prevBorn) / REFRESH_FADE_MS, 0, 1);
          gl.bindTexture(gl.TEXTURE_2D, e.prevTex);
          gl.uniform1f(mesh.u.uAlpha, 1);
          gl.drawElements(gl.TRIANGLES, grid.count, gl.UNSIGNED_INT, 0);
          if (pa >= 1) { gl.deleteTexture(e.prevTex); e.prevTex = null; }
        }
        gl.bindTexture(gl.TEXTURE_2D, e.tex);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
        gl.uniform1f(mesh.u.uAlpha, a);
        gl.drawElements(gl.TRIANGLES, grid.count, gl.UNSIGNED_INT, 0);
      }
      const shown = ownOk ? own! : anc!.e;
      this.drawn.add(shown.key);
      this.lodHist[shown.lod]++;
    }
    gl.depthMask(false);
    gl.disable(gl.DEPTH_TEST);
  }

  private bindHeight(mesh: Prog, hInfo: HInfo | null): void {
    const gl = this.gl!;
    const ht = hInfo ? this.heights!.upload(hInfo.tile) : null;
    if (ht && hInfo) {
      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, ht);
      gl.uniform1f(mesh.u.uHasH, 1);
      gl.uniform4f(mesh.u.uHRect, hInfo.u, hInfo.v, hInfo.s, hInfo.s);
      gl.uniform1f(mesh.u.uHSize, hInfo.tile.size);
    } else {
      gl.uniform1f(mesh.u.uHasH, 0);
      gl.uniform4f(mesh.u.uHRect, 0, 0, 1, 1);
    }
  }

  private pickGrid(target: number): number {
    for (const g of GRIDS) if (g >= target) return g;
    return GRIDS[GRIDS.length - 1];
  }

  private evict(): void {
    if (this.cache.size <= MAX_TILES) return;
    const candidates: TileEntry[] = [];
    for (const e of this.cache.values()) {
      if (e.state !== 'loading' && !this.usedNow.has(e.key) && !this.usedPrev.has(e.key)) candidates.push(e);
    }
    candidates.sort((a, b) => a.lastUsed - b.lastUsed);
    let excess = this.cache.size - MAX_TILES;
    for (const e of candidates) {
      if (excess <= 0) break;
      this.disposeEntry(e);
      this.cache.delete(e.key);
      this.evictCount++;
      excess--;
    }
  }

  dispose(): void {
    for (const e of this.cache.values()) this.disposeEntry(e);
    this.cache.clear();
  }
}