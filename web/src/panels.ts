import type { Layer, Marker, Category, Player } from './types';
import { el, storageGet, storageSet, debounce, formatInt } from './util';
import { iconSvg, hasIcon } from './icons';
import { avatarDataUrl, closeAnimated } from './ui';

interface Node {
  key: string;
  label: string;
  icon: string | null;
  children: Node[];
  count: number;
  isLayer: boolean;
  parent: Node | null;
  owner: string | null;
}

type TriState = 'true' | 'false' | 'mixed';

/** Panel header: icon tile, title with a live sub-line, optional actions, close button. */
export function panelHead(icon: string, title: string, closeLabel: string, onClose: () => void):
  { head: HTMLElement; sub: HTMLElement; actions: HTMLElement } {
  const head = el('div', 'panel-head');
  const tile = el('span', 'panel-icon');
  tile.innerHTML = iconSvg(icon, 16);
  head.appendChild(tile);
  const text = el('div', 'panel-heading');
  const t = el('h2', 'panel-title');
  t.textContent = title;
  text.appendChild(t);
  const sub = el('span', 'panel-sub');
  sub.setAttribute('aria-live', 'polite');
  text.appendChild(sub);
  head.appendChild(text);
  const actions = el('div', 'panel-actions');
  const close = el('button', 'btn panel-close', { type: 'button', 'aria-label': closeLabel, title: 'Close' });
  close.innerHTML = iconSvg('x', 15);
  close.addEventListener('click', onClose);
  actions.appendChild(close);
  head.appendChild(actions);
  sheetDrag(head, onClose);
  return { head, sub, actions };
}

/** Phone bottom sheet: drag the header down to dismiss, release early to spring back. */
function sheetDrag(head: HTMLElement, onClose: () => void): void {
  const phone = matchMedia('(max-width: 720px)');
  let startY = 0, dy = 0, id = -1;
  let sheet: HTMLElement | null = null;
  head.addEventListener('pointerdown', e => {
    if (!phone.matches || e.button !== 0 || (e.target as Element).closest('button, input')) return;
    sheet = head.parentElement;
    if (!sheet) return;
    id = e.pointerId; startY = e.clientY; dy = 0;
    head.setPointerCapture(id);
    sheet.classList.remove('settle');
    sheet.classList.add('dragging');
  });
  head.addEventListener('pointermove', e => {
    if (e.pointerId !== id || !sheet) return;
    dy = Math.max(0, e.clientY - startY);
    sheet.style.transform = dy > 0 ? `translateY(${dy.toFixed(1)}px)` : '';
  });
  const end = (e: PointerEvent) => {
    if (e.pointerId !== id || !sheet) return;
    const s = sheet;
    id = -1; sheet = null;
    s.classList.remove('dragging');
    if (dy > 72) {
      onClose();
      setTimeout(() => { s.style.transform = ''; }, 260);
    } else {
      s.classList.add('settle');
      s.style.transform = '';
      setTimeout(() => s.classList.remove('settle'), 400);
    }
  };
  head.addEventListener('pointerup', end);
  head.addEventListener('pointercancel', end);
}

/** Empty state: a soft icon disc, one short title and one helpful line. */
export function emptyState(icon: string, title: string, hint: string): HTMLElement {
  const box = el('div', 'panel-empty');
  const disc = el('span', 'panel-empty-icon');
  disc.innerHTML = iconSvg(icon, 20);
  box.appendChild(disc);
  box.appendChild(el('div', 'panel-empty-title')).textContent = title;
  if (hint) box.appendChild(el('div', 'panel-empty-hint')).textContent = hint;
  return box;
}

/**
 * Layer panel: nested category tree with tri-state checkboxes, marker counts,
 * search filter and localStorage persistence.
 */
export class LayerPanel {
  readonly root: HTMLElement;
  private body: HTMLElement;
  private searchInput: HTMLInputElement;
  private treeHost: HTMLElement;
  private nodes: Node[] = [];
  private vis = new Map<string, boolean>();
  private parentOf = new Map<string, string | null>();
  private triEls = new Map<string, HTMLButtonElement>();
  private query = '';
  private collapsed = new Set<string>();
  onChange: (() => void) | null = null;
  onClose: (() => void) | null = null;

  constructor() {
    this.root = el('section', 'panel glass glass-dense panel-layers');
    this.root.setAttribute('aria-label', 'Map layers');
    const { head, sub } = panelHead('layers', 'Layers', 'Close layers panel', () => this.onClose?.());
    sub.id = 'layer-count';
    this.root.appendChild(head);

    const sw = el('div', 'filter');
    sw.innerHTML = iconSvg('search', 14);
    this.searchInput = el('input', 'filter-input', {
      type: 'search', placeholder: 'Filter layers', 'aria-label': 'Filter layers',
      autocomplete: 'off', spellcheck: 'false'
    });
    const clear = el('button', 'filter-clear', { type: 'button', 'aria-label': 'Clear filter', title: 'Clear' });
    clear.innerHTML = iconSvg('x', 12);
    clear.hidden = true;
    const apply = () => {
      const q = this.searchInput.value.trim().toLowerCase();
      clear.hidden = this.searchInput.value === '';
      if (q === this.query) return;
      this.query = q;
      this.rebuildTree();
    };
    const applySoon = debounce(apply, 110);
    this.searchInput.addEventListener('input', () => { clear.hidden = this.searchInput.value === ''; applySoon(); });
    this.searchInput.addEventListener('keydown', e => {
      if (e.key === 'Escape' && this.searchInput.value) {
        e.stopPropagation();
        this.searchInput.value = '';
        apply();
      }
    });
    clear.addEventListener('click', () => { this.searchInput.value = ''; apply(); this.searchInput.focus(); });
    sw.appendChild(this.searchInput);
    sw.appendChild(clear);
    this.root.appendChild(sw);

    this.body = el('div', 'panel-body');
    this.treeHost = el('div');
    this.body.appendChild(this.treeHost);
    this.root.appendChild(this.body);

    try {
      const saved = JSON.parse(storageGet('vibemap.vis') ?? '{}') as Record<string, boolean>;
      for (const k in saved) this.vis.set(k, !!saved[k]);
    } catch { /* fresh state */ }
  }

  setData(layers: Layer[], markers: Marker[]): void {
    const sorted = layers.slice().sort((a, b) => (b.priority ?? 0) - (a.priority ?? 0));
    this.parentOf.clear();
    const nodeById = new Map<string, Node>();
    const counts = this.countMarkers(markers);
    for (const l of sorted) {
      this.parentOf.set(l.id, l.parent ?? null);
      nodeById.set(l.id, this.buildNode(l, counts));
    }
    const roots: Node[] = [];
    for (const l of sorted) {
      const node = nodeById.get(l.id)!;
      const parentNode = l.parent ? nodeById.get(l.parent) : undefined;
      if (parentNode && parentNode !== node) {
        node.parent = parentNode;
        parentNode.children.push(node);
      } else {
        roots.push(node);
      }
    }
    this.nodes = roots;
    const total = markers.length;
    const sub = this.root.querySelector('#layer-count');
    if (sub) sub.textContent = `${formatInt(roots.length)} ${roots.length === 1 ? 'layer' : 'layers'} · ${formatInt(total)} markers`;
    this.rebuildTree();
  }

  /** One pass over the markers: count per layer and per category prefix ("layer:a", "layer:a/b"). */
  private countMarkers(markers: Marker[]): Map<string, number> {
    const counts = new Map<string, number>();
    const bump = (k: string) => counts.set(k, (counts.get(k) ?? 0) + 1);
    for (const m of markers) {
      bump(m.layer);
      const cat = m.category;
      if (!cat) continue;
      let i = cat.indexOf('/');
      while (i >= 0) {
        bump(`${m.layer}:${cat.slice(0, i)}`);
        i = cat.indexOf('/', i + 1);
      }
      bump(`${m.layer}:${cat}`);
    }
    return counts;
  }

  private buildNode(layer: Layer, counts: Map<string, number>): Node {
    const layerKey = layer.id;
    if (!this.vis.has(layerKey)) this.vis.set(layerKey, layer.default_visible !== false);
    const node: Node = {
      key: layerKey, label: layer.label, icon: 'layers', children: [], count: counts.get(layerKey) ?? 0,
      isLayer: true, parent: null, owner: layer.owner ?? null
    };
    const walk = (cats: Category[], path: string, parent: Node): Node[] =>
      cats.map(c => {
        const p = path ? `${path}/${c.id}` : c.id;
        const key = `${layer.id}:${p}`;
        if (!this.vis.has(key)) this.vis.set(key, c.default_visible !== false);
        const n: Node = {
          key, label: c.label, icon: c.icon && hasIcon(c.icon) ? c.icon : null,
          children: [], count: counts.get(key) ?? 0, isLayer: false, parent, owner: null
        };
        n.children = walk(c.children ?? [], p, n);
        return n;
      });
    node.children = walk(layer.categories ?? [], '', node);
    return node;
  }

  private state(n: Node): TriState {
    const own = this.vis.get(n.key) !== false;
    if (n.children.length === 0) return own ? 'true' : 'false';
    let on = own, off = !own;
    for (const c of n.children) {
      const s = this.state(c);
      if (s !== 'true') on = false;
      if (s !== 'false') off = false;
      if (!on && !off) return 'mixed';
    }
    return on ? 'true' : off ? 'false' : 'mixed';
  }

  private toggle(n: Node): void {
    const target = this.state(n) !== 'true';
    const setAll = (x: Node) => {
      this.vis.set(x.key, target);
      x.children.forEach(setAll);
    };
    setAll(n);
    if (target) {
      let p = n.parent;
      while (p) { this.vis.set(p.key, true); p = p.parent; }
    }
    this.persist();
    this.refreshTris();
    this.onChange?.();
  }

  private persist(): void {
    const obj: Record<string, boolean> = {};
    for (const [k, v] of this.vis) obj[k] = v;
    storageSet('vibemap.vis', JSON.stringify(obj));
  }

  private paintTri(btn: HTMLButtonElement, s: TriState, animate = false): void {
    if (btn.getAttribute('aria-checked') === s && btn.firstChild) return;
    // Draw the tick in only for user toggles, not when the whole tree is rebuilt.
    btn.classList.toggle('pop', animate);
    btn.setAttribute('aria-checked', s);
    btn.innerHTML = s === 'mixed' ? iconSvg('minus', 12) : iconSvg('check', 12);
    // The row reads the state too: hidden layers dim their label and count.
    btn.parentElement?.setAttribute('data-state', s);
  }

  private refreshTris(): void {
    const walk = (n: Node) => {
      const btn = this.triEls.get(n.key);
      if (btn) this.paintTri(btn, this.state(n), true);
      n.children.forEach(walk);
    };
    this.nodes.forEach(walk);
  }

  isVisible(m: Marker): boolean {
    // A marker shows only when its layer and every ancestor layer are visible.
    let lid: string | null | undefined = m.layer;
    const guard = new Set<string>();
    while (lid && !guard.has(lid)) {
      guard.add(lid);
      if (this.vis.get(lid) === false) return false;
      lid = this.parentOf.get(lid);
    }
    const path = m.category ?? '';
    if (!path) return true;
    let acc = '';
    for (const seg of path.split('/')) {
      acc = acc ? `${acc}/${seg}` : seg;
      if (this.vis.get(`${m.layer}:${acc}`) === false) return false;
    }
    return true;
  }

  private matches(n: Node): boolean {
    if (!this.query) return true;
    if (n.label.toLowerCase().includes(this.query)) return true;
    return n.children.some(c => this.matches(c));
  }

  private rebuildTree(): void {
    const scroll = this.body.scrollTop;
    this.treeHost.textContent = '';
    this.triEls.clear();
    const ul = el('ul', 'tree');
    ul.setAttribute('role', 'tree');
    ul.setAttribute('aria-label', 'Layers');
    let shown = 0;
    for (const n of this.nodes) {
      if (!this.matches(n)) continue;
      ul.appendChild(this.renderNode(n, 1));
      shown++;
    }
    if (shown === 0) {
      this.treeHost.appendChild(this.query
        ? emptyState('search', 'No matching layers', `Nothing matches “${this.searchInput.value.trim()}”. Try a shorter word.`)
        : emptyState('layers', 'No layers yet', 'Layers from the server and the editor show up here.'));
    } else {
      this.treeHost.appendChild(ul);
    }
    this.body.scrollTop = scroll;
  }

  private renderNode(n: Node, depth: number): HTMLElement {
    const li = el('li', 'tree-item');
    li.setAttribute('role', 'treeitem');
    li.setAttribute('aria-level', String(depth));
    const row = el('div', 'tree-row' + (n.isLayer ? ' layer-row' : ' cat'));

    const hasKids = n.children.length > 0;
    const isCollapsed = hasKids && this.collapsed.has(n.key) && !this.query;
    const kidsWrap = el('div', 'tree-children' + (isCollapsed ? ' collapsed' : ''));
    const twisty = el('button', 'twisty' + (hasKids ? '' : ' leaf') + (isCollapsed ? ' collapsed' : ''), { type: 'button' });
    if (hasKids) {
      twisty.innerHTML = iconSvg('chevron', 13);
      twisty.setAttribute('aria-label', (isCollapsed ? 'Expand ' : 'Collapse ') + n.label);
      li.setAttribute('aria-expanded', String(!isCollapsed));
      twisty.addEventListener('click', () => {
        const nowCollapsed = !this.collapsed.has(n.key);
        if (nowCollapsed) this.collapsed.add(n.key); else this.collapsed.delete(n.key);
        twisty.classList.toggle('collapsed', nowCollapsed);
        kidsWrap.classList.toggle('collapsed', nowCollapsed);
        twisty.setAttribute('aria-label', (nowCollapsed ? 'Expand ' : 'Collapse ') + n.label);
        li.setAttribute('aria-expanded', String(!nowCollapsed));
      });
    } else {
      twisty.tabIndex = -1;
      twisty.setAttribute('aria-hidden', 'true');
    }
    row.appendChild(twisty);

    const tri = el('button', 'tri', { type: 'button', role: 'checkbox', 'aria-label': 'Show ' + n.label });
    tri.addEventListener('click', () => this.toggle(n));
    this.triEls.set(n.key, tri);
    row.appendChild(tri);
    this.paintTri(tri, this.state(n));

    if (n.icon) {
      const ic = el('span', 'tree-icon');
      ic.innerHTML = iconSvg(n.icon, 14);
      row.appendChild(ic);
    }

    // The label toggles too: a bigger target than the checkbox alone.
    const label = el('span', 'tree-label');
    const hit = this.query ? n.label.toLowerCase().indexOf(this.query) : -1;
    if (hit >= 0) {
      label.appendChild(document.createTextNode(n.label.slice(0, hit)));
      label.appendChild(el('mark')).textContent = n.label.slice(hit, hit + this.query.length);
      label.appendChild(document.createTextNode(n.label.slice(hit + this.query.length)));
    } else {
      label.textContent = n.label;
    }
    label.title = n.label;
    label.addEventListener('click', () => this.toggle(n));
    row.appendChild(label);

    if (n.isLayer && n.owner === 'editor') {
      const badge = el('span', 'tree-edit-badge', { title: 'Editor layer', 'aria-label': 'Editor layer' });
      badge.innerHTML = iconSvg('edit', 11);
      row.appendChild(badge);
    }

    const count = el('span', 'tree-count' + (n.count === 0 ? ' zero' : ''));
    count.textContent = formatInt(n.count);
    count.setAttribute('aria-label', `${formatInt(n.count)} markers`);
    row.appendChild(count);
    li.appendChild(row);

    if (hasKids) {
      const sub = el('ul', 'tree');
      sub.setAttribute('role', 'group');
      for (const c of n.children) {
        if (this.matches(c)) sub.appendChild(this.renderNode(c, depth + 1));
      }
      kidsWrap.appendChild(sub);
      li.appendChild(kidsWrap);
    }
    return li;
  }

  close(): void { closeAnimated(this.root, 'closing', 200); }
}

interface PlayerRow {
  item: HTMLElement;
  row: HTMLButtonElement;
  world: HTMLElement;
  worldKey: string;
  hpWrap: HTMLElement;
  hp: HTMLElement;
  hpText: HTMLElement;
  armor: HTMLElement;
  armorWrap: HTMLElement;
  x: HTMLElement;
  z: HTMLElement;
  last: string;
}

/** Friendly dimension name and colour key for a world id. */
export function dimension(world: string): { label: string; kind: string } {
  if (world.endsWith('_nether') || world === 'nether') return { label: 'Nether', kind: 'nether' };
  if (world.endsWith('_the_end') || world === 'the_end' || world === 'end') return { label: 'The End', kind: 'end' };
  if (world === 'world' || world === 'overworld') return { label: 'Overworld', kind: 'overworld' };
  return { label: world, kind: 'other' };
}

/** Player list panel: click a row to follow. Rows are keyed by UUID and patched in place. */
export class PlayerPanel {
  readonly root: HTMLElement;
  private body: HTMLElement;
  private list: HTMLElement;
  private sub: HTMLElement;
  private empty: HTMLElement;
  private players: Player[] = [];
  private following: string | null = null;
  private rows = new Map<string, PlayerRow>();
  private order = '';
  onFollow: ((uuid: string) => void) | null = null;
  onClose: (() => void) | null = null;

  constructor() {
    this.root = el('section', 'panel glass glass-dense panel-players');
    this.root.setAttribute('aria-label', 'Online players');
    const { head, sub } = panelHead('users', 'Players', 'Close players panel', () => this.onClose?.());
    this.sub = sub;
    this.root.appendChild(head);
    this.body = el('div', 'panel-body');
    this.list = el('div', 'player-list', { role: 'list' });
    this.empty = emptyState('users', 'Nobody online', 'Players appear here live as they join the server.');
    this.body.appendChild(this.list);
    this.root.appendChild(this.body);
    this.render();
  }

  setPlayers(players: Player[]): void {
    this.players = players;
    this.render();
  }

  setFollowing(uuid: string | null): void {
    this.following = uuid;
    this.render();
  }

  private makeRow(p: Player): PlayerRow {
    const item = el('div', 'player-item', { role: 'listitem' });
    const row = el('button', 'player-row', { type: 'button' });
    item.appendChild(row);
    row.addEventListener('click', () => this.onFollow?.(p.uuid));
    const avWrap = el('span', 'player-avatar-wrap');
    avWrap.appendChild(el('img', 'player-avatar', { alt: '', src: avatarDataUrl(p.uuid), width: '34', height: '34' }));
    row.appendChild(avWrap);

    const meta = el('span', 'player-meta');
    const top = el('span', 'player-top');
    top.appendChild(el('span', 'player-name')).textContent = p.name;
    const world = el('span', 'player-world');
    top.appendChild(world);
    meta.appendChild(top);

    const stats = el('span', 'player-stats');
    const hpWrap = el('span', 'stat stat-hp', { title: 'Health' });
    hpWrap.innerHTML = iconSvg('heart', 10);
    const hpBar = el('span', 'stat-bar');
    const hp = el('i');
    hpBar.appendChild(hp);
    hpWrap.appendChild(hpBar);
    const hpText = el('span', 'stat-num');
    hpWrap.appendChild(hpText);
    stats.appendChild(hpWrap);
    const armorWrap = el('span', 'stat stat-armor', { title: 'Armor' });
    armorWrap.innerHTML = iconSvg('shield', 10);
    const arBar = el('span', 'stat-bar');
    const armor = el('i');
    arBar.appendChild(armor);
    armorWrap.appendChild(arBar);
    stats.appendChild(armorWrap);
    meta.appendChild(stats);
    row.appendChild(meta);

    const coords = el('span', 'player-coords');
    const cx = el('span');
    cx.appendChild(el('b')).textContent = 'X';
    const x = cx.appendChild(el('span'));
    const cz = el('span');
    cz.appendChild(el('b')).textContent = 'Z';
    const z = cz.appendChild(el('span'));
    coords.append(cx, cz);
    row.appendChild(coords);

    const go = el('span', 'player-go', { 'aria-hidden': 'true' });
    go.innerHTML = iconSvg('target', 15);
    row.appendChild(go);

    return { item, row, world, worldKey: '', hpWrap, hp, hpText, armor, armorWrap, x, z, last: '' };
  }

  private render(): void {
    const n = this.players.length;
    this.sub.textContent = n === 0 ? 'No one online' : `${n} online`;
    if (n === 0) {
      for (const r of this.rows.values()) r.item.remove();
      this.rows.clear();
      this.order = '';
      if (this.empty.parentNode !== this.body) this.body.appendChild(this.empty);
      return;
    }
    if (this.empty.parentNode) this.empty.remove();

    const sorted = [...this.players].sort((a, b) => a.name.localeCompare(b.name));
    const seen = new Set<string>();
    for (const p of sorted) {
      seen.add(p.uuid);
      let r = this.rows.get(p.uuid);
      if (!r) { r = this.makeRow(p); this.rows.set(p.uuid, r); }
      const following = p.uuid === this.following;
      const health = Math.max(0, Math.min(20, p.health ?? 20));
      const armor = p.armor == null ? 0 : Math.max(0, Math.min(20, p.armor));
      const x = Math.round(p.x), z = Math.round(p.z);
      // Skip DOM writes when nothing visible changed (samples arrive twice a second).
      const key = `${following ? 1 : 0}|${p.world}|${health}|${armor}|${x}|${z}`;
      if (key === r.last) continue;
      r.last = key;
      r.row.classList.toggle('following', following);
      r.row.setAttribute('aria-pressed', String(following));
      r.row.setAttribute('aria-label', following ? `Following ${p.name}` : `Follow ${p.name}`);
      if (r.worldKey !== p.world) {
        r.worldKey = p.world;
        const d = dimension(p.world);
        r.world.textContent = d.label;
        r.world.dataset.dim = d.kind;
      }
      r.hp.style.transform = `scaleX(${(health / 20).toFixed(3)})`;
      r.hpWrap.classList.toggle('low', health <= 6);
      r.hpText.textContent = String(Math.ceil(health / 2));
      r.hpWrap.title = `Health ${Math.ceil(health / 2)} / 10`;
      r.armorWrap.hidden = armor <= 0;
      if (armor > 0) {
        r.armor.style.transform = `scaleX(${(armor / 20).toFixed(3)})`;
        r.armorWrap.title = `Armor ${Math.ceil(armor / 2)} / 10`;
      }
      r.x.textContent = formatInt(x);
      r.z.textContent = formatInt(z);
    }
    for (const [id, r] of this.rows) {
      if (!seen.has(id)) { r.item.remove(); this.rows.delete(id); }
    }
    const order = sorted.map(p => p.uuid).join(',');
    if (order !== this.order) {
      this.order = order;
      for (const p of sorted) this.list.appendChild(this.rows.get(p.uuid)!.item);
    }
  }

  close(): void { closeAnimated(this.root, 'closing', 200); }
}
