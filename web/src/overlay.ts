import type { Camera } from './camera';
import type { Marker, Pos } from './types';
import { parseColor, rgba, type RGBA, clamp } from './util';
import { iconPath2D, hasIcon } from './icons';
import { pointInRing, distToSegment } from './geometry';

/** World-edge hatch spacing in CSS px. */
const HATCH = 10;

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
  /** Extra pass drawn on top (editor handles, draft shapes, measure ruler). CSS-pixel space. */
  extraDraw: ((ctx: CanvasRenderingContext2D, cam: Camera) => void) | null = null;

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
    const gb = cam.groundBounds(80 / s, cam.mode3d && cam.viewDistance > 0 ? cam.viewDistance * 1.05 : 0);
    const minX = gb.minX, maxX = gb.maxX, minZ = gb.minZ, maxZ = gb.maxZ;
    const zoom = cam.zoom;

    if (!cam.mode3d) {
      this.drawGrid(cam);
      this.drawWorldEdge(cam);
    }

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
      const pr = cam.project(p.x, p.z);
      const sx = pr.x, sy = pr.y;
      if (pr.depth < 0 || sx < -80 || sx > this.width + 80 || sy < -40 || sy > this.height + 40) continue;
      if (m.type !== 'point' && s > 3) continue; // shape labels only when zoomed out
      if (cam.occluded(p.x, p.z)) continue;
      const vis = cam.visibility(p.x, p.z);
      if (vis < 0.05) continue;
      const text = m.label!;
      let tw = this.labelWidths.get(text);
      if (tw === undefined) { tw = ctx.measureText(text).width; this.labelWidths.set(text, tw); }
      const offY = m.type === 'point' ? -16 : 0;
      const r: Rect = { x: sx - tw / 2 - 4, y: sy + offY - 8, w: tw + 8, h: 16 };
      if (r.x < 2 || r.y < 2 || r.x + r.w > this.width - 2 || r.y + r.h > this.height - 2) continue;
      if (this.collides(r)) continue;
      this.insert(r);
      ctx.globalAlpha = vis;
      ctx.lineWidth = 3.5;
      ctx.strokeStyle = this.palette.labelHalo;
      ctx.lineJoin = 'round';
      ctx.strokeText(text, sx, sy + offY);
      ctx.fillStyle = m.id === this.hoverId ? this.palette.spawn : this.palette.labelFill;
      ctx.fillText(text, sx, sy + offY);
      ctx.globalAlpha = 1;
    }

    // Spawn crosshair.
    if (this.spawn) {
      const pr = cam.project(this.spawn.x, this.spawn.z);
      const sx = pr.x, sy = pr.y;
      const vis = cam.visibility(this.spawn.x, this.spawn.z);
      if (pr.depth > 0 && vis >= 0.05 && sx > -20 && sx < this.width + 20 && sy > -20 && sy < this.height + 20) {
        ctx.globalAlpha = vis;
        ctx.strokeStyle = this.palette.spawn;
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        const r = 7;
        ctx.moveTo(sx, sy - r); ctx.lineTo(sx + r, sy); ctx.lineTo(sx, sy + r); ctx.lineTo(sx - r, sy);
        ctx.closePath(); ctx.stroke();
        ctx.beginPath(); ctx.arc(sx, sy, 1.6, 0, Math.PI * 2);
        ctx.fillStyle = this.palette.spawn; ctx.fill();
        ctx.globalAlpha = 1;
      }
    }

    if (this.extraDraw) this.extraDraw(ctx, cam);
  }

  private hatch: { color: string; pattern: CanvasPattern } | null = null;

  /** Outside the rendered world: a faint hatch that moves with the map, an inner
   *  shadow and a hairline, so the void reads as the map's edge, not a failed tile. */
  private drawWorldEdge(cam: Camera): void {
    const b = cam.bounds;
    if (!b) return;
    const ctx = this.ctx;
    const x0 = cam.worldToScreenX(b.minX), x1 = cam.worldToScreenX(b.maxX);
    const y0 = cam.worldToScreenY(b.minZ), y1 = cam.worldToScreenY(b.maxZ);
    if (x0 <= 0 && y0 <= 0 && x1 >= this.width && y1 >= this.height) return;

    const color = this.palette.labelFill;
    if (!this.hatch || this.hatch.color !== color) {
      const c = document.createElement('canvas');
      const n = HATCH * this.dpr;
      c.width = n; c.height = n;
      const g = c.getContext('2d')!;
      g.strokeStyle = color;
      g.lineWidth = this.dpr;
      g.beginPath();
      // Two segments so the diagonal stays continuous across pattern tiles.
      g.moveTo(0, n); g.lineTo(n, 0);
      g.moveTo(-n / 2, n / 2); g.lineTo(n / 2, -n / 2);
      g.moveTo(n / 2, n * 1.5); g.lineTo(n * 1.5, n / 2);
      g.stroke();
      this.hatch = { color, pattern: ctx.createPattern(c, 'repeat')! };
    }
    const pat = this.hatch.pattern;
    // Anchor to the world origin so the hatch pans with the map; undo the dpr scale.
    const ox = ((x0 % HATCH) + HATCH) % HATCH, oy = ((y0 % HATCH) + HATCH) % HATCH;
    pat.setTransform(new DOMMatrix().translate(ox, oy).scale(1 / this.dpr));

    ctx.save();
    ctx.beginPath();
    ctx.rect(0, 0, this.width, this.height);
    ctx.rect(x0, y0, x1 - x0, y1 - y0);
    ctx.globalAlpha = 0.07;
    ctx.fillStyle = pat;
    ctx.fill('evenodd');

    // Inner shadow: dark band just outside the edge fading into the void.
    ctx.globalAlpha = 1;
    ctx.clip('evenodd');
    ctx.shadowColor = 'rgba(0,0,0,0.35)';
    ctx.shadowBlur = 16;
    ctx.strokeStyle = 'rgba(0,0,0,0.22)';
    ctx.lineWidth = 6;
    ctx.strokeRect(x0 - 3, y0 - 3, x1 - x0 + 6, y1 - y0 + 6);
    ctx.restore();

    ctx.save();
    ctx.globalAlpha = 0.35;
    ctx.strokeStyle = color;
    ctx.lineWidth = 1;
    ctx.setLineDash([6, 4]);
    ctx.strokeRect(Math.round(x0) - 0.5, Math.round(y0) - 0.5, Math.round(x1 - x0) + 1, Math.round(y1 - y0) + 1);
    ctx.restore();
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
    const vis = cam.visibility(c.centroid.x, c.centroid.z);
    if (vis <= 0.02) return;
    const hovered = m.id === this.hoverId;
    // In 3D, long edges are subdivided so they hug the terrain silhouette.
    const line = (a: Pos, b: Pos, move: boolean) => {
      if (!cam.mode3d) {
        const p = cam.project(b.x, b.z);
        if (move) ctx.moveTo(p.x, p.y); else ctx.lineTo(p.x, p.y);
        return;
      }
      const len = Math.hypot(b.x - a.x, b.z - a.z);
      const n = clamp(Math.ceil(len * s / 22), 1, 48);
      for (let i = 1; i <= n; i++) {
        const t = i / n;
        const p = cam.project(a.x + (b.x - a.x) * t, a.z + (b.z - a.z) * t);
        if (move && i === 1) ctx.moveTo(p.x, p.y); else ctx.lineTo(p.x, p.y);
      }
    };
    const ring = (pts: Pos[]) => {
      if (!pts.length) return;
      const p0 = cam.project(pts[0].x, pts[0].z);
      ctx.moveTo(p0.x, p0.y);
      for (let i = 1; i < pts.length; i++) line(pts[i - 1], pts[i], false);
      line(pts[pts.length - 1], pts[0], false);
      ctx.closePath();
    };
    ctx.beginPath();
    if (m.type === 'polygon' && m.points) {
      ring(m.points);
      if (m.holes) for (const hole of m.holes) ring(hole);
    } else if (m.type === 'polyline' && m.points) {
      const p0 = cam.project(m.points[0].x, m.points[0].z);
      ctx.moveTo(p0.x, p0.y);
      for (let i = 1; i < m.points.length; i++) line(m.points[i - 1], m.points[i], false);
    } else if (m.type === 'circle' && m.center) {
      const r = m.radius ?? 0;
      if (cam.mode3d) {
        const n = 48;
        for (let i = 0; i <= n; i++) {
          const a = (i / n) * Math.PI * 2;
          const p = cam.project(m.center.x + Math.cos(a) * r, m.center.z + Math.sin(a) * r);
          if (i === 0) ctx.moveTo(p.x, p.y); else ctx.lineTo(p.x, p.y);
        }
        ctx.closePath();
      } else {
        const p = cam.project(m.center.x, m.center.z);
        ctx.arc(p.x, p.y, Math.max(1, r * s), 0, Math.PI * 2);
      }
    } else if (m.type === 'rect' && m.min && m.max) {
      const a = m.min, b = m.max;
      const corners: Pos[] = [a, { x: b.x, z: a.z }, b, { x: a.x, z: b.z }];
      const p0 = cam.project(a.x, a.z);
      ctx.moveTo(p0.x, p0.y);
      for (let i = 1; i <= 4; i++) line(corners[i - 1], corners[i % 4], false);
      ctx.closePath();
    } else return;

    if (hovered) { ctx.shadowColor = c.stroke ? rgba(c.stroke, 0.9) : 'rgba(255,255,255,0.6)'; ctx.shadowBlur = 14; }
    ctx.globalAlpha = vis;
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
    ctx.globalAlpha = 1;
    ctx.shadowBlur = 0;
  }

  private drawPoint(m: Marker, c: CachedStyle, cam: Camera): void {
    if (!m.pos) return;
    const ctx = this.ctx;
    const pr = cam.project(m.pos.x, m.pos.z);
    if (pr.depth < 0) return;
    const vis = cam.visibility(m.pos.x, m.pos.z);
    if (vis <= 0.02) return;
    const sx = pr.x, sy = pr.y;
    const dim = (cam.occluded(m.pos.x, m.pos.z) ? 0.3 : 1) * vis;
    const hovered = m.id === this.hoverId;
    const fill = c.fill ?? parseColor('#34d562')!;
    const small = !m.label && (m.icon === 'target' || c.z <= 2);
    ctx.globalAlpha = dim;
    if (small) {
      ctx.beginPath();
      ctx.arc(sx, sy, hovered ? 4 : 2.4, 0, Math.PI * 2);
      ctx.fillStyle = rgba(fill, hovered ? 1 : 0.85);
      ctx.fill();
      ctx.globalAlpha = 1;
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
    ctx.globalAlpha = 1;
  }

  private hitOrder: Marker[] = [];
  private hitOrderFor: Marker[] | null = null;

  /** Click priority: points, then lines and outlines, then filled areas, so a marker inside
   *  an area stays clickable. Cached until `items` is replaced. */
  private ordered(): Marker[] {
    if (this.hitOrderFor === this.items) return this.hitOrder;
    const rank = (m: Marker): number => m.type === 'point' ? 0 : m.type === 'polyline' ? 1
      : m.type === 'circle' && !cached(m).fill ? 1 : 2;
    const area = (m: Marker): number => { const b = cached(m).bbox; return (b[2] - b[0]) * (b[3] - b[1]); };
    // Areas: the smallest first (a claim inside a realm must stay clickable; the realm is
    // reachable everywhere else). Points and lines: the topmost first.
    this.hitOrder = [...this.items].sort((a, b) => {
      const r = rank(a) - rank(b);
      if (r) return r;
      return rank(a) === 2 ? area(a) - area(b) || cached(b).z - cached(a).z
        : cached(b).z - cached(a).z;
    });
    this.hitOrderFor = this.items;
    return this.hitOrder;
  }

  hitTest(sx: number, sy: number, cam: Camera): Marker | null {
    const s = cam.scale;
    const w = cam.screenToWorld(sx, sy);
    const wx = w.x, wz = w.z;
    for (const m of this.ordered()) {
      const c = cached(m);
      if (cam.zoom < c.minZoom || cam.zoom > c.maxZoom) continue;
      const [bx0, bz0, bx1, bz1] = c.bbox;
      const pad = 12 / s;
      if (wx < bx0 - pad || wx > bx1 + pad || wz < bz0 - pad || wz > bz1 + pad) continue;
      if (m.type === 'point' && m.pos) {
        if (cam.mode3d) {
          const pr = cam.project(m.pos.x, m.pos.z);
          if (pr.depth < 0) continue;
          const dx = pr.x - sx, dy = pr.y - sy;
          if (dx * dx + dy * dy <= 11 * 11) return m;
        } else {
          const dx = (m.pos.x - wx) * s, dz = (m.pos.z - wz) * s;
          if (dx * dx + dz * dz <= 11 * 11) return m;
        }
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