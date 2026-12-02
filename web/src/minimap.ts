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

const SIZE = 168;
const COLLAPSE_KEY = 'vibemap.minimapCollapsed';

interface Palette { accent: string; fill: string; void: string; halo: string }

/**
 * Collapsible corner overview: whole-world highest-lod tiles + live viewport footprint
 * (rotated with the 3D yaw, plus a view wedge in 3D). Redraws only when the camera,
 * overview or theme changed, and not at all while collapsed.
 */
export class Minimap {
  private host: MinimapHost;
  private root: HTMLElement;
  private app: HTMLElement;
  private toggle: HTMLButtonElement;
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
  private pal: Palette = { accent: '#34d562', fill: 'rgba(52,213,98,0.14)', void: '#060c08', halo: 'rgba(0,0,0,0.6)' };
  private themeObs: MutationObserver | null = null;
  // Last drawn state; frame() skips the canvas entirely when all match.
  private dirty = true;
  private lx = NaN; private lz = NaN; private ls = NaN; private lyaw = NaN;
  private lw = 0; private lh = 0; private l3d = false; private lov: HTMLCanvasElement | null = null;

  constructor(host: MinimapHost, app: HTMLElement) {
    this.host = host;
    this.app = app;
    this.root = el('div', 'minimap glass', { role: 'region', 'aria-label': 'Overview map' });
    const head = el('div', 'minimap-head');
    head.innerHTML = iconSvg('minimap', 13);
    head.appendChild(el('span', 'minimap-title')).textContent = 'Overview';
    this.toggle = el('button', 'btn minimap-toggle', { type: 'button', 'aria-expanded': 'true' });
    this.toggle.innerHTML = iconSvg('chevron', 14);
    this.toggle.addEventListener('click', () => this.setCollapsed(!this.collapsed));
    head.appendChild(this.toggle);
    this.root.appendChild(head);

    const frame = el('div', 'minimap-frame');
    this.canvas = el('canvas', 'minimap-canvas');
    this.canvas.width = SIZE * this.dpr;
    this.canvas.height = SIZE * this.dpr;
    this.canvas.style.width = `${SIZE}px`;
    this.canvas.style.height = `${SIZE}px`;
    this.ctx = this.canvas.getContext('2d')!;
    this.canvas.setAttribute('role', 'img');
    this.canvas.setAttribute('aria-label', 'World overview map. Click or drag to navigate.');
    frame.appendChild(this.canvas);
    frame.appendChild(el('span', 'minimap-n')).textContent = 'N';
    this.root.appendChild(frame);
    app.appendChild(this.root);

    this.canvas.addEventListener('pointerdown', e => {
      if (e.button !== 0 && e.pointerType === 'mouse') return;
      this.dragging = true;
      this.root.classList.add('dragging');
      this.canvas.setPointerCapture(e.pointerId);
      this.nav(e);
    });
    this.canvas.addEventListener('pointermove', e => { if (this.dragging) this.nav(e); });
    const end = (e: PointerEvent) => {
      this.dragging = false;
      this.root.classList.remove('dragging');
      try { this.canvas.releasePointerCapture(e.pointerId); } catch { /* not captured */ }
    };
    this.canvas.addEventListener('pointerup', end);
    this.canvas.addEventListener('pointercancel', end);

    this.readPalette();
    this.themeObs = new MutationObserver(() => { this.readPalette(); this.dirty = true; });
    this.themeObs.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });

    let stored = false;
    try { stored = localStorage.getItem(COLLAPSE_KEY) === '1'; } catch { /* storage blocked */ }
    this.setCollapsed(stored, false);
  }

  /** Canvas colours follow the theme tokens (read on theme change only). */
  private readPalette(): void {
    const cs = getComputedStyle(this.root);
    const accent = cs.getPropertyValue('--grass').trim() || '#34d562';
    const voidC = cs.getPropertyValue('--bg1').trim() || '#060c08';
    const light = document.documentElement.dataset.theme === 'light';
    this.pal = {
      accent,
      fill: hexAlpha(accent, 0.16),
      void: voidC,
      halo: light ? 'rgba(255,255,255,0.8)' : 'rgba(0,0,0,0.6)'
    };
  }

  private setCollapsed(c: boolean, persist = true): void {
    this.collapsed = c;
    this.root.classList.toggle('collapsed', c);
    this.app.classList.toggle('minimap-collapsed', c);
    this.toggle.setAttribute('aria-expanded', String(!c));
    this.toggle.setAttribute('aria-label', c ? 'Expand overview' : 'Collapse overview');
    this.toggle.title = c ? 'Expand overview' : 'Collapse overview';
    this.dirty = true;
    if (persist) {
      try { localStorage.setItem(COLLAPSE_KEY, c ? '1' : '0'); } catch { /* storage blocked */ }
    }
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
    this.dirty = true;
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
    // Transparent offscreen: the void colour is painted per draw so theme flips are free.
    const off = document.createElement('canvas');
    off.width = SIZE * this.dpr; off.height = SIZE * this.dpr;
    const ctx = off.getContext('2d')!;
    ctx.scale(this.dpr, this.dpr);
    ctx.imageSmoothingQuality = 'high';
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
    this.dirty = true;
  }

  frame(): void {
    this.refresh();
    if (this.collapsed) return;
    const cam = this.host.cam;
    const yaw = cam.mode3d ? cam.yaw : 0;
    if (!this.dirty && cam.cx === this.lx && cam.cz === this.lz && cam.scale === this.ls && yaw === this.lyaw
      && cam.width === this.lw && cam.height === this.lh && cam.mode3d === this.l3d && this.overview === this.lov) return;
    this.dirty = false;
    this.lx = cam.cx; this.lz = cam.cz; this.ls = cam.scale; this.lyaw = yaw;
    this.lw = cam.width; this.lh = cam.height; this.l3d = cam.mode3d; this.lov = this.overview;

    const ctx = this.ctx;
    const p = this.pal;
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    ctx.fillStyle = p.void;
    ctx.fillRect(0, 0, SIZE, SIZE);
    if (this.overview) ctx.drawImage(this.overview, 0, 0, SIZE, SIZE);
    const b = this.bounds;
    if (!b) return;
    const scale = Math.min(SIZE / (b.maxX - b.minX || 1), SIZE / (b.maxZ - b.minZ || 1));
    const offX = (SIZE - (b.maxX - b.minX) * scale) / 2;
    const offY = (SIZE - (b.maxZ - b.minZ) * scale) / 2;
    const mx = clamp((cam.cx - b.minX) * scale + offX, 0, SIZE);
    const my = clamp((cam.cz - b.minZ) * scale + offY, 0, SIZE);
    // Viewport footprint, centred on the camera target and turned with the yaw
    // (screen-down maps to (sin yaw, cos yaw) on the ground).
    const hw = Math.max(2, cam.width / 2 / cam.scale * scale);
    const hh = Math.max(2, cam.height / 2 / cam.scale * scale);
    const sy = Math.sin(yaw), cy = Math.cos(yaw);
    ctx.save();
    ctx.translate(mx, my);
    ctx.transform(cy, -sy, sy, cy, 0, 0);
    ctx.lineJoin = 'round';
    ctx.beginPath();
    ctx.rect(-hw, -hh, hw * 2, hh * 2);
    ctx.fillStyle = p.fill;
    ctx.fill();
    ctx.lineWidth = 3;
    ctx.strokeStyle = p.halo;
    ctx.stroke();
    ctx.lineWidth = 1.5;
    ctx.strokeStyle = p.accent;
    ctx.stroke();
    if (cam.mode3d) {
      // Facing wedge: points "up" in view space = forward on the ground.
      const len = clamp(Math.min(hw, hh) * 0.9, 9, 26);
      ctx.beginPath();
      ctx.moveTo(0, 0);
      ctx.lineTo(-len * 0.45, -len);
      ctx.lineTo(len * 0.45, -len);
      ctx.closePath();
      ctx.fillStyle = p.fill;
      ctx.fill();
      ctx.lineWidth = 1;
      ctx.strokeStyle = p.accent;
      ctx.stroke();
    }
    ctx.restore();
    // Centre dot.
    ctx.beginPath();
    ctx.arc(mx, my, 2.6, 0, Math.PI * 2);
    ctx.fillStyle = p.accent;
    ctx.fill();
    ctx.lineWidth = 1.5;
    ctx.strokeStyle = p.halo;
    ctx.stroke();
  }

  dispose(): void {
    cancelAnimationFrame(this.frameReq);
    this.themeObs?.disconnect();
    this.app.classList.remove('minimap-collapsed');
    this.root.remove();
  }
}

/** `#rgb`/`#rrggbb` + alpha → rgba(); other colour syntaxes pass through opaque. */
function hexAlpha(c: string, a: number): string {
  let h = c.startsWith('#') ? c.slice(1) : '';
  if (h.length === 3) h = h[0] + h[0] + h[1] + h[1] + h[2] + h[2];
  if (h.length !== 6) return c;
  const n = parseInt(h, 16);
  if (Number.isNaN(n)) return c;
  return `rgba(${(n >> 16) & 255},${(n >> 8) & 255},${n & 255},${a})`;
}
