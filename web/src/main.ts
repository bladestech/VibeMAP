import './style.css';
import type { Backend } from './api';
import { createBackend } from './api';
import type { Settings, WorldInfo, Marker, Layer, Player, Delta, MarkerOp, Pos, ConnectionStatus, HashPin } from './types';
import { Camera } from './camera';
import { TileRenderer } from './renderer';
import { MarkerOverlay, type OverlayPalette } from './overlay';
import { Input, type GestureInterceptor, type WheelMode } from './input';
import { LayerPanel, PlayerPanel } from './panels';
import { WidgetHost } from './widgets';
import { PlayerMarkers } from './players';
import { Popup, Tooltip } from './popup';
import { Theme, type ThemeStyle, toast, initToasts } from './ui';
import { el, clamp, cssVar, formatInt } from './util';
import { iconSvg } from './icons';
import { shapeCentroid } from './geometry';
import { EditorController } from './editor';
import { EditorUI } from './editui';
import { SearchPalette } from './search';
import { MeasureTool } from './measure';
import { Minimap } from './minimap';
import { Waypoints } from './waypoints';
import { Pulse } from './pulse';
import { HeightField } from './heights';
import { TerrainUI } from './terrainui';
import { Sidebar, Popover } from './shell';
import { ParticleLayer, type ParticleQuality } from './effects';
import { EffectsPanel } from './effectspanel';
import { readBranding, applyBranding } from './branding';

const app = document.getElementById('app')!;

// ---------- query options (?embed, ?style=default|lite, ?scroll=ctrl|off, ?widgets=1) ----------
const urlQuery = new URLSearchParams(location.search);
const EMBED = urlQuery.has('embed') && urlQuery.get('embed') !== '0' && urlQuery.get('embed') !== 'false';
const EMBED_WIDGETS = urlQuery.get('widgets') === '1' || urlQuery.get('widgets') === 'true';
const styleParam = urlQuery.get('style');
const STYLE_OVERRIDE: ThemeStyle | undefined =
  styleParam === 'lite' || styleParam === 'default' ? styleParam : (EMBED ? 'lite' : undefined);
const scrollParam = urlQuery.get('scroll');
const WHEEL_MODE: WheelMode =
  scrollParam === 'ctrl' ? 'ctrl' : (scrollParam === 'off' || scrollParam === '0' ? 'off' : 'normal');
if (EMBED) document.documentElement.classList.add('embed');
if (EMBED && EMBED_WIDGETS) document.documentElement.classList.add('embed-widgets');

// ---------- DOM skeleton ----------
const map = el('div', 'map');
map.setAttribute('role', 'application');
map.setAttribute('aria-label', 'Minecraft world map. Drag to pan, scroll to zoom, arrow keys to move.');
map.tabIndex = 0;
const tilesCanvas = el('canvas');
tilesCanvas.id = 'tiles';
const overlayCanvas = el('canvas');
overlayCanvas.id = 'overlay';
const effectsCanvas = el('canvas');
effectsCanvas.id = 'effects';
const playerLayer = el('div', 'player-layer');
const worldWidgets = el('div', 'world-widgets');
const vignette = el('div', 'vignette');
map.append(tilesCanvas, effectsCanvas, overlayCanvas, playerLayer, worldWidgets, vignette);
app.appendChild(map);

const navbar = el('header', 'navbar glass');
navbar.innerHTML = `
  <div class="brand">
    <img class="brand-mark" src="logo-256.png" alt="" width="30" height="30" decoding="async" />
    <div>
      <div class="brand-name">Vibe<em>MAP</em></div>
      <div class="brand-tag">LIVE WORLD ATLAS</div>
    </div>
  </div>
  <div class="nav-sep"></div>
  <div class="world-select">
    <button class="world-btn" aria-haspopup="listbox" aria-expanded="false">
      <span class="world-dot"></span>
      <span class="world-name">…</span>
      ${iconSvg('chevron', 14, 'chev')}
    </button>
    <div class="world-menu glass" role="listbox" aria-label="Worlds" hidden></div>
  </div>
  <button class="btn nav-layers" type="button" aria-haspopup="dialog" aria-expanded="false" aria-label="Map layers" title="Layers">
    ${iconSvg('layers', 15)}<span class="embed-layers-label">Layers</span>
  </button>
  <div class="conn" title="Connection status"><span class="conn-dot"></span><span class="conn-text">…</span></div>
  <div class="nav-spacer"></div>
  <button class="nav-search" aria-label="Search places, players and coordinates (Ctrl+K)">
    ${iconSvg('search', 16)}<span class="nav-search-text">Search places, players, coordinates</span><span class="nav-kbd">Ctrl K</span>
  </button>
  <div class="nav-spacer"></div>
  <div class="nav-view" role="group" aria-label="View"></div>
  <div class="nav-sep"></div>
  <button class="btn nav-measure" aria-pressed="false" aria-label="Measure distance" title="Measure distance">
    ${iconSvg('ruler', 17)}<span class="nav-label">Measure</span>
  </button>
  <button class="btn nav-copy" aria-label="Copy link to this view" title="Copy link to this view">${iconSvg('link', 17)}</button>
  <button class="btn nav-settings" aria-label="Map settings" title="Map settings">${iconSvg('settings', 17)}</button>
`;
app.appendChild(navbar);

const hud = el('div', 'hud glass');
hud.innerHTML = `
  <button class="hud-coords" type="button" title="Click to copy coordinates" aria-label="Copy coordinates"><span><span class="ax">X</span> <b class="cx">0</b></span><span><span class="ax">Z</span> <b class="cz">0</b></span></button>
  <span class="hud-zoom">×1.00</span>
  <div class="scalebar"><div class="scalebar-line" style="width:80px"></div><span class="scalebar-text">80 blocks</span></div>
  <div class="hud-convert" hidden></div>
`;
app.appendChild(hud);

const zoombar = el('div', 'zoombar glass');
zoombar.innerHTML = `
  <button class="btn zoom-in" aria-label="Zoom in">${iconSvg('plus', 17)}</button>
  <button class="btn zoom-out" aria-label="Zoom out">${iconSvg('minus', 17)}</button>
  <div class="zoombar-sep"></div>
  <button class="btn zoom-home" aria-label="Go to spawn">${iconSvg('home', 16)}</button>
`;
app.appendChild(zoombar);

let embedCompassNeedle: SVGGElement | null = null;
let lastEmbedNeedle = '';
if (EMBED) {
  const compass = el('button', 'embed-compass glass', {
    type: 'button', 'aria-label': 'Reset view to north', title: 'Reset north'
  });
  compass.innerHTML = `
    <svg viewBox="0 0 40 40" width="32" height="32" aria-hidden="true">
      <circle class="tdc-face" cx="20" cy="20" r="18.5"/>
      <g class="td-needle">
        <path class="tdc-ticks" d="M20 3.5v3M36.5 20h-3M20 36.5v-3M3.5 20h3"/>
        <path class="tdc-n" d="M20 9 23.2 20H16.8Z"/>
        <path class="tdc-s" d="M20 31 23.2 20H16.8Z"/>
      </g>
      <circle class="tdc-hub" cx="20" cy="20" r="1.8"/>
    </svg>`;
  compass.addEventListener('click', () => cam.resetNorth());
  embedCompassNeedle = compass.querySelector('.td-needle') as unknown as SVGGElement;
  app.appendChild(compass);
}

const toastRoot = el('div', 'toast-root');
app.appendChild(toastRoot);
initToasts(toastRoot);

const splash = el('div', 'splash');
splash.innerHTML = `
  <div class="splash-card">
    <img class="splash-mark" src="logo-256.png" alt="" width="72" height="72" />
    <div class="splash-name">Vibe<em>MAP</em></div>
    <div class="splash-bar"><i></i></div>
    <div class="splash-hint">SUMMONING TERRAIN…</div>
  </div>
`;
app.appendChild(splash);

// ---------- state ----------
const cam = new Camera();
const theme = new Theme({ overrideStyle: STYLE_OVERRIDE });
let backend: Backend | null = null;
let settings: Settings | null = null;
let world = '';
let layers: Layer[] = [];
let markers: Marker[] = [];
let overlayDirty = true;
let hoverDirty = false;
let hoverId: string | null = null;
const mouse = { x: 0, y: 0, inside: false };
let wasFollowing: string | null = null;
let activePin: HashPin | null = null;
let lastPlayers: Player[] = [];

function paletteFromTheme(): OverlayPalette {
  return {
    labelFill: cssVar('--text'),
    labelHalo: cssVar('--label-halo'),
    pointRing: cssVar('--label-halo'),
    glyph: 'rgba(10,14,12,0.92)',
    grid: cssVar('--grid'),
    gridMajor: cssVar('--grid-major'),
    spawn: cssVar('--amber')
  };
}

const overlay = new MarkerOverlay(overlayCanvas, paletteFromTheme());
const renderer = new TileRenderer(
  tilesCanvas,
  (w, l, x, z, v) => backend ? backend.loadTile(w, l, x, z, v) : Promise.resolve(null),
  w => settings?.worlds.find(x => x.name === w)?.tile_bounds ?? null
);
const playerMarkers = new PlayerMarkers(playerLayer);
const particles = new ParticleLayer(effectsCanvas);
const widgetHost = new WidgetHost(map, worldWidgets);

// ---------- 3D terrain ----------
const heights = new HeightField((w, l, x, z) =>
  backend?.loadHeightTile ? backend.loadHeightTile(w, l, x, z) : Promise.resolve(null));
renderer.attachHeights(heights);
cam.heightFn = (x, z) => heights.sample(world, x, z);

// ---------- ?debug overlay ----------
renderer.debugTint = urlQuery.get('debug') === 'tiles';
const debugHud = urlQuery.has('debug') ? el('div', 'debug-hud glass') : null;
if (debugHud) {
  debugHud.innerHTML = `
    <div class="dbg-row"><span class="dbg-k">tiles</span><span class="dbg-v" data-d="tiles"></span></div>
    <div class="dbg-row"><span class="dbg-k">height</span><span class="dbg-v" data-d="height"></span></div>
    <div class="dbg-row"><span class="dbg-k">evict/s</span><span class="dbg-v" data-d="evict"></span></div>
    <div class="dbg-row"><span class="dbg-k">req/s</span><span class="dbg-v" data-d="req"></span></div>
    <div class="dbg-row"><span class="dbg-k">frame</span><span class="dbg-v" data-d="frame"></span></div>
    <div class="dbg-row"><span class="dbg-k">lod</span><span class="dbg-v" data-d="lod"></span></div>
  `;
  app.appendChild(debugHud);
}
const dbgField = (name: string): HTMLElement | null =>
  debugHud ? debugHud.querySelector(`[data-d="${name}"]`) : null;
const dbgTiles = dbgField('tiles'), dbgHeight = dbgField('height'), dbgEvict = dbgField('evict');
const dbgReq = dbgField('req'), dbgFrame = dbgField('frame'), dbgLod = dbgField('lod');
let lastDebug = 0;

function updateDebug(now: number): void {
  if (!debugHud || now - lastDebug < 200) return;
  lastDebug = now;
  const s = renderer.debugStats();
  if (dbgTiles) dbgTiles.textContent = `want ${s.wanted} · draw ${s.drawn} · load ${s.loading} · cache ${s.cached}`;
  if (dbgHeight) dbgHeight.textContent = `load ${s.hLoading} · cache ${s.hCached}`;
  if (dbgEvict) dbgEvict.textContent = `colour ${s.evictedPerSec} · height ${s.hEvictedPerSec}`;
  if (dbgReq) dbgReq.textContent = `colour ${s.requestsPerSec} · height ${s.hRequestsPerSec}`;
  if (dbgFrame) dbgFrame.textContent = `${s.frameMs.toFixed(1)} ms · mesh ${s.quality}%`;
  if (dbgLod) dbgLod.textContent = s.lodHist.map((n, l) => `${l}:${n}`).join(' ');
}

const popup = new Popup(map);
const tooltip = new Tooltip();
const layerPanel = new LayerPanel();
const playerPanel = new PlayerPanel();
layerPanel.onChange = () => { refreshVisible(); };
theme.onChange = () => {
  overlay.palette = paletteFromTheme();
  overlayDirty = true;
  syncSettings();
};

// ---------- round-2 features ----------
const pulse = new Pulse();
const measure = new MeasureTool({ cam, invalidate: () => { overlayDirty = true; } });

const editor: EditorController = new EditorController({
  world: () => world,
  layers: () => layers,
  markers: () => markers,
  visibleMarkers: () => overlay.items,
  cam,
  overlay,
  editorApi: () => backend?.editor ?? null,
  applyOps: ops => applyMarkerOps(ops),
  refresh: () => refreshVisible(),
  invalidate: () => { overlayDirty = true; },
  previewFor: (m: Marker): Marker | null => editor.previewFor(m),
  openSheet: () => editorUI.sync(),
  stateChanged: () => { editorUI.sync(); overlayDirty = true; },
  pulse: pos => pulse.trigger(pos)
});
const editorUI = new EditorUI(editor, app, () => layers, () => world, () => cam.mode3d);
/** The editor lives on its own page, `<map>/editor`; the public map has no editor at all. */
const EDITOR_PAGE = /\/editor$/.test(location.pathname);
editorUI.mountEnterButton(() => editorUI.openLogin(backend?.kind === 'mock'));

const terrain = new TerrainUI({
  cam,
  renderer,
  ticks: () => widgetHost.worldTicks(world),
  invalidate: () => { overlayDirty = true; },
  modeChanged: () => { editorUI.sync(); overlayDirty = true; writeHash(); }
}, app, navbar);

const waypoints = new Waypoints({
  cam,
  world: () => world,
  worlds: () => settings?.worlds.map(w => w.name) ?? [],
  flyTo: (x, z, zoom) => { stopFollow(false); cam.flyTo(x, z, zoom); },
  pulse: pos => pulse.trigger(pos),
  setWorld: name => { void setWorld(name); },
  pinUrl: wp => `${location.origin}${location.pathname}#${encodeURIComponent(wp.world)};${wp.x};${wp.z};${Math.max(cam.zoom, 0.5).toFixed(2)};pin=${wp.x},${wp.z},${encodeURIComponent(wp.name)}`,
  copy: text => void copyText(text, 'Waypoint link copied')
}, app);

const minimap = new Minimap({
  cam,
  world: () => world,
  maxLod: () => settings?.max_lod ?? 6,
  tileSize: () => settings?.tile_size ?? 512,
  loadTile: (w, l, x, z) => backend ? backend.loadTile(w, l, x, z, 0) : Promise.resolve(null),
  navigate: (x, z) => { stopFollow(false); cam.flyTo(x, z); }
}, app);

const search = new SearchPalette({
  cam,
  players: () => lastPlayers,
  markers: () => markers,
  layers: () => layers,
  world: () => world,
  worlds: () => settings?.worlds ?? [],
  flyTo: (x, z, zoom) => { stopFollow(false); cam.flyTo(x, z, zoom); },
  pulse: pos => pulse.trigger(pos),
  followPlayer: uuid => startFollow(uuid),
  openMarker: m => popup.show(m, markerAnchor(m)),
  setWorld: name => { void setWorld(name); },
  focusLayer: layerId => {
    const ms = markers.filter(m => m.layer === layerId);
    if (ms.length) {
      const c = shapeCentroid(ms[0]);
      stopFollow(false);
      cam.flyTo(c.x, c.z, Math.max(cam.zoom, 0));
      pulse.trigger(c);
    }
    sidebar.open('layers');
  }
}, app);
search.enabled = !EMBED;

overlay.extraDraw = (ctx, c) => {
  if (!c.mode3d) editor.drawExtra(ctx, c);
  measure.draw(ctx, c);
  waypoints.draw(ctx, c);
  pulse.draw(ctx, c, performance.now());
};

// ---------- helpers ----------
const worldInfo = (name: string): WorldInfo | undefined => settings?.worlds.find(w => w.name === name);

function applyBounds(): void {
  const info = worldInfo(world);
  const ts = settings?.tile_size ?? 512;
  if (info?.tile_bounds) {
    const [a, b, c, d] = info.tile_bounds;
    cam.bounds = { minX: a * ts, minZ: b * ts, maxX: (c + 1) * ts, maxZ: (d + 1) * ts };
  } else {
    cam.bounds = null;
  }
  cam.maxZoom = (settings?.max_lod ?? 6) + 2;
  cam.minZoom = -4;
}

function refreshVisible(): void {
  overlay.items = markers.filter(m => layerPanel.isVisible(m)).map(m => editor.previewFor(m) ?? m);
  overlayDirty = true;
}

function markerAnchor(m: Marker): Pos {
  if (m.type === 'point' && m.pos) return m.pos;
  if (m.type === 'circle' && m.center) return m.center;
  if (m.type === 'rect' && m.min && m.max) return { x: (m.min.x + m.max.x) / 2, z: (m.min.z + m.max.z) / 2 };
  return shapeCentroid(m);
}

// ---------- hash ----------
function parseHash(): { world?: string; x?: number; z?: number; zoom?: number; pin?: HashPin; td?: { pitch: number; yaw: number } } {
  const h = location.hash.replace(/^#/, '');
  if (!h || h.startsWith('login=')) return {};
  const parts = h.split(';');
  if (parts.length < 4) return {};
  const x = parseFloat(parts[1]), z = parseFloat(parts[2]), zoom = parseFloat(parts[3]);
  if (!Number.isFinite(x) || !Number.isFinite(z) || !Number.isFinite(zoom)) return {};
  let pin: HashPin | undefined;
  const pinPart = parts.find(p => p.startsWith('pin='));
  if (pinPart) {
    const seg = pinPart.slice(4).split(',');
    const px = parseFloat(seg[0]), pz = parseFloat(seg[1]);
    if (Number.isFinite(px) && Number.isFinite(pz)) {
      pin = { x: px, z: pz, name: seg.slice(2).join(',') ? decodeURIComponent(seg.slice(2).join(',')) : 'Shared pin' };
    }
  }
  let td: { pitch: number; yaw: number } | undefined;
  const tdPart = parts.find(p => p.startsWith('3d='));
  if (tdPart) {
    const seg = tdPart.slice(3).split(',');
    const pitch = parseFloat(seg[0]), yaw = parseFloat(seg[1]);
    if (Number.isFinite(pitch) && Number.isFinite(yaw)) td = { pitch, yaw };
  }
  return { world: decodeURIComponent(parts[0]), x, z, zoom, pin, td };
}

function hashString(): string {
  let h = `#${encodeURIComponent(world)};${cam.cx.toFixed(1)};${cam.cz.toFixed(1)};${cam.zoom.toFixed(2)}`;
  if (activePin) h += `;pin=${activePin.x},${activePin.z},${encodeURIComponent(activePin.name)}`;
  if (cam.mode3d) h += `;3d=${(cam.pitch * 180 / Math.PI).toFixed(1)},${(cam.yaw * 180 / Math.PI).toFixed(1)}`;
  return h;
}

const writeHash = (() => {
  let lastWrite = 0;
  let trailing: ReturnType<typeof setTimeout> | undefined;
  const write = (): void => {
    lastWrite = performance.now();
    const h = hashString();
    if (location.hash !== h) history.replaceState(null, '', h);
  };
  // Throttled, but the last call always lands: leaving 3D used to leave a stale `3d=`
  // in the URL because the final write fell inside the throttle window.
  return () => {
    if (!world) return;
    const wait = 800 - (performance.now() - lastWrite);
    if (wait <= 0) { clearTimeout(trailing); trailing = undefined; write(); return; }
    if (trailing === undefined) trailing = setTimeout(() => { trailing = undefined; write(); }, wait);
  };
})();

function viewUrl(): string {
  return `${location.origin}${location.pathname}${hashString()}`;
}

async function copyText(text: string, msg = 'Link to this view copied'): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    toast(msg, 'link');
  } catch {
    const ta = el('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    try { document.execCommand('copy'); toast(msg, 'link'); }
    catch { toast('Could not copy — URL is in the address bar', 'info'); }
    ta.remove();
  }
}

async function copyLink(): Promise<void> {
  await copyText(viewUrl());
  writeHash();
}

// ---------- sidebar & settings ----------

const sidebar = new Sidebar(app);
if (!EMBED) sidebar.addTab('layers', 'layers', 'Layers', layerPanel);
sidebar.addTab('players', 'users', 'Players', playerPanel);
sidebar.addTab('waypoints', 'waypoint', 'Waypoints', waypoints);
const effectsPanel = new EffectsPanel(particles);
sidebar.addTab('effects', 'wind', 'Effects', effectsPanel);
sidebar.setTabHidden('effects', true);
particles.onListChange = () => {
  sidebar.setTabHidden('effects', particles.list().length === 0);
  effectsPanel.render();
};
sidebar.onChange = id => { if (id === 'waypoints') syncWaypointBadge(); };
waypoints.onListChange = syncWaypointBadge;

// Embed mode: compact floating Layers popover anchored below the slim navbar.
const embedLayersBtn = navbar.querySelector('.nav-layers') as HTMLButtonElement;
let embedLayersPop: HTMLElement | null = null;
let embedLayersOpen = false;
function closeEmbedLayers(): void {
  if (!embedLayersPop || !embedLayersOpen) return;
  embedLayersOpen = false;
  embedLayersBtn.setAttribute('aria-expanded', 'false');
  layerPanel.root.classList.add('closing');
  setTimeout(() => {
    if (!embedLayersOpen && embedLayersPop) {
      embedLayersPop.hidden = true;
      layerPanel.root.classList.remove('closing');
    }
  }, 145);
}
function openEmbedLayers(): void {
  if (!embedLayersPop) return;
  closeWorldMenu();
  embedLayersOpen = true;
  embedLayersPop.hidden = false;
  layerPanel.root.classList.remove('closing');
  embedLayersBtn.setAttribute('aria-expanded', 'true');
}
if (EMBED) {
  embedLayersPop = el('div', 'embed-layers-pop');
  embedLayersPop.hidden = true;
  embedLayersPop.appendChild(layerPanel.root);
  app.appendChild(embedLayersPop);
  layerPanel.onClose = closeEmbedLayers;
  embedLayersBtn.addEventListener('click', () => {
    if (embedLayersOpen) closeEmbedLayers(); else openEmbedLayers();
  });
  document.addEventListener('pointerdown', e => {
    if (!embedLayersOpen || !embedLayersPop) return;
    const t = e.target as Node;
    if (!embedLayersPop.contains(t) && !embedLayersBtn.contains(t)) closeEmbedLayers();
  });
}

function syncWaypointBadge(): void {
  sidebar.setBadge('waypoints', waypoints.list.length);
}

const settingsBtn = navbar.querySelector('.nav-settings') as HTMLButtonElement;
const settingsMenu = new Popover(settingsBtn, 'settings-menu', 'Map settings');
app.appendChild(settingsMenu.root);
settingsMenu.root.innerHTML = `
  <div class="pop-section">
    <div class="pop-title">Theme</div>
    <div class="segmented" role="radiogroup" aria-label="Interface theme">
      <button role="radio" data-style-mode="default"><span>Default</span></button>
      <button role="radio" data-style-mode="lite"><span>Lite</span></button>
    </div>
  </div>
  <div class="pop-section pop-appearance">
    <div class="pop-title">Appearance</div>
    <div class="segmented" role="radiogroup" aria-label="Colour appearance">
      <button role="radio" data-theme-mode="system">${iconSvg('monitor', 14)}<span>Auto</span></button>
      <button role="radio" data-theme-mode="light">${iconSvg('sun', 14)}<span>Light</span></button>
      <button role="radio" data-theme-mode="dark">${iconSvg('moon', 14)}<span>Dark</span></button>
    </div>
  </div>
  <div class="pop-section">
    <div class="pop-title">Particles</div>
    <div class="segmented" role="radiogroup" aria-label="Particle effects">
      <button role="radio" data-quality="off"><span>Off</span></button>
      <button role="radio" data-quality="low"><span>Low</span></button>
      <button role="radio" data-quality="full"><span>Full</span></button>
    </div>
  </div>
  <div class="pop-section">
    <div class="pop-title">Show on map</div>
    <label class="pop-switch"><span>${iconSvg('info', 15)}Widgets</span><input type="checkbox" data-pref="widgets" /><i></i></label>
    <label class="pop-switch"><span>${iconSvg('minimap', 15)}Overview map</span><input type="checkbox" data-pref="minimap" /><i></i></label>
    <label class="pop-switch"><span>${iconSvg('crosshair', 15)}Coordinates bar</span><input type="checkbox" data-pref="hud" /><i></i></label>
  </div>
  <div class="pop-section pop-tools">
    <div class="pop-title">Tools</div>
    <button class="pop-action" data-act="measure">${iconSvg('ruler', 15)}<span>Measure distance</span></button>
    <button class="pop-action" data-act="relief">${iconSvg('mountain', 15)}<span>Relief shading</span></button>
    <button class="pop-action" data-act="copy">${iconSvg('link', 15)}<span>Copy link to this view</span></button>
  </div>
  <div class="pop-foot"><span class="pop-conn"></span><span class="pop-ver">VibeMAP ${__APP_VERSION__}</span></div>
`;
for (const b of settingsMenu.root.querySelectorAll<HTMLButtonElement>('[data-style-mode]')) {
  b.addEventListener('click', () => theme.setStyle(b.dataset.styleMode as ThemeStyle));
}
for (const b of settingsMenu.root.querySelectorAll<HTMLButtonElement>('[data-theme-mode]')) {
  b.addEventListener('click', () => theme.set(b.dataset.themeMode as 'system' | 'light' | 'dark'));
}

/** Map-chrome visibility preferences, kept per browser. */
const PREFS = ['widgets', 'minimap', 'hud'] as const;
type Pref = typeof PREFS[number];
function prefOn(p: Pref): boolean {
  try { return localStorage.getItem(`vibemap.show.${p}`) !== '0'; } catch { return true; }
}
function applyPref(p: Pref, on: boolean): void {
  app.classList.toggle(`hide-${p}`, !on);
}
for (const input of settingsMenu.root.querySelectorAll<HTMLInputElement>('[data-pref]')) {
  const p = input.dataset.pref as Pref;
  input.checked = prefOn(p);
  applyPref(p, input.checked);
  input.addEventListener('change', () => {
    applyPref(p, input.checked);
    try { localStorage.setItem(`vibemap.show.${p}`, input.checked ? '1' : '0'); } catch { /* blocked */ }
  });
}

settingsMenu.root.querySelector('[data-act="measure"]')!.addEventListener('click', () => {
  settingsMenu.close();
  (navbar.querySelector('.nav-measure') as HTMLButtonElement).click();
});
settingsMenu.root.querySelector('[data-act="relief"]')!.addEventListener('click', () => {
  settingsMenu.close();
  (navbar.querySelector('.nav-relief') as HTMLButtonElement | null)?.click();
});
settingsMenu.root.querySelector('[data-act="copy"]')!.addEventListener('click', () => {
  settingsMenu.close();
  void copyLink();
});

/** Particle quality: saved per browser; reduced-motion viewers start with particles off. */
function loadQuality(): ParticleQuality {
  try {
    const q = localStorage.getItem('vibemap.particles');
    if (q === 'off' || q === 'low' || q === 'full') return q;
  } catch { /* blocked */ }
  return matchMedia('(prefers-reduced-motion: reduce)').matches ? 'off' : 'full';
}
particles.quality = loadQuality();
for (const b of settingsMenu.root.querySelectorAll<HTMLButtonElement>('[data-quality]')) {
  b.addEventListener('click', () => {
    particles.quality = b.dataset.quality as ParticleQuality;
    try { localStorage.setItem('vibemap.particles', particles.quality); } catch { /* blocked */ }
    syncSettings();
    effectsPanel.render();
  });
}

function syncSettings(): void {
  for (const b of settingsMenu.root.querySelectorAll<HTMLButtonElement>('[data-quality]')) {
    b.setAttribute('aria-checked', String(b.dataset.quality === particles.quality));
  }
  for (const b of settingsMenu.root.querySelectorAll<HTMLButtonElement>('[data-style-mode]')) {
    b.setAttribute('aria-checked', String(b.dataset.styleMode === theme.style));
  }
  for (const b of settingsMenu.root.querySelectorAll<HTMLButtonElement>('[data-theme-mode]')) {
    b.setAttribute('aria-checked', String(b.dataset.themeMode === theme.mode));
  }
}
theme.onChange();

// ---------- world switching ----------
const worldSelect = navbar.querySelector('.world-select') as HTMLElement;
const worldBtn = navbar.querySelector('.world-btn') as HTMLButtonElement;
const worldMenu = navbar.querySelector('.world-menu') as HTMLElement;

const DIM_COLORS: Record<string, string> = {
  'minecraft:overworld': 'var(--grass)',
  'minecraft:the_nether': 'var(--redstone)',
  'minecraft:the_end': 'var(--ender)'
};
const DIM_LABELS: Record<string, string> = {
  'minecraft:overworld': 'Overworld',
  'minecraft:the_nether': 'Nether',
  'minecraft:the_end': 'The End'
};

function buildWorldMenu(): void {
  const worlds = settings?.worlds ?? [];
  worldSelect.hidden = EMBED && worlds.length <= 1;
  worldMenu.textContent = '';
  for (const w of worlds) {
    const item = el('button', 'world-item', { role: 'option' });
    item.setAttribute('aria-selected', String(w.name === world));
    const dot = el('span', 'world-dot');
    dot.style.background = DIM_COLORS[w.dimension] ?? 'var(--water)';
    dot.style.color = DIM_COLORS[w.dimension] ?? 'var(--water)';
    item.appendChild(dot);
    item.appendChild(el('span')).textContent = w.name;
    item.appendChild(el('small')).textContent = DIM_LABELS[w.dimension] ?? w.dimension;
    item.addEventListener('click', () => {
      closeWorldMenu();
      if (w.name !== world) void setWorld(w.name);
    });
    worldMenu.appendChild(item);
  }
}

function openWorldMenu(): void {
  settingsMenu.close();
  closeEmbedLayers();
  worldMenu.hidden = false;
  worldSelect.classList.add('open');
  worldBtn.setAttribute('aria-expanded', 'true');
}
function closeWorldMenu(): void {
  worldMenu.hidden = true;
  worldSelect.classList.remove('open');
  worldBtn.setAttribute('aria-expanded', 'false');
}
settingsBtn.addEventListener('click', () => closeWorldMenu());
worldBtn.addEventListener('click', () => {
  if (worldMenu.hidden) openWorldMenu(); else closeWorldMenu();
});
document.addEventListener('pointerdown', e => {
  if (!worldSelect.contains(e.target as Node)) closeWorldMenu();
});

async function setWorld(name: string, keepView = false): Promise<void> {
  world = name;
  renderer.currentWorld = name;
  playerMarkers.setWorld(name);
  popup.hide(true);
  stopFollow(false);
  applyBounds();
  const info = worldInfo(name);
  overlay.spawn = info ? { x: info.spawn[0], z: info.spawn[2] } : null;
  const dot = navbar.querySelector('.world-dot') as HTMLElement;
  dot.style.background = DIM_COLORS[info?.dimension ?? ''] ?? 'var(--water)';
  dot.style.color = DIM_COLORS[info?.dimension ?? ''] ?? 'var(--water)';
  (navbar.querySelector('.world-name') as HTMLElement).textContent = name;
  buildWorldMenu();
  if (!keepView && info) {
    cam.snapTo(info.spawn[0], info.spawn[2], cam.zoom);
    cam.zoom = cam.zoom - 1.4;
    cam.targetZoom = clamp(cam.targetZoom, cam.minZoom, cam.maxZoom);
  }
  const wm = await backend!.markers(name);
  if (world !== name) return;
  layers = wm.layers;
  markers = wm.markers;
  particles.world = name;
  particles.setEffects(wm.effects ?? []);
  layerPanel.setData(layers, markers);
  if (editor.active) { editor.ensureActiveLayer(); editor.select(null); editorUI.sync(); }
  refreshVisible();
  writeHash();
}

// ---------- follow ----------
function startFollow(uuid: string): void {
  const p = lastPlayers.find(x => x.uuid === uuid);
  if (!p) return;
  if (p.world !== world) {
    void setWorld(p.world, true).then(() => startFollow(uuid));
    return;
  }
  playerMarkers.setFollowing(uuid);
  playerPanel.setFollowing(uuid);
  cam.follow = () => playerMarkers.getFollowPos();
  if (cam.targetZoom < -1.6) cam.zoomBy(-1.6 - cam.targetZoom);
  wasFollowing = uuid;
  toast(`Following ${p.name} — drag to stop`, 'target');
}

function stopFollow(notify = true): void {
  if (!wasFollowing) return;
  wasFollowing = null;
  cam.follow = null;
  playerMarkers.setFollowing(null);
  playerPanel.setFollowing(null);
  if (notify) toast('Follow stopped', 'info');
}
playerMarkers.onFollow = uuid => startFollow(uuid);
// Clicking the followed player's row again stops following.
playerPanel.onFollow = uuid => { if (wasFollowing === uuid) stopFollow(); else startFollow(uuid); };

// ---------- live data ----------
function applyMarkerOps(ops: MarkerOp[]): void {
  let layersChanged = false;
  for (const op of ops) {
    switch (op.op) {
      case 'upsert_layer': {
        const i = layers.findIndex(l => l.id === op.layer.id);
        if (i >= 0) layers[i] = op.layer; else layers.push(op.layer);
        layersChanged = true;
        break;
      }
      case 'remove_layer':
        layers = layers.filter(l => l.id !== op.id);
        markers = markers.filter(m => m.layer !== op.id);
        layersChanged = true;
        break;
      case 'upsert_marker': {
        const i = markers.findIndex(m => m.id === op.marker.id && m.layer === op.marker.layer);
        if (i >= 0) markers[i] = op.marker; else markers.push(op.marker);
        break;
      }
      case 'remove_marker':
        markers = markers.filter(m => !(m.id === op.id && m.layer === op.layer));
        break;
      case 'set_markers':
        markers = markers.filter(m => m.layer !== op.layer).concat(op.markers);
        break;
      case 'upsert_effect':
        particles.upsert(op.effect);
        break;
      case 'remove_effect':
        particles.remove(op.id);
        break;
      case 'remove_owner':
        layers = layers.filter(l => l.owner !== op.owner);
        markers = markers.filter(m => layers.some(l => l.id === m.layer));
        layersChanged = true;
        break;
      default:
        break;
    }
  }
  if (layersChanged) layerPanel.setData(layers, markers);
  if (editor.active) { editor.ensureActiveLayer(); editorUI.sync(); }
  refreshVisible();
}

async function resync(): Promise<void> {
  if (!backend) return;
  const [wm, ws] = await Promise.all([backend.markers(world), backend.widgets()]);
  layers = wm.layers;
  markers = wm.markers;
  particles.setEffects(wm.effects ?? []);
  layerPanel.setData(layers, markers);
  if (editor.active) { editor.ensureActiveLayer(); editorUI.sync(); }
  refreshVisible();
  widgetHost.setWidgets(ws);
}

function setConn(status: ConnectionStatus): void {
  const conn = navbar.querySelector('.conn') as HTMLElement;
  conn.className = `conn ${status}`;
  const text = navbar.querySelector('.conn-text') as HTMLElement;
  const labels: Record<ConnectionStatus, string> = {
    connecting: 'LINKING', live: 'LIVE', static: 'STATIC', mock: 'DEMO', offline: 'OFFLINE'
  };
  text.textContent = labels[status];
  const pc = settingsMenu.root.querySelector('.pop-conn') as HTMLElement;
  pc.className = `pop-conn ${status}`;
  pc.textContent = { connecting: 'Connecting…', live: 'Live', static: 'Static hosting', mock: 'Demo mode', offline: 'Offline' }[status];
  // Only shown when something needs attention; a permanent "LIVE" badge was noise.
  conn.hidden = status === 'live' || status === 'static' || status === 'mock';
  conn.title = status === 'mock'
    ? 'Demo mode: procedural terrain and simulated players'
    : status === 'live' ? 'Connected to the live SSE feed'
    : status === 'static' ? 'Static hosting: polling players.json'
    : 'Connecting…';
}

// ---------- context menu ----------
let ctxMenu: HTMLElement | null = null;
function closeCtxMenu(): void {
  if (!ctxMenu) return;
  const m = ctxMenu;
  ctxMenu = null;
  m.classList.add('closing');
  setTimeout(() => m.remove(), 130);
}
function showContextMenu(sx: number, sy: number): void {
  closeCtxMenu();
  const w = cam.screenToWorld(sx, sy);
  const r = map.getBoundingClientRect();
  const menu = el('div', 'ctx-menu glass');
  menu.setAttribute('role', 'menu');
  const item = (icon: string, label: string, fn: () => void) => {
    const b = el('button', 'ctx-item', { role: 'menuitem' });
    b.innerHTML = iconSvg(icon, 15);
    b.appendChild(el('span')).textContent = label;
    b.addEventListener('click', () => { closeCtxMenu(); fn(); });
    menu.appendChild(b);
  };
  item('waypoint', 'Add waypoint here', () => { waypoints.add(w.x, w.z, world); syncWaypointBadge(); });
  item('copy', 'Copy coordinates', () => void copyText(`${Math.round(w.x)}, ${Math.round(w.z)}`, 'Coordinates copied'));
  item('ruler', 'Measure from here', () => {
    if (editor.active) { toast('Leave the editor to use the ruler', 'info'); return; }
    measure.startAt(w);
    navbar.querySelector('.nav-measure')!.setAttribute('aria-pressed', 'true');
    navbar.querySelector('.nav-measure')!.classList.add('on');
  });
  if (editor.active && !cam.mode3d) {
    menu.appendChild(el('div', 'ctx-sep'));
    item('pin', 'Add marker here', () => editor.placeMarkerHere(w));
  }
  app.appendChild(menu);
  const mw = menu.offsetWidth || 200, mh = menu.offsetHeight || 160;
  menu.style.left = `${clamp(sx + r.left, 8, window.innerWidth - mw - 8)}px`;
  menu.style.top = `${clamp(sy + r.top, 60, window.innerHeight - mh - 8)}px`;
  ctxMenu = menu;
  setTimeout(() => {
    const onDoc = (e: PointerEvent) => {
      if (!menu.contains(e.target as Node)) { closeCtxMenu(); document.removeEventListener('pointerdown', onDoc); }
    };
    document.addEventListener('pointerdown', onDoc);
  }, 0);
}

// ---------- input ----------
const gesture: GestureInterceptor = {
  active: () => (editor.active && !cam.mode3d) || measure.enabled,
  down: (sx, sy, e) => editor.active ? editor.down(sx, sy, e) : measure.down(sx, sy, e),
  move: (sx, sy, e) => { if (editor.active) editor.move(sx, sy, e); else measure.move(sx, sy, e); },
  up: (sx, sy, e) => { if (editor.active) editor.up(sx, sy, e); else measure.up(); },
  dbl: (sx, sy) => editor.active ? editor.dbl(sx, sy) : measure.dbl(sx, sy),
  cancel: () => { if (editor.active) editor.cancel(); else measure.cancel(); },
  // Click tools (editor points/corners, ruler points): drag pans, click places.
  wantsTap: () => editor.active ? editor.wantsTap() : measure.enabled,
  tap: (sx, sy, e) => editor.active ? editor.tap(sx, sy, e) : measure.down(sx, sy, e)
};

let lastWheelHint = -Infinity;
const input = new Input(map, cam, {
  click(sx, sy) {
    closeWorldMenu();
    closeEmbedLayers();
    if (editor.active && !cam.mode3d && editor.tool === 'select' && editor.clickSelect(sx, sy)) return;
    const hit = overlay.hitTest(sx, sy, cam);
    // Points anchor on themselves; areas and lines open where they were clicked (a big
    // area's centroid can be far away, even off-screen).
    if (hit) popup.show(hit, hit.type === 'point' ? markerAnchor(hit) : cam.screenToWorld(sx, sy));
    else popup.hide();
  },
  hover(sx, sy) {
    mouse.x = sx; mouse.y = sy; mouse.inside = true;
    hoverDirty = true;
  },
  hoverEnd() {
    mouse.inside = false;
    hoverDirty = true;
  },
  home() {
    const info = worldInfo(world);
    if (info) { stopFollow(false); cam.flyTo(info.spawn[0], info.spawn[2], -1.2); }
  },
  escape() {
    if (ctxMenu) { closeCtxMenu(); return; }
    if (search.open_) { search.close(); return; }
    if (editorUI.modalOpen) { editorUI.closeModal(); return; }
    if (measure.hasPoints) { measure.clear(); return; }
    if (popup.open) popup.hide();
    else if (embedLayersOpen) closeEmbedLayers();
    else if (settingsMenu.open) settingsMenu.close();
    else if (sidebar.openId) sidebar.close();
    closeWorldMenu();
  },
  interact() { closeWorldMenu(); closeEmbedLayers(); closeCtxMenu(); },
  contextMenu(sx, sy) { if (!EMBED) showContextMenu(sx, sy); },
  wheelBlocked() {
    const now = performance.now();
    if (now - lastWheelHint > 3000) {
      lastWheelHint = now;
      toast('Hold Ctrl + scroll to zoom', 'info');
    }
  }
});
input.wheelMode = WHEEL_MODE;
input.setGesture(gesture);
// Dev-server only (stripped from production builds): lets tests read camera/editor state.
if (import.meta.env.DEV) (window as unknown as { vm: unknown }).vm = { cam, editor, measure, particles, overlay, popup };

navbar.querySelector('.nav-search')!.addEventListener('click', () => search.open());
navbar.querySelector('.nav-measure')!.addEventListener('click', () => {
  if (editor.active) { toast('Leave the editor to use the ruler', 'info'); return; }
  const on = measure.toggle();
  const btn = navbar.querySelector('.nav-measure')!;
  btn.setAttribute('aria-pressed', String(on));
  btn.classList.toggle('on', on);
  if (on) toast('Click points to measure · double-click to close an area · Esc clears', 'ruler');
});
navbar.querySelector('.nav-copy')!.addEventListener('click', () => void copyLink());
zoombar.querySelector('.zoom-in')!.addEventListener('click', () => cam.zoomBy(0.6));
zoombar.querySelector('.zoom-out')!.addEventListener('click', () => cam.zoomBy(-0.6));
zoombar.querySelector('.zoom-home')!.addEventListener('click', () => {
  const info = worldInfo(world);
  if (info) { stopFollow(false); cam.flyTo(info.spawn[0], info.spawn[2], -1.2); }
});

// ---------- resize ----------
function doResize(): void {
  const r = map.getBoundingClientRect();
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  cam.resize(r.width, r.height);
  renderer.resize(r.width, r.height, dpr);
  overlay.resize(r.width, r.height, dpr);
  particles.resize(r.width, r.height, dpr);
  widgetHost.resize(r.width, r.height);
  overlayDirty = true;
}
new ResizeObserver(doResize).observe(map);
doResize();

// ---------- HUD ----------
const hudCoords = hud.querySelector('.hud-coords') as HTMLButtonElement;
const hudCx = hud.querySelector('.cx') as HTMLElement;
const hudCz = hud.querySelector('.cz') as HTMLElement;
hudCoords.addEventListener('click', () => {
  void copyText(`${Math.round(cam.cx)}, ${Math.round(cam.cz)}`, 'Coordinates copied');
});
const hudZoom = hud.querySelector('.hud-zoom') as HTMLElement;
const hudConvert = hud.querySelector('.hud-convert') as HTMLElement;
const scaleLine = hud.querySelector('.scalebar-line') as HTMLElement;
const scaleText = hud.querySelector('.scalebar-text') as HTMLElement;
let lastHud = 0;

function updateHud(now: number): void {
  if (now - lastHud < 90) return;
  lastHud = now;
  const p = mouse.inside ? cam.screenToWorld(mouse.x, mouse.y) : { x: cam.cx, z: cam.cz };
  hudCx.textContent = formatInt(p.x);
  hudCz.textContent = formatInt(p.z);
  hudZoom.textContent = `×${cam.scale >= 1 ? cam.scale.toFixed(2) : cam.scale.toFixed(3)}`;
  const target = 110 / cam.scale;
  const pow = Math.pow(10, Math.floor(Math.log10(target)));
  let nice = pow;
  for (const m of [1, 2, 5, 10]) { if (pow * m <= target) nice = pow * m; }
  scaleLine.style.width = `${Math.max(12, nice * cam.scale)}px`;
  scaleText.textContent = `${formatInt(nice)} blocks`;
  const dim = worldInfo(world)?.dimension;
  if (dim === 'minecraft:the_nether') {
    hudConvert.hidden = false;
    hudConvert.textContent = `Overworld ×8 · ${formatInt(p.x * 8)}, ${formatInt(p.z * 8)}`;
  } else if (dim === 'minecraft:overworld') {
    hudConvert.hidden = false;
    hudConvert.textContent = `Nether ÷8 · ${formatInt(p.x / 8)}, ${formatInt(p.z / 8)}`;
  } else {
    hudConvert.hidden = true;
  }
}

// ---------- main loop ----------
let raf = 0;
let last = performance.now();
let playersMoved = false;

function frame(now: number): void {
  raf = requestAnimationFrame(frame);
  const dt = Math.min(0.05, (now - last) / 1000);
  last = now;
  cam.update(dt);
  const camDirty = cam.consumeDirty();
  terrain.frame();
  if (pulse.active) overlayDirty = true;
  // Terrain arriving under static markers/labels needs an overlay repaint too.
  if (now - heights.lastChange < 400) overlayDirty = true;

  if (wasFollowing && !cam.follow) stopFollow(true);

  let overlayDrew = false;
  if (camDirty || overlayDirty || playersMoved || hoverDirty) {
    if (hoverDirty) {
      hoverDirty = false;
      const hit = mouse.inside ? overlay.hitTest(mouse.x, mouse.y, cam) : null;
      const id = hit?.id ?? null;
      if (id !== hoverId) {
        hoverId = id;
        overlay.hoverId = id;
        map.classList.toggle('pointing', !!id);
      }
      if (hit?.tooltip && !editor.active) {
        const r = map.getBoundingClientRect();
        tooltip.show(hit.tooltip, mouse.x + r.left, mouse.y + r.top);
      } else tooltip.hide();
    }
    overlay.draw(cam);
    overlayDirty = false;
    overlayDrew = true;
  }
  particles.frame(dt, cam);
  playerMarkers.frame(dt, cam, overlay, overlayDrew);
  playersMoved = playerMarkers.moved;

  if (camDirty || renderer.pending > 0 || now - renderer.lastChange < 700) {
    renderer.render(cam, now);
  }
  widgetHost.frame(cam, world, now);
  popup.frame(cam);
  if (!EMBED) {
    minimap.frame();
    updateHud(now);
  } else if (embedCompassNeedle && cam.mode3d) {
    const t = `rotate(${(-cam.yaw * 180 / Math.PI).toFixed(1)} 20 20)`;
    if (t !== lastEmbedNeedle) {
      lastEmbedNeedle = t;
      embedCompassNeedle.setAttribute('transform', t);
    }
  }
  updateDebug(now);
  if (camDirty || wasFollowing) writeHash();
}

document.addEventListener('visibilitychange', () => {
  if (document.hidden) {
    cancelAnimationFrame(raf);
  } else {
    last = performance.now();
    raf = requestAnimationFrame(frame);
  }
});

// ---------- splash ----------
const splashStart = performance.now();
let splashDone = false;
function finishSplash(): void {
  if (splashDone) return;
  splashDone = true;
  const wait = Math.max(0, 550 - (performance.now() - splashStart));
  setTimeout(() => {
    splash.classList.add('done');
    setTimeout(() => splash.remove(), 600);
  }, wait);
}
if (EMBED) {
  splashDone = true;
  splash.remove();
} else {
  renderer.onFirstTile = finishSplash;
  setTimeout(finishSplash, 5000);
}

// ---------- boot ----------
async function init(): Promise<void> {
  backend = await createBackend();
  settings = backend.settings;
  renderer.maxLod = settings.max_lod;
  renderer.tileSize = settings.tile_size;
  heights.maxLod = settings.max_lod;
  heights.tileSize = settings.tile_size;
  for (const w of settings.worlds) heights.setMinY(w.name, w.min_y ?? -64);
  terrain.setHeightsAvailable(settings.heights === true);
  applyBranding(readBranding(settings.ui as Record<string, unknown> | undefined));

  const hash = parseHash();
  const names = settings.worlds.map(w => w.name);
  const defaultWorld = (settings.ui?.default_world as string) || names[0] || 'world';
  world = hash.world && names.includes(hash.world) ? hash.world : defaultWorld;

  applyBounds();
  const info = worldInfo(world);
  const spawn: Pos = info ? { x: info.spawn[0], z: info.spawn[2] } : { x: 0, z: 0 };
  overlay.spawn = spawn;
  if (hash.pin) {
    activePin = hash.pin;
    waypoints.setHashPin(hash.pin);
    cam.snapTo(hash.pin.x, hash.pin.z, hash.zoom ?? 0.5);
  } else if (hash.x !== undefined && hash.z !== undefined && hash.zoom !== undefined) {
    cam.snapTo(hash.x, hash.z, hash.zoom);
  } else {
    cam.snapTo(spawn.x, spawn.z, -1.35);
    cam.zoom = -3.3;
  }
  if (hash.td && renderer.canTerrain && settings.heights === true) {
    cam.restore3D(hash.td.pitch, hash.td.yaw);
    if (urlQuery.get('orbit') === '1' || urlQuery.get('orbit') === 'true') cam.startOrbit();
    terrain.sync();
  }

  setConn(backend.kind);
  if (!EMBED) sidebar.restore();
  backend.subscribe({
    players(ps) {
      lastPlayers = ps;
      playerMarkers.update(ps);
      playerPanel.setPlayers(ps);
      sidebar.setBadge('players', ps.length);
      if (wasFollowing && !ps.some(p => p.uuid === wasFollowing)) stopFollow(true);
    },
    tiles(ev) {
      renderer.invalidate(ev.world, ev.tiles, ev.version);
    },
    markers(delta: Delta) {
      if (delta.world && delta.world !== world) return;
      applyMarkerOps(delta.ops);
    },
    widgets(delta: Delta) {
      widgetHost.applyOps(delta.ops);
    },
    resync() { void resync(); },
    status(s) { setConn(s); }
  });

  const [, ws] = await Promise.all([setWorld(world, true), backend.widgets()]);
  widgetHost.setWidgets(ws);
  syncWaypointBadge();

  // Editor: only on the editor page (the demo keeps it on the map so visitors can try it). A
  // login code from /vibemap editor arrives in the hash; otherwise restore a session or ask.
  const demo = backend.kind === 'mock';
  const editorHere = !EMBED && !!backend.editor && (EDITOR_PAGE || demo);
  if (editorHere) {
    /** Logs in with a `#login=` code in the URL; false if there is none. */
    const loginFromHash = (): boolean => {
      const code = location.hash.match(/(?:^#|;)login=([^;&]+)/);
      if (!code) return false;
      history.replaceState(null, '', location.pathname + location.search);
      void editor.login(decodeURIComponent(code[1]), true).then(ok => {
        writeHash();
        if (!ok) editorUI.openLogin(demo);
      });
      return true;
    };
    // A login link pasted into an open editor tab only changes the hash.
    window.addEventListener('hashchange', () => { loginFromHash(); });
    if (!loginFromHash()) {
      void editor.restore().then(() => {
        if (EDITOR_PAGE && !editor.active) editorUI.openLogin(demo);
      });
    }
  } else if (EDITOR_PAGE) {
    toast('The editor is not enabled on this server', 'x');
  }
  if (demo) {
    const enterSpan = document.querySelector('.editor-enter span');
    if (enterSpan) enterSpan.textContent = 'Enter editor (demo)';
    if (!EMBED) setTimeout(() => toast('Demo mode — procedural terrain, simulated players', 'info'), 900);
  }
  if (!editorHere) {
    const enter = document.querySelector('.editor-enter') as HTMLElement | null;
    if (enter) enter.hidden = true;
  }
  raf = requestAnimationFrame(frame);
}

init().catch(err => {
  console.error('[vibemap] boot failed', err);
  finishSplash();
  toast('Could not load map data', 'x');
});