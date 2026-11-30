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

/**
 * Terrain chrome: navbar 3D / Relief buttons plus a permanently visible dock
 * of live view, light and render controls (and the north-reset compass).
 */
export class TerrainUI {
  private host: TerrainHost;
  private app: HTMLElement;
  private dock: HTMLElement;
  private viewGroup: HTMLElement;
  private needle: SVGGElement;
  private btn3d: HTMLButtonElement;
  private btnRelief: HTMLButtonElement;
  private orbitBtn: HTMLButtonElement;
  private resetBtn: HTMLButtonElement;
  private syncInput: HTMLInputElement;
  private reliefInput: HTMLInputElement;
  private qualitySelect: HTMLSelectElement;
  private pitch: Slider;
  private az: Slider;
  private elev: Slider;
  private syncSun = true;
  private lastMode = false;
  private draggingPitch = false;

  constructor(host: TerrainHost, app: HTMLElement, navbar: HTMLElement) {
    this.host = host;
    this.app = app;

    // ---- navbar buttons ----
    this.btn3d = el('button', 'btn nav-3d', { 'aria-pressed': 'false', 'aria-label': 'Toggle 3D terrain view' }) as HTMLButtonElement;
    this.btn3d.innerHTML = iconSvg('box', 17);
    this.btn3d.appendChild(el('span', 'nav-label')).textContent = '3D';
    this.btnRelief = el('button', 'btn nav-relief', { 'aria-pressed': 'false', 'aria-label': 'Toggle relief hillshade in 2D' }) as HTMLButtonElement;
    this.btnRelief.innerHTML = iconSvg('mountain', 17);
    this.btnRelief.appendChild(el('span', 'nav-label')).textContent = 'Relief';
    const themeBtn = navbar.querySelector('.nav-theme')!;
    navbar.insertBefore(this.btn3d, themeBtn);
    navbar.insertBefore(this.btnRelief, themeBtn);
    if (!host.renderer.canTerrain) {
      this.btn3d.disabled = true;
      this.btn3d.title = '3D terrain needs WebGL2 (this browser fell back to 2D)';
      this.btnRelief.disabled = true;
      this.btnRelief.title = 'Relief shading needs WebGL2';
    }
    this.btn3d.addEventListener('click', () => this.toggle3D());
    this.btnRelief.addEventListener('click', () => this.toggleRelief());

    // ---- dock ----
    this.dock = el('div', 'terrain-dock glass');
    this.dock.setAttribute('role', 'region');
    this.dock.setAttribute('aria-label', 'Terrain controls');
    this.dock.hidden = true;

    const compass = el('button', 'td-compass', { 'aria-label': 'Reset view to north', title: 'Reset north' }) as HTMLButtonElement;
    compass.innerHTML = `
      <svg viewBox="0 0 48 48" width="46" height="46" aria-hidden="true">
        <circle cx="24" cy="24" r="21" fill="rgba(10,16,13,0.55)" stroke="rgba(148,210,170,0.4)" stroke-width="1.5"/>
        <g class="td-needle">
          <g fill="rgba(234,255,240,0.75)" font-size="7.5" font-weight="700" text-anchor="middle" font-family="system-ui,sans-serif">
            <text x="24" y="9.5" fill="#e5484d">N</text><text x="24" y="44">S</text>
            <text x="41.5" y="27">E</text><text x="6.5" y="27">W</text>
          </g>
          <path d="M24 13 L27 24 L24 22 L21 24 Z" fill="#e5484d"/>
          <path d="M24 35 L27 24 L24 26 L21 24 Z" fill="rgba(234,255,240,0.85)"/>
        </g>
        <circle cx="24" cy="24" r="2" fill="#0a0e0c" stroke="rgba(234,255,240,0.7)" stroke-width="1"/>
      </svg>`;
    compass.addEventListener('click', () => { this.host.cam.resetNorth(); });
    this.needle = compass.querySelector('.td-needle') as unknown as SVGGElement;
    this.dock.appendChild(compass);

    const scroll = el('div', 'td-scroll');
    this.dock.appendChild(scroll);

    // View group (3D only)
    this.viewGroup = el('div', 'td-group td-view');
    this.viewGroup.appendChild(el('div', 'td-title')).textContent = 'View';
    this.pitch = this.slider(this.viewGroup, 'Tilt', 0, Math.round(MAX_PITCH * DEG), 1, Math.round(DEFAULT_PITCH * DEG), '°', v => {
      this.host.cam.rotateBy(0, v / DEG - this.host.cam.targetPitch);
    });
    this.pitch.input.addEventListener('pointerdown', () => { this.draggingPitch = true; });
    window.addEventListener('pointerup', () => { this.draggingPitch = false; });
    this.slider(this.viewGroup, 'Height', 0.5, 4, 0.1, this.host.cam.exaggeration, '×', v => {
      this.host.cam.setExaggeration(v);
      this.host.renderer.reliefExag = v;
      this.host.invalidate();
    });
    const viewBtns = el('div', 'td-btnrow');
    this.orbitBtn = el('button', 'btn td-btn', { 'aria-pressed': 'false', title: 'Slow cinematic orbit' }) as HTMLButtonElement;
    this.orbitBtn.innerHTML = iconSvg('orbit', 14);
    this.orbitBtn.appendChild(el('span')).textContent = 'Orbit';
    this.orbitBtn.addEventListener('click', () => {
      if (this.host.cam.orbiting) this.host.cam.catchOrbit();
      else this.host.cam.startOrbit();
      this.syncOrbit();
    });
    this.resetBtn = el('button', 'btn td-btn', { title: 'North up, default tilt' }) as HTMLButtonElement;
    this.resetBtn.innerHTML = iconSvg('compass', 14);
    this.resetBtn.appendChild(el('span')).textContent = 'Reset';
    this.resetBtn.addEventListener('click', () => {
      this.host.cam.resetNorth();
      this.host.cam.targetPitch = DEFAULT_PITCH;
    });
    viewBtns.appendChild(this.orbitBtn);
    viewBtns.appendChild(this.resetBtn);
    this.viewGroup.appendChild(viewBtns);
    scroll.appendChild(this.viewGroup);

    // Light group
    const light = el('div', 'td-group');
    light.appendChild(el('div', 'td-title')).textContent = 'Light';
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
    const syncRow = el('label', 'td-toggle');
    this.syncInput = el('input', '', { type: 'checkbox' }) as HTMLInputElement;
    this.syncInput.checked = true;
    this.syncInput.addEventListener('change', () => {
      this.syncSun = this.syncInput.checked;
      if (!this.syncSun) this.host.renderer.night = 0;
      this.syncLightInputs();
      this.host.invalidate();
    });
    syncRow.appendChild(this.syncInput);
    syncRow.appendChild(el('span', 'td-switch')).setAttribute('aria-hidden', 'true');
    syncRow.appendChild(el('span', 'td-toggle-label')).textContent = 'Sync sun with server time';
    light.appendChild(syncRow);
    scroll.appendChild(light);

    // Render group
    const render = el('div', 'td-group');
    render.appendChild(el('div', 'td-title')).textContent = 'Render';
    const reliefRow = el('label', 'td-toggle');
    this.reliefInput = el('input', '', { type: 'checkbox' }) as HTMLInputElement;
    this.reliefInput.addEventListener('change', () => {
      this.host.renderer.relief = this.reliefInput.checked;
      this.host.invalidate();
      this.sync();
    });
    reliefRow.appendChild(this.reliefInput);
    reliefRow.appendChild(el('span', 'td-switch')).setAttribute('aria-hidden', 'true');
    reliefRow.appendChild(el('span', 'td-toggle-label')).textContent = 'Relief hillshade (2D)';
    render.appendChild(reliefRow);
    const qRow = el('div', 'td-selectrow');
    qRow.appendChild(el('span', 'td-slider-label')).textContent = 'Mesh quality';
    this.qualitySelect = el('select', 'td-select', { 'aria-label': 'Mesh quality' }) as HTMLSelectElement;
    for (const [v, label] of [['auto', 'Auto (adaptive)'], ['high', 'High'], ['low', 'Low']]) {
      const o = el('option'); o.value = v; o.textContent = label;
      this.qualitySelect.appendChild(o);
    }
    this.qualitySelect.addEventListener('change', () => {
      this.host.renderer.qualityMode = this.qualitySelect.value as 'auto' | 'high' | 'low';
    });
    qRow.appendChild(this.qualitySelect);
    render.appendChild(qRow);
    this.slider(render, 'Atmosphere', 0.4, 2.2, 0.05, 1, '', v => {
      this.host.renderer.atmosphere = v;
    });
    scroll.appendChild(render);

    app.appendChild(this.dock);
    this.syncLightInputs();
    this.sync();
  }

  private slider(parent: HTMLElement, label: string, min: number, max: number, step: number, value: number, unit: string, onInput: (v: number) => void): Slider {
    const row = el('div', 'td-slider');
    const head = el('div', 'td-slider-head');
    head.appendChild(el('span', 'td-slider-label')).textContent = label;
    const val = el('span', 'td-slider-val');
    head.appendChild(val);
    row.appendChild(head);
    const input = el('input', 'td-range', {
      type: 'range', min: String(min), max: String(max), step: String(step),
      value: String(value), 'aria-label': label
    }) as HTMLInputElement;
    const fmt = (v: number) => `${step < 1 ? v.toFixed(step < 0.1 ? 2 : 1) : Math.round(v)}${unit}`;
    val.textContent = fmt(value);
    input.addEventListener('input', () => {
      const v = Number(input.value);
      val.textContent = fmt(v);
      onInput(v);
    });
    row.appendChild(input);
    parent.appendChild(row);
    return { row, input, val };
  }

  toggle3D(): void {
    if (!this.host.renderer.canTerrain) {
      toast('3D terrain needs WebGL2 — staying in 2D', 'info');
      return;
    }
    const cam = this.host.cam;
    if (cam.mode3d) {
      cam.exit3D();
    } else {
      cam.enter3D();
      if (!cam.reduced) toast('Right-drag to tilt & rotate · Q/E turn · R/F tilt · grab to stop the orbit', 'box');
    }
    this.sync();
  }

  /** Servers without height tiles can still run 2D; grey out the 3D entry. */
  setHeightsAvailable(on: boolean): void {
    if (on || !this.host.renderer.canTerrain) return;
    this.btn3d.disabled = true;
    this.btn3d.title = 'This server publishes no height tiles — 3D unavailable';
  }

  toggleRelief(): void {
    if (!this.host.renderer.canTerrain) return;
    this.host.renderer.relief = !this.host.renderer.relief;
    this.host.invalidate();
    this.sync();
    toast(this.host.renderer.relief ? 'Relief hillshade on' : 'Relief hillshade off', 'mountain');
  }

  /** Reflect current mode into buttons + dock visibility. */
  sync(): void {
    const in3d = this.host.cam.mode3d;
    const relief = this.host.renderer.relief;
    this.btn3d.setAttribute('aria-pressed', String(in3d));
    this.btn3d.classList.toggle('on', in3d);
    this.btnRelief.setAttribute('aria-pressed', String(relief));
    this.btnRelief.classList.toggle('on', relief);
    this.reliefInput.checked = relief;
    const show = in3d || relief;
    this.dock.hidden = !show;
    this.app.classList.toggle('terrain-on', show);
    this.app.classList.toggle('mode-3d', in3d);
    this.viewGroup.hidden = !in3d;
    this.orbitBtn.disabled = !in3d;
    this.resetBtn.disabled = !in3d;
    this.syncOrbit();
  }

  private syncOrbit(): void {
    const on = this.host.cam.orbiting;
    this.orbitBtn.classList.toggle('on', on);
    this.orbitBtn.setAttribute('aria-pressed', String(on));
  }

  private syncLightInputs(): void {
    this.az.input.disabled = this.syncSun;
    this.elev.input.disabled = this.syncSun;
    this.az.row.classList.toggle('disabled', this.syncSun);
    this.elev.row.classList.toggle('disabled', this.syncSun);
    this.az.row.title = this.syncSun ? 'Turn off time sync to aim the sun manually' : '';
    this.elev.row.title = this.az.row.title;
  }

  /** Per-frame: sun sync, compass needle, orbit state, pitch readback. */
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
        this.az.input.value = String(Math.round(s.az));
        this.az.val.textContent = `${Math.round(s.az)}°`;
        this.elev.input.value = String(Math.round(s.el));
        this.elev.val.textContent = `${Math.round(s.el)}°`;
      }
    }
    this.needle.setAttribute('transform', `rotate(${(cam.yaw * DEG).toFixed(1)} 24 24)`);
    if (!this.draggingPitch) {
      const deg = Math.round(cam.pitch * DEG);
      if (Number(this.pitch.input.value) !== deg) {
        this.pitch.input.value = String(deg);
        this.pitch.val.textContent = `${deg}°`;
      }
    }
    this.syncOrbit();
  }
}