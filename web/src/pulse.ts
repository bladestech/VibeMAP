import type { Camera } from './camera';
import type { Pos } from './types';
import { cssVar, parseColor, rgba } from './util';

interface Ring { x: number; z: number; start: number }

/** Expanding highlight rings drawn on the overlay to mark a fly-to target. */
export class Pulse {
  private rings: Ring[] = [];
  private duration = 1100;

  trigger(pos: Pos): void {
    this.rings.push({ x: pos.x, z: pos.z, start: performance.now() });
    if (this.rings.length > 6) this.rings.shift();
  }

  get active(): boolean { return this.rings.length > 0; }

  draw(ctx: CanvasRenderingContext2D, cam: Camera, now: number): void {
    if (!this.rings.length) return;
    const color = parseColor(cssVar('--amber') || '#f5a623')!;
    const ringPath = (x: number, z: number, radiusPx: number) => {
      ctx.beginPath();
      if (!cam.mode3d) {
        const p = cam.project(x, z);
        ctx.arc(p.x, p.y, radiusPx, 0, Math.PI * 2);
        return;
      }
      const wr = radiusPx / cam.scale;
      for (let i = 0; i <= 32; i++) {
        const a = (i / 32) * Math.PI * 2;
        const p = cam.project(x + Math.cos(a) * wr, z + Math.sin(a) * wr);
        if (i === 0) ctx.moveTo(p.x, p.y); else ctx.lineTo(p.x, p.y);
      }
      ctx.closePath();
    };
    ctx.save();
    this.rings = this.rings.filter(r => now - r.start < this.duration);
    for (const r of this.rings) {
      const t = (now - r.start) / this.duration;
      for (let k = 0; k < 2; k++) {
        const tt = t - k * 0.18;
        if (tt < 0 || tt > 1) continue;
        const radius = 8 + tt * 46;
        const alpha = (1 - tt) * 0.8;
        ringPath(r.x, r.z, radius);
        ctx.strokeStyle = rgba(color, alpha);
        ctx.lineWidth = 2.5 * (1 - tt) + 0.5;
        ctx.stroke();
      }
      ringPath(r.x, r.z, 3.5);
      ctx.fillStyle = rgba(color, 1 - t);
      ctx.fill();
    }
    ctx.restore();
  }
}