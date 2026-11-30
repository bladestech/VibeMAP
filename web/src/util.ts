export const clamp = (v: number, lo: number, hi: number) => (v < lo ? lo : v > hi ? hi : v);
export const lerp = (a: number, b: number, t: number) => a + (b - a) * t;
/** Frame-rate independent exponential approach. */
export const damp = (a: number, b: number, tau: number, dt: number) => lerp(a, b, 1 - Math.exp(-dt / tau));

export function lerpAngle(a: number, b: number, t: number): number {
  let d = (b - a) % 360;
  if (d > 180) d -= 360;
  if (d < -180) d += 360;
  return a + d * t;
}

/** Deterministic PRNG. */
export function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a |= 0; a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export function hashString(s: string): number {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) { h ^= s.charCodeAt(i); h = Math.imul(h, 16777619); }
  return h >>> 0;
}

export type RGBA = [number, number, number, number];

/** Parse #rgb / #rrggbb / #rrggbbaa. Returns null when invalid. */
export function parseColor(c: string | null | undefined): RGBA | null {
  if (!c || c[0] !== '#') return null;
  const h = c.slice(1);
  if (h.length === 3 || h.length === 4) {
    const r = parseInt(h[0] + h[0], 16), g = parseInt(h[1] + h[1], 16), b = parseInt(h[2] + h[2], 16);
    const a = h.length === 4 ? parseInt(h[3] + h[3], 16) : 255;
    return Number.isFinite(r + g + b + a) ? [r, g, b, a / 255] : null;
  }
  if (h.length === 6 || h.length === 8) {
    const n = parseInt(h.slice(0, 6), 16);
    const a = h.length === 8 ? parseInt(h.slice(6, 8), 16) : 255;
    return Number.isFinite(n + a) ? [(n >> 16) & 255, (n >> 8) & 255, n & 255, a / 255] : null;
  }
  return null;
}

export function rgba(c: RGBA, alphaMul = 1): string {
  return `rgba(${c[0]},${c[1]},${c[2]},${(c[3] * alphaMul).toFixed(3)})`;
}

export function mixRGBA(a: RGBA, b: RGBA, t: number): RGBA {
  return [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t), lerp(a[3], b[3], t)];
}

/** Only http(s) links are ever rendered. */
export function safeLink(url: string | null | undefined): string | null {
  if (!url) return null;
  try {
    const u = new URL(url);
    return u.protocol === 'http:' || u.protocol === 'https:' ? u.href : null;
  } catch { return null; }
}

export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K, cls?: string, attrs?: Record<string, string>
): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (attrs) for (const k in attrs) e.setAttribute(k, attrs[k]);
  return e;
}

export function debounce<A extends unknown[]>(fn: (...args: A) => void, ms: number): (...args: A) => void {
  let t: ReturnType<typeof setTimeout> | undefined;
  return (...args: A) => { clearTimeout(t); t = setTimeout(() => fn(...args), ms); };
}

export function formatInt(n: number): string {
  return Math.round(n).toLocaleString('en-US');
}

/** Minecraft ticks (0..24000) → "HH:MM" (tick 0 = 06:00). */
export function ticksToClock(ticks: number): string {
  const t = ((ticks % 24000) + 24000) % 24000;
  const mins = Math.floor((t / 1000) * 60 + 6 * 60) % (24 * 60);
  const h = Math.floor(mins / 60), m = mins % 60;
  return `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}`;
}

export function dayPhase(ticks: number): 'dawn' | 'day' | 'dusk' | 'night' {
  const t = ((ticks % 24000) + 24000) % 24000;
  if (t < 1000) return 'dawn';
  if (t < 12000) return 'day';
  if (t < 13800) return 'dusk';
  if (t < 22800) return 'night';
  return 'dawn';
}

export const prefersReducedMotion = (): boolean =>
  window.matchMedia('(prefers-reduced-motion: reduce)').matches;

/** Read a CSS custom property from :root (theme-aware palette for canvas drawing). */
export function cssVar(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

export function storageGet(key: string): string | null {
  try { return localStorage.getItem(key); } catch { return null; }
}
export function storageSet(key: string, value: string): void {
  try { localStorage.setItem(key, value); } catch { /* private mode */ }
}

/** Short unique id (editor markers/layers, waypoints). */
export function uid(prefix = ''): string {
  let r: string;
  try { r = crypto.randomUUID().slice(0, 8); }
  catch { r = Math.random().toString(36).slice(2, 10); }
  return prefix ? `${prefix}-${r}` : r;
}

/**
 * Subsequence fuzzy match. Returns a score (higher = better) or null when the
 * query is not a subsequence of the text. Contiguous and word-start matches rank higher.
 */
export function fuzzyScore(query: string, text: string): number | null {
  if (!query) return 0;
  const q = query.toLowerCase(), t = text.toLowerCase();
  let ti = 0, score = 0, streak = 0, prev = -2;
  for (let qi = 0; qi < q.length; qi++) {
    const ch = q[qi];
    let found = -1;
    while (ti < t.length) { if (t[ti] === ch) { found = ti; break; } ti++; }
    if (found < 0) return null;
    if (found === prev + 1) { streak++; score += 6 + streak * 2; }
    else { streak = 0; score += 1; }
    if (found === 0 || /[\s/_:-]/.test(t[found - 1])) score += 8;
    score -= Math.min(4, found - (prev + 1)) * 0.3;
    prev = found; ti = found + 1;
  }
  score -= t.length * 0.05;
  return score;
}

export interface ParsedCoords { x: number; z: number; y?: number }

/** Parse "x z", "x, z", "x y z", "/tp x y z", "/tp <name> x y z" into map coords. */
export function parseCoords(input: string): ParsedCoords | null {
  let s = input.trim();
  if (!s) return null;
  s = s.replace(/^\/?(tp|teleport)\s+/i, '');
  // Drop a leading player name token if followed by numbers.
  const tokens = s.split(/[\s,]+/).filter(Boolean);
  const nums: number[] = [];
  for (const tok of tokens) {
    const n = Number(tok);
    if (Number.isFinite(n)) nums.push(n);
    else if (nums.length === 0) continue; // leading name
    else return null;
  }
  if (nums.length === 2) return { x: nums[0], z: nums[1] };
  if (nums.length === 3) return { x: nums[0], y: nums[1], z: nums[2] };
  if (nums.length === 1) return { x: nums[0], z: nums[0] };
  return null;
}