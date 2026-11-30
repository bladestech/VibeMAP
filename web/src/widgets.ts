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
  lastText: number;
}

interface Win {
  widget: Widget;
  el: HTMLElement;
  body: HTMLElement;
  clock: ClockState | null;
  clockNode: HTMLElement | null;
  weatherNode: HTMLElement | null;
  weatherState: WeatherState | null;
  collapsed: boolean;
}

const CORNERS: Corner[] = ['top_left', 'top_right', 'bottom_left', 'bottom_right'];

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
let gradientSeq = 0;

/** Floating plugin windows: corner-stacked or world-anchored, springy, collapsible. */
export class WidgetHost {
  private corners = new Map<Corner, HTMLElement>();
  private worldLayer: HTMLElement;
  private wins = new Map<string, Win>();
  private closed = new Set<string>();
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
      const saved = JSON.parse(storageGet('vibemap.closedWidgets') ?? '[]') as string[];
      saved.forEach(id => this.closed.add(id));
    } catch { /* ignore */ }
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
      // Small screens: world-anchored callouts start collapsed so they don't cover the map.
      if (w.anchor.type === 'world' && matchMedia('(max-width: 720px)').matches) {
        win.collapsed = true;
        win.el.classList.add('collapsed');
        win.el.querySelector('.widget-collapse')?.setAttribute('aria-expanded', 'false');
      }
      this.wins.set(w.id, win);
    }
    win.widget = w;
    this.place(win);
    this.renderBody(win);
  }

  private remove(id: string): void {
    const win = this.wins.get(id);
    if (!win) return;
    this.wins.delete(id);
    closeAnimated(win.el, 'closing', 220);
  }

  private create(w: Widget): Win {
    const node = el('section', 'widget glass');
    node.setAttribute('aria-label', w.title ?? 'Widget');
    node.style.animationDelay = `${Math.min(this.wins.size * 70, 350)}ms`;
    const head = el('div', 'widget-head');
    const title = el('span', 'widget-title');
    title.textContent = w.title ?? 'Widget';
    head.appendChild(title);
    const win: Win = {
      widget: w, el: node, body: el('div', 'widget-body'),
      clock: null, clockNode: null, weatherNode: null, weatherState: null, collapsed: false
    };
    if (w.closable !== false) {
      const collapse = el('button', 'btn widget-collapse');
      collapse.innerHTML = iconSvg('chevron', 13);
      collapse.setAttribute('aria-label', 'Collapse ' + (w.title ?? 'widget'));
      collapse.setAttribute('aria-expanded', 'true');
      collapse.addEventListener('click', () => {
        win.collapsed = !win.collapsed;
        node.classList.toggle('collapsed', win.collapsed);
        collapse.setAttribute('aria-expanded', String(!win.collapsed));
      });
      head.appendChild(collapse);
      const close = el('button', 'btn');
      close.innerHTML = iconSvg('x', 13);
      close.setAttribute('aria-label', 'Close ' + (w.title ?? 'widget'));
      close.addEventListener('click', () => {
        this.closed.add(w.id);
        storageSet('vibemap.closedWidgets', JSON.stringify([...this.closed]));
        this.remove(w.id);
      });
      head.appendChild(close);
    }
    node.appendChild(head);
    node.appendChild(win.body);
    return win;
  }

  private place(win: Win): void {
    const a = win.widget.anchor;
    if (a.type === 'screen') {
      const corner = this.corners.get(a.corner)!;
      if (win.el.parentElement !== corner) corner.appendChild(win.el);
      win.el.classList.remove('world-anchored');
      const off = a.offset ?? [0, 0];
      // `translate` (not `transform`) so the entrance animation's fill mode can't override it.
      win.el.style.translate = off[0] || off[1] ? `${off[0]}px ${off[1]}px` : '';
    } else {
      if (win.el.parentElement !== this.worldLayer) this.worldLayer.appendChild(win.el);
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
        const d = el('div', 'w-progress');
        const top = el('div', 'w-progress-top');
        top.appendChild(el('span')).textContent = comp.label ?? 'Progress';
        top.appendChild(el('span')).textContent = `${Math.round(clamp(comp.value, 0, 1) * 100)}%`;
        d.appendChild(top);
        const track = el('div', 'w-progress-track');
        const fill = el('div', 'w-progress-fill');
        fill.style.width = `${clamp(comp.value, 0, 1) * 100}%`;
        if (comp.color) fill.style.background = comp.color;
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
        <clipPath id="${gid}c"><circle cx="37" cy="37" r="33"/></clipPath>
      </defs>
      <circle cx="37" cy="37" r="33" fill="url(#${gid})"/>
      <g clip-path="url(#${gid}c)">
        <g class="stars" opacity="0">
          <circle cx="18" cy="16" r="1.1" fill="#fff"/><circle cx="30" cy="10" r="0.8" fill="#dfe8ff"/>
          <circle cx="48" cy="14" r="1.2" fill="#fff"/><circle cx="60" cy="22" r="0.8" fill="#dfe8ff"/>
          <circle cx="12" cy="30" r="0.9" fill="#fff"/><circle cx="42" cy="24" r="0.7" fill="#fff"/>
          <circle cx="56" cy="34" r="1" fill="#dfe8ff"/><circle cx="24" cy="26" r="0.7" fill="#fff"/>
        </g>
        <circle class="sun-glow" cx="37" cy="14" r="12" fill="#ffd75e" opacity="0.3"/>
        <circle class="sun" cx="37" cy="14" r="7" fill="#ffd75e"/>
        <g class="moon" opacity="0">
          <circle cx="37" cy="14" r="6.5" fill="#e9edf5"/>
          <circle cx="35" cy="12" r="1.6" fill="#c3cad9"/>
          <circle cx="40" cy="17" r="1.1" fill="#c3cad9"/>
        </g>
        <path d="M4 52 Q 20 44 37 50 T 70 48 L 70 74 L 4 74 Z" fill="#14231a" opacity="0.85"/>
        <path d="M4 58 Q 24 52 44 57 T 70 56 L 70 74 L 4 74 Z" fill="#0d1811" opacity="0.9"/>
      </g>
      <circle cx="37" cy="37" r="33" fill="none" stroke="rgba(148,210,170,0.35)" stroke-width="1.5"/>
      <g stroke="rgba(232,242,234,0.5)" stroke-width="1.5" stroke-linecap="round">
        <line x1="37" y1="2.5" x2="37" y2="6"/><line x1="37" y1="68" x2="37" y2="71.5"/>
        <line x1="2.5" y1="37" x2="6" y2="37"/><line x1="68" y1="37" x2="71.5" y2="37"/>
      </g>`;
    wrap.appendChild(svg);
    const info = el('div', 'clock-info');
    const timeEl = el('div', 'clock-time');
    timeEl.textContent = ticksToClock(comp.ticks);
    const phaseEl = el('div', 'clock-phase');
    const dotEl = el('span', 'dot');
    phaseEl.appendChild(dotEl);
    const phaseText = el('span');
    phaseEl.appendChild(phaseText);
    const tickEl = el('div', 'clock-day');
    info.appendChild(timeEl);
    info.appendChild(phaseEl);
    info.appendChild(tickEl);
    wrap.appendChild(info);

    win.clock = {
      base: comp.ticks, at: performance.now(), ticking: comp.ticking !== false,
      sun: svg.querySelector<SVGCircleElement>('.sun')!,
      sunGlow: svg.querySelector<SVGCircleElement>('.sun-glow')!,
      moon: svg.querySelector<SVGGElement>('.moon')!,
      stars: svg.querySelector<SVGGElement>('.stars')!,
      stopA: svg.querySelector<SVGStopElement>('stop')!,
      stopB: svg.querySelectorAll<SVGStopElement>('stop')[1]!,
      timeEl, phaseEl: phaseText, dotEl, tickEl, lastText: 0
    };
    win.clockNode = wrap;
    this.tickClock(win.clock, performance.now());
    return wrap;
  }

  private tickClock(c: ClockState, now: number): void {
    const t = ((c.base + (c.ticking ? (now - c.at) / 50 : 0)) % 24000 + 24000) % 24000;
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
      c.sun.setAttribute('cx', String(x)); c.sun.setAttribute('cy', String(y));
      c.sunGlow.setAttribute('cx', String(x)); c.sunGlow.setAttribute('cy', String(y));
      c.sun.setAttribute('opacity', String(edge));
      c.sunGlow.setAttribute('opacity', String(edge * 0.32));
      c.moon.setAttribute('opacity', '0');
    } else {
      const dx = x - 37, dy = y - 14;
      c.moon.setAttribute('transform', `translate(${dx},${dy})`);
      c.moon.setAttribute('opacity', String(edge));
      c.sun.setAttribute('opacity', '0');
      c.sunGlow.setAttribute('opacity', '0');
    }
    const night = t > 13200 && t < 22800 ? 1 : t >= 12000 && t <= 13200 ? (t - 12000) / 1200 : t >= 22800 ? 1 - (t - 22800) / 1200 : 0;
    c.stars.setAttribute('opacity', String(clamp(night, 0, 1) * 0.95));
    if (now - c.lastText > 240) {
      c.lastText = now;
      c.timeEl.textContent = ticksToClock(t);
      const phase = dayPhase(t);
      c.phaseEl.textContent = phase;
      const colors: Record<string, string> = { dawn: '#e8a06a', day: '#ffd75e', dusk: '#e8825a', night: '#8fa8e8' };
      c.dotEl.style.background = colors[phase];
      c.dotEl.style.boxShadow = `0 0 6px ${colors[phase]}`;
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
    wrap.appendChild(scene);
    const info = el('div', 'weather-info');
    const stateEl = el('div', 'weather-state');
    const labels: Record<WeatherState, string> = { clear: 'Clear', rain: 'Rain', thunder: 'Thunder' };
    stateEl.textContent = labels[comp.state];
    const desc = el('div', 'weather-desc');
    const descs: Record<WeatherState, string> = {
      clear: 'Clear skies over the overworld.',
      rain: 'Rain is falling. Crops love it.',
      thunder: 'Thunderstorm — mobs spawn in the dark.'
    };
    desc.textContent = descs[comp.state];
    info.appendChild(stateEl);
    info.appendChild(desc);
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
      const t = ((c.base + (c.ticking ? (now - c.at) / 50 : 0)) % 24000 + 24000) % 24000;
      const a = win.widget.anchor;
      if (a.type === 'world' && a.world === world) return t;
      if (fallback === null) fallback = t;
    }
    return fallback;
  }

  frame(cam: Camera, world: string, now: number): void {
    for (const win of this.wins.values()) {
      if (win.clock && !win.collapsed) this.tickClock(win.clock, now);
      const a = win.widget.anchor;
      if (a.type === 'world') {
        if (a.world !== world) {
          win.el.style.display = 'none';
          continue;
        }
        const pr = cam.project(a.pos.x, a.pos.z);
        if (pr.depth < 0) {
          win.el.style.display = 'none';
          continue;
        }
        win.el.style.display = '';
        win.el.style.opacity = cam.occluded(a.pos.x, a.pos.z) ? '0.35' : '';
        // Offset from the anchor like a callout; clamp so it never leaves the viewport.
        const ww = win.el.offsetWidth || 228, wh = win.el.offsetHeight || 120;
        const sx = clamp(pr.x + 12, 8, Math.max(8, this.vw - ww - 8));
        const sy = clamp(pr.y + 12, 76, Math.max(76, this.vh - wh - 8));
        win.el.style.translate = `${sx.toFixed(1)}px ${sy.toFixed(1)}px`;
      }
    }
  }
}