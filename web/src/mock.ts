// Dev-only mock backend: procedural worlds, wandering players, marker layers,
// showcase widgets and simulated SSE traffic. Loaded when ?mock is set or the
// real API is unreachable.
import type { Backend, EditorApi } from './api';
import type { TileImage } from './renderer';
import type {
  Settings, WorldMarkers, Widget, LiveHandlers, Marker, Layer, Player, Pos, RichText, WeatherState, MarkerOp,
  EditorLogin, EditorMe, EditorOpsResult, EditorOpError, EditorWidget, Effect, FieldEffect
} from './types';
import { mulberry32, hashString } from './util';
import { isLand, worldSeed, heightAt, moistureAt } from './noise';

const TILE = 512;
const MAX_LOD = 6;
const BOUNDS: [number, number, number, number] = [-16, -16, 15, 15];

const SETTINGS: Settings = {
  version: '0.1.0-mock',
  tile_size: TILE,
  max_lod: MAX_LOD,
  format: 'webp',
  worlds: [
    { name: 'world', dimension: 'minecraft:overworld', spawn: [0, 64, 0], tile_bounds: BOUNDS, min_y: -64 },
    { name: 'world_nether', dimension: 'minecraft:the_nether', spawn: [120, 40, -80], tile_bounds: BOUNDS, min_y: -64 },
    { name: 'world_the_end', dimension: 'minecraft:the_end', spawn: [0, 60, 0], tile_bounds: BOUNDS, min_y: -64 }
  ],
  ui: { title: 'VibeMAP', default_world: 'world' },
  editor: true,
  heights: true
};

function findLand(rng: () => number, tx: number, tz: number, world: string): Pos {
  const w = worldSeed(world);
  if (isLand(tx, tz, w)) return { x: tx, z: tz };
  for (let r = 40; r < 4000; r += 40) {
    for (let a = 0; a < 10; a++) {
      const ang = rng() * Math.PI * 2;
      const x = tx + Math.cos(ang) * r, z = tz + Math.sin(ang) * r;
      if (isLand(x, z, w)) return { x: Math.round(x), z: Math.round(z) };
    }
  }
  return { x: tx, z: tz };
}

const rt = (text: string, extra?: Partial<RichText[number]>): RichText[number] => ({ text, ...extra });

interface Town { name: string; pos: Pos; capital?: boolean; color: string }

function buildOverworld(): WorldMarkers {
  const rng = mulberry32(20261130);
  const w = worldSeed('world');
  const townDefs: [string, number, number, string, boolean?][] = [
    ['Spawnhold', 0, 0, '#ffb224', true],
    ['Oakhurst', 640, -480, '#6fd44f'],
    ['Riverbend', -920, 340, '#4aa8ff'],
    ['Sandstone', 1450, 950, '#e8b04a'],
    ['Windhelm', -1650, -1150, '#3ee6d8'],
    ['Frostmere', 320, 1580, '#9db8ff'],
    ['Deepdelve', -540, -1950, '#e879f9'],
    ['Port Azure', 2150, -350, '#5aa2ff']
  ];
  const towns: Town[] = townDefs.map(([name, x, z, color, capital]) => ({
    name, pos: findLand(rng, x, z, 'world'), color, capital
  }));

  const layers: Layer[] = [
    {
      id: 'places', label: 'Places', world: 'world', priority: 30, default_visible: true,
      categories: [
        {
          id: 'settlements', label: 'Settlements', icon: 'home', children: [
            { id: 'capitals', label: 'Capitals', icon: 'star' },
            { id: 'towns', label: 'Towns', icon: 'pin' },
            { id: 'villages', label: 'Villages', icon: 'home' }
          ]
        },
        {
          id: 'landmarks', label: 'Landmarks', icon: 'mountain', children: [
            { id: 'peaks', label: 'Peaks', icon: 'mountain' },
            { id: 'waters', label: 'Waters', icon: 'drop' },
            { id: 'forests', label: 'Forests', icon: 'tree' }
          ]
        }
      ]
    },
    {
      id: 'claims', label: 'Claims', world: 'world', priority: 20, default_visible: true,
      categories: [
        {
          id: 'factions', label: 'Factions', icon: 'shield', children: [
            { id: 'spawn_guard', label: 'Spawn Guard', icon: 'shield' },
            { id: 'alliances', label: 'Alliances', icon: 'flag' }
          ]
        }
      ]
    },
    {
      id: 'roads', label: 'Roads', world: 'world', priority: 10, default_visible: true,
      categories: [
        { id: 'highways', label: 'Highways', icon: 'road' },
        { id: 'trails', label: 'Trails', icon: 'road' }
      ]
    },
    {
      id: 'survey', label: 'Survey Grid', world: 'world', priority: 5, default_visible: true,
      categories: [{ id: 'stakes', label: 'Stakes (1,200)', icon: 'target' }]
    }
  ];

  const markers: Marker[] = [];
  const townPopup = (t: Town): RichText => [
    rt(t.name, { bold: true, color: t.color }),
    rt(t.capital ? ' — capital of the realm' : ' — a thriving town', { italic: true }),
    rt('', { newline: true }),
    rt(`Population ${Math.floor(rng() * 40 + 8)} · Founded day ${Math.floor(rng() * 400 + 40)}`),
    rt('', { newline: true }),
    rt('Visit the wiki', { link: 'https://minecraft.net', color: '#4aa8ff' })
  ];

  for (const t of towns) {
    markers.push({
      id: `town-${t.name}`, layer: 'places',
      category: t.capital ? 'settlements/capitals' : 'settlements/towns',
      type: 'point', pos: t.pos, icon: t.capital ? 'star' : 'pin',
      label: t.name, tooltip: `${t.name} — click for details`, popup: townPopup(t),
      style: { fill: t.color, stroke: '#0c1210', stroke_width: 2, z_index: t.capital ? 50 : 40 }
    });
  }
  // Villages scattered on land.
  for (let i = 0; i < 9; i++) {
    const p = findLand(rng, (rng() - 0.5) * 6000, (rng() - 0.5) * 6000, 'world');
    const name = ['Willow Creek', 'Birch Hollow', 'Stonebrook', 'Moss Landing', 'Fernstead', 'Amber Fields', 'Cedar Rest', 'Lily Pond', 'Brackenford'][i];
    markers.push({
      id: `village-${i}`, layer: 'places', category: 'settlements/villages',
      type: 'point', pos: p, icon: 'home', label: name, tooltip: `${name} (village)`,
      popup: [rt(name, { bold: true, color: '#9db4a4' }), rt('', { newline: true }), rt('A quiet village. Trade hours: dawn till dusk.')],
      style: { fill: '#9db4a4', stroke: '#0c1210', stroke_width: 1.5, z_index: 30 }
    });
  }
  // Landmarks chosen from the terrain field.
  for (let i = 0; i < 14; i++) {
    const x = (rng() - 0.5) * 7000, z = (rng() - 0.5) * 7000;
    const h = heightAt(x, z, w), m = moistureAt(x, z, w);
    if (h > 96) {
      markers.push({
        id: `peak-${i}`, layer: 'places', category: 'landmarks/peaks', type: 'point',
        pos: { x: Math.round(x), z: Math.round(z) }, icon: 'mountain',
        label: `Peak ${Math.round(h)}m`, tooltip: `Elevation ${Math.round(h)}`,
        style: { fill: '#cfd8dc', stroke: '#0c1210', stroke_width: 1.5, z_index: 20 }
      });
    } else if (m > 0.62 && h > 64) {
      markers.push({
        id: `forest-${i}`, layer: 'places', category: 'landmarks/forests', type: 'point',
        pos: { x: Math.round(x), z: Math.round(z) }, icon: 'tree',
        label: ['Elderwood', 'Whispering Grove', 'Mossdeep', 'Thornwood'][i % 4],
        style: { fill: '#4f9e3f', stroke: '#0c1210', stroke_width: 1.5, z_index: 18 }
      });
    }
  }
  const lake = findLand(rng, -1200, 1200, 'world');
  markers.push({
    id: 'lake-mirror', layer: 'places', category: 'landmarks/waters', type: 'circle',
    center: lake, radius: 160, label: 'Mirror Lake', tooltip: 'Mirror Lake',
    popup: [rt('Mirror Lake', { bold: true, color: '#4aa8ff' }), rt('', { newline: true }), rt('Still water, perfect for a fishing hut.')],
    style: { fill: '#4aa8ff', fill_opacity: 0.3, stroke: '#7cc4ff', stroke_width: 2, z_index: 15 }
  });

  // Claims: noisy polygons around towns; Spawnhold has an excluded inner zone.
  towns.forEach((t, i) => {
    const n = 9, radius = t.capital ? 380 : 220 + rng() * 120;
    const pts: Pos[] = [];
    for (let k = 0; k < n; k++) {
      const ang = (k / n) * Math.PI * 2;
      const r = radius * (0.8 + rng() * 0.4);
      pts.push({ x: t.pos.x + Math.cos(ang) * r, z: t.pos.z + Math.sin(ang) * r });
    }
    const holes: Pos[][] = [];
    if (t.capital) {
      const hole: Pos[] = [];
      for (let k = 0; k < 6; k++) {
        const ang = (k / 6) * Math.PI * 2;
        hole.push({ x: t.pos.x + Math.cos(ang) * 90, z: t.pos.z + Math.sin(ang) * 90 });
      }
      holes.push(hole);
    }
    markers.push({
      id: `claim-${i}`, layer: 'claims',
      category: t.capital ? 'factions/spawn_guard' : 'factions/alliances',
      type: 'polygon', points: pts, holes,
      label: `${t.name} claim`, tooltip: `${t.name} — protected claim`,
      popup: [rt(`${t.name} claim`, { bold: true, color: t.color }), rt('', { newline: true }),
        rt(t.capital ? 'Spawn Guard territory. PvP disabled inside the ring.' : 'Allied territory. Griefing is rolled back hourly.')],
      style: { fill: t.color, fill_opacity: 0.14, stroke: t.color, stroke_width: 2, stroke_opacity: 0.85, z_index: 8 }
    });
  });

  // Roads from the capital to every town.
  towns.slice(1).forEach((t, i) => {
    const a = towns[0].pos;
    const pts: Pos[] = [];
    const segs = 26;
    const nx = -(t.pos.z - a.z), nz = t.pos.x - a.x;
    const nl = Math.hypot(nx, nz) || 1;
    for (let k = 0; k <= segs; k++) {
      const u = k / segs;
      const wob = Math.sin(u * 9 + i) * 60 * Math.sin(u * Math.PI);
      pts.push({
        x: a.x + (t.pos.x - a.x) * u + (nx / nl) * wob,
        z: a.z + (t.pos.z - a.z) * u + (nz / nl) * wob
      });
    }
    const highway = i < 3;
    markers.push({
      id: `road-${i}`, layer: 'roads', category: highway ? 'highways' : 'trails',
      type: 'polyline', points: pts,
      label: highway ? `King's Road ${i + 1}` : undefined,
      tooltip: highway ? `King's Road to ${t.name}` : `Trail to ${t.name}`,
      style: highway
        ? { stroke: '#e8b04a', stroke_width: 3, stroke_opacity: 0.9, z_index: 12 }
        : { stroke: '#b0a58c', stroke_width: 1.5, stroke_opacity: 0.7, z_index: 11 }
    });
  });

  // 1,200 survey stakes: the marker stress test.
  const surveyRng = mulberry32(777);
  for (let i = 0; i < 1200; i++) {
    const x = (surveyRng() - 0.5) * 7600, z = (surveyRng() - 0.5) * 7600;
    if (!isLand(x, z, w)) continue;
    markers.push({
      id: `stake-${i}`, layer: 'survey', category: 'stakes', type: 'point',
      pos: { x: Math.round(x), z: Math.round(z) }, icon: 'target',
      tooltip: `Survey stake #${i}`,
      style: { fill: '#3ee6d8', stroke: '#0c1210', stroke_width: 1, z_index: 2, min_zoom: -2.5 }
    });
  }

  // Editor-owned nested layers (demo): a country and a county sharing a border,
  // so the editor's vertex/edge snapping has something real to bite onto.
  layers.push(
    {
      id: 'regions', label: 'Regions', world: 'world', priority: 26, default_visible: true,
      owner: 'editor', editable: true, parent: null,
      categories: [{ id: 'countries', label: 'Countries', icon: 'flag' }]
    },
    {
      id: 'regions-counties', label: 'Counties', world: 'world', priority: 25, default_visible: true,
      owner: 'editor', editable: true, parent: 'regions',
      categories: [{ id: 'counties', label: 'Counties', icon: 'shield' }]
    }
  );
  const avalon: Pos[] = [
    { x: -500, z: -400 }, { x: 300, z: -500 }, { x: 600, z: -100 },
    { x: 450, z: 400 }, { x: -100, z: 550 }, { x: -550, z: 250 }
  ];
  markers.push({
    id: 'region-avalon', layer: 'regions', category: 'countries', type: 'polygon', points: avalon,
    label: 'Avalon', tooltip: 'Kingdom of Avalon — edit me',
    popup: [rt('Avalon', { bold: true, color: '#6fd44f' }), rt('', { newline: true }), rt('A realm drawn in the editor. Drag its vertices, or snap a county to its border.')],
    style: { fill: '#6fd44f', fill_opacity: 0.1, stroke: '#6fd44f', stroke_width: 2.5, stroke_opacity: 0.9, z_index: 9 }
  });
  markers.push({
    id: 'county-westmarch', layer: 'regions-counties', category: 'counties', type: 'polygon',
    points: [{ x: -500, z: -400 }, { x: -100, z: -200 }, { x: -50, z: 200 }, { x: -100, z: 550 }, { x: -550, z: 250 }],
    label: 'Westmarch', tooltip: 'County of Westmarch — shares Avalon’s border',
    style: { fill: '#3ee6d8', fill_opacity: 0.12, stroke: '#3ee6d8', stroke_width: 2, stroke_opacity: 0.9, z_index: 10 }
  });
  markers.push({
    id: 'note-trailhead', layer: 'regions', type: 'point', pos: { x: 120, z: -160 }, icon: 'tent',
    label: 'Trailhead', tooltip: 'Editor point marker — change my icon',
    style: { fill: '#ffb224', stroke: '#0c1210', stroke_width: 2, z_index: 40 }
  });
  return { layers, markers, effects: demoEffects(towns, markers) };
}

/** Demo wind: a prevailing westerly with slow swirls; `phase` drifts the pattern over time. */
export function demoWind(phase: number): FieldEffect {
  const cols = 40, rows = 40, half = 4000;
  const u: number[] = [], v: number[] = [];
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < cols; c++) {
      const x = -half + (c + 0.5) * (2 * half / cols), z = -half + (r + 0.5) * (2 * half / rows);
      const a = x / 900 + phase, b = z / 760 - phase * 0.7;
      u.push(+(3.2 + 2.6 * Math.sin(b) * Math.cos(a * 0.8) + 1.2 * Math.sin((x + z) / 1300)).toFixed(3));
      v.push(+(1.9 * Math.sin(a * 1.1 + b * 0.4) - 0.8 * Math.cos(z / 1500)).toFixed(3));
    }
  }
  return {
    id: 'demo-wind', world: 'world', label: 'Wind', type: 'field',
    min: { x: -half, z: -half }, max: { x: half, z: half }, cols, rows, u, v,
    look: {
      ramp: [
        { at: 0, color: '#ffffff60' }, { at: 2.5, color: '#f2fff5d0' },
        { at: 5, color: '#a6f5c0' }, { at: 7.5, color: '#4ee27a' }, { at: 10, color: '#ffc24a' }
      ],
      size: 1.6, trail: 16, speed_scale: 4
    }
  };
}

function demoEffects(towns: Town[], markers: Marker[]): Effect[] {
  const out: Effect[] = [demoWind(0)];
  // Chimney smoke over every town, bent east by the wind.
  towns.forEach((t, i) => out.push({
    id: `smoke-${i}`, world: 'world', label: `${t.name} chimneys`, type: 'emitter',
    pos: { x: t.pos.x + 18, z: t.pos.z - 12 }, rate: 7, lifetime: 5, direction: 270, spread: 70,
    speed: 1.6, speed_jitter: 0.6, drift: [1.4, 0.25], radius: 10, min_zoom: -2.2,
    look: { ramp: [{ at: 0, color: '#f4f6f4e0' }, { at: 0.5, color: '#c9d1cca0' }, { at: 1, color: '#9aa39e00' }], size: 4.5, trail: 0 }
  }));
  // Caravans along the first King's Road, both directions.
  const road = markers.find(m => m.id === 'road-0');
  if (road && road.type === 'polyline' && road.points) {
    out.push({
      id: 'caravans', world: 'world', label: 'Caravans', type: 'path', points: road.points,
      speed: 22, spacing: 70, both_ways: true,
      look: { color: '#fff0c4', size: 4.5, trail: 6, glow: true }
    });
  }
  // A shimmering portal at Deepdelve.
  const deep = towns.find(t => t.name === 'Deepdelve');
  if (deep) {
    out.push({
      id: 'portal', world: 'world', label: 'Deepdelve portal', type: 'emitter',
      pos: { x: deep.pos.x - 40, z: deep.pos.z + 30 }, rate: 45, lifetime: 1.3, spread: 360, speed: 9, speed_jitter: 4,
      drift: [0, 0], radius: 6, min_zoom: -2.6,
      look: { ramp: [{ at: 0, color: '#f5b8ff' }, { at: 0.5, color: '#e879f9c0' }, { at: 1, color: '#7c3aed00' }], size: 2.4, trail: 3, glow: true }
    });
  }
  return out;
}

function buildNether(): WorldMarkers {
  const rng = mulberry32(91721);
  const layers: Layer[] = [{
    id: 'nether-outposts', label: 'Outposts', world: 'world_nether', priority: 10,
    categories: [{ id: 'bases', label: 'Bases', icon: 'flame' }, { id: 'hazards', label: 'Lava seas', icon: 'drop' }]
  }];
  const markers: Marker[] = [];
  for (let i = 0; i < 4; i++) {
    const p = findLand(rng, (rng() - 0.5) * 4000, (rng() - 0.5) * 4000, 'world_nether');
    markers.push({
      id: `outpost-${i}`, layer: 'nether-outposts', category: 'bases', type: 'point', pos: p, icon: 'flame',
      label: ['Bastion Reach', 'Cinder Hold', 'Warped Rest', 'Soul Anchor'][i],
      tooltip: 'Nether outpost',
      style: { fill: '#ff8a3c', stroke: '#0c1210', stroke_width: 2, z_index: 10 }
    });
  }
  for (let i = 0; i < 3; i++) {
    const p = { x: (rng() - 0.5) * 5000, z: (rng() - 0.5) * 5000 };
    markers.push({
      id: `lava-${i}`, layer: 'nether-outposts', category: 'hazards', type: 'circle', center: p, radius: 200 + rng() * 200,
      tooltip: 'Lava sea — do not swim',
      style: { fill: '#ff6a00', fill_opacity: 0.18, stroke: '#ffb224', stroke_width: 1.5, z_index: 5 }
    });
  }
  return { layers, markers };
}

function buildEnd(): WorldMarkers {
  const rng = mulberry32(55107);
  const layers: Layer[] = [{
    id: 'end-gates', label: 'Gateways', world: 'world_the_end', priority: 10,
    categories: [{ id: 'gates', label: 'End gates', icon: 'sparkle' }]
  }];
  const markers: Marker[] = [];
  for (let i = 0; i < 5; i++) {
    const p = findLand(rng, (rng() - 0.5) * 6000, (rng() - 0.5) * 6000, 'world_the_end');
    markers.push({
      id: `gate-${i}`, layer: 'end-gates', category: 'gates', type: 'point', pos: p, icon: 'sparkle',
      label: `Gate ${i + 1}`, tooltip: 'End gateway',
      style: { fill: '#e879f9', stroke: '#0c1210', stroke_width: 2, z_index: 10 }
    });
  }
  return { layers, markers };
}

const PLAYER_NAMES = [
  'Aria_Builds', 'BlockBaron', 'CreeperKate', 'DiamondDan', 'EnderEllie', 'FarmerFinn',
  'GhastGus', 'IronIvy', 'JungleJax', 'KelpKing', 'LavaLena', 'MossyMax', 'NetherNia', 'ObsidianOz'
];

interface SimPlayer extends Player {
  tx: number; tz: number; speed: number; pause: number;
}

export function createMockBackend(): Backend {
  const worldData: Record<string, WorldMarkers> = {
    world: buildOverworld(),
    world_nether: buildNether(),
    world_the_end: buildEnd()
  };

  // --- tile workers -------------------------------------------------------
  const workers: Worker[] = [];
  const pendingJobs = new Map<number, (buf: ArrayBuffer | null) => void>();
  let jobSeq = 0, workerSeq = 0;  const nWorkers = Math.min(6, Math.max(2, Math.floor((navigator.hardwareConcurrency || 4) / 2)));
  for (let i = 0; i < nWorkers; i++) {
    const wk = new Worker(new URL('./mock.worker.ts', import.meta.url), { type: 'module' });
    wk.onmessage = (ev: MessageEvent<{ id: number; buffer: ArrayBuffer }>) => {
      const cb = pendingJobs.get(ev.data.id);
      pendingJobs.delete(ev.data.id);
      cb?.(ev.data.buffer);
    };
    wk.onerror = () => { /* a failed tile simply stays missing */ };
    workers.push(wk);
  }

  function loadTile(_world: string, _lod: number, _tx: number, _tz: number, _version: number): Promise<TileImage | null> {
    return new Promise(resolve => {
      const id = jobSeq++;
      pendingJobs.set(id, buf => {
        if (!buf) { resolve(null); return; }
        const data = new ImageData(new Uint8ClampedArray(buf), TILE, TILE);
        createImageBitmap(data).then(resolve).catch(() => resolve(null));
      });
      workers[workerSeq++ % workers.length].postMessage({ id, world: _world, lod: _lod, tx: _tx, tz: _tz });
    });
  }

  function loadHeightTile(world: string, lod: number, tx: number, tz: number): Promise<Uint16Array | null> {
    return new Promise(resolve => {
      const id = jobSeq++;
      pendingJobs.set(id, buf => resolve(buf ? new Uint16Array(buf) : null));
      workers[workerSeq++ % workers.length].postMessage({ id, world, lod, tx, tz, kind: 'height' });
    });
  }

  // --- widgets ------------------------------------------------------------
  let ticks = 6000;
  let weather: WeatherState = 'clear';
  const widgets: Widget[] = [
    {
      id: 'clock', title: 'Overworld time', closable: true, owner: 'VibeMAP',
      anchor: { type: 'screen', corner: 'top_right', offset: [0, 0] },
      components: [{ type: 'clock', world: 'world', ticks, ticking: true }]
    },
    {
      id: 'weather', title: 'Weather', closable: true, owner: 'VibeMAP',
      anchor: { type: 'screen', corner: 'top_right', offset: [0, 0] },
      components: [{ type: 'weather', world: 'world', state: weather }]
    },
    {
      id: 'server', title: 'Server', closable: true,
      anchor: { type: 'screen', corner: 'bottom_left', offset: [0, 0] },
      components: [
        { type: 'key_value', key: 'TPS', value: '20.0' },
        { type: 'key_value', key: 'Online', value: String(PLAYER_NAMES.length) },
        { type: 'progress', value: 0.62, label: 'Memory', color: '#6fd44f' },
        { type: 'divider' },
        { type: 'text', text: [rt('Paper 26.1 · ', { color: '#9db4a4' }), rt('VibeMAP demo', { bold: true, color: '#6fd44f' })] }
      ]
    },
    {
      id: 'spawn-info', title: 'Spawnhold', closable: true,
      anchor: { type: 'world', world: 'world', pos: { x: 120, z: -160 } },
      components: [
        { type: 'text', text: [rt('Welcome, traveller.', { bold: true }), rt('', { newline: true }), rt('Grab a starter kit from the chest by the fountain.', { color: '#9db4a4' })] },
        { type: 'key_value', key: 'Protection', value: 'Spawn Guard' }
      ]
    }
  ];

  // --- players ------------------------------------------------------------
  const rng = mulberry32(4242);
  const towns = worldData.world.markers.filter(m => m.layer === 'places' && m.category?.startsWith('settlements') && m.pos);
  const sims: SimPlayer[] = PLAYER_NAMES.map((name, i) => {
    const world = i < 11 ? 'world' : i < 13 ? 'world_nether' : 'world_the_end';
    const home = world === 'world' ? towns[i % towns.length].pos! : { x: (rng() - 0.5) * 2000, z: (rng() - 0.5) * 2000 };
    const x = home.x + (rng() - 0.5) * 200, z = home.z + (rng() - 0.5) * 200;
    return {
      uuid: hashString(name).toString(16).padStart(8, '0') + '-0000-4000-8000-' + hashString(name + 'x').toString(16).padStart(12, '0').slice(0, 12),
      name, world, x, y: 64, z, yaw: rng() * 360,
      health: 14 + rng() * 6, armor: Math.floor(rng() * 20),
      tx: home.x + (rng() - 0.5) * 400, tz: home.z + (rng() - 0.5) * 400,
      speed: 3.5 + rng() * 4, pause: 0
    };
  });

  let handlers: LiveHandlers = {};
  const timers: ReturnType<typeof setInterval>[] = [];
  let tileVersion = 1;
  let caravanT = 0;
  let weatherTimer = 0;
  let disposed = false;

  function emitPlayers(): void {
    handlers.players?.(sims.map(s => ({
      uuid: s.uuid, name: s.name, world: s.world, x: s.x, y: s.y, z: s.z,
      yaw: s.yaw, health: s.health, armor: s.armor
    })));
  }

  function stepPlayers(dt: number): void {
    const w = worldSeed('world');
    for (const s of sims) {
      if (s.pause > 0) { s.pause -= dt; continue; }
      const dx = s.tx - s.x, dz = s.tz - s.z;
      const dist = Math.hypot(dx, dz);
      if (dist < 8) {
        if (rng() < 0.25) { s.pause = 1 + rng() * 4; }
        const home = s.world === 'world' && towns.length ? towns[Math.floor(rng() * towns.length)].pos! : { x: s.x, z: s.z };
        s.tx = home.x + (rng() - 0.5) * 500;
        s.tz = home.z + (rng() - 0.5) * 500;
        continue;
      }
      const step = Math.min(dist, s.speed * dt);
      const nx = s.x + (dx / dist) * step, nz = s.z + (dz / dist) * step;
      if (s.world === 'world' && !isLand(nx, nz, w)) {
        s.tx = s.x + (rng() - 0.5) * 300; s.tz = s.z + (rng() - 0.5) * 300;
        continue;
      }
      s.x = nx; s.z = nz;
      s.yaw = Math.atan2(-(dx / dist), dz / dist) * 180 / Math.PI;
      s.health = Math.max(6, Math.min(20, (s.health ?? 20) + (rng() - 0.48) * 0.6));
    }
  }

  /** Widgets hidden in the editor (the demo starts with everything shown). */
  const hiddenWidgets = new Set<string>();
  function widgetDelta(ops: MarkerOp[]): void {
    ops = ops.filter(op => op.op !== 'upsert_widget' || !hiddenWidgets.has(op.widget.id));
    if (ops.length) handlers.widgets?.({ rev: Date.now(), world: null, ops });
  }

  function start(): void {
    emitPlayers();
    timers.push(setInterval(() => { stepPlayers(0.5); emitPlayers(); }, 500));
    // The wind shifts every few seconds, like a weather plugin pushing fresh data.
    let windPhase = 0;
    timers.push(setInterval(() => {
      windPhase += 0.08;
      const effect = demoWind(windPhase);
      const wm = worldData.world;
      if (wm.effects) wm.effects = wm.effects.map(e => e.id === effect.id ? effect : e);
      handlers?.markers?.({ rev: Date.now(), world: 'world', ops: [{ op: 'upsert_effect', effect }] });
    }, 4000));
    timers.push(setInterval(() => {
      ticks = (ticks + 20) % 24000;
      const cw = widgets.find(x => x.id === 'clock')!;
      cw.components = [{ type: 'clock', world: 'world', ticks, ticking: true }];
      widgetDelta([{ op: 'upsert_widget', widget: cw }]);
      weatherTimer++;
      const cycle = weatherTimer % 90;
      const next: WeatherState = cycle < 45 ? 'clear' : cycle < 72 ? 'rain' : 'thunder';
      if (next !== weather) {
        weather = next;
        const ww = widgets.find(x => x.id === 'weather')!;
        ww.components = [{ type: 'weather', world: 'world', state: weather }];
        widgetDelta([{ op: 'upsert_widget', widget: ww }]);
      }
    }, 1000));
    // Periodic tile invalidations near a random town.
    timers.push(setInterval(() => {
      const t = towns[Math.floor(rng() * towns.length)];
      if (!t?.pos) return;
      const tx = Math.floor(t.pos.x / TILE), tz = Math.floor(t.pos.z / TILE);
      const keys: [number, number, number][] = [[0, tx, tz]];
      for (let l = 1; l <= MAX_LOD; l++) keys.push([l, Math.floor(tx / (1 << l)), Math.floor(tz / (1 << l))]);
      handlers.tiles?.({ world: 'world', tiles: keys, version: tileVersion++ });
    }, 9000));
    // A caravan marker crawling along the first highway.
    const road = worldData.world.markers.find(m => m.id === 'road-0');
    if (road?.points) {
      const pts = road.points;
      timers.push(setInterval(() => {
        caravanT = (caravanT + 0.02) % 2;
        const u = caravanT < 1 ? caravanT : 2 - caravanT;
        const f = u * (pts.length - 1);
        const i = Math.min(pts.length - 2, Math.floor(f));
        const frac = f - i;
        const pos = { x: pts[i].x + (pts[i + 1].x - pts[i].x) * frac, z: pts[i].z + (pts[i + 1].z - pts[i].z) * frac };
        const m: Marker = {
          id: 'caravan', layer: 'places', category: 'settlements/towns', type: 'point', pos,
          icon: 'box', label: 'Caravan', tooltip: 'Merchant caravan — moving fast(ish)',
          style: { fill: '#e8b04a', stroke: '#0c1210', stroke_width: 2, z_index: 45 }
        };
        const layer = worldData.world;
        const idx = layer.markers.findIndex(x => x.id === 'caravan');
        if (idx >= 0) layer.markers[idx] = m; else layer.markers.push(m);
        handlers.markers?.({ rev: Date.now(), world: 'world', ops: [{ op: 'upsert_marker', marker: m }] });
      }, 1500));
    }
  }

  // --- editor (mock implementation of the docs/EDITOR.md contract) ---------
  const sessions = new Map<string, { player: string; expires: number }>();
  let editorRev = 1_000_000;

  function findLayer(id: string): { layer: Layer; world: string } | null {
    for (const world in worldData) {
      const layer = worldData[world].layers.find(l => l.id === id);
      if (layer) return { layer, world };
    }
    return null;
  }
  const isEditor = (l: Layer | undefined): boolean => !!l && l.owner === 'editor';

  function descendantIds(world: string, root: string): string[] {
    const out = [root];
    const queue = [root];
    while (queue.length) {
      const cur = queue.shift()!;
      for (const l of worldData[world].layers) {
        if (l.parent === cur && !out.includes(l.id)) { out.push(l.id); queue.push(l.id); }
      }
    }
    return out;
  }

  function shapeOk(m: Marker): string | null {
    const fin = (p?: Pos) => !!p && Number.isFinite(p.x) && Number.isFinite(p.z);
    if (m.type === 'point') return fin(m.pos) ? null : 'point needs a finite position';
    if (m.type === 'circle') return fin(m.center) && (m.radius ?? 0) > 0 ? null : 'circle needs a centre and radius > 0';
    if (m.type === 'rect') return fin(m.min) && fin(m.max) ? null : 'rect needs two corners';
    if (m.type === 'polygon') {
      if (!m.points || m.points.length < 3) return 'polygon needs at least 3 points';
      if (!m.points.every(fin)) return 'polygon has a non-finite point';
      if (m.holes) for (const h of m.holes) if (h.length < 3 || !h.every(fin)) return 'polygon hole needs 3 finite points';
      return null;
    }
    if (m.type === 'polyline') return m.points && m.points.length >= 2 && m.points.every(fin) ? null : 'polyline needs 2 finite points';
    return 'unknown shape';
  }

  function applyEditorOps(ops: MarkerOp[]): EditorOpsResult {
    const errors: EditorOpError[] = [];
    const groups = new Map<string, MarkerOp[]>();
    const push = (world: string, op: MarkerOp) => {
      let g = groups.get(world); if (!g) { g = []; groups.set(world, g); } g.push(op);
    };
    ops.forEach((op, index) => {
      const fail = (message: string) => errors.push({ index, message });
      switch (op.op) {
        case 'upsert_layer': {
          const layer: Layer = { ...op.layer, owner: 'editor', editable: true };
          const wm = worldData[layer.world];
          if (!wm) { fail('unknown world'); return; }
          const existing = wm.layers.find(l => l.id === layer.id);
          if (existing && existing.owner !== 'editor') { fail(`layer "${layer.id}" is read-only`); return; }
          if (layer.parent) {
            const p = wm.layers.find(l => l.id === layer.parent);
            if (!p) { fail('parent layer does not exist in this world'); return; }
            let cur: string | null | undefined = layer.parent;
            while (cur) {
              if (cur === layer.id) { fail('layer parent cycle'); return; }
              cur = wm.layers.find(l => l.id === cur)?.parent;
            }
          }
          if (existing) Object.assign(existing, layer); else wm.layers.push(layer);
          push(layer.world, { op: 'upsert_layer', layer });
          break;
        }
        case 'remove_layer': {
          const found = findLayer(op.id);
          if (!found) return; // no-op
          if (!isEditor(found.layer)) { fail(`layer "${op.id}" is read-only`); return; }
          const ids = descendantIds(found.world, op.id);
          for (const id of ids) {
            const l = worldData[found.world].layers.find(x => x.id === id);
            if (!isEditor(l)) { fail('cannot remove: a child layer is read-only'); return; }
          }
          for (const id of ids) {
            worldData[found.world].layers = worldData[found.world].layers.filter(l => l.id !== id);
            worldData[found.world].markers = worldData[found.world].markers.filter(m => m.layer !== id);
            push(found.world, { op: 'remove_layer', id });
          }
          break;
        }
        case 'upsert_marker': {
          const found = findLayer(op.marker.layer);
          if (!found) { fail('unknown layer'); return; }
          if (!isEditor(found.layer)) { fail(`layer "${op.marker.layer}" is read-only`); return; }
          const bad = shapeOk(op.marker); if (bad) { fail(bad); return; }
          const ms = worldData[found.world].markers;
          const i = ms.findIndex(m => m.id === op.marker.id && m.layer === op.marker.layer);
          if (i >= 0) ms[i] = op.marker; else ms.push(op.marker);
          push(found.world, op);
          break;
        }
        case 'remove_marker': {
          const found = findLayer(op.layer);
          if (!found) { fail('unknown layer'); return; }
          if (!isEditor(found.layer)) { fail(`layer "${op.layer}" is read-only`); return; }
          worldData[found.world].markers = worldData[found.world].markers.filter(m => !(m.id === op.id && m.layer === op.layer));
          push(found.world, op);
          break;
        }
        case 'set_markers': {
          const found = findLayer(op.layer);
          if (!found) { fail('unknown layer'); return; }
          if (!isEditor(found.layer)) { fail(`layer "${op.layer}" is read-only`); return; }
          for (const m of op.markers) { const bad = shapeOk(m); if (bad) { fail(bad); return; } }
          worldData[found.world].markers = worldData[found.world].markers.filter(m => m.layer !== op.layer).concat(op.markers);
          push(found.world, op);
          break;
        }
        default:
          fail('widgets and remove_owner are not allowed in the editor');
      }
    });
    if (groups.size) {
      editorRev++;
      for (const [world, gops] of groups) handlers.markers?.({ rev: editorRev, world, ops: gops });
    }
    return { rev: editorRev, errors };
  }

  const editorApi: EditorApi = {
    login(token: string): Promise<EditorLogin> {
      if (!token) return Promise.reject(new Error('missing token'));
      const session = 'mock-' + Math.random().toString(36).slice(2);
      const expires = Math.floor(Date.now() / 1000) + 24 * 3600;
      sessions.set(session, { player: 'DemoAdmin', expires });
      return Promise.resolve({ session, player: 'DemoAdmin', expires_at: expires });
    },
    me(session: string): Promise<EditorMe> {
      const s = sessions.get(session);
      if (!s) return Promise.reject(new Error('401'));
      return Promise.resolve({ player: s.player, expires_at: s.expires });
    },
    logout(session: string): Promise<void> { sessions.delete(session); return Promise.resolve(); },
    ops(session: string, ops: MarkerOp[]): Promise<EditorOpsResult> {
      if (!sessions.has(session)) return Promise.reject(new Error('401'));
      return Promise.resolve(applyEditorOps(ops));
    },
    widgets(session: string): Promise<EditorWidget[]> {
      if (!sessions.has(session)) return Promise.reject(new Error('401'));
      return Promise.resolve(widgets.map(w => ({ id: w.id, title: w.title, owner: w.owner, visible: !hiddenWidgets.has(w.id) })));
    },
    setWidgetVisible(session: string, id: string, visible: boolean): Promise<void> {
      if (!sessions.has(session)) return Promise.reject(new Error('401'));
      const w = widgets.find(x => x.id === id);
      if (!w) return Promise.reject(new Error(`unknown widget ${id}`));
      if (visible) { hiddenWidgets.delete(id); widgetDelta([{ op: 'upsert_widget', widget: { ...w } }]); }
      else { hiddenWidgets.add(id); widgetDelta([{ op: 'remove_widget', id }]); }
      return Promise.resolve();
    }
  };

  return {
    kind: 'mock',
    settings: SETTINGS,
    editor: editorApi,
    markers: world => Promise.resolve(worldData[world] ?? { layers: [], markers: [] }),
    widgets: () => Promise.resolve(widgets.filter(w => !hiddenWidgets.has(w.id)).map(w => ({ ...w }))),
    subscribe(h) {
      handlers = h;
      h.status?.('mock');
      if (!disposed) start();
    },
    loadTile,
    loadHeightTile,
    dispose() {
      disposed = true;
      timers.forEach(clearInterval);
      workers.forEach(w => w.terminate());
    }
  };
}