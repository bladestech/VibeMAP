import type { Camera } from './camera';
import type { Waypoint, HashPin, Pos } from './types';
import { el, uid, storageGet, storageSet, cssVar, parseColor, rgba, formatInt } from './util';
import { iconSvg, iconPath2D, MARKER_ICONS, hasIcon } from './icons';
import { toast, closeAnimated } from './ui';
import { panelHead, emptyState, dimension } from './panels';

export interface WaypointHost {
  cam: Camera;
  world(): string;
  worlds(): string[];
  flyTo(x: number, z: number, zoom?: number): void;
  pulse(pos: Pos): void;
  setWorld(name: string): void;
  pinUrl(wp: { world: string; x: number; z: number; name: string }): string;
  copy(text: string): void;
}

const COLORS = ['#f5a623', '#34d562', '#4fd6e0', '#e5484d', '#c678dd', '#5c9dff'];
const KEY = 'vibemap.waypoints';

/** Personal waypoints in localStorage: list, editor, share links, map pins. */
export class Waypoints {
  private host: WaypointHost;
  private app: HTMLElement;
  list: Waypoint[] = [];
  readonly root: HTMLElement;
  private body: HTMLElement;
  private sub: HTMLElement;
  private hashPin: HashPin | null = null;
  onClose: (() => void) | null = null;
  /** Fires after the list changes (add, edit, delete), e.g. to refresh the rail badge. */
  onListChange: (() => void) | null = null;
  private modal: HTMLElement | null = null;

  constructor(host: WaypointHost, app: HTMLElement) {
    this.host = host;
    this.app = app;
    try {
      const raw = JSON.parse(storageGet(KEY) ?? '[]') as Waypoint[];
      if (Array.isArray(raw)) this.list = raw.filter(w => w && typeof w.x === 'number' && typeof w.z === 'number');
    } catch { this.list = []; }

    this.root = el('section', 'panel glass glass-dense panel-waypoints');
    this.root.setAttribute('aria-label', 'Your waypoints');
    const { head, sub, actions } = panelHead('waypoint', 'Waypoints', 'Close waypoints panel', () => this.onClose?.());
    this.sub = sub;
    const addBtn = el('button', 'btn panel-action', {
      type: 'button', 'aria-label': 'Add waypoint at map centre', title: 'Add at map centre'
    });
    addBtn.innerHTML = iconSvg('plus', 16);
    addBtn.addEventListener('click', () => this.addAtCentre());
    actions.insertBefore(addBtn, actions.firstChild);
    this.root.appendChild(head);
    this.body = el('div', 'panel-body');
    this.root.appendChild(this.body);
    this.render();
  }

  private save(): void {
    storageSet(KEY, JSON.stringify(this.list));
    this.onListChange?.();
  }

  private addAtCentre(): void {
    const wp = this.add(this.host.cam.cx, this.host.cam.cz, this.host.world());
    this.host.pulse({ x: wp.x, z: wp.z });
  }

  setHashPin(pin: HashPin | null): void { this.hashPin = pin; }

  add(x: number, z: number, world: string, name?: string): Waypoint {
    const wp: Waypoint = {
      id: uid('wp'),
      name: name ?? `Waypoint ${this.list.length + 1}`,
      color: COLORS[this.list.length % COLORS.length],
      icon: 'waypoint',
      world, x: Math.round(x), z: Math.round(z)
    };
    this.list.push(wp);
    this.save();
    this.render();
    toast(`Waypoint “${wp.name}” added`, 'waypoint');
    return wp;
  }

  remove(id: string): void {
    this.list = this.list.filter(w => w.id !== id);
    this.save();
    this.render();
  }

  private go(wp: Waypoint): void {
    const switchAndGo = () => {
      this.host.flyTo(wp.x, wp.z, Math.max(this.host.cam.zoom, 0.5));
      this.host.pulse({ x: wp.x, z: wp.z });
    };
    if (wp.world !== this.host.world()) {
      this.host.setWorld(wp.world);
      setTimeout(switchAndGo, 350);
    } else switchAndGo();
  }

  private share(wp: Waypoint): void {
    this.host.copy(this.host.pinUrl(wp));
    toast('Waypoint link copied', 'link');
  }

  private render(): void {
    const scroll = this.body.scrollTop;
    this.body.textContent = '';
    const n = this.list.length;
    this.sub.textContent = n === 0 ? 'Saved in this browser' : `${n} saved`;
    if (!n) {
      const empty = emptyState('waypoint', 'No waypoints yet', 'Right-click the map, or press + to drop one at the centre.');
      this.body.appendChild(empty);
      return;
    }
    const ul = el('ul', 'wp-list');
    for (const wp of this.list) {
      const row = el('li', 'wp-row');
      row.style.setProperty('--wp', wp.color);
      // The whole left part is one "go" button; actions sit beside it.
      const go = el('button', 'wp-go', { type: 'button', 'aria-label': `Go to ${wp.name}` });
      const dot = el('span', 'wp-dot');
      dot.innerHTML = iconSvg(hasIcon(wp.icon) ? wp.icon : 'waypoint', 14);
      go.appendChild(dot);
      const meta = el('span', 'wp-meta');
      const name = el('span', 'wp-name');
      name.textContent = wp.name;
      name.title = wp.name;
      meta.appendChild(name);
      const line = el('span', 'wp-coords');
      const dim = dimension(wp.world);
      const w = line.appendChild(el('span', 'wp-world'));
      w.textContent = dim.label;
      w.dataset.dim = dim.kind;
      line.appendChild(el('span', 'wp-xz')).textContent = `${formatInt(wp.x)}, ${formatInt(wp.z)}`;
      meta.appendChild(line);
      go.appendChild(meta);
      go.addEventListener('click', () => this.go(wp));
      row.appendChild(go);
      const actions = el('div', 'wp-actions');
      const btn = (icon: string, label: string, cls = '') => {
        const b = el('button', 'btn wp-btn' + cls, { type: 'button', 'aria-label': `${label}: ${wp.name}`, title: label });
        b.innerHTML = iconSvg(icon, 14);
        actions.appendChild(b);
        return b;
      };
      btn('link', 'Copy share link').addEventListener('click', () => this.share(wp));
      btn('edit', 'Edit').addEventListener('click', () => this.openEditor(wp));
      btn('trash', 'Delete', ' danger').addEventListener('click', () => { this.remove(wp.id); toast('Waypoint deleted', 'trash'); });
      row.appendChild(actions);
      ul.appendChild(row);
    }
    this.body.appendChild(ul);
    this.body.scrollTop = scroll;
  }

  private openEditor(wp: Waypoint): void {
    this.closeModal();
    const scrim = el('div', 'modal-scrim');
    const card = el('div', 'modal glass');
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-label', 'Edit waypoint');
    const head = el('div', 'modal-head');
    const t = el('div', 'modal-title');
    t.innerHTML = iconSvg('waypoint', 17);
    t.appendChild(el('span')).textContent = 'Edit waypoint';
    head.appendChild(t);
    const close = el('button', 'btn panel-close');
    close.innerHTML = iconSvg('x', 15);
    close.addEventListener('click', () => this.closeModal());
    head.appendChild(close);
    card.appendChild(head);

    const body = el('div', 'modal-body');
    const name = el('input', 'field-input', { value: wp.name, 'aria-label': 'Waypoint name' });
    body.appendChild(name);
    const colorRow = el('div', 'wp-color-row');
    let color = wp.color;
    for (const c of COLORS) {
      const b = el('button', 'swatch' + (c === color ? ' on' : ''));
      b.style.background = c;
      b.setAttribute('aria-label', `Colour ${c}`);
      b.addEventListener('click', () => {
        color = c;
        colorRow.querySelectorAll('.swatch').forEach(s => s.classList.remove('on'));
        b.classList.add('on');
      });
      colorRow.appendChild(b);
    }
    body.appendChild(colorRow);
    const grid = el('div', 'icon-grid');
    let icon = wp.icon;
    for (const n of MARKER_ICONS) {
      const b = el('button', 'icon-cell' + (n === icon ? ' on' : ''));
      b.innerHTML = iconSvg(n, 18);
      b.title = n;
      b.addEventListener('click', () => {
        icon = n;
        grid.querySelectorAll('.icon-cell').forEach(s => s.classList.remove('on'));
        b.classList.add('on');
      });
      grid.appendChild(b);
    }
    body.appendChild(grid);
    card.appendChild(body);

    const foot = el('div', 'modal-foot');
    const cancel = el('button', 'btn ghost'); cancel.textContent = 'Cancel';
    cancel.addEventListener('click', () => this.closeModal());
    const save = el('button', 'btn primary'); save.textContent = 'Save';
    save.addEventListener('click', () => {
      wp.name = name.value.trim() || wp.name;
      wp.color = color;
      wp.icon = icon;
      this.save();
      this.render();
      this.closeModal();
    });
    foot.appendChild(cancel); foot.appendChild(save);
    card.appendChild(foot);
    scrim.appendChild(card);
    scrim.addEventListener('pointerdown', e => { if (e.target === scrim) this.closeModal(); });
    this.app.appendChild(scrim);
    this.modal = scrim;
    setTimeout(() => name.focus(), 50);
  }

  private closeModal(): void {
    if (!this.modal) return;
    const m = this.modal;
    this.modal = null;
    closeAnimated(m, 'closing', 160);
  }

  /** Draw personal waypoints + the shared hash pin on the overlay. */
  draw(ctx: CanvasRenderingContext2D, cam: Camera): void {
    const world = this.host.world();
    const put = (x: number, z: number, color: string, icon: string, label: string, big = false) => {
      const pr = cam.project(x, z);
      if (pr.depth < 0) return;
      this.pin(ctx, pr.x, pr.y, color, icon, label, big);
    };
    for (const wp of this.list) {
      if (wp.world !== world) continue;
      put(wp.x, wp.z, wp.color, hasIcon(wp.icon) ? wp.icon : 'waypoint', wp.name);
    }
    if (this.hashPin) {
      const amber = cssVar('--amber') || '#f5a623';
      put(this.hashPin.x, this.hashPin.z, amber, 'pin', this.hashPin.name, true);
    }
  }

  private pin(ctx: CanvasRenderingContext2D, sx: number, sy: number, color: string, icon: string, label: string, big = false): void {
    const cam = this.host.cam;
    if (sx < -40 || sx > cam.width + 40 || sy < -40 || sy > cam.height + 40) return;
    const c = parseColor(color) ?? parseColor('#f5a623')!;
    const r = big ? 11 : 9;
    ctx.save();
    // teardrop stem
    ctx.beginPath();
    ctx.moveTo(sx, sy);
    ctx.lineTo(sx - r * 0.7, sy - r * 1.1);
    ctx.lineTo(sx + r * 0.7, sy - r * 1.1);
    ctx.closePath();
    ctx.fillStyle = rgba(c, 0.9);
    ctx.fill();
    const cy = sy - r * 1.5;
    ctx.beginPath();
    ctx.arc(sx, cy, r, 0, Math.PI * 2);
    ctx.fillStyle = rgba(c, 1);
    ctx.shadowColor = rgba(c, 0.7); ctx.shadowBlur = big ? 16 : 10;
    ctx.fill();
    ctx.shadowBlur = 0;
    ctx.lineWidth = 2;
    ctx.strokeStyle = 'rgba(10,14,12,0.85)';
    ctx.stroke();
    const paths = iconPath2D(icon);
    const gs = (r * 1.1) / 24;
    ctx.translate(sx - r * 0.55, cy - r * 0.55);
    ctx.scale(gs, gs);
    ctx.lineWidth = 2.6; ctx.lineCap = 'round'; ctx.lineJoin = 'round';
    ctx.strokeStyle = 'rgba(10,14,12,0.92)';
    for (const p of paths) ctx.stroke(p);
    ctx.restore();
    if (label && cam.scale > 0.4) {
      ctx.save();
      ctx.font = '600 11px system-ui, sans-serif';
      ctx.textAlign = 'center'; ctx.textBaseline = 'middle';
      const ty = cy - r - 9;
      ctx.lineWidth = 3.5; ctx.strokeStyle = cssVar('--label-halo') || 'rgba(8,12,10,0.9)';
      ctx.strokeText(label, sx, ty);
      ctx.fillStyle = cssVar('--text') || '#eafff0';
      ctx.fillText(label, sx, ty);
      ctx.restore();
    }
  }

  close(): void { closeAnimated(this.root, 'closing', 200); }
}