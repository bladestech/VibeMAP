import { el } from './util';
import { iconSvg } from './icons';
import { closeAnimated } from './ui';

/** A panel the sidebar can host: its root node, and how to close it (animated). */
export interface SidebarPanel {
  root: HTMLElement;
  close(): void;
  onClose: (() => void) | null;
}

interface Tab {
  id: string;
  btn: HTMLButtonElement;
  badge: HTMLElement;
  panel: SidebarPanel;
}

const STORE_KEY = 'vibemap.sidebar';

/**
 * Left icon rail plus one docked panel at a time (Layers, Players, Waypoints, ...).
 * Desktop: a vertical rail under the navbar, the panel docks beside it, and
 * `--left-inset` on the app root tells left-hand chrome (HUD, widgets) where the
 * free map starts. Phone: the rail becomes a bottom tab bar and the panel a sheet.
 */
export class Sidebar {
  readonly rail: HTMLElement;
  readonly dock: HTMLElement;
  private tabs: Tab[] = [];
  private current: Tab | null = null;
  onChange: ((id: string | null) => void) | null = null;

  constructor(private app: HTMLElement) {
    this.rail = el('nav', 'rail glass', { 'aria-label': 'Map panels' });
    this.dock = el('div', 'sidebar-dock');
    app.append(this.rail, this.dock);
    this.syncInset();
  }

  get openId(): string | null { return this.current?.id ?? null; }

  addTab(id: string, icon: string, label: string, panel: SidebarPanel): void {
    const btn = el('button', 'btn rail-btn', {
      'aria-pressed': 'false', 'aria-label': label, title: label, 'data-tab': id
    }) as HTMLButtonElement;
    btn.innerHTML = iconSvg(icon, 19);
    btn.appendChild(el('span', 'rail-label')).textContent = label;
    const badge = el('span', 'badge');
    badge.hidden = true;
    btn.appendChild(badge);
    btn.addEventListener('click', () => this.toggle(id));
    this.rail.appendChild(btn);
    const tab = { id, btn, badge, panel };
    panel.onClose = () => { if (this.current === tab) this.close(); };
    this.tabs.push(tab);
  }

  /** Hides a tab's rail button (and closes its panel) when it has nothing to show. */
  setTabHidden(id: string, hidden: boolean): void {
    const t = this.tabs.find(x => x.id === id);
    if (!t || t.btn.hidden === hidden) return;
    t.btn.hidden = hidden;
    if (hidden && this.current === t) this.close();
  }

  setBadge(id: string, n: number): void {
    const t = this.tabs.find(x => x.id === id);
    if (!t) return;
    t.badge.hidden = n <= 0;
    t.badge.textContent = n > 99 ? '99+' : String(n);
  }

  toggle(id: string): void {
    if (this.current?.id === id) this.close(); else this.open(id);
  }

  open(id: string): void {
    const t = this.tabs.find(x => x.id === id);
    if (!t || this.current === t) return;
    if (this.current) this.detach(this.current, true);
    this.current = t;
    t.btn.setAttribute('aria-pressed', 'true');
    t.panel.root.classList.remove('closing');
    this.dock.appendChild(t.panel.root);
    this.app.classList.add('sidebar-open');
    this.remember(id);
    this.syncInset();
    this.onChange?.(id);
  }

  close(): void {
    if (!this.current) return;
    this.detach(this.current, false);
    this.current = null;
    this.app.classList.remove('sidebar-open');
    this.remember(null);
    this.syncInset();
    this.onChange?.(null);
  }

  /** Reopens the panel that was open last visit (desktop only: on phones it would cover the map). */
  restore(): void {
    if (matchMedia('(max-width: 720px)').matches) return;
    let id: string | null = null;
    try { id = localStorage.getItem(STORE_KEY); } catch { /* storage blocked */ }
    if (id) this.open(id);
  }

  private detach(t: Tab, switching: boolean): void {
    t.btn.setAttribute('aria-pressed', 'false');
    // Switching tabs swaps instantly; closing animates out.
    if (switching) t.panel.root.remove();
    else closeAnimated(t.panel.root, 'closing', 200);
  }

  private remember(id: string | null): void {
    try {
      if (id) localStorage.setItem(STORE_KEY, id); else localStorage.removeItem(STORE_KEY);
    } catch { /* storage blocked */ }
  }

  private syncInset(): void {
    // Rail (56) + gaps; plus the panel (320 + 8) when open. Phones ignore it (CSS).
    const inset = 12 + 56 + 10 + (this.current ? 320 + 10 : 0);
    // A separate name: an inline --left-inset would beat the phone media rule in CSS.
    this.app.style.setProperty('--sidebar-inset', `${inset}px`);
  }
}

/** Small anchored popover menu (settings). Closes on outside press and Escape. */
export class Popover {
  readonly root: HTMLElement;
  private openState = false;

  constructor(private anchor: HTMLElement, cls: string, label: string) {
    this.root = el('div', `popover glass ${cls}`, { role: 'dialog', 'aria-label': label });
    this.root.hidden = true;
    anchor.setAttribute('aria-haspopup', 'dialog');
    anchor.setAttribute('aria-expanded', 'false');
    anchor.addEventListener('click', () => this.toggle());
    document.addEventListener('pointerdown', e => {
      if (!this.openState) return;
      const t = e.target as Node;
      if (!this.root.contains(t) && !anchor.contains(t)) this.close();
    });
    document.addEventListener('keydown', e => {
      if (e.key === 'Escape' && this.openState) { this.close(); anchor.focus(); }
    });
  }

  get open(): boolean { return this.openState; }

  toggle(): void { if (this.openState) this.close(); else this.show(); }

  show(): void {
    this.openState = true;
    this.root.hidden = false;
    this.root.classList.remove('closing');
    this.anchor.setAttribute('aria-expanded', 'true');
    this.anchor.classList.add('on');
  }

  close(): void {
    if (!this.openState) return;
    this.openState = false;
    this.anchor.setAttribute('aria-expanded', 'false');
    this.anchor.classList.remove('on');
    this.root.classList.add('closing');
    setTimeout(() => { if (!this.openState) this.root.hidden = true; }, 150);
  }
}
