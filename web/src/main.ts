import './style.css';
import type { Backend } from './api';
import { createBackend } from './api';
import type { Settings, WorldInfo, Marker, Layer, Player, Delta, MarkerOp, Pos, ConnectionStatus } from './types';
import { Camera } from './camera';
import { TileRenderer } from './renderer';
import { MarkerOverlay, type OverlayPalette } from './overlay';
import { Input } from './input';
import { LayerPanel, PlayerPanel } from './panels';
import { WidgetHost } from './widgets';
import { PlayerMarkers } from './players';
import { Popup, Tooltip } from './popup';
import { Theme, toast, initToasts } from './ui';
import { el, clamp, cssVar, formatInt } from './util';
import { iconSvg } from './icons';

const app = document.getElementById('app')!;

// ---------- DOM skeleton ----------
const map = el('div', 'map');
map.setAttribute('role', 'application');
map.setAttribute('aria-label', 'Minecraft world map. Drag to pan, scroll to zoom, arrow keys to move.');
map.tabIndex = 0;
const tilesCanvas = el('canvas');
tilesCanvas.id = 'tiles';
const overlayCanvas = el('canvas');
overlayCanvas.id = 'overlay';
const playerLayer = el('div', 'player-layer');
const worldWidgets = el('div', 'world-widgets');
const vignette = el('div', 'vignette');
map.append(tilesCanvas, overlayCanvas, playerLayer, worldWidgets, vignette);
app.appendChild(map);

const navbar = el('header', 'navbar glass');
navbar.innerHTML = `
  <div class="brand">
    <div class="brand-mark">${iconSvg('mountain', 18)}</div>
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
  <div class="nav-spacer"></div>
  <div class="conn" title="Connection status"><span class="conn-dot"></span><span class="conn-text">…</span></div>
  <div class="nav-sep"></div>
  <button class="btn nav-players" aria-pressed="false" aria-label="Toggle player list">
    ${iconSvg('users', 17)}<span class="nav-label">Players</span><span class="badge" hidden>0</span>
  </button>
  <button class="btn nav-layers" aria-pressed="false" aria-label="Toggle layers panel">
    ${iconSvg('layers', 17)}<span class="nav-label">Layers</span>
  </button>
  <button class="btn nav-theme" aria-label="Cycle colour theme">${iconSvg('monitor', 17)}</button>
  <button class="btn nav-copy" aria-label="Copy link to this view">${iconSvg('link', 17)}</button>
`;
app.appendChild(navbar);

const hud = el('div', 'hud glass');
hud.innerHTML = `
  <div class="hud-coords"><span><span class="ax">X</span> <b class="cx">0</b></span><span><span class="ax">Z</span> <b class="cz">0</b></span></div>
  <span class="hud-zoom">×1.00</span>
  <div class="scalebar"><div class="scalebar-line" style="width:80px"></div><span class="scalebar-text">80 blocks</span></div>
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

const toastRoot = el('div', 'toast-root');
app.appendChild(toastRoot);
initToasts(toastRoot);

const splash = el('div', 'splash');
splash.innerHTML = `
  <div class="splash-card">
    <div class="splash-mark">${iconSvg('mountain', 36)}</div>
    <div class="splash-name">Vibe<em>MAP</em></div>
    <div class="splash-bar"><i></i></div>
    <div class="splash-hint">SUMMONING TERRAIN…</div>
  </div>
`;
app.appendChild(splash);

// ---------- state ----------
const cam = new Camera();
const theme = new Theme();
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
const widgetHost = new WidgetHost(map, worldWidgets);
const popup = new Popup(map);
const tooltip = new Tooltip();
const layerPanel = new LayerPanel();
const playerPanel = new PlayerPanel();
layerPanel.onChange = () => { refreshVisible(); };
theme.onChange = () => {
  overlay.palette = paletteFromTheme();
  overlayDirty = true;
  const btn = navbar.querySelector('.nav-theme') as HTMLElement;
  btn.innerHTML = iconSvg(theme.icon(), 17);
  btn.setAttribute('aria-label', `Theme: ${theme.mode}. Click to change.`);
};
theme.onChange();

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
  overlay.items = markers.filter(m => layerPanel.isVisible(m));
  overlayDirty = true;
}

function markerAnchor(m: Marker): Pos {
  if (m.type === 'point' && m.pos) return m.pos;
  if (m.type === 'circle' && m.center) return m.center;
  if (m.type === 'rect' && m.min && m.max) return { x: (m.min.x + m.max.x) / 2, z: (m.min.z + m.max.z) / 2 };
  if (m.points && m.points.length) {
    let x = 0, z = 0;
    for (const p of m.points) { x += p.x; z += p.z; }
    return { x: x / m.points.length, z: z / m.points.length };
  }
  return { x: cam.cx, z: cam.cz };
}

// ---------- hash ----------
function parseHash(): { world?: string; x?: number; z?: number; zoom?: number } {
  const h = location.hash.replace(/^#/, '');
  if (!h) return {};
  const parts = h.split(';');
  if (parts.length < 4) return {};
  const x = parseFloat(parts[1]), z = parseFloat(parts[2]), zoom = parseFloat(parts[3]);
  if (!Number.isFinite(x) || !Number.isFinite(z) || !Number.isFinite(zoom)) return {};
  return { world: decodeURIComponent(parts[0]), x, z, zoom };
}

const writeHash = (() => {
  let lastWrite = 0;
  return () => {
    if (!world) return;
    const now = performance.now();
    if (now - lastWrite < 800) return;
    lastWrite = now;
    const h = `#${encodeURIComponent(world)};${cam.cx.toFixed(1)};${cam.cz.toFixed(1)};${cam.zoom.toFixed(2)}`;
    if (location.hash !== h) history.replaceState(null, '', h);
  };
})();

function viewUrl(): string {
  return `${location.origin}${location.pathname}#${encodeURIComponent(world)};${cam.cx.toFixed(1)};${cam.cz.toFixed(1)};${cam.zoom.toFixed(2)}`;
}

async function copyLink(): Promise<void> {
  const url = viewUrl();
  try {
    await navigator.clipboard.writeText(url);
    toast('Link to this view copied', 'link');
  } catch {
    const ta = el('textarea');
    ta.value = url;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    try { document.execCommand('copy'); toast('Link to this view copied', 'link'); }
    catch { toast('Could not copy — URL is in the address bar', 'info'); }
    ta.remove();
  }
  writeHash();
}

// ---------- panels ----------
let openPanel: 'layers' | 'players' | null = null;
function togglePanel(which: 'layers' | 'players'): void {
  const btn = navbar.querySelector(which === 'layers' ? '.nav-layers' : '.nav-players') as HTMLElement;
  if (openPanel === which) {
    (which === 'layers' ? layerPanel : playerPanel).close();
    openPanel = null;
    btn.setAttribute('aria-pressed', 'false');
    return;
  }
  if (openPanel) {
    (openPanel === 'layers' ? layerPanel : playerPanel).close();
    (navbar.querySelector(openPanel === 'layers' ? '.nav-layers' : '.nav-players') as HTMLElement)
      .setAttribute('aria-pressed', 'false');
  }
  openPanel = which;
  btn.setAttribute('aria-pressed', 'true');
  const node = which === 'layers' ? layerPanel.root : playerPanel.root;
  node.classList.remove('closing');
  app.appendChild(node);
}
layerPanel.onClose = () => { if (openPanel === 'layers') togglePanel('layers'); };
playerPanel.onClose = () => { if (openPanel === 'players') togglePanel('players'); };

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
  worldMenu.textContent = '';
  for (const w of settings?.worlds ?? []) {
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
  worldMenu.hidden = false;
  worldSelect.classList.add('open');
  worldBtn.setAttribute('aria-expanded', 'true');
}
function closeWorldMenu(): void {
  worldMenu.hidden = true;
  worldSelect.classList.remove('open');
  worldBtn.setAttribute('aria-expanded', 'false');
}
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
  if (world !== name) return; // switched again while loading
  layers = wm.layers;
  markers = wm.markers;
  layerPanel.setData(layers, markers);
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
playerPanel.onFollow = uuid => startFollow(uuid);

// ---------- live data ----------
let lastPlayers: Player[] = [];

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
  refreshVisible();
}

async function resync(): Promise<void> {
  if (!backend) return;
  const [wm, ws] = await Promise.all([backend.markers(world), backend.widgets()]);
  layers = wm.layers;
  markers = wm.markers;
  layerPanel.setData(layers, markers);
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
  conn.title = status === 'mock'
    ? 'Demo mode: procedural terrain and simulated players'
    : status === 'live' ? 'Connected to the live SSE feed'
    : status === 'static' ? 'Static hosting: polling players.json'
    : 'Connecting…';
}

// ---------- input ----------
const input = new Input(map, cam, {
  click(sx, sy) {
    closeWorldMenu();
    const hit = overlay.hitTest(sx, sy, cam);
    if (hit) {
      popup.show(hit, markerAnchor(hit));
    } else {
      popup.hide();
    }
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
    if (popup.open) popup.hide();
    else if (openPanel) togglePanel(openPanel);
    closeWorldMenu();
  },
  interact() { closeWorldMenu(); }
});
void input;

navbar.querySelector('.nav-layers')!.addEventListener('click', () => togglePanel('layers'));
navbar.querySelector('.nav-players')!.addEventListener('click', () => togglePanel('players'));
navbar.querySelector('.nav-theme')!.addEventListener('click', () => {
  const mode = theme.cycle();
  toast(`Theme: ${mode}`, theme.icon());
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
  widgetHost.resize(r.width, r.height);
  overlayDirty = true;
}
new ResizeObserver(doResize).observe(map);
doResize();

// ---------- HUD ----------
const hudCx = hud.querySelector('.cx') as HTMLElement;
const hudCz = hud.querySelector('.cz') as HTMLElement;
const hudZoom = hud.querySelector('.hud-zoom') as HTMLElement;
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
      if (hit?.tooltip) {
        const r = map.getBoundingClientRect();
        tooltip.show(hit.tooltip, mouse.x + r.left, mouse.y + r.top);
      } else tooltip.hide();
    }
    overlay.draw(cam);
    overlayDirty = false;
    overlayDrew = true;
  }
  playerMarkers.frame(dt, cam, overlay, overlayDrew);
  playersMoved = playerMarkers.moved;

  if (camDirty || renderer.pending > 0 || now - renderer.lastChange < 700) {
    renderer.render(cam, now);
  }
  widgetHost.frame(cam, world, now);
  popup.frame(cam);
  updateHud(now);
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
renderer.onFirstTile = finishSplash;
setTimeout(finishSplash, 5000);

// ---------- boot ----------
async function init(): Promise<void> {
  backend = await createBackend();
  settings = backend.settings;
  renderer.maxLod = settings.max_lod;
  renderer.tileSize = settings.tile_size;
  const title = (settings.ui?.title as string) || 'VibeMAP';
  document.title = `${title} — live world map`;

  const hash = parseHash();
  const names = settings.worlds.map(w => w.name);
  const defaultWorld = (settings.ui?.default_world as string) || names[0] || 'world';
  world = hash.world && names.includes(hash.world) ? hash.world : defaultWorld;

  applyBounds();
  const info = worldInfo(world);
  const spawn: Pos = info ? { x: info.spawn[0], z: info.spawn[2] } : { x: 0, z: 0 };
  overlay.spawn = spawn;
  if (hash.x !== undefined && hash.z !== undefined && hash.zoom !== undefined) {
    cam.snapTo(hash.x, hash.z, hash.zoom);
  } else {
    cam.snapTo(spawn.x, spawn.z, -1.35);
    cam.zoom = -3.3; // entrance: spring zoom-in around spawn
  }

  setConn(backend.kind);
  backend.subscribe({
    players(ps) {
      lastPlayers = ps;
      playerMarkers.update(ps);
      playerPanel.setPlayers(ps);
      const badge = navbar.querySelector('.nav-players .badge') as HTMLElement;
      badge.hidden = ps.length === 0;
      badge.textContent = String(ps.length);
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
  if (backend.kind === 'mock') {
    setTimeout(() => toast('Demo mode — procedural terrain, simulated players', 'info'), 900);
  }
  raf = requestAnimationFrame(frame);
}

init().catch(err => {
  console.error('[vibemap] boot failed', err);
  finishSplash();
  toast('Could not load map data', 'x');
});