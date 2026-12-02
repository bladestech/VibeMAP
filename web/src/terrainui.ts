import type { Camera } from './camera';
import { DEFAULT_PITCH, MAX_PITCH } from './camera';
import type { TileRenderer } from './renderer';
import { el } from './util';
import { iconSvg } from './icons';
import { toast } from './ui';
import { sunFromTicks } from './sun';

export interface TerrainHost {
  cam: Camera;
  renderer: TileRenderer;
  /** Current world's server ticks (from the clock widget), or null. */
  ticks(): number | null;
  invalidate(): void;
  /** Fired when the 3D mode actually flips (after the exit swing settles). */
  modeChanged(on: boolean): void;
}

interface Slider {
  row: HTMLElement;
  input: HTMLInputElement;
  val: HTMLElement;
}

const DEG = 180 / Math.PI;
const EXPAND_KEY = 'vibemap.terrainDock';
/** The viewer's relief choice: '1' on, '0' off; absent = the default (on). */
const RELIEF_KEY = 'vibemap.relief';

function storedRelief(): boolean | null {
  try {
    const v = localStorage.getItem(RELIEF_KEY);
    return v === '1' ? true : v === '0' ? false : null;
  } catch { return null; }
}

/**
 * Terrain chrome: a 2D | 3D segmented control plus a Relief toggle in the navbar's
 * `.nav-view` group, and a compact dock that appears while 3D or relief is on.
 *
 * The dock is a slim bar (compass, tilt, orbit, reset) that expands upward into a
 * panel with the less-used terrain, light and relief settings. It sits above the
 * coordinates HUD, centred in the free strip between `--left-inset` and the
 * minimap + zoom bar, and publishes the height it occupies from the bottom of the
 * viewport as `--terrain-dock-h` on the app root so toasts etc. can clear it.
 */
export class TerrainUI {
  private host: TerrainHost;
  private app: HTMLElement;
  private dock: HTMLElement;
  private body: HTMLElement;
  private moreBtn: HTMLButtonElement;
  private badge: HTMLElement;
  private terrainGroup: HTMLElement;
  private needle: SVGGElement;
  private viewSeg: HTMLElement;
  private btn2d: HTMLButtonElement;
  private btn3d: HTMLButtonElement;
  private btnRelief: HTMLButtonElement;
  private orbitBtn: HTMLButtonElement;
  private resetBtn: HTMLButtonElement;
  private syncInput: HTMLInputElement;
  private reliefInput: HTMLInputElement;
  /** True once the viewer has chosen relief themselves; only then does relief open the 2D dock. */
  private reliefChosen = false;
  private qualitySelect: HTMLSelectElement;
  private pitch: Slider;
  private az: Slider;
  private elev: Slider;
  private syncSun = true;
  private lastMode = false;
  /** We asked the camera to leave 3D and it is still swinging back to top-down. */
  private exiting = false;
  private draggingPitch = false;
  private expanded = false;
  // Per-frame caches: only touch the DOM when a shown value actually changes.
  private lastNeedle = '';
  private lastAz = NaN;
  private lastEl = NaN;
  private lastOrbit: boolean | null = null;
  private lastPitch = NaN;

  constructor(host: TerrainHost, app: HTMLElement, navbar: HTMLElement) {
    this.host = host;
    this.app = app;

    // ---- navbar: [2D | 3D] segmented control + Relief toggle ----
    this.viewSeg = el('div', 'view-seg', { role: 'group', 'aria-label': 'Map view' });
    this.viewSeg.dataset.mode = '2d';
    this.viewSeg.appendChild(el('i', 'view-seg-thumb')).setAttribute('aria-hidden', 'true');
    this.btn2d = el('button', 'view-seg-btn nav-2d', {
      type: 'button', 'aria-pressed': 'true', 'aria-label': 'Top-down 2D map', title: 'Top-down 2D map'
    });
    this.btn2d.textContent = '2D';
    this.btn3d = el('button', 'view-seg-btn nav-3d', {
      type: 'button', 'aria-pressed': 'false', 'aria-label': '3D terrain view', title: '3D terrain view'
    });
    this.btn3d.textContent = '3D';
    this.viewSeg.append(this.btn2d, this.btn3d);

    this.btnRelief = el('button', 'btn nav-relief', {
      type: 'button', 'aria-pressed': 'false', 'aria-label': 'Relief hillshade in 2D', title: 'Relief hillshade (2D)'
    });
    this.btnRelief.innerHTML = iconSvg('mountain', 16);
    this.btnRelief.appendChild(el('span', 'nav-label')).textContent = 'Relief';

    const view = navbar.querySelector('.nav-view') ?? navbar;
    view.append(this.viewSeg, this.btnRelief);
    if (!host.renderer.canTerrain) {
      this.btn3d.disabled = true;
      this.btn3d.title = '3D terrain needs WebGL2 (this browser fell back to 2D)';
      this.btnRelief.disabled = true;
      this.btnRelief.title = 'Relief shading needs WebGL2';
    }
    // Relief is on by default; a viewer's own choice (remembered per browser) wins.
    const chosen = storedRelief();
    this.reliefChosen = chosen === true;
    host.renderer.relief = host.renderer.canTerrain && (chosen ?? true);
    this.btn2d.addEventListener('click', () => { if (this.in3d()) this.toggle3D(); });
    this.btn3d.addEventListener('click', () => { if (!this.in3d()) this.toggle3D(); });
    this.btnRelief.addEventListener('click', () => this.toggleRelief());

    // ---- dock ----
    this.dock = el('div', 'terrain-dock glass', { role: 'region', 'aria-label': 'Terrain controls' });
    this.dock.hidden = true;

    // Expandable settings panel (sits above the bar).
    this.body = el('div', 'td-body', { id: 'td-body' });
    this.body.hidden = true;

    // Terrain group (3D only)
    this.terrainGroup = this.group('Terrain', 'box');
    this.slider(this.terrainGroup, 'Height', 0.5, 4, 0.1, this.host.cam.exaggeration, '×', v => {
      this.host.cam.setExaggeration(v);
      this.host.renderer.reliefExag = v;
      this.host.invalidate();
    });
    this.slider(this.terrainGroup, 'Atmosphere', 0.4, 2.2, 0.05, 1, '', v => {
      this.host.renderer.atmosphere = v;
    });
    const qRow = el('label', 'td-selectrow');
    qRow.appendChild(el('span', 'td-label')).textContent = 'Mesh quality';
    this.qualitySelect = el('select', 'td-select');
    for (const [v, label] of [['auto', 'Auto'], ['high', 'High'], ['low', 'Low']]) {
      const o = el('option'); o.value = v; o.textContent = label;
      this.qualitySelect.appendChild(o);
    }
    this.qualitySelect.title = 'Auto lowers mesh detail when frames run long';
    this.qualitySelect.addEventListener('change', () => {
      this.host.renderer.qualityMode = this.qualitySelect.value as 'auto' | 'high' | 'low';
    });
    qRow.appendChild(this.qualitySelect);
    this.terrainGroup.appendChild(qRow);
    this.body.appendChild(this.terrainGroup);

    // Light group (3D and relief)
    const light = this.group('Light', 'sun');
    const syncRow = this.toggleRow(light, 'Follow server time');
    this.syncInput = syncRow;
    this.syncInput.checked = true;
    this.syncInput.addEventListener('change', () => {
      this.syncSun = this.syncInput.checked;
      if (!this.syncSun) this.host.renderer.night = 0;
      this.syncLightInputs();
      this.host.invalidate();
    });
    this.az = this.slider(light, 'Sun azimuth', 0, 360, 1, this.host.renderer.sunAz, '°', v => {
      this.host.renderer.sunAz = v;
      this.host.renderer.night = 0;
      this.host.invalidate();
    });
    this.elev = this.slider(light, 'Sun elevation', 4, 85, 1, this.host.renderer.sunEl, '°', v => {
      this.host.renderer.sunEl = v;
      this.host.renderer.night = 0;
      this.host.invalidate();
    });
    this.reliefInput = this.toggleRow(light, 'Relief in 2D');
    this.reliefInput.parentElement!.classList.add('td-relief');
    this.reliefInput.addEventListener('change', () => {
      this.host.renderer.relief = this.reliefInput.checked;
      this.rememberRelief();
      this.host.invalidate();
      this.sync();
    });
    this.body.appendChild(light);
    this.dock.appendChild(this.body);

    // Always-visible bar.
    const bar = el('div', 'td-bar');
    this.badge = el('span', 'td-badge');
    this.badge.innerHTML = iconSvg('mountain', 14);
    this.badge.appendChild(el('span')).textContent = 'Relief';
    bar.appendChild(this.badge);

    const compass = el('button', 'td-compass td-3d', { type: 'button', 'aria-label': 'Reset view to north', title: 'Reset north' });
    compass.innerHTML = `
      <svg viewBox="0 0 40 40" width="34" height="34" aria-hidden="true">
        <circle class="tdc-face" cx="20" cy="20" r="18.5"/>
        <g class="td-needle">
          <path class="tdc-ticks" d="M20 3.5v3M36.5 20h-3M20 36.5v-3M3.5 20h3"/>
          <path class="tdc-n" d="M20 9 23.2 20H16.8Z"/>
          <path class="tdc-s" d="M20 31 23.2 20H16.8Z"/>
        </g>
        <circle class="tdc-hub" cx="20" cy="20" r="1.8"/>
      </svg>`;
    compass.addEventListener('click', () => { this.host.cam.resetNorth(); });
    this.needle = compass.querySelector('.td-needle') as unknown as SVGGElement;
    bar.appendChild(compass);

    this.pitch = this.slider(bar, 'Tilt', 0, Math.round(MAX_PITCH * DEG), 1, Math.round(DEFAULT_PITCH * DEG), '°', v => {
      this.lastPitch = v;
      this.host.cam.rotateBy(0, v / DEG - this.host.cam.targetPitch);
    });
    this.pitch.row.classList.add('td-inline', 'td-3d');
    this.pitch.input.addEventListener('pointerdown', () => { this.draggingPitch = true; });
    window.addEventListener('pointerup', () => { this.draggingPitch = false; });
    window.addEventListener('pointercancel', () => { this.draggingPitch = false; });

    this.orbitBtn = el('button', 'btn td-icon td-3d', {
      type: 'button', 'aria-pressed': 'false', 'aria-label': 'Orbit', title: 'Slow cinematic orbit'
    });
    this.orbitBtn.innerHTML = iconSvg('orbit', 16);
    this.orbitBtn.addEventListener('click', () => {
      if (this.host.cam.orbiting) this.host.cam.catchOrbit();
      else this.host.cam.startOrbit();
      this.syncOrbit();
    });
    this.resetBtn = el('button', 'btn td-icon td-reset td-3d', {
      type: 'button', 'aria-label': 'Reset view', title: 'North up, default tilt'
    });
    this.resetBtn.innerHTML = iconSvg('compass', 16);
    this.resetBtn.addEventListener('click', () => {
      this.host.cam.resetNorth();
      this.host.cam.targetPitch = DEFAULT_PITCH;
    });
    bar.append(this.orbitBtn, this.resetBtn);
    bar.appendChild(el('span', 'td-sep td-3d')).setAttribute('aria-hidden', 'true');

    this.moreBtn = el('button', 'btn td-more', {
      type: 'button', 'aria-expanded': 'false', 'aria-controls': 'td-body', title: 'Terrain & light settings'
    });
    this.moreBtn.innerHTML = iconSvg('settings', 15);
    this.moreBtn.appendChild(el('span', 'td-more-label')).textContent = 'Adjust';
    this.moreBtn.insertAdjacentHTML('beforeend', iconSvg('chevron', 13, 'td-chev'));
    this.moreBtn.addEventListener('click', () => this.setExpanded(!this.expanded));
    bar.appendChild(this.moreBtn);
    this.dock.appendChild(bar);

    // Escape inside the dock folds the panel back.
    this.dock.addEventListener('keydown', e => {
      if (e.key === 'Escape' && this.expanded) {
        e.stopPropagation();
        this.setExpanded(false);
        this.moreBtn.focus();
      }
    });

    app.appendChild(this.dock);
    this.publishHeight();

    let stored = false;
    try { stored = localStorage.getItem(EXPAND_KEY) === '1'; } catch { /* storage blocked */ }
    this.setExpanded(stored, false);
    this.syncLightInputs();
    this.sync();
  }

  private group(title: string, icon: string): HTMLElement {
    const g = el('div', 'td-group');
    const t = el('div', 'td-title');
    t.innerHTML = iconSvg(icon, 12);
    t.appendChild(el('span')).textContent = title;
    g.appendChild(t);
    return g;
  }

  private toggleRow(parent: HTMLElement, label: string): HTMLInputElement {
    const row = el('label', 'td-toggle');
    row.appendChild(el('span', 'td-label')).textContent = label;
    const input = el('input', '', { type: 'checkbox', role: 'switch' });
    row.appendChild(input);
    row.appendChild(el('i', 'td-switch')).setAttribute('aria-hidden', 'true');
    parent.appendChild(row);
    return input;
  }

  private slider(parent: HTMLElement, label: string, min: number, max: number, step: number, value: number, unit: string, onInput: (v: number) => void): Slider {
    const row = el('div', 'td-slider');
    const head = el('div', 'td-slider-head');
    head.appendChild(el('span', 'td-label')).textContent = label;
    const val = el('span', 'td-slider-val');
    head.appendChild(val);
    row.appendChild(head);
    const input = el('input', 'td-range', {
      type: 'range', min: String(min), max: String(max), step: String(step),
      value: String(value), 'aria-label': label
    });
    const fmt = (v: number) => `${step < 1 ? v.toFixed(step < 0.1 ? 2 : 1) : Math.round(v)}${unit}`;
    const paint = (v: number) => {
      val.textContent = fmt(v);
      input.style.setProperty('--fill', `${((v - min) / (max - min || 1)) * 100}%`);
    };
    paint(value);
    input.addEventListener('input', () => {
      const v = Number(input.value);
      paint(v);
      onInput(v);
    });
    row.appendChild(input);
    parent.appendChild(row);
    return { row, input, val };
  }

  /** Set a slider from code (per-frame readback); no input event. */
  private setSlider(s: Slider, v: number, text: string): void {
    s.input.value = String(v);
    s.val.textContent = text;
    const min = Number(s.input.min), max = Number(s.input.max);
    s.input.style.setProperty('--fill', `${((v - min) / (max - min || 1)) * 100}%`);
  }

  private setExpanded(on: boolean, persist = true): void {
    this.expanded = on;
    this.body.hidden = !on;
    this.dock.classList.toggle('expanded', on);
    this.moreBtn.setAttribute('aria-expanded', String(on));
    this.moreBtn.classList.toggle('on', on);
    this.lastAz = this.lastEl = NaN;
    if (persist) {
      try { localStorage.setItem(EXPAND_KEY, on ? '1' : '0'); } catch { /* storage blocked */ }
    }
  }

  /**
   * Publish the space the dock takes up from the bottom of the viewport as
   * `--terrain-dock-h` (0px while hidden). Runs only on size changes, never per frame.
   */
  private publishHeight(): void {
    if (typeof ResizeObserver === 'undefined') return;
    let last = '';
    const write = () => {
      const h = this.dock.hidden ? 0 : this.dock.offsetHeight;
      const v = h > 0 ? `${Math.round(h + (parseFloat(getComputedStyle(this.dock).bottom) || 0))}px` : '0px';
      if (v !== last) { last = v; this.app.style.setProperty('--terrain-dock-h', v); }
    };
    new ResizeObserver(write).observe(this.dock);
    window.addEventListener('resize', write);
  }

  /** True while 3D is on and not already swinging back to 2D. */
  private in3d(): boolean {
    return this.host.cam.mode3d && !this.exiting;
  }

  toggle3D(): void {
    if (!this.host.renderer.canTerrain) {
      toast('3D terrain needs WebGL2 — staying in 2D', 'info');
      return;
    }
    if (this.btn3d.disabled && !this.host.cam.mode3d) return;
    const cam = this.host.cam;
    if (this.in3d()) {
      this.exiting = true;
      cam.exit3D();
    } else {
      const fresh = !cam.mode3d;
      this.exiting = false;
      cam.enter3D();
      if (fresh && !cam.reduced) toast('Right-drag to tilt & rotate · Q/E turn · R/F tilt · grab to stop the orbit', 'box');
    }
    this.sync();
  }

  /** Servers without height tiles can still run 2D; grey out 3D and relief. */
  setHeightsAvailable(on: boolean): void {
    if (on || !this.host.renderer.canTerrain) return;
    this.btn3d.disabled = true;
    this.btn3d.title = 'This server publishes no height tiles — 3D unavailable';
    this.btnRelief.disabled = true;
    this.btnRelief.title = 'This server publishes no height tiles — relief unavailable';
    this.host.renderer.relief = false;
    this.sync();
  }

  private rememberRelief(): void {
    this.reliefChosen = true;
    try { localStorage.setItem(RELIEF_KEY, this.host.renderer.relief ? '1' : '0'); } catch { /* storage blocked */ }
  }

  toggleRelief(): void {
    if (!this.host.renderer.canTerrain || this.btnRelief.disabled) return;
    this.host.renderer.relief = !this.host.renderer.relief;
    this.rememberRelief();
    this.host.invalidate();
    this.sync();
    toast(this.host.renderer.relief ? 'Relief hillshade on' : 'Relief hillshade off', 'mountain');
  }

  /** Reflect current mode into buttons + dock visibility. */
  sync(): void {
    if (!this.host.cam.mode3d) this.exiting = false;
    const in3d = this.in3d();
    const mode3d = this.host.cam.mode3d;
    const relief = this.host.renderer.relief;
    this.viewSeg.dataset.mode = in3d ? '3d' : '2d';
    this.btn2d.setAttribute('aria-pressed', String(!in3d));
    this.btn3d.setAttribute('aria-pressed', String(in3d));
    this.btn3d.classList.toggle('on', in3d);
    this.btnRelief.setAttribute('aria-pressed', String(relief));
    this.btnRelief.classList.toggle('on', relief);
    this.reliefInput.checked = relief;
    // In 2D the dock (light settings for relief) appears only when the viewer turned relief on.
    const show = mode3d || (relief && this.reliefChosen);
    this.dock.hidden = !show;
    this.dock.dataset.mode = mode3d ? '3d' : '2d';
    this.app.classList.toggle('terrain-on', show);
    this.app.classList.toggle('mode-3d', mode3d);
    this.terrainGroup.hidden = !mode3d;
    this.badge.hidden = mode3d;
    this.orbitBtn.disabled = !in3d;
    this.resetBtn.disabled = !in3d;
    this.pitch.input.disabled = !in3d;
    this.lastOrbit = null;
    this.syncOrbit();
  }

  private syncOrbit(): void {
    const on = this.host.cam.orbiting;
    if (on === this.lastOrbit) return;
    this.lastOrbit = on;
    this.orbitBtn.classList.toggle('on', on);
    this.orbitBtn.setAttribute('aria-pressed', String(on));
  }

  private syncLightInputs(): void {
    this.az.input.disabled = this.syncSun;
    this.elev.input.disabled = this.syncSun;
    this.az.row.classList.toggle('disabled', this.syncSun);
    this.elev.row.classList.toggle('disabled', this.syncSun);
    this.az.row.title = this.syncSun ? 'Turn off “Follow server time” to aim the sun' : '';
    this.elev.row.title = this.az.row.title;
    this.lastAz = this.lastEl = NaN;
  }

  /** Per-frame: sun sync, compass needle, orbit state, pitch readback. DOM writes only on change. */
  frame(): void {
    const cam = this.host.cam;
    if (cam.mode3d !== this.lastMode) {
      this.lastMode = cam.mode3d;
      this.sync();
      this.host.modeChanged(cam.mode3d);
    }
    if (this.dock.hidden) return;
    const r = this.host.renderer;
    if (this.syncSun) {
      const t = this.host.ticks();
      if (t !== null) {
        const s = sunFromTicks(t);
        r.sunAz = s.az; r.sunEl = s.el; r.night = s.night;
        // Only the readouts in the open panel need updating.
        if (this.expanded) {
          const az = Math.round(s.az), elv = Math.round(s.el);
          if (az !== this.lastAz) { this.lastAz = az; this.setSlider(this.az, az, `${az}°`); }
          if (elv !== this.lastEl) { this.lastEl = elv; this.setSlider(this.elev, elv, `${elv}°`); }
        }
      }
    }
    if (!cam.mode3d) return;
    const rot = `rotate(${(cam.yaw * DEG).toFixed(1)} 20 20)`;
    if (rot !== this.lastNeedle) {
      this.lastNeedle = rot;
      this.needle.setAttribute('transform', rot);
    }
    if (!this.draggingPitch) {
      const deg = Math.round(cam.pitch * DEG);
      if (deg !== this.lastPitch) { this.lastPitch = deg; this.setSlider(this.pitch, deg, `${deg}°`); }
    }
    this.syncOrbit();
  }
}
