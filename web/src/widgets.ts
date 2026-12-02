import type { Widget, Component, Corner, WeatherState, MarkerOp } from './types';
import type { Camera } from './camera';
import { el, clamp, ticksToClock, dayPhase, storageGet, storageSet, mulberry32, mixRGBA, type RGBA } from './util';
import { iconSvg } from './icons';
import { renderRichText, closeAnimated } from './ui';

interface ClockState {
  base: number;
  at: number;
  ticking: boolean;
  sun: SVGCircleElement;
  sunGlow: SVGCircleElement;
  moon: SVGGElement;
  stars: SVGGElement;
  stopA: SVGStopElement;
  stopB: SVGStopElement;
  timeEl: HTMLElement;
  phaseEl: HTMLElement;
  dotEl: HTMLElement;
  tickEl: HTMLElement;
  /** Collapsed-chip readout; mirrors timeEl while the clock is the widget's summary. */
  summaryEl: HTMLElement | null;
  lastText: number;
  /** Tick time of the last dial redraw: the SVG only updates when it would visibly move. */
  lastSvgT: number;
  lastTime: string;
  lastPhase: string;
}

interface Win {
  widget: Widget;
  el: HTMLElement;
  body: HTMLElement;
  titleEl: HTMLElement;
  iconEl: HTMLElement;
  summaryEl: HTMLElement;
  toggleBtn: HTMLButtonElement;
  collapseBtn: HTMLButtonElement;
  closeBtn: HTMLButtonElement | null;
  clock: ClockState | null;
  clockNode: HTMLElement | null;
  weatherNode: HTMLElement | null;
  weatherState: WeatherState | null;
  collapsed: boolean;
  /** Render keys so the per-second upserts don't touch unchanged header DOM. */
  iconKey: string;
  summaryKey: string;
  /** World-anchored layout cache: size from a ResizeObserver, last written styles. */
  w: number;
  h: number;
  shown: boolean;
  dim: boolean;
  tx: string;
}

const CORNERS: Corner[] = ['top_left', 'top_right', 'bottom_left', 'bottom_right'];
const COLLAPSE_KEY = 'vibemap.collapsedWidgets';
const PHASE_COLORS: Record<string, string> = { dawn: '#e8a06a', day: '#ffd75e', dusk: '#e8825a', night: '#8fa8e8' };
const WEATHER_LABELS: Record<WeatherState, string> = { clear: 'Clear', rain: 'Rain', thunder: 'Thunder' };
const WEATHER_ICONS: Record<WeatherState, string> = { clear: 'sun', rain: 'drop', thunder: 'zap' };
const WEATHER_DESCS: Record<WeatherState, string> = {
  clear: 'Clear skies over the overworld.',
  rain: 'Rain is falling. Crops love it.',
  thunder: 'Thunderstorm. Mobs spawn in the dark.'
};

const SKY_KEYS: [number, RGBA, RGBA][] = [
  [0, [53, 80, 126, 1], [232, 160, 106, 1]],
  [1500, [61, 126, 194, 1], [168, 212, 240, 1]],
  [11000, [61, 126, 194, 1], [168, 212, 240, 1]],
  [12800, [74, 58, 107, 1], [232, 130, 90, 1]],
  [14200, [10, 18, 38, 1], [34, 48, 78, 1]],
  [22200, [10, 18, 38, 1], [34, 48, 78, 1]],
  [23600, [53, 80, 126, 1], [232, 160, 106, 1]],
  [24000, [53, 80, 126, 1], [232, 160, 106, 1]]
];

function skyAt(t: number): [RGBA, RGBA] {
  for (let i = 0; i < SKY_KEYS.length - 1; i++) {
    const a = SKY_KEYS[i], b = SKY_KEYS[i + 1];
    if (t >= a[0] && t <= b[0]) {
      const u = (t - a[0]) / Math.max(1, b[0] - a[0]);
      return [mixRGBA(a[1], b[1], u), mixRGBA(a[2], b[2], u)];
    }
  }
  return [SKY_KEYS[0][1], SKY_KEYS[0][2]];
}

const rgb = (c: RGBA) => `rgb(${c[0] | 0},${c[1] | 0},${c[2] | 0})`;
/** Interpolated tick time of a clock (advances at 20 ticks/s between server updates). */
const clockTicks = (c: ClockState, now: number) =>
  ((c.base + (c.ticking ? (now - c.at) / 50 : 0)) % 24000 + 24000) % 24000;
let gradientSeq = 0;
let bodySeq = 0;

/** Floating plugin windows: corner-stacked or world-anchored, springy, collapsible. */
export class WidgetHost {
  private corners = new Map<Corner, HTMLElement>();
  private worldLayer: HTMLElement;
  private wins = new Map<string, Win>();
  private byEl = new Map<Element, Win>();
  private closed = new Set<string>();
  /** Explicit collapse choices by widget id (true = collapsed); absent = the screen's default. */
  private collapsedPref: Record<string, boolean> = {};
  private phone: MediaQueryList | null;
  private ro: ResizeObserver | null;
  private vw = 0;
  private vh = 0;

  constructor(mapEl: HTMLElement, worldLayer: HTMLElement) {
    this.worldLayer = worldLayer;
    for (const c of CORNERS) {
      const div = el('div', `widget-corner ${c}`);
      mapEl.appendChild(div);
      this.corners.set(c, div);
    }
    try {
      const saved = JSON.parse(storageGet('vibemap.closedWidgets') ?? '[]') as unknown;
      if (Array.isArray(saved)) saved.forEach(id => this.closed.add(String(id)));
    } catch { /* ignore */ }
    try {
      const saved = JSON.parse(storageGet(COLLAPSE_KEY) ?? '{}') as unknown;
      if (saved && typeof saved === 'object' && !Array.isArray(saved)) {
        for (const [k, v] of Object.entries(saved)) if (typeof v === 'boolean') this.collapsedPref[k] = v;
      }
    } catch { /* ignore */ }
    this.phone = typeof matchMedia === 'function' ? matchMedia('(max-width: 720px)') : null;
    // Sizes for world-anchored clamping, kept here so frame() never forces a layout.
    this.ro = typeof ResizeObserver === 'function'
      ? new ResizeObserver(entries => {
        for (const e of entries) {
          const win = this.byEl.get(e.target);
          if (!win) continue;
          const box = e.borderBoxSize?.[0];
          if (box) { win.w = box.inlineSize; win.h = box.blockSize; }
          else { win.w = e.contentRect.width; win.h = e.contentRect.height; }
        }
      })
      : null;
  }

  resize(w: number, h: number): void {
    this.vw = w; this.vh = h;
  }

  setWidgets(widgets: Widget[]): void {
    const seen = new Set<string>();
    for (const w of widgets) { seen.add(w.id); this.upsert(w); }
    for (const id of [...this.wins.keys()]) {
      if (!seen.has(id)) this.remove(id);
    }
  }

  applyOps(ops: MarkerOp[]): void {
    for (const op of ops) {
      if (op.op === 'upsert_widget') this.upsert(op.widget);
      else if (op.op === 'remove_widget') this.remove(op.id);
      else if (op.op === 'remove_owner') {
        for (const [id, win] of [...this.wins]) {
          if (win.widget.owner === op.owner) this.remove(id);
        }
      }
    }
  }

  private upsert(w: Widget): void {
    if (this.closed.has(w.id)) return;
    let win = this.wins.get(w.id);
    if (!win) {
      win = this.create(w);
      this.wins.set(w.id, win);
      this.byEl.set(win.el, win);
      this.ro?.observe(win.el);
      // Phones start every widget as a one-line chip unless the user chose otherwise before.
      this.setCollapsed(win, this.collapsedPref[w.id] ?? (this.phone?.matches ?? false));
    } else if ((win.widget.title ?? '') !== (w.title ?? '')) {
      win.widget = w;
      this.syncLabels(win);
    }
    win.widget = w;
    this.place(win);
    this.renderBody(win);
  }

  private remove(id: string): void {
    const win = this.wins.get(id);
    if (!win) return;
    this.wins.delete(id);
    this.byEl.delete(win.el);
    this.ro?.unobserve(win.el);
    closeAnimated(win.el, 'closing', 200);
  }

  private setCollapsed(win: Win, collapsed: boolean): void {
    win.collapsed = collapsed;
    win.el.classList.toggle('collapsed', collapsed);
    win.toggleBtn.setAttribute('aria-expanded', String(!collapsed));
    win.collapseBtn.setAttribute('aria-expanded', String(!collapsed));
    this.syncLabels(win);
    // frame() skips the dial while collapsed: redraw it on the next frame.
    if (!collapsed && win.clock) { win.clock.lastSvgT = -1e9; win.clock.lastText = 0; }
  }

  private syncLabels(win: Win): void {
    const name = win.widget.title ?? 'Widget';
    win.el.setAttribute('aria-label', name);
    win.titleEl.textContent = name;
    const verb = win.collapsed ? 'Expand ' : 'Collapse ';
    win.collapseBtn.setAttribute('aria-label', verb + name);
    win.collapseBtn.title = win.collapsed ? 'Expand' : 'Collapse';
    win.closeBtn?.setAttribute('aria-label', 'Close ' + name);
  }

  private toggle(win: Win): void {
    this.setCollapsed(win, !win.collapsed);
    this.collapsedPref[win.widget.id] = win.collapsed;
    storageSet(COLLAPSE_KEY, JSON.stringify(this.collapsedPref));
  }

  private create(w: Widget): Win {
    const node = el('section', 'widget glass');
    node.style.animationDelay = `${Math.min(this.wins.size * 70, 350)}ms`;
    const body = el('div', 'widget-body');
    body.id = `widget-body-${bodySeq++}`;

    const head = el('div', 'widget-head');
    // The whole title row toggles too, so a collapsed chip expands with one tap anywhere on it.
    // Keyboard users get the labelled chevron button instead (the row is skipped in tab order).
    const toggleBtn = el('button', 'widget-toggle');
    toggleBtn.type = 'button';
    toggleBtn.tabIndex = -1;
    toggleBtn.setAttribute('aria-controls', body.id);
    const iconEl = el('span', 'widget-icon');
    const titleEl = el('span', 'widget-title');
    const summaryEl = el('span', 'widget-summary');
    toggleBtn.append(iconEl, titleEl, summaryEl);
    head.appendChild(toggleBtn);

    const collapseBtn = el('button', 'btn widget-btn widget-collapse');
    collapseBtn.type = 'button';
    collapseBtn.innerHTML = iconSvg('chevron', 15);
    collapseBtn.setAttribute('aria-controls', body.id);
    head.appendChild(collapseBtn);

    let closeBtn: HTMLButtonElement | null = null;
    if (w.closable !== false) {
      closeBtn = el('button', 'btn widget-btn widget-close');
      closeBtn.type = 'button';
      closeBtn.innerHTML = iconSvg('x', 15);
      closeBtn.title = 'Close';
      closeBtn.addEventListener('click', () => {
        this.closed.add(w.id);
        storageSet('vibemap.closedWidgets', JSON.stringify([...this.closed]));
        this.remove(w.id);
      });
      head.appendChild(closeBtn);
    }
    node.appendChild(head);
    node.appendChild(body);

    const win: Win = {
      widget: w, el: node, body, titleEl, iconEl, summaryEl, toggleBtn, collapseBtn, closeBtn,
      clock: null, clockNode: null, weatherNode: null, weatherState: null, collapsed: false,
      iconKey: '', summaryKey: '', w: 0, h: 0, shown: true, dim: false, tx: ''
    };
    toggleBtn.addEventListener('click', () => this.toggle(win));
    collapseBtn.addEventListener('click', () => this.toggle(win));
    this.syncLabels(win);
    return win;
  }

  private place(win: Win): void {
    const a = win.widget.anchor;
    if (a.type === 'screen') {
      const corner = this.corners.get(a.corner);
      if (!corner) return;
      if (win.el.parentElement !== corner) {
        corner.appendChild(win.el);
        win.el.style.display = ''; win.el.style.opacity = '';
        win.shown = true; win.dim = false; win.tx = '';
      }
      win.el.classList.remove('world-anchored');
      const off = a.offset ?? [0, 0];
      // `translate` (not `transform`) so the entrance animation's fill mode can't override it.
      win.el.style.translate = off[0] || off[1] ? `${off[0]}px ${off[1]}px` : '';
    } else {
      if (win.el.parentElement !== this.worldLayer) {
        this.worldLayer.appendChild(win.el);
        win.tx = '';
      }
      win.el.classList.add('world-anchored');
    }
  }

  private renderBody(win: Win): void {
    const body = win.body;
    body.textContent = '';
    let sawClock = false, sawWeather = false;
    for (const comp of win.widget.components) {
      if (comp.type === 'clock') sawClock = true;
      if (comp.type === 'weather') sawWeather = true;
      const node = this.renderComponent(comp, win);
      if (node) body.appendChild(node);
    }
    if (!sawClock) { win.clock = null; win.clockNode = null; }
    if (!sawWeather) { win.weatherNode = null; win.weatherState = null; }
    if (!body.firstChild) {
      const empty = el('div', 'w-empty');
      empty.textContent = 'Nothing to show yet.';
      body.appendChild(empty);
    }
    this.renderHeader(win);
  }

  /** Header icon plus the one-line summary the collapsed chip shows next to the title. */
  private renderHeader(win: Win): void {
    let icon = win.widget.anchor.type === 'world' ? 'pin' : 'info';
    let key = '', value = '';
    let clockSummary = false;
    for (const c of win.widget.components) {
      if (c.type === 'clock') { icon = 'clock'; clockSummary = true; break; }
      if (c.type === 'weather') { icon = WEATHER_ICONS[c.state] ?? 'cloud'; value = WEATHER_LABELS[c.state] ?? ''; break; }
      if (c.type === 'key_value') { key = c.key; value = c.value; break; }
      if (c.type === 'progress') { key = c.label ?? ''; value = `${Math.round(clamp(c.value, 0, 1) * 100)}%`; break; }
    }
    if (win.iconKey !== icon) {
      win.iconKey = icon;
      win.iconEl.innerHTML = iconSvg(icon, 14);
    }
    if (win.clock) win.clock.summaryEl = clockSummary ? win.summaryEl : null;
    const sk = clockSummary ? '\u0000clock' : key + '\u0000' + value;
    if (win.summaryKey === sk) return;
    win.summaryKey = sk;
    const s = win.summaryEl;
    s.textContent = '';
    if (clockSummary) {
      if (win.clock) s.textContent = win.clock.lastTime;
      return;
    }
    if (key) s.appendChild(el('span', 'k')).textContent = key;
    if (value) s.appendChild(el('span', 'v')).textContent = value;
  }

  private renderComponent(comp: Component, win: Win): HTMLElement | null {
    switch (comp.type) {
      case 'text': {
        const d = el('div', 'w-text');
        d.appendChild(renderRichText(comp.text));
        return d;
      }
      case 'key_value': {
        const d = el('div', 'w-kv');
        d.appendChild(el('span', 'k')).textContent = comp.key;
        d.appendChild(el('span', 'v')).textContent = comp.value;
        return d;
      }
      case 'progress': {
        const v = Number.isFinite(comp.value) ? clamp(comp.value, 0, 1) : 0;
        const d = el('div', 'w-progress');
        const top = el('div', 'w-progress-top');
        top.appendChild(el('span', 'w-progress-label')).textContent = comp.label ?? 'Progress';
        top.appendChild(el('span', 'w-progress-pct')).textContent = `${Math.round(v * 100)}%`;
        d.appendChild(top);
        const track = el('div', 'w-progress-track');
        track.setAttribute('role', 'progressbar');
        track.setAttribute('aria-valuemin', '0');
        track.setAttribute('aria-valuemax', '100');
        track.setAttribute('aria-valuenow', String(Math.round(v * 100)));
        track.setAttribute('aria-label', comp.label ?? 'Progress');
        const fill = el('div', 'w-progress-fill');
        fill.style.width = `${v * 100}%`;
        if (comp.color) fill.style.setProperty('--fill', comp.color);
        track.appendChild(fill);
        d.appendChild(track);
        return d;
      }
      case 'icon': {
        const d = el('div', 'w-icon-row');
        d.innerHTML = iconSvg(comp.icon, comp.size ?? 20);
        return d;
      }
      case 'divider':
        return el('div', 'w-divider');
      case 'list': {
        const ul = el('ul', 'w-list');
        for (const item of comp.items) {
          const li = el('li');
          li.appendChild(renderRichText(item));
          ul.appendChild(li);
        }
        return ul;
      }
      case 'clock':
        return this.renderClock(comp, win);
      case 'weather':
        return this.renderWeather(comp, win);
    }
    return null;
  }

  private renderClock(comp: Extract<Component, { type: 'clock' }>, win: Win): HTMLElement {
    // Reuse the existing dial so updates don't restart the animation.
    if (win.clockNode && win.clock) {
      win.clock.base = comp.ticks;
      win.clock.at = performance.now();
      win.clock.ticking = comp.ticking !== false;
      return win.clockNode;
    }
    const wrap = el('div', 'w-clock');
    const gid = `sky${gradientSeq++}`;
    const ns = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(ns, 'svg');
    svg.setAttribute('viewBox', '0 0 74 74');
    svg.setAttribute('class', 'clock-dial');
    svg.setAttribute('aria-hidden', 'true');
    svg.innerHTML = `
      <defs>
        <linearGradient id="${gid}" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stop-color="#3d7ec2"/>
          <stop offset="1" stop-color="#a8d4f0"/>
        </linearGradient>
        <radialGradient id="${gid}v" cx="0.5" cy="0.35" r="0.65">
          <stop offset="0.6" stop-color="#000" stop-opacity="0"/>
          <stop offset="1" stop-color="#000" stop-opacity="0.32"/>
        </radialGradient>
        <clipPath id="${gid}c"><circle cx="37" cy="37" r="33"/></clipPath>
      </defs>
      <circle cx="37" cy="37" r="35.5" fill="rgba(3,8,5,0.55)"/>
      <circle cx="37" cy="37" r="33" fill="url(#${gid})"/>
      <g clip-path="url(#${gid}c)">
        <g class="stars" opacity="0">
          <circle cx="18" cy="16" r="1.1" fill="#fff"/><circle cx="30" cy="10" r="0.8" fill="#dfe8ff"/>
          <circle cx="48" cy="14" r="1.2" fill="#fff"/><circle cx="60" cy="22" r="0.8" fill="#dfe8ff"/>
          <circle cx="12" cy="30" r="0.9" fill="#fff"/><circle cx="42" cy="24" r="0.7" fill="#fff"/>
          <circle cx="56" cy="34" r="1" fill="#dfe8ff"/><circle cx="24" cy="26" r="0.7" fill="#fff"/>
        </g>
        <path d="M10 42 A 27 28 0 0 1 64 42" fill="none" stroke="rgba(255,255,255,0.16)" stroke-width="0.8" stroke-dasharray="1.5 2.5"/>
        <circle class="sun-glow" cx="37" cy="14" r="12" fill="#ffd75e" opacity="0.3"/>
        <circle class="sun" cx="37" cy="14" r="7" fill="#ffd75e"/>
        <g class="moon" opacity="0">
          <circle cx="37" cy="14" r="6.5" fill="#e9edf5"/>
          <circle cx="35" cy="12" r="1.6" fill="#c3cad9"/>
          <circle cx="40" cy="17" r="1.1" fill="#c3cad9"/>
        </g>
        <path d="M4 52 Q 20 44 37 50 T 70 48 L 70 74 L 4 74 Z" fill="#123a1d" opacity="0.92"/>
        <path d="M4 58 Q 24 52 44 57 T 70 56 L 70 74 L 4 74 Z" fill="#082810"/>
        <circle cx="37" cy="37" r="33" fill="url(#${gid}v)"/>
      </g>
      <circle cx="37" cy="37" r="33" fill="none" stroke="rgba(52,213,98,0.38)" stroke-width="1.2"/>
      <g stroke="rgba(228,241,231,0.55)" stroke-width="1.4" stroke-linecap="round">
        <line x1="37" y1="2.5" x2="37" y2="5.5"/><line x1="37" y1="68.5" x2="37" y2="71.5"/>
        <line x1="2.5" y1="37" x2="5.5" y2="37"/><line x1="68.5" y1="37" x2="71.5" y2="37"/>
      </g>`;
    wrap.appendChild(svg);
    const info = el('div', 'clock-info');
    const timeEl = el('div', 'clock-time');
    const phaseChip = el('div', 'clock-phase');
    const dotEl = el('span', 'dot');
    const phaseText = el('span');
    phaseChip.append(dotEl, phaseText);
    const tickEl = el('div', 'clock-day');
    info.append(timeEl, phaseChip, tickEl);
    wrap.appendChild(info);

    const stops = svg.querySelectorAll<SVGStopElement>(`#${gid} stop`);
    win.clock = {
      base: comp.ticks, at: performance.now(), ticking: comp.ticking !== false,
      sun: svg.querySelector<SVGCircleElement>('.sun')!,
      sunGlow: svg.querySelector<SVGCircleElement>('.sun-glow')!,
      moon: svg.querySelector<SVGGElement>('.moon')!,
      stars: svg.querySelector<SVGGElement>('.stars')!,
      stopA: stops[0], stopB: stops[1],
      timeEl, phaseEl: phaseText, dotEl, tickEl, summaryEl: null,
      lastText: 0, lastSvgT: -1e9, lastTime: '', lastPhase: ''
    };
    win.clockNode = wrap;
    this.tickClock(win.clock, performance.now(), true);
    return wrap;
  }

  /** Advance a clock. `full` = redraw the dial too (skipped while the widget is collapsed). */
  private tickClock(c: ClockState, now: number, full: boolean): void {
    const t = clockTicks(c, now);
    // The dial moves < 0.1 SVG units per 4 ticks (200 ms): redraw at that cadence, not 60 fps.
    if (full && Math.abs(t - c.lastSvgT) >= 4) {
      c.lastSvgT = t;
      const [top, bottom] = skyAt(t);
      c.stopA.setAttribute('stop-color', rgb(top));
      c.stopB.setAttribute('stop-color', rgb(bottom));
      // Sun arc 0..12000, moon arc 12000..24000.
      const day = t < 12000;
      const p = day ? t / 12000 : (t - 12000) / 12000;
      const x = 37 - Math.cos(p * Math.PI) * 27;
      const y = 42 - Math.sin(p * Math.PI) * 28;
      const edge = Math.min(1, Math.min(p, 1 - p) * 8 + 0.15);
      if (day) {
        c.sun.setAttribute('cx', x.toFixed(2)); c.sun.setAttribute('cy', y.toFixed(2));
        c.sunGlow.setAttribute('cx', x.toFixed(2)); c.sunGlow.setAttribute('cy', y.toFixed(2));
        c.sun.setAttribute('opacity', edge.toFixed(3));
        c.sunGlow.setAttribute('opacity', (edge * 0.32).toFixed(3));
        c.moon.setAttribute('opacity', '0');
      } else {
        c.moon.setAttribute('transform', `translate(${(x - 37).toFixed(2)},${(y - 14).toFixed(2)})`);
        c.moon.setAttribute('opacity', edge.toFixed(3));
        c.sun.setAttribute('opacity', '0');
        c.sunGlow.setAttribute('opacity', '0');
      }
      const night = t > 13200 && t < 22800 ? 1 : t >= 12000 && t <= 13200 ? (t - 12000) / 1200 : t >= 22800 ? 1 - (t - 22800) / 1200 : 0;
      c.stars.setAttribute('opacity', (clamp(night, 0, 1) * 0.95).toFixed(3));
    }
    if (now - c.lastText > 240) {
      c.lastText = now;
      const time = ticksToClock(t);
      if (time !== c.lastTime) {
        c.lastTime = time;
        c.timeEl.textContent = time;
        if (c.summaryEl) c.summaryEl.textContent = time;
      }
      if (!full) return;
      const phase = dayPhase(t);
      if (phase !== c.lastPhase) {
        c.lastPhase = phase;
        c.phaseEl.textContent = phase;
        const col = PHASE_COLORS[phase] ?? '#ffd75e';
        c.dotEl.style.background = col;
        c.dotEl.style.boxShadow = `0 0 6px ${col}`;
      }
      c.tickEl.textContent = `tick ${Math.floor(t)} · 20 t/s`;
    }
  }

  private renderWeather(comp: Extract<Component, { type: 'weather' }>, win: Win): HTMLElement {
    if (win.weatherNode && win.weatherState === comp.state) return win.weatherNode;
    win.weatherState = comp.state;
    const wrap = el('div', 'w-weather');
    const scene = el('div', `weather-scene ${comp.state}`);
    scene.setAttribute('aria-hidden', 'true');
    const rng = mulberry32(99);
    if (comp.state === 'clear') {
      const rays = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
      rays.setAttribute('viewBox', '0 0 50 50');
      rays.setAttribute('class', 'wx-rays');
      let lines = '';
      for (let i = 0; i < 8; i++) {
        const a = (i / 8) * Math.PI * 2;
        const x1 = 25 + Math.cos(a) * 16, y1 = 25 + Math.sin(a) * 16;
        const x2 = 25 + Math.cos(a) * 22, y2 = 25 + Math.sin(a) * 22;
        lines += `<line x1="${x1.toFixed(1)}" y1="${y1.toFixed(1)}" x2="${x2.toFixed(1)}" y2="${y2.toFixed(1)}"/>`;
      }
      rays.innerHTML = lines;
      scene.appendChild(rays);
      scene.appendChild(el('div', 'wx-sun'));
    } else {
      scene.appendChild(el('div', 'wx-cloud c1'));
      scene.appendChild(el('div', 'wx-cloud c2'));
      const drops = comp.state === 'thunder' ? 16 : 12;
      for (let i = 0; i < drops; i++) {
        const d = el('i', 'wx-drop');
        d.style.left = `${4 + rng() * 66}px`;
        d.style.top = `${18 + rng() * 14}px`;
        d.style.animationDuration = `${0.55 + rng() * 0.5}s`;
        d.style.animationDelay = `${-rng() * 1.2}s`;
        scene.appendChild(d);
      }
      if (comp.state === 'thunder') {
        const bolt = el('div', 'wx-bolt');
        bolt.innerHTML = iconSvg('zap', 20);
        scene.appendChild(bolt);
        scene.appendChild(el('div', 'wx-flash'));
      }
    }
    scene.appendChild(el('div', 'wx-ground'));
    wrap.appendChild(scene);
    const info = el('div', 'weather-info');
    const stateEl = el('div', 'weather-state');
    stateEl.textContent = WEATHER_LABELS[comp.state] ?? comp.state;
    const desc = el('div', 'weather-desc');
    desc.textContent = WEATHER_DESCS[comp.state] ?? '';
    info.append(stateEl, desc);
    wrap.appendChild(info);
    win.weatherNode = wrap;
    return wrap;
  }

  /** Interpolated ticks of a world's clock widget (any clock as fallback); null if none. */
  worldTicks(world: string): number | null {
    const now = performance.now();
    let fallback: number | null = null;
    for (const win of this.wins.values()) {
      const c = win.clock;
      if (!c) continue;
      const t = clockTicks(c, now);
      const a = win.widget.anchor;
      if (a.type === 'world' && a.world === world) return t;
      if (fallback === null) fallback = t;
    }
    return fallback;
  }

  /** Per-frame: advance clocks and move world-anchored callouts. Writes only what changed, reads no layout. */
  frame(cam: Camera, world: string, now: number): void {
    for (const win of this.wins.values()) {
      if (win.clock) this.tickClock(win.clock, now, !win.collapsed);
      const a = win.widget.anchor;
      if (a.type !== 'world') continue;
      let show = a.world === world;
      let pr: { x: number; y: number; depth: number } | null = null;
      if (show) {
        pr = cam.project(a.pos.x, a.pos.z);
        if (pr.depth < 0) show = false;
      }
      if (show !== win.shown) {
        win.shown = show;
        win.el.style.display = show ? '' : 'none';
      }
      if (!show || !pr) continue;
      const dim = cam.occluded(a.pos.x, a.pos.z);
      if (dim !== win.dim) {
        win.dim = dim;
        win.el.classList.toggle('occluded', dim);
      }
      // Offset from the anchor like a callout; clamp so it never leaves the viewport.
      const ww = win.w || 228, wh = win.h || 44;
      const sx = clamp(pr.x + 12, 8, Math.max(8, this.vw - ww - 8));
      const sy = clamp(pr.y + 12, 76, Math.max(76, this.vh - wh - 8));
      // Whole pixels: a fractional offset blurs the widget's text and icons on 1x screens.
      const tx = `${Math.round(sx)}px ${Math.round(sy)}px`;
      if (tx !== win.tx) {
        win.tx = tx;
        win.el.style.translate = tx;
      }
    }
  }
}
