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
  /** Verb shown on the selected row ("Follow", "Open", ...). */
  verb: string;
  score: number;
  avatar?: string;
  /** Stable identity for the recent list; coordinates carry the raw query instead. */
  key: string;
  run(): void;
}

interface Recent { k: string; q?: string }

const RECENT_KEY = 'vibemap.search.recent';
const RECENT_MAX = 5;
const PER_GROUP = 6;
const MAX_RESULTS = 40;
const GROUP_ORDER = ['Recent', 'Go to', 'Players', 'Places', 'Layers', 'Categories', 'Worlds'];

function loadRecent(): Recent[] {
  try {
    const raw = localStorage.getItem(RECENT_KEY);
    const v: unknown = raw ? JSON.parse(raw) : [];
    if (!Array.isArray(v)) return [];
    return v.filter((r): r is Recent => !!r && typeof (r as Recent).k === 'string').slice(0, RECENT_MAX);
  } catch { return []; }
}

function saveRecent(list: Recent[]): void {
  try { localStorage.setItem(RECENT_KEY, JSON.stringify(list.slice(0, RECENT_MAX))); } catch { /* storage blocked */ }
}

let uid = 0;

/** Ctrl+K command palette: players, markers, layers, categories, coordinates, worlds. */
export class SearchPalette {
  private host: SearchHost;
  private app: HTMLElement;
  private scrim: HTMLElement | null = null;
  private input: HTMLInputElement | null = null;
  private listEl: HTMLElement | null = null;
  private countEl: HTMLElement | null = null;
  private rows: HTMLElement[] = [];
  private results: Result[] = [];
  private active = 0;
  private returnFocus: HTMLElement | null = null;
  private readonly listId = `search-list-${++uid}`;
  enabled = true;

  constructor(host: SearchHost, app: HTMLElement) {
    this.host = host;
    this.app = app;
    window.addEventListener('keydown', e => {
      if (!this.enabled) return;
      if ((e.ctrlKey || e.metaKey) && !e.altKey && (e.key === 'k' || e.key === 'K')) {
        e.preventDefault();
        if (this.scrim) this.close(); else this.open();
      }
    });
  }

  get open_(): boolean { return this.scrim !== null; }

  open(): void {
    if (this.scrim) { this.input?.focus(); return; }
    const prev = document.activeElement;
    this.returnFocus = prev instanceof HTMLElement && prev !== document.body ? prev : null;

    const scrim = el('div', 'search-scrim');
    const card = el('div', 'search-card glass glass-dense');
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');
    card.setAttribute('aria-label', 'Search the map');

    const head = el('div', 'search-head');
    head.innerHTML = iconSvg('search', 18);
    const input = el('input', 'search-input-big', {
      type: 'text', placeholder: 'Search players, places, layers… or type coordinates',
      'aria-label': 'Search', autocomplete: 'off', spellcheck: 'false',
      role: 'combobox', 'aria-expanded': 'true', 'aria-autocomplete': 'list', 'aria-controls': this.listId
    });
    head.appendChild(input);
    const esc = el('button', 'search-kbd', { type: 'button', 'aria-label': 'Close search' });
    esc.textContent = 'Esc';
    esc.addEventListener('click', () => this.close());
    head.appendChild(esc);
    card.appendChild(head);

    const list = el('div', 'search-list', { id: this.listId, role: 'listbox', 'aria-label': 'Results' });
    card.appendChild(list);

    const foot = el('div', 'search-foot');
    foot.innerHTML =
      '<span><kbd>↑</kbd><kbd>↓</kbd> navigate</span><span><kbd>↵</kbd> open</span><span><kbd>esc</kbd> close</span>';
    const count = el('span', 'search-count');
    count.setAttribute('aria-live', 'polite');
    foot.appendChild(count);
    card.appendChild(foot);

    scrim.appendChild(card);
    scrim.addEventListener('pointerdown', e => { if (e.target === scrim) this.close(); });
    this.app.appendChild(scrim);
    this.scrim = scrim;
    this.input = input;
    this.listEl = list;
    this.countEl = count;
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
    this.countEl = null;
    this.rows = [];
    s.classList.add('closing');
    setTimeout(() => s.remove(), 160);
    const back = this.returnFocus;
    this.returnFocus = null;
    if (back && back.isConnected) back.focus({ preventScroll: true });
  }

  private onKey(e: KeyboardEvent): void {
    switch (e.key) {
      case 'Escape': e.preventDefault(); e.stopPropagation(); this.close(); return;
      case 'ArrowDown': e.preventDefault(); this.move(1); return;
      case 'ArrowUp': e.preventDefault(); this.move(-1); return;
      case 'PageDown': e.preventDefault(); this.setActive(Math.min(this.active + 5, this.results.length - 1)); return;
      case 'PageUp': e.preventDefault(); this.setActive(Math.max(this.active - 5, 0)); return;
      case 'Enter': e.preventDefault(); this.runActive(); return;
      case 'Tab':
        // Keep focus in the dialog; Tab acts like the arrows.
        e.preventDefault(); this.move(e.shiftKey ? -1 : 1); return;
    }
  }

  private move(d: number): void {
    const n = this.results.length;
    if (!n) return;
    this.setActive((this.active + d + n) % n);
  }

  /** Moves the selection by toggling two rows; never rebuilds the list. */
  private setActive(i: number, scroll = true): void {
    if (i < 0 || i >= this.rows.length) return;
    const prev = this.rows[this.active];
    if (prev) { prev.classList.remove('on'); prev.setAttribute('aria-selected', 'false'); }
    this.active = i;
    const row = this.rows[i];
    row.classList.add('on');
    row.setAttribute('aria-selected', 'true');
    this.input?.setAttribute('aria-activedescendant', row.id);
    if (scroll) row.scrollIntoView({ block: 'nearest' });
  }

  private runActive(): void {
    const r = this.results[this.active];
    if (!r) return;
    this.remember(r);
    this.close();
    r.run();
  }

  private remember(r: Result): void {
    const entry: Recent = r.group === 'Go to' ? { k: r.key, q: this.input?.value.trim() ?? '' } : { k: r.key };
    const list = loadRecent().filter(x => x.k !== entry.k && !(entry.q && x.q === entry.q));
    list.unshift(entry);
    saveRecent(list);
  }

  private coordResult(q: string, score: number): Result | null {
    const c = parseCoords(q);
    if (!c) return null;
    const h = this.host;
    return {
      icon: 'crosshair', group: 'Go to', verb: 'Jump', score,
      key: `go:${Math.round(c.x)},${Math.round(c.z)}`,
      title: `${formatInt(c.x)}, ${formatInt(c.z)}`,
      sub: c.y !== undefined ? `x ${formatInt(c.x)} · y ${formatInt(c.y)} · z ${formatInt(c.z)}` : 'Jump to coordinates',
      run: () => { h.flyTo(c.x, c.z, Math.max(h.cam.zoom, 0.5)); h.pulse({ x: c.x, z: c.z }); }
    };
  }

  /** Every candidate, scored against `query` (score 0 for all when empty). */
  private candidates(query: string, out: Result[]): void {
    const h = this.host;
    const empty = !query;
    const score = (text: string): number | null => empty ? 0 : fuzzyScore(query, text);

    for (const p of h.players()) {
      const s = score(p.name);
      if (s === null) continue;
      out.push({
        icon: 'users', group: 'Players', verb: 'Follow', score: s + 40, avatar: avatarDataUrl(p.uuid),
        key: `p:${p.uuid}`,
        title: p.name, sub: `${p.world} · ${formatInt(p.x)}, ${formatInt(p.z)}`,
        run: () => h.followPlayer(p.uuid)
      });
    }

    for (const m of h.markers()) {
      const label = m.label ?? '';
      const tip = m.tooltip ?? '';
      const s = empty ? 0 : Math.max(score(label) ?? -1, (score(tip) ?? -1) - 6);
      if (s < 0) continue;
      const c = shapeCentroid(m);
      out.push({
        icon: m.type === 'point' && m.icon && hasIcon(m.icon) ? m.icon : m.type === 'circle' ? 'circle' : m.type === 'rect' ? 'rect' : m.type === 'polyline' ? 'line' : 'polygon',
        group: 'Places', verb: 'Show', score: s + 20,
        key: `m:${m.layer}:${m.id}`,
        title: label || 'Untitled marker', sub: `${m.layer} · ${formatInt(c.x)}, ${formatInt(c.z)}`,
        run: () => { h.flyTo(c.x, c.z, Math.max(h.cam.zoom, 0.5)); h.pulse(c); h.openMarker(m); }
      });
    }

    for (const l of h.layers()) {
      const s = score(l.label);
      if (s !== null) {
        out.push({
          icon: 'layers', group: 'Layers', verb: 'Show', score: s + 10,
          key: `l:${l.id}`,
          title: l.label, sub: l.owner === 'editor' ? 'Editor layer' : 'Plugin layer',
          run: () => h.focusLayer(l.id)
        });
      }
      for (const cat of l.categories ?? []) {
        const cs = score(cat.label);
        if (cs === null) continue;
        out.push({
          icon: cat.icon && hasIcon(cat.icon) ? cat.icon : 'list', group: 'Categories', verb: 'Show', score: cs + 5,
          key: `c:${l.id}:${cat.label}`,
          title: cat.label, sub: l.label,
          run: () => h.focusLayer(l.id)
        });
      }
    }

    const current = h.world();
    for (const w of h.worlds()) {
      const s = score(w.name);
      if (s === null) continue;
      out.push({
        icon: 'globe', group: 'Worlds', verb: w.name === current ? 'Current' : 'Switch', score: s + 8,
        key: `w:${w.name}`,
        title: w.name, sub: w.dimension.replace('minecraft:', ''),
        run: () => h.setWorld(w.name)
      });
    }
  }

  private query(q: string): void {
    const query = q.trim();
    const all: Result[] = [];
    let picked: Result[];

    if (!query) {
      this.candidates('', all);
      picked = [];
      // Recent picks first, re-resolved against live data so stale entries drop out.
      const byKey = new Map<string, Result>();
      for (const r of all) byKey.set(r.key, r);
      const used = new Set<string>();
      for (const rec of loadRecent()) {
        const live = rec.q ? this.coordResult(rec.q, 0) : byKey.get(rec.k);
        if (!live || used.has(live.key)) continue;
        used.add(live.key);
        picked.push({ ...live, group: 'Recent' });
      }
      // Then a short browse list: players online, worlds, layers.
      const take = (group: string, n: number) => {
        let k = 0;
        for (const r of all) {
          if (k >= n) break;
          if (r.group === group && !used.has(r.key)) { picked.push(r); k++; }
        }
      };
      take('Players', PER_GROUP);
      take('Worlds', PER_GROUP);
      take('Layers', PER_GROUP);
    } else {
      const coord = this.coordResult(query, 1e6);
      if (coord) all.push(coord);
      this.candidates(query, all);
      // Group by kind, rank groups by their best hit, keep the best few of each.
      const groups = new Map<string, Result[]>();
      for (const r of all) {
        let g = groups.get(r.group);
        if (!g) { g = []; groups.set(r.group, g); }
        g.push(r);
      }
      const ranked: { best: number; items: Result[] }[] = [];
      const single = groups.size === 1;
      for (const items of groups.values()) {
        items.sort((a, b) => b.score - a.score);
        ranked.push({ best: items[0].score, items: single ? items : items.slice(0, PER_GROUP) });
      }
      ranked.sort((a, b) => b.best - a.best ||
        GROUP_ORDER.indexOf(a.items[0].group) - GROUP_ORDER.indexOf(b.items[0].group));
      picked = [];
      for (const g of ranked) for (const r of g.items) picked.push(r);
    }

    this.results = picked.slice(0, MAX_RESULTS);
    this.active = 0;
    this.render(query);
  }

  private render(query: string): void {
    const list = this.listEl;
    if (!list) return;
    list.textContent = '';
    this.rows = [];
    this.input?.removeAttribute('aria-activedescendant');
    const n = this.results.length;
    if (this.countEl) this.countEl.textContent = query ? (n ? `${n} result${n === 1 ? '' : 's'}` : 'No results') : '';

    if (!n) {
      const empty = el('div', 'search-empty');
      const ic = el('div', 'search-empty-icon');
      ic.innerHTML = iconSvg(query ? 'search' : 'map', 22);
      empty.appendChild(ic);
      const title = el('div', 'search-empty-title');
      if (query) {
        title.textContent = 'No matches for ';
        title.appendChild(el('q')).textContent = query;
      } else {
        title.textContent = 'Nothing to search yet';
      }
      empty.appendChild(title);
      empty.appendChild(el('div', 'search-empty-hint')).textContent = query
        ? 'Try a player, a place name, or coordinates like “120 -340”.'
        : 'Type coordinates like “120 -340” to jump anywhere.';
      list.appendChild(empty);
      return;
    }

    const lower = query.toLowerCase();
    let lastGroup = '';
    let groupEl: HTMLElement | null = null;
    this.results.forEach((r, i) => {
      if (r.group !== lastGroup || !groupEl) {
        groupEl = el('div', 'search-group', { role: 'group' });
        const head = el('div', 'search-group-head', { 'aria-hidden': 'true' });
        if (r.group === 'Recent') head.innerHTML = iconSvg('clock', 11);
        head.appendChild(el('span')).textContent = r.group;
        groupEl.setAttribute('aria-label', r.group);
        groupEl.appendChild(head);
        list.appendChild(groupEl);
        lastGroup = r.group;
      }
      const on = i === this.active;
      const row = el('div', 'search-row' + (on ? ' on' : ''), {
        role: 'option', id: `${this.listId}-${i}`, 'aria-selected': String(on)
      });
      if (r.avatar) {
        const av = el('span', 'search-icon search-icon-avatar');
        av.appendChild(el('img', 'search-avatar', { src: r.avatar, alt: '', width: '20', height: '20' }));
        row.appendChild(av);
      } else {
        const ic = el('span', `search-icon g-${r.group === 'Recent' ? 'recent' : r.group.toLowerCase().replace(/\s+/g, '')}`);
        ic.innerHTML = iconSvg(r.icon, 16);
        row.appendChild(ic);
      }
      const meta = el('div', 'search-meta');
      const title = meta.appendChild(el('div', 'search-title'));
      appendHighlighted(title, r.title, lower);
      meta.appendChild(el('div', 'search-sub')).textContent = r.sub;
      row.appendChild(meta);
      const act = el('span', 'search-enter', { 'aria-hidden': 'true' });
      act.textContent = r.verb;
      act.appendChild(el('kbd')).textContent = '↵';
      row.appendChild(act);
      row.addEventListener('click', () => { this.active = i; this.runActive(); });
      row.addEventListener('pointermove', () => { if (this.active !== i) this.setActive(i, false); });
      groupEl.appendChild(row);
      this.rows.push(row);
    });
    if (this.rows[0]) this.input?.setAttribute('aria-activedescendant', this.rows[0].id);
    list.scrollTop = 0;
  }
}

/** Title text with the first literal occurrence of the query wrapped in <mark>. */
function appendHighlighted(parent: HTMLElement, text: string, lowerQuery: string): void {
  const at = lowerQuery ? text.toLowerCase().indexOf(lowerQuery) : -1;
  if (at < 0) { parent.textContent = text; return; }
  if (at > 0) parent.appendChild(document.createTextNode(text.slice(0, at)));
  parent.appendChild(el('mark')).textContent = text.slice(at, at + lowerQuery.length);
  if (at + lowerQuery.length < text.length) parent.appendChild(document.createTextNode(text.slice(at + lowerQuery.length)));
}
