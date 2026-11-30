import type { Camera } from './camera';
import type { Marker, Layer, Player, WorldInfo, Pos } from './types';
import { el, fuzzyScore, parseCoords, formatInt } from './util';
import { iconSvg, hasIcon } from './icons';
import { shapeCentroid } from './geometry';
import { avatarDataUrl } from './ui';

export interface SearchHost {
  cam: Camera;
  players(): Player[];
  markers(): Marker[];
  layers(): Layer[];
  world(): string;
  worlds(): WorldInfo[];
  flyTo(x: number, z: number, zoom?: number): void;
  pulse(pos: Pos): void;
  followPlayer(uuid: string): void;
  openMarker(m: Marker): void;
  setWorld(name: string): void;
  focusLayer(layerId: string): void;
}

interface Result {
  icon: string;
  title: string;
  sub: string;
  group: string;
  score: number;
  avatar?: string;
  run(): void;
}

/** Ctrl+K command palette: players, markers, layers, categories, coordinates, worlds. */
export class SearchPalette {
  private host: SearchHost;
  private app: HTMLElement;
  private scrim: HTMLElement | null = null;
  private input: HTMLInputElement | null = null;
  private listEl: HTMLElement | null = null;
  private results: Result[] = [];
  private active = 0;

  constructor(host: SearchHost, app: HTMLElement) {
    this.host = host;
    this.app = app;
    window.addEventListener('keydown', e => {
      if ((e.ctrlKey || e.metaKey) && (e.key === 'k' || e.key === 'K')) {
        e.preventDefault();
        if (this.scrim) this.close(); else this.open();
      }
    });
  }

  get open_(): boolean { return this.scrim !== null; }

  open(): void {
    if (this.scrim) { this.input?.focus(); return; }
    const scrim = el('div', 'search-scrim');
    const card = el('div', 'search-card glass');
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');
    card.setAttribute('aria-label', 'Search the map');
    const head = el('div', 'search-head');
    head.innerHTML = iconSvg('search', 18);
    const input = el('input', 'search-input-big', {
      type: 'text', placeholder: 'Search players, places, layers… or type coordinates',
      'aria-label': 'Search', autocomplete: 'off', spellcheck: 'false'
    });
    head.appendChild(input);
    const kbd = el('span', 'search-kbd');
    kbd.textContent = 'ESC';
    head.appendChild(kbd);
    card.appendChild(head);
    const list = el('div', 'search-list');
    list.setAttribute('role', 'listbox');
    card.appendChild(list);
    const foot = el('div', 'search-foot');
    foot.innerHTML = `<span><b>↑↓</b> navigate</span><span><b>↵</b> open</span><span><b>esc</b> close</span>`;
    card.appendChild(foot);
    scrim.appendChild(card);
    scrim.addEventListener('pointerdown', e => { if (e.target === scrim) this.close(); });
    this.app.appendChild(scrim);
    this.scrim = scrim;
    this.input = input;
    this.listEl = list;
    input.addEventListener('input', () => this.query(input.value));
    input.addEventListener('keydown', e => this.onKey(e));
    this.query('');
    // Focus synchronously (button clicks steal focus back after the handler),
    // then re-assert next frame in case the entrance animation delayed layout.
    input.focus({ preventScroll: true });
    requestAnimationFrame(() => { if (this.input === input) input.focus({ preventScroll: true }); });
  }

  close(): void {
    if (!this.scrim) return;
    const s = this.scrim;
    this.scrim = null;
    this.input = null;
    this.listEl = null;
    s.classList.add('closing');
    setTimeout(() => s.remove(), 160);
  }

  private onKey(e: KeyboardEvent): void {
    if (e.key === 'Escape') { e.preventDefault(); this.close(); return; }
    if (e.key === 'ArrowDown') { e.preventDefault(); this.move(1); return; }
    if (e.key === 'ArrowUp') { e.preventDefault(); this.move(-1); return; }
    if (e.key === 'Enter') { e.preventDefault(); this.runActive(); return; }
  }

  private move(d: number): void {
    if (!this.results.length) return;
    this.active = (this.active + d + this.results.length) % this.results.length;
    this.render();
    const node = this.listEl?.querySelector('.search-row.on') as HTMLElement | null;
    node?.scrollIntoView({ block: 'nearest' });
  }

  private runActive(): void {
    const r = this.results[this.active];
    if (!r) return;
    this.close();
    r.run();
  }

  private query(q: string): void {
    const query = q.trim();
    const out: Result[] = [];
    const h = this.host;

    // Coordinates first when the input parses as coords.
    const coords = parseCoords(query);
    if (coords && query) {
      out.push({
        icon: 'crosshair', group: 'Go to', score: 1e6,
        title: `${formatInt(coords.x)}, ${formatInt(coords.z)}`,
        sub: coords.y !== undefined ? `x ${formatInt(coords.x)} · y ${formatInt(coords.y)} · z ${formatInt(coords.z)}` : 'Jump to coordinates',
        run: () => { h.flyTo(coords.x, coords.z, Math.max(h.cam.zoom, 0.5)); h.pulse({ x: coords.x, z: coords.z }); }
      });
    }

    const score = (text: string): number | null => query ? fuzzyScore(query, text) : 0;

    for (const p of h.players()) {
      const s = score(p.name);
      if (s === null) continue;
      out.push({
        icon: 'users', group: 'Players', score: s + 40, avatar: avatarDataUrl(p.uuid),
        title: p.name, sub: `${p.world} · ${formatInt(p.x)}, ${formatInt(p.z)}`,
        run: () => h.followPlayer(p.uuid)
      });
    }

    for (const m of h.markers()) {
      const label = m.label ?? '';
      const tip = m.tooltip ?? '';
      const s = Math.max(score(label) ?? -1, (score(tip) ?? -1) - 6);
      if (s < 0) continue;
      const c = shapeCentroid(m);
      out.push({
        icon: m.type === 'point' && m.icon && hasIcon(m.icon) ? m.icon : m.type === 'circle' ? 'circle' : m.type === 'rect' ? 'rect' : m.type === 'polyline' ? 'line' : 'polygon',
        group: 'Places', score: s + 20,
        title: label || 'Untitled marker', sub: `${m.layer} · ${formatInt(c.x)}, ${formatInt(c.z)}`,
        run: () => { h.flyTo(c.x, c.z, Math.max(h.cam.zoom, 0.5)); h.pulse(c); h.openMarker(m); }
      });
    }

    for (const l of h.layers()) {
      const s = score(l.label);
      if (s === null) continue;
      out.push({
        icon: 'layers', group: 'Layers', score: s + 10,
        title: l.label, sub: l.owner === 'editor' ? 'Editor layer' : 'Plugin layer',
        run: () => h.focusLayer(l.id)
      });
      for (const cat of l.categories ?? []) {
        const cs = score(cat.label);
        if (cs === null) continue;
        out.push({
          icon: cat.icon && hasIcon(cat.icon) ? cat.icon : 'list', group: 'Categories', score: cs + 5,
          title: cat.label, sub: l.label,
          run: () => h.focusLayer(l.id)
        });
      }
    }

    for (const w of h.worlds()) {
      const s = score(w.name);
      if (s === null) continue;
      out.push({
        icon: 'globe', group: 'Worlds', score: s + 8,
        title: w.name, sub: w.dimension.replace('minecraft:', ''),
        run: () => h.setWorld(w.name)
      });
    }

    out.sort((a, b) => b.score - a.score);
    this.results = out.slice(0, 40);
    this.active = 0;
    this.render();
  }

  private render(): void {
    const list = this.listEl;
    if (!list) return;
    list.textContent = '';
    if (!this.results.length) {
      list.appendChild(el('div', 'search-empty')).textContent = 'No matches. Try a name, place or “x z” coordinates.';
      return;
    }
    let lastGroup = '';
    this.results.forEach((r, i) => {
      if (r.group !== lastGroup) {
        list.appendChild(el('div', 'search-group')).textContent = r.group;
        lastGroup = r.group;
      }
      const row = el('button', 'search-row' + (i === this.active ? ' on' : ''));
      row.setAttribute('role', 'option');
      row.setAttribute('aria-selected', String(i === this.active));
      if (r.avatar) {
        row.appendChild(el('img', 'search-avatar', { src: r.avatar, alt: '', width: '24', height: '24' }));
      } else {
        const ic = el('span', 'search-icon');
        ic.innerHTML = iconSvg(r.icon, 16);
        row.appendChild(ic);
      }
      const meta = el('div', 'search-meta');
      meta.appendChild(el('div', 'search-title')).textContent = r.title;
      meta.appendChild(el('div', 'search-sub')).textContent = r.sub;
      row.appendChild(meta);
      row.appendChild(el('span', 'search-enter')).textContent = '↵';
      row.addEventListener('click', () => { this.active = i; this.runActive(); });
      row.addEventListener('mousemove', () => { if (this.active !== i) { this.active = i; this.render(); } });
      list.appendChild(row);
    });
  }
}