import type { Camera } from './camera';
import type { Pos } from './types';
import type { GestureInterceptor } from './input';
import { cssVar, parseColor, rgba, clamp } from './util';
import { ringArea, ringPerimeter, formatArea, formatLength, shapeCentroid } from './geometry';

export interface MeasureHost { cam: Camera; invalidate(): void }

/** Ruler: click points to measure distance; double-click closes a loop for area. */
export class MeasureTool implements GestureInterceptor {
  private host: MeasureHost;
  enabled = false;
  private points: Pos[] = [];
  private cursor: Pos = { x: 0, z: 0 };
  private closed = false;

  constructor(host: MeasureHost) { this.host = host; }

  toggle(): boolean {
    this.enabled = !this.enabled;
    if (!this.enabled) this.clear();
    this.host.invalidate();
    return this.enabled;
  }

  clear(): void {
    this.points = [];
    this.closed = false;
    this.host.invalidate();
  }

  get hasPoints(): boolean { return this.points.length > 0; }

  /** Context-menu action: begin measuring from a fixed world position. */
  startAt(p: Pos): void {
    this.enabled = true;
    this.closed = false;
    this.points = [{ x: Math.round(p.x), z: Math.round(p.z) }];
    this.cursor = { ...this.points[0] };
    this.host.invalidate();
  }

  active(): boolean { return this.enabled; }

  down(sx: number, sy: number, _e: PointerEvent): boolean {
    if (!this.enabled) return false;
    const w = this.host.cam.screenToWorld(sx, sy);
    const p = { x: Math.round(w.x), z: Math.round(w.z) };
    if (this.closed) { this.points = []; this.closed = false; }
    this.points.push(p);
    this.cursor = p;
    this.host.invalidate();
    return true;
  }

  move(sx: number, sy: number, _e: PointerEvent): void {
    if (!this.enabled) return;
    const w = this.host.cam.screenToWorld(sx, sy);
    this.cursor = { x: w.x, z: w.z };
    this.host.invalidate();
  }

  up(): void { /* points committed on down */ }

  dbl(_sx: number, _sy: number): boolean {
    if (!this.enabled || this.points.length < 3) return false;
    // drop the duplicate finishing vertex, then close
    const last = this.points[this.points.length - 1];
    const prev = this.points[this.points.length - 2];
    if (last && prev && last.x === prev.x && last.z === prev.z) this.points.pop();
    this.closed = true;
    this.host.invalidate();
    return true;
  }

  cancel(): void { this.clear(); }

  draw(ctx: CanvasRenderingContext2D, cam: Camera): void {
    if (!this.enabled || this.points.length === 0) return;
    const amber = cssVar('--amber') || '#f5a623';
    const diamond = cssVar('--diamond') || '#4fd6e0';
    const P = (x: number, z: number) => cam.project(x, z);
    const pts = this.points;
    const col = parseColor(amber)!;
    ctx.save();
    ctx.lineJoin = 'round'; ctx.lineCap = 'round';

    const path = this.closed ? pts : [...pts, this.cursor];
    ctx.beginPath();
    path.forEach((p, i) => {
      const q = P(p.x, p.z);
      if (i === 0) { ctx.moveTo(q.x, q.y); return; }
      const a = path[i - 1];
      const n = cam.mode3d ? clamp(Math.ceil(Math.hypot(p.x - a.x, p.z - a.z) * cam.scale / 24), 1, 32) : 1;
      for (let k = 1; k <= n; k++) {
        const t = k / n;
        const m = P(a.x + (p.x - a.x) * t, a.z + (p.z - a.z) * t);
        ctx.lineTo(m.x, m.y);
      }
    });
    if (this.closed) ctx.closePath();
    if (this.closed && pts.length >= 3) {
      ctx.fillStyle = rgba(parseColor(diamond)!, 0.14);
      ctx.fill();
    }
    ctx.strokeStyle = rgba(col, 0.95);
    ctx.lineWidth = 2;
    ctx.setLineDash(this.closed ? [] : [7, 4]);
    ctx.stroke();
    ctx.setLineDash([]);

    // segment labels
    ctx.font = '600 10px system-ui, sans-serif';
    ctx.textAlign = 'center'; ctx.textBaseline = 'middle';
    const segs = this.closed ? pts.length : pts.length - 1;
    for (let i = 0; i < segs; i++) {
      const a = pts[i], b = pts[(i + 1) % pts.length];
      const len = Math.hypot(b.x - a.x, b.z - a.z);
      if (len < 1) continue;
      const m = P((a.x + b.x) / 2, (a.z + b.z) / 2);
      this.label(ctx, m.x, m.y, formatLength(len), amber);
    }
    // vertices
    for (const p of pts) {
      const q = P(p.x, p.z);
      ctx.beginPath(); ctx.arc(q.x, q.y, 4, 0, Math.PI * 2);
      ctx.fillStyle = rgba(col, 1); ctx.fill();
      ctx.lineWidth = 1.5; ctx.strokeStyle = 'rgba(10,14,12,0.85)'; ctx.stroke();
    }

    // total / area badge near cursor or centroid
    if (this.closed && pts.length >= 3) {
      const area = ringArea(pts);
      const peri = ringPerimeter(pts, true);
      const c = shapeCentroid({ id: '', layer: '', type: 'polygon', points: pts });
      const q = P(c.x, c.z);
      this.label(ctx, q.x, q.y, `${formatArea(area)} · ${formatLength(peri)}`, diamond, true);
    } else {
      const total = ringPerimeter([...pts, this.cursor], false);
      const q = P(this.cursor.x, this.cursor.z);
      this.label(ctx, q.x + 16, q.y - 16, `Σ ${formatLength(total)}`, amber, true);
    }
    ctx.restore();
  }

  private label(ctx: CanvasRenderingContext2D, x: number, y: number, text: string, color: string, big = false): void {
    ctx.save();
    ctx.font = `${big ? '700 12px' : '600 10px'} system-ui, sans-serif`;
    const w = ctx.measureText(text).width + 12;
    const h = big ? 22 : 17;
    const bx = clamp(x - w / 2, 4, this.host.cam.width - w - 4);
    const by = clamp(y - h / 2, 4, this.host.cam.height - h - 4);
    ctx.fillStyle = 'rgba(12,16,14,0.88)';
    ctx.strokeStyle = rgba(parseColor(color)!, 0.5);
    ctx.lineWidth = 1;
    ctx.beginPath();
    const r = 5;
    ctx.moveTo(bx + r, by);
    ctx.arcTo(bx + w, by, bx + w, by + h, r);
    ctx.arcTo(bx + w, by + h, bx, by + h, r);
    ctx.arcTo(bx, by + h, bx, by, r);
    ctx.arcTo(bx, by, bx + w, by, r);
    ctx.closePath(); ctx.fill(); ctx.stroke();
    ctx.fillStyle = '#eafff0';
    ctx.textAlign = 'center'; ctx.textBaseline = 'middle';
    ctx.fillText(text, bx + w / 2, by + h / 2 + 0.5);
    ctx.restore();
  }
}