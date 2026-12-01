import type { Camera, Bounds } from './camera';
import type { TileImage } from './renderer';
import { el, clamp } from './util';
import { iconSvg } from './icons';

export interface MinimapHost {
  cam: Camera;
  world(): string;
  maxLod(): number;
  tileSize(): number;
  loadTile(world: string, lod: number, tx: number, tz: number): Promise<TileImage | null>;
  navigate(x: number, z: number): void;
}

const SIZE = 176;

/** Collapsible corner overview: whole-world highest-lod tiles + live viewport rect. */
export class Minimap {
  private host: MinimapHost;
  private root: HTMLElement;
  private canvas: HTMLCanvasElement;
  private ctx: CanvasRenderingContext2D;
  private overview: HTMLCanvasElement | null = null;
  private bounds: Bounds | null = null;
  private lastWorld = '';
  private loadToken = 0;
  /** The camera bounds the current overview was built from (null = unbounded world). */
  private srcBounds: Bounds | null | undefined = undefined;
  private collapsed = false;
  private dragging = false;
  private dpr = Math.min(window.devicePixelRatio || 1, 2);
  private frameReq = 0;

  constructor(host: MinimapHost, app: HTMLElement) {
    this.host = host;
    this.root = el('div', 'minimap glass');
    const head = el('div', 'minimap-head');
    head.innerHTML = iconSvg('minimap', 13);
    head.appendChild(el('span')).textContent = 'Overview';
    const toggle = el('button', 'btn minimap-toggle');
    toggle.innerHTML = iconSvg('chevron', 13);
    toggle.setAttribute('aria-label', 'Collapse overview');
    toggle.addEventListener('click', () => this.setCollapsed(!this.collapsed));
    head.appendChild(toggle);
    this.root.appendChild(head);

    this.canvas = el('canvas', 'minimap-canvas');
    this.canvas.width = SIZE * this.dpr;
    this.canvas.height = SIZE * this.dpr;
    this.canvas.style.width = `${SIZE}px`;
    this.canvas.style.height = `${SIZE}px`;
    this.ctx = this.canvas.getContext('2d')!;
    this.canvas.setAttribute('role', 'img');
    this.canvas.setAttribute('aria-label', 'World overview map. Click or drag to navigate.');
    this.root.appendChild(this.canvas);
    app.appendChild(this.root);

    this.canvas.addEventListener('pointerdown', e => {
      this.dragging = true;
      this.canvas.setPointerCapture(e.pointerId);
      this.nav(e);
    });
    this.canvas.addEventListener('pointermove', e => { if (this.dragging) this.nav(e); });
    const end = (e: PointerEvent) => { this.dragging = false; try { this.canvas.releasePointerCapture(e.pointerId); } catch { /* */ } };
    this.canvas.addEventListener('pointerup', end);
    this.canvas.addEventListener('pointercancel', end);
    this.setCollapsed(false);
  }

  private setCollapsed(c: boolean): void {
    this.collapsed = c;
    this.root.classList.toggle('collapsed', c);
    const toggle = this.root.querySelector('.minimap-toggle') as HTMLElement;
    toggle.innerHTML = iconSvg('chevron', 13, c ? 'flip' : '');
    toggle.setAttribute('aria-label', c ? 'Expand overview' : 'Collapse overview');
  }

  private nav(e: PointerEvent): void {
    if (!this.bounds) return;
    const r = this.canvas.getBoundingClientRect();
    const k = SIZE / (r.width || SIZE);
    const px = clamp((e.clientX - r.left) * k, 0, SIZE);
    const py = clamp((e.clientY - r.top) * k, 0, SIZE);
    const b = this.bounds;
    const scale = Math.min(SIZE / (b.maxX - b.minX || 1), SIZE / (b.maxZ - b.minZ || 1));
    const offX = (SIZE - (b.maxX - b.minX) * scale) / 2;
    const offY = (SIZE - (b.maxZ - b.minZ) * scale) / 2;
    const wx = b.minX + (px - offX) / scale;
    const wz = b.minZ + (py - offY) / scale;
    this.host.navigate(wx, wz);
  }

  /** Rebuild the overview when the world (or its bounds) changes. */
  refresh(): void {
    const w = this.host.world();
    const b = this.host.cam.bounds ?? null;
    // Compare against the camera's own value (not the defaulted copy) so an unbounded
    // world doesn't restart the build every frame; an in-flight build counts as done.
    if (w === this.lastWorld && b === this.srcBounds) return;
    this.lastWorld = w;
    this.srcBounds = b;
    this.bounds = b ?? { minX: -2048, maxX: 2048, minZ: -2048, maxZ: 2048 };
    void this.build();
  }

  private async build(): Promise<void> {
    const token = ++this.loadToken;
    this.overview = null;
    const b = this.bounds!;
    const world = this.lastWorld;
    const lod = this.host.maxLod();
    const span = this.host.tileSize() * Math.pow(2, lod);
    const tx0 = Math.floor(b.minX / span), tx1 = Math.floor(b.maxX / span);
    const tz0 = Math.floor(b.minZ / span), tz1 = Math.floor(b.maxZ / span);
    const off = document.createElement('canvas');
    off.width = SIZE * this.dpr; off.height = SIZE * this.dpr;
    const ctx = off.getContext('2d')!;
    ctx.scale(this.dpr, this.dpr);
    ctx.fillStyle = 'rgba(20,26,22,0.6)';
    ctx.fillRect(0, 0, SIZE, SIZE);
    const scale = Math.min(SIZE / (b.maxX - b.minX || 1), SIZE / (b.maxZ - b.minZ || 1));
    const offX = (SIZE - (b.maxX - b.minX) * scale) / 2;
    const offY = (SIZE - (b.maxZ - b.minZ) * scale) / 2;
    const jobs: Promise<void>[] = [];
    let count = 0;
    for (let tx = tx0; tx <= tx1 && count < 25; tx++) {
      for (let tz = tz0; tz <= tz1 && count < 25; tz++) {
        count++;
        const wx = tx * span, wz = tz * span;
        jobs.push(this.host.loadTile(world, lod, tx, tz).then(img => {
          if (!img || token !== this.loadToken) return;
          const dx = (wx - b.minX) * scale + offX;
          const dy = (wz - b.minZ) * scale + offY;
          ctx.drawImage(img, dx, dy, span * scale, span * scale);
        }).catch(() => { /* missing tile */ }));
      }
    }
    await Promise.all(jobs);
    if (token !== this.loadToken) return;
    this.overview = off;
  }

  frame(): void {
    this.refresh();
    const ctx = this.ctx;
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    ctx.clearRect(0, 0, SIZE, SIZE);
    if (this.overview) ctx.drawImage(this.overview, 0, 0, SIZE, SIZE);
    else {
      ctx.fillStyle = 'rgba(20,26,22,0.6)';
      ctx.fillRect(0, 0, SIZE, SIZE);
    }
    const b = this.bounds;
    if (!b) return;
    const cam = this.host.cam;
    const scale = Math.min(SIZE / (b.maxX - b.minX || 1), SIZE / (b.maxZ - b.minZ || 1));
    const offX = (SIZE - (b.maxX - b.minX) * scale) / 2;
    const offY = (SIZE - (b.maxZ - b.minZ) * scale) / 2;
    const halfW = cam.width / 2 / cam.scale, halfH = cam.height / 2 / cam.scale;
    const x = (cam.cx - halfW - b.minX) * scale + offX;
    const y = (cam.cz - halfH - b.minZ) * scale + offY;
    const w = halfW * 2 * scale, h = halfH * 2 * scale;
    ctx.save();
    ctx.strokeStyle = 'rgba(111,212,79,0.95)';
    ctx.lineWidth = 1.5;
    ctx.fillStyle = 'rgba(111,212,79,0.12)';
    ctx.beginPath();
    ctx.rect(clamp(x, 0, SIZE), clamp(y, 0, SIZE), clamp(w, 2, SIZE), clamp(h, 2, SIZE));
    ctx.fill(); ctx.stroke();
    ctx.restore();
  }

  dispose(): void { cancelAnimationFrame(this.frameReq); this.root.remove(); }
}