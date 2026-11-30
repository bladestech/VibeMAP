import type { Camera } from './camera';
import type { Marker, Pos } from './types';
import { parseColor, rgba, type RGBA, clamp } from './util';
import { iconPath2D, hasIcon } from './icons';

export interface OverlayPalette {
  labelFill: string;
  labelHalo: string;
  pointRing: string;
  glyph: string;
  grid: string;
  gridMajor: string;
  spawn: string;
}

interface CachedStyle {
  fill: RGBA | null;
  stroke: RGBA | null;
  strokeWidth: number;
  fillOpacity: number;
  strokeOpacity: number;
  z: number;
  minZoom: number;
  maxZoom: number;
  bbox: [number, number, number, number];
  centroid: Pos;
}

const styleCache = new WeakMap<Marker, CachedStyle>();

function cached(m: Marker): CachedStyle {
  let c = styleCache.get(m);
  if (c) return c;
  const s = m.style ?? {};
  const fill = parseColor(s.fill);
  const stroke = parseColor(s.stroke);
  let minX = Infinity, minZ = Infinity, maxX = -Infinity, maxZ = -Infinity;
  let cx = 0, cz = 0, n = 0;
  const eat = (p: Pos) => {
    if (p.x < minX) minX = p.x; if (p.x > maxX) maxX = p.x;
    if (p.z < minZ) minZ = p.z; if (p.z > maxZ) maxZ = p.z;
    cx += p.x; cz += p.z; n++;
  };
  if (m.type === 'point' && m.pos) eat(m.pos);
  else if (m.type === 'circle' && m.center) {
    const r = m.radius ?? 0;
    minX = m.center.x - r; maxX = m.center.x + r; minZ = m.center.z - r; maxZ = m.center.z + r;
    cx = m.center.x; cz = m.center.z; n = 1;
  } else if (m.type === 'rect' && m.min && m.max) { eat(m.min); eat(m.max); }
  else if (m.points) for (const p of m.points) eat(p);
  if (!n) { minX = maxX = minZ = maxZ = 0; }
  c = {
    fill, stroke,
    strokeWidth: s.stroke_width ?? 2,
    fillOpacity: s.fill_opacity ?? (m.type === 'point' ? 1 : 0.22),
    strokeOpacity: s.stroke_opacity ?? 1,
    z: s.z_index ?? 0,
    minZoom: s.min_zoom ?? -Infinity,
    maxZoom: s.max_zoom ?? Infinity,
    bbox: [minX, minZ, maxX, maxZ],
    centroid: { x: cx / n, z: cz / n }
  };
  styleCache.set(m, c);
  return c;
}

interface Rect { x: number; y: number; w: number; h: number }

/**
 * Canvas-2d overlay: shapes, point icons and collision-avoided labels.
 * Handles 1000+ markers by culling to the viewport and caching parsed styles.
 */
export class MarkerOverlay {
  private canvas: HTMLCanvasElement;
  private ctx: CanvasRenderingContext2D;
  private dpr = 1;
  private width = 0; private height = 0;
  private occupancy = new Map<number, Rect[]>();
  private labelWidths = new Map<string, number>();
  items: Marker[] = [];
  hoverId: string | null = null;
  palette: OverlayPalette;
  spawn: Pos | null = null;

  constructor(canvas: HTMLCanvasElement, palette: OverlayPalette) {
    this.canvas = canvas;
    this.ctx = canvas.getContext('2d')!;
    this.palette = palette;
  }

  resize(w: number, h: number, dpr: number): void {
    this.dpr = dpr; this.width = w; this.height = h;
    const W = Math.max(1, Math.round(w * dpr)), H = Math.max(1, Math.round(h * dpr));
    if (this.canvas.width !== W || this.canvas.height !== H) {
      this.canvas.width = W; this.canvas.height = H;
    }
  }

  /** Reserve screen space so player labels can avoid marker labels. */
  tryReserve(r: Rect): boolean {
    if (this.collides(r)) return false;
    this.insert(r);
    return true;
  }

  private cellKey(cx: number, cy: number): number { return cx * 100000 + cy; }

  private collides(r: Rect): boolean {
    const x0 = Math.floor(r.x / 96), x1 = Math.floor((r.x + r.w) / 96);
    const y0 = Math.floor(r.y / 96), y1 = Math.floor((r.y + r.h) / 96);
    for (let cy = y0; cy <= y1; cy++) {
      for (let cx = x0; cx <= x1; cx++) {
        const cell = this.occupancy.get(this.cellKey(cx, cy));
        if (cell) for (const o of cell) {
          if (r.x < o.x + o.w && r.x + r.w > o.x && r.y < o.y + o.h && r.y + r.h > o.y) return true;
        }
      }
    }
    return false;
  }

  private insert(r: Rect): void {
    const x0 = Math.floor(r.x / 96), x1 = Math.floor((r.x + r.w) / 96);
    const y0 = Math.floor(r.y / 96), y1 = Math.floor((r.y + r.h) / 96);
    for (let cy = y0; cy <= y1; cy++) {
      for (let cx = x0; cx <= x1; cx++) {
        const k = this.cellKey(cx, cy);
        let cell = this.occupancy.get(k);
        if (!cell) { cell = []; this.occupancy.set(k, cell); }
        cell.push(r);
      }
    }
  }

  draw(cam: Camera): void {
    const ctx = this.ctx;
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    ctx.clearRect(0, 0, this.width, this.height);
    this.occupancy.clear();
    const s = cam.scale;
    const minX = cam.cx - this.width / 2 / s - 64 / s;
    const maxX = cam.cx + this.width / 2 / s + 64 / s;
    const minZ = cam.cz - this.height / 2 / s - 64 / s;
    const maxZ = cam.cz + this.height / 2 / s + 64 / s;
    const zoom = cam.zoom;

    this.drawGrid(cam);

    const visible: { m: Marker; c: CachedStyle }[] = [];
    for (const m of this.items) {
      const c = cached(m);
      if (zoom < c.minZoom || zoom > c.maxZoom) continue;
      const [bx0, bz0, bx1, bz1] = c.bbox;
      if (bx1 < minX || bx0 > maxX || bz1 < minZ || bz0 > maxZ) continue;
      visible.push({ m, c });
    }
    visible.sort((a, b) => a.c.z - b.c.z);

    // Shapes under points.
    for (const { m, c } of visible) {
      if (m.type !== 'point') this.drawShape(m, c, cam);
    }
    for (const { m, c } of visible) {
      if (m.type === 'point') this.drawPoint(m, c, cam);
    }
    // Labels: highest priority first.
    ctx.font = '600 11px system-ui, sans-serif';
    ctx.textBaseline = 'middle';
    ctx.textAlign = 'center';
    const labelCandidates = visible.filter(v => v.m.label).sort((a, b) => b.c.z - a.c.z);
    for (const { m, c } of labelCandidates) {
      const p = m.type === 'point' ? m.pos! : c.centroid;
      const sx = cam.worldToScreenX(p.x), sy = cam.worldToScreenY(p.z);
      if (sx < -80 || sx > this.width + 80 || sy < -40 || sy > this.height + 40) continue;
      if (m.type !== 'point' && s > 3) continue; // shape labels only when zoomed out
      const text = m.label!;
      let tw = this.labelWidths.get(text);
      if (tw === undefined) { tw = ctx.measureText(text).width; this.labelWidths.set(text, tw); }
      const offY = m.type === 'point' ? -16 : 0;
      const r: Rect = { x: sx - tw / 2 - 4, y: sy + offY - 8, w: tw + 8, h: 16 };
      if (r.x < 2 || r.y < 2 || r.x + r.w > this.width - 2 || r.y + r.h > this.height - 2) continue;
      if (this.collides(r)) continue;
      this.insert(r);
      ctx.lineWidth = 3.5;
      ctx.strokeStyle = this.palette.labelHalo;
      ctx.lineJoin = 'round';
      ctx.strokeText(text, sx, sy + offY);
      ctx.fillStyle = m.id === this.hoverId ? this.palette.spawn : this.palette.labelFill;
      ctx.fillText(text, sx, sy + offY);
    }

    // Spawn crosshair.
    if (this.spawn) {
      const sx = cam.worldToScreenX(this.spawn.x), sy = cam.worldToScreenY(this.spawn.z);
      if (sx > -20 && sx < this.width + 20 && sy > -20 && sy < this.height + 20) {
        ctx.strokeStyle = this.palette.spawn;
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        const r = 7;
        ctx.moveTo(sx, sy - r); ctx.lineTo(sx + r, sy); ctx.lineTo(sx, sy + r); ctx.lineTo(sx - r, sy);
        ctx.closePath(); ctx.stroke();
        ctx.beginPath(); ctx.arc(sx, sy, 1.6, 0, Math.PI * 2);
        ctx.fillStyle = this.palette.spawn; ctx.fill();
      }
    }
  }

  private drawGrid(cam: Camera): void {
    const s = cam.scale;
    if (s < 5) return;
    const ctx = this.ctx;
    const step = 16;
    const minX = Math.floor((cam.cx - this.width / 2 / s) / step) * step;
    const maxX = cam.cx + this.width / 2 / s;
    const minZ = Math.floor((cam.cz - this.height / 2 / s) / step) * step;
    const maxZ = cam.cz + this.height / 2 / s;
    ctx.lineWidth = 1;
    for (let x = minX; x <= maxX; x += step) {
      ctx.strokeStyle = x % 512 === 0 ? this.palette.gridMajor : this.palette.grid;
      const sx = Math.round(cam.worldToScreenX(x)) + 0.5;
      ctx.beginPath(); ctx.moveTo(sx, 0); ctx.lineTo(sx, this.height); ctx.stroke();
    }
    for (let z = minZ; z <= maxZ; z += step) {
      ctx.strokeStyle = z % 512 === 0 ? this.palette.gridMajor : this.palette.grid;
      const sy = Math.round(cam.worldToScreenY(z)) + 0.5;
      ctx.beginPath(); ctx.moveTo(0, sy); ctx.lineTo(this.width, sy); ctx.stroke();
    }
  }

  private drawShape(m: Marker, c: CachedStyle, cam: Camera): void {
    const ctx = this.ctx;
    const s = cam.scale;
    const X = (x: number) => cam.worldToScreenX(x);
    const Y = (z: number) => cam.worldToScreenY(z);
    const hovered = m.id === this.hoverId;
    ctx.beginPath();
    if (m.type === 'polygon' && m.points) {
      m.points.forEach((p, i) => i === 0 ? ctx.moveTo(X(p.x), Y(p.z)) : ctx.lineTo(X(p.x), Y(p.z)));
      ctx.closePath();
      if (m.holes) for (const hole of m.holes) {
        hole.forEach((p, i) => i === 0 ? ctx.moveTo(X(p.x), Y(p.z)) : ctx.lineTo(X(p.x), Y(p.z)));
        ctx.closePath();
      }
    } else if (m.type === 'polyline' && m.points) {
      m.points.forEach((p, i) => i === 0 ? ctx.moveTo(X(p.x), Y(p.z)) : ctx.lineTo(X(p.x), Y(p.z)));
    } else if (m.type === 'circle' && m.center) {
      ctx.arc(X(m.center.x), Y(m.center.z), Math.max(1, (m.radius ?? 0) * s), 0, Math.PI * 2);
    } else if (m.type === 'rect' && m.min && m.max) {
      ctx.rect(X(m.min.x), Y(m.min.z), (m.max.x - m.min.x) * s, (m.max.z - m.min.z) * s);
    } else return;

    if (hovered) { ctx.shadowColor = c.stroke ? rgba(c.stroke, 0.9) : 'rgba(255,255,255,0.6)'; ctx.shadowBlur = 14; }
    if (c.fill && m.type !== 'polyline') {
      ctx.fillStyle = rgba(c.fill, c.fillOpacity * (hovered ? 1.5 : 1));
      ctx.fill('evenodd');
    }
    if (c.stroke) {
      ctx.strokeStyle = rgba(c.stroke, clamp(c.strokeOpacity * (hovered ? 1.3 : 1), 0, 1));
      ctx.lineWidth = c.strokeWidth + (hovered ? 1 : 0);
      ctx.lineJoin = 'round'; ctx.lineCap = 'round';
      ctx.stroke();
    }
    ctx.shadowBlur = 0;
  }

  private drawPoint(m: Marker, c: CachedStyle, cam: Camera): void {
    if (!m.pos) return;
    const ctx = this.ctx;
    const sx = cam.worldToScreenX(m.pos.x), sy = cam.worldToScreenY(m.pos.z);
    const hovered = m.id === this.hoverId;
    const fill = c.fill ?? parseColor('#6fd44f')!;
    const small = !m.label && (m.icon === 'target' || c.z <= 2);
    if (small) {
      ctx.beginPath();
      ctx.arc(sx, sy, hovered ? 4 : 2.4, 0, Math.PI * 2);
      ctx.fillStyle = rgba(fill, hovered ? 1 : 0.85);
      ctx.fill();
      return;
    }
    const r = (c.z >= 45 ? 8 : 6.5) + (hovered ? 2 : 0);
    if (hovered) { ctx.shadowColor = rgba(fill, 0.95); ctx.shadowBlur = 16; }
    ctx.beginPath();
    ctx.arc(sx, sy, r, 0, Math.PI * 2);
    ctx.fillStyle = rgba(fill, 1);
    ctx.fill();
    ctx.shadowBlur = 0;
    ctx.lineWidth = 2;
    ctx.strokeStyle = this.palette.pointRing;
    ctx.stroke();
    const iconName = m.icon && hasIcon(m.icon) ? m.icon : 'pin';
    const paths = iconPath2D(iconName);
    const gs = (r * 1.15) / 24;
    ctx.save();
    ctx.translate(sx - r * 0.575, sy - r * 0.575);
    ctx.scale(gs, gs);
    ctx.lineWidth = 2.6;
    ctx.lineCap = 'round'; ctx.lineJoin = 'round';
    ctx.strokeStyle = this.palette.glyph;
    for (const p of paths) ctx.stroke(p);
    ctx.restore();
  }

  hitTest(sx: number, sy: number, cam: Camera): Marker | null {
    const s = cam.scale;
    const wx = cam.cx + (sx - this.width / 2) / s;
    const wz = cam.cz + (sy - this.height / 2) / s;
    const sorted = [...this.items].sort((a, b) => cached(b).z - cached(a).z);
    for (const m of sorted) {
      const c = cached(m);
      if (cam.zoom < c.minZoom || cam.zoom > c.maxZoom) continue;
      const [bx0, bz0, bx1, bz1] = c.bbox;
      const pad = 12 / s;
      if (wx < bx0 - pad || wx > bx1 + pad || wz < bz0 - pad || wz > bz1 + pad) continue;
      if (m.type === 'point' && m.pos) {
        const dx = (m.pos.x - wx) * s, dz = (m.pos.z - wz) * s;
        if (dx * dx + dz * dz <= 11 * 11) return m;
      } else if (m.type === 'circle' && m.center) {
        const d = Math.hypot(m.center.x - wx, m.center.z - wz);
        const r = m.radius ?? 0;
        if (d <= r + 4 / s && (d >= r - 6 / s || c.fill)) return m;
      } else if (m.type === 'rect' && m.min && m.max) {
        if (wx >= m.min.x && wx <= m.max.x && wz >= m.min.z && wz <= m.max.z) return m;
      } else if (m.type === 'polygon' && m.points) {
        if (pointInRing(wx, wz, m.points)) {
          let inHole = false;
          if (m.holes) for (const h of m.holes) if (pointInRing(wx, wz, h)) { inHole = true; break; }
          if (!inHole) return m;
        }
      } else if (m.type === 'polyline' && m.points) {
        const tol = Math.max(5, c.strokeWidth + 3) / s;
        for (let i = 0; i < m.points.length - 1; i++) {
          if (distToSegment(wx, wz, m.points[i], m.points[i + 1]) <= tol) return m;
        }
      }
    }
    return null;
  }
}

function pointInRing(x: number, z: number, ring: Pos[]): boolean {
  let inside = false;
  for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
    const a = ring[i], b = ring[j];
    if ((a.z > z) !== (b.z > z) && x < ((b.x - a.x) * (z - a.z)) / (b.z - a.z) + a.x) inside = !inside;
  }
  return inside;
}

function distToSegment(x: number, z: number, a: Pos, b: Pos): number {
  const dx = b.x - a.x, dz = b.z - a.z;
  const l2 = dx * dx + dz * dz;
  if (l2 === 0) return Math.hypot(x - a.x, z - a.z);
  let t = ((x - a.x) * dx + (z - a.z) * dz) / l2;
  t = clamp(t, 0, 1);
  return Math.hypot(x - (a.x + t * dx), z - (a.z + t * dz));
}