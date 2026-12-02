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
    this.root = el('section', 'panel glass glass-dense');
    this.root.setAttribute('aria-label', 'Map layers');
    const head = el('div', 'panel-head');
    const title = el('div', 'panel-title');
    title.innerHTML = iconSvg('layers', 15);
    title.appendChild(el('span')).textContent = 'Layers';
    head.appendChild(title);
    const sub = el('span', 'panel-sub');
    sub.id = 'layer-count';
    head.appendChild(sub);
    const close = el('button', 'btn panel-close');
    close.innerHTML = iconSvg('x', 15);
    close.setAttribute('aria-label', 'Close layers panel');
    close.addEventListener('click', () => this.onClose?.());
    head.appendChild(close);
    this.root.appendChild(head);

    const sw = el('div', 'search-wrap');
    sw.innerHTML = iconSvg('search', 14);
    this.searchInput = el('input', 'search-input', {
      type: 'search', placeholder: 'Filter layers…', 'aria-label': 'Filter layers'
    });
    this.searchInput.addEventListener('input', debounce(() => {
      this.query = this.searchInput.value.trim().toLowerCase();
      this.rebuildTree();
    }, 110));
    sw.appendChild(this.searchInput);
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
    for (const l of sorted) {
      this.parentOf.set(l.id, l.parent ?? null);
      nodeById.set(l.id, this.buildNode(l, markers));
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
    if (sub) sub.textContent = `${formatInt(total)} markers`;
    this.rebuildTree();
  }

  private buildNode(layer: Layer, markers: Marker[]): Node {
    const layerKey = layer.id;
    if (!this.vis.has(layerKey)) this.vis.set(layerKey, layer.default_visible !== false);
    const node: Node = {
      key: layerKey, label: layer.label, icon: 'layers', children: [], count: 0, isLayer: true, parent: null,
      owner: layer.owner ?? null
    };
    const walk = (cats: Category[], path: string, parent: Node): Node[] =>
      cats.map(c => {
        const p = path ? `${path}/${c.id}` : c.id;
        const key = `${layer.id}:${p}`;
        if (!this.vis.has(key)) this.vis.set(key, c.default_visible !== false);
        const n: Node = {
          key, label: c.label, icon: c.icon && hasIcon(c.icon) ? c.icon : null,
          children: [], count: 0, isLayer: false, parent, owner: null
        };
        n.children = walk(c.children ?? [], p, n);
        return n;
      });
    node.children = walk(layer.categories ?? [], '', node);
    const assign = (n: Node, path: string) => {
      n.count = markers.filter(m => m.layer === layer.id &&
        (path === '' || (m.category ?? '') === path || (m.category ?? '').startsWith(path + '/'))).length;
      for (const ch of n.children) {
        const cid = ch.key.slice(layer.id.length + 1);
        assign(ch, cid);
      }
    };
    assign(node, '');
    return node;
  }

  private state(n: Node): TriState {
    const own = this.vis.get(n.key) !== false;
    if (n.children.length === 0) return own ? 'true' : 'false';
    const states = n.children.map(c => this.state(c));
    const allOn = own && states.every(s => s === 'true');
    const allOff = !own && states.every(s => s === 'false');
    if (allOn) return 'true';
    if (allOff) return 'false';
    return 'mixed';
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

  private refreshTris(): void {
    const walk = (n: Node) => {
      const btn = this.triEls.get(n.key);
      if (btn) {
        const s = this.state(n);
        btn.setAttribute('aria-checked', s);
        btn.innerHTML = s === 'mixed' ? iconSvg('minus', 12) : iconSvg('check', 12);
      }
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

  private labelHtml(label: string): string {
    if (!this.query) return '';
    const i = label.toLowerCase().indexOf(this.query);
    if (i < 0) return '';
    return label.slice(0, i) + '\u0000' + label.slice(i, i + this.query.length) + '\u0001' + label.slice(i + this.query.length);
  }

  private rebuildTree(): void {
    this.treeHost.textContent = '';
    this.triEls.clear();
    const ul = el('ul', 'tree');
    ul.setAttribute('role', 'tree');
    let shown = 0;
    for (const n of this.nodes) {
      if (!this.matches(n)) continue;
      ul.appendChild(this.renderNode(n, 1));
      shown++;
    }
    if (shown === 0) {
      const empty = el('div', 'tree-empty');
      empty.textContent = this.query ? `No layers match “${this.query}”.` : 'No layers in this world yet.';
      this.treeHost.appendChild(empty);
    } else {
      this.treeHost.appendChild(ul);
    }
  }

  private renderNode(n: Node, depth: number): HTMLElement {
    const li = el('li');
    li.setAttribute('role', 'treeitem');
    li.setAttribute('aria-level', String(depth));
    const row = el('div', 'tree-row' + (n.isLayer ? ' layer-row' : ' cat'));

    const hasKids = n.children.length > 0;
    const twisty = el('button', 'twisty' + (hasKids ? '' : ' leaf'));
    twisty.innerHTML = iconSvg('chevron', 13);
    twisty.setAttribute('aria-label', 'Toggle ' + n.label);
    const kidsWrap = el('div', 'tree-children');
    const isCollapsed = this.collapsed.has(n.key) && !this.query;
    if (isCollapsed) twisty.classList.add('collapsed');
    twisty.addEventListener('click', () => {
      if (this.collapsed.has(n.key)) this.collapsed.delete(n.key);
      else this.collapsed.add(n.key);
      twisty.classList.toggle('collapsed');
      kidsWrap.classList.toggle('collapsed');
    });
    row.appendChild(twisty);

    const tri = el('button', 'tri');
    tri.setAttribute('role', 'checkbox');
    tri.setAttribute('aria-label', 'Toggle ' + n.label);
    const s = this.state(n);
    tri.setAttribute('aria-checked', s);
    tri.innerHTML = s === 'mixed' ? iconSvg('minus', 12) : iconSvg('check', 12);
    tri.addEventListener('click', () => this.toggle(n));
    this.triEls.set(n.key, tri);
    row.appendChild(tri);

    if (n.icon) {
      const ic = el('span', 'tree-icon');
      ic.innerHTML = iconSvg(n.icon, 14);
      row.appendChild(ic);
    }

    const label = el('span', 'tree-label');
    const marked = this.labelHtml(n.label);
    if (marked) {
      const [before, rest] = marked.split('\u0000');
      const [hit, after] = rest.split('\u0001');
      label.appendChild(document.createTextNode(before));
      label.appendChild(el('mark')).textContent = hit;
      label.appendChild(document.createTextNode(after));
    } else {
      label.textContent = n.label;
    }
    label.title = n.label;
    row.appendChild(label);

    if (n.isLayer && n.owner === 'editor') {
      const badge = el('span', 'tree-edit-badge');
      badge.innerHTML = iconSvg('edit', 11);
      badge.title = 'Editor layer';
      row.appendChild(badge);
    }

    const count = el('span', 'tree-count');
    count.textContent = formatInt(n.count);
    row.appendChild(count);
    li.appendChild(row);

    if (hasKids) {
      if (isCollapsed) kidsWrap.classList.add('collapsed');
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

/** Player list panel: click a row to follow. */
export class PlayerPanel {
  readonly root: HTMLElement;
  private body: HTMLElement;
  private sub: HTMLElement;
  private players: Player[] = [];
  private following: string | null = null;
  onFollow: ((uuid: string) => void) | null = null;
  onClose: (() => void) | null = null;

  constructor() {
    this.root = el('section', 'panel glass glass-dense');
    this.root.setAttribute('aria-label', 'Online players');
    const head = el('div', 'panel-head');
    const title = el('div', 'panel-title');
    title.innerHTML = iconSvg('users', 15);
    title.appendChild(el('span')).textContent = 'Players';
    head.appendChild(title);
    this.sub = el('span', 'panel-sub');
    head.appendChild(this.sub);
    const close = el('button', 'btn panel-close');
    close.innerHTML = iconSvg('x', 15);
    close.setAttribute('aria-label', 'Close players panel');
    close.addEventListener('click', () => this.onClose?.());
    head.appendChild(close);
    this.root.appendChild(head);
    this.body = el('div', 'panel-body');
    this.root.appendChild(this.body);
  }

  setPlayers(players: Player[]): void {
    this.players = players;
    this.render();
  }

  setFollowing(uuid: string | null): void {
    this.following = uuid;
    this.render();
  }

  private render(): void {
    const scroll = this.body.scrollTop;
    this.body.textContent = '';
    this.sub.textContent = `${this.players.length} online`;
    if (this.players.length === 0) {
      const empty = el('div', 'tree-empty');
      empty.textContent = 'Nobody is online right now.';
      this.body.appendChild(empty);
      return;
    }
    const sorted = [...this.players].sort((a, b) => a.name.localeCompare(b.name));
    for (const p of sorted) {
      const row = el('button', 'player-row' + (p.uuid === this.following ? ' following' : ''));
      row.setAttribute('aria-label', `Follow ${p.name}`);
      const av = el('img', 'player-avatar', { alt: '', src: avatarDataUrl(p.uuid), width: '30', height: '30' });
      row.appendChild(av);
      const meta = el('div', 'player-meta');
      const name = el('div', 'player-name');
      name.textContent = p.name;
      meta.appendChild(name);
      const world = el('div', 'player-world');
      world.textContent = p.world === 'world' ? 'Overworld'
        : p.world.endsWith('_nether') ? 'Nether'
        : p.world.endsWith('_the_end') ? 'The End' : p.world;
      meta.appendChild(world);
      const hearts = el('div', 'player-health');
      const hp = Math.round((p.health ?? 20) / 2);
      for (let i = 0; i < 10; i++) {
        const h = el('span', 'icon' + (i < hp ? '' : ' empty'));
        h.innerHTML = iconSvg('heart', 9);
        hearts.appendChild(h);
      }
      meta.appendChild(hearts);
      row.appendChild(meta);
      const coords = el('span', 'player-coords');
      coords.textContent = `${Math.round(p.x)}, ${Math.round(p.z)}`;
      row.appendChild(coords);
      row.addEventListener('click', () => this.onFollow?.(p.uuid));
      this.body.appendChild(row);
    }
    this.body.scrollTop = scroll;
  }

  close(): void { closeAnimated(this.root, 'closing', 200); }
}