// Tiny stroke icon set (24×24 grid). Shared between DOM (SVG) and canvas (Path2D).

const c = (cx: number, cy: number, r: number) =>
  `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${r * 2} 0a${r} ${r} 0 1 0 ${-r * 2} 0`;

export const ICON_PATHS: Record<string, string[]> = {
  widgets: ['M3 3h8v8H3z', 'M13 3h8v5h-8z', 'M13 10h8v11h-8z', 'M3 13h8v8H3z'],
  layers: ['M12 2 2 7l10 5 10-5-10-5z', 'M2 17l10 5 10-5', 'M2 12l10 5 10-5'],
  users: ['M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2', c(9, 7, 4), 'M23 21v-2a4 4 0 0 0-3-3.87', 'M16 3.13a4 4 0 0 1 0 7.75'],
  link: ['M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71', 'M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71'],
  sun: [c(12, 12, 4), 'M12 2v2', 'M12 20v2', 'M4.93 4.93l1.41 1.41', 'M17.66 17.66l1.41 1.41', 'M2 12h2', 'M20 12h2', 'M6.34 17.66l-1.41 1.41', 'M19.07 4.93l-1.41 1.41'],
  moon: ['M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z'],
  monitor: ['M2 4h20v12H2z', 'M8 21h8', 'M12 16v5'],
  plus: ['M12 5v14', 'M5 12h14'],
  minus: ['M5 12h14'],
  home: ['M3 9.5 12 3l9 6.5V21a1 1 0 0 1-1 1h-5v-7h-6v7H4a1 1 0 0 1-1-1z'],
  search: [c(11, 11, 7), 'M21 21l-4.35-4.35'],
  x: ['M18 6 6 18', 'M6 6l12 12'],
  chevron: ['M6 9l6 6 6-6'],
  compass: [c(12, 12, 10), 'M16.24 7.76l-2.12 6.36-6.36 2.12 2.12-6.36 6.36-2.12z'],
  target: [c(12, 12, 9), c(12, 12, 4), 'M12 1v4', 'M12 19v4', 'M1 12h4', 'M19 12h4'],
  star: ['M12 2l3.09 6.26L22 9.27l-5 4.87 1.18 6.88L12 17.77l-6.18 3.25L7 14.14 2 9.27l6.91-1.01L12 2z'],
  flag: ['M4 22V4c4-2 8 2 12 0v10c-4 2-8-2-12 0'],
  pin: ['M20 10c0 6-8 12-8 12s-8-6-8-12a8 8 0 0 1 16 0z', c(12, 10, 3)],
  road: ['M4 22 10 2', 'M20 22 14 2', 'M12 6v2', 'M12 12v2', 'M12 18v2'],
  shield: ['M12 22s8-3.5 8-10V5l-8-3-8 3v7c0 6.5 8 10 8 10z'],
  clock: [c(12, 12, 10), 'M12 6v6l4 2'],
  cloud: ['M17.5 19a4.5 4.5 0 1 0-.42-8.98 6 6 0 1 0-11 3.24A3.5 3.5 0 0 0 6.5 19z'],
  zap: ['M13 2 3 14h9l-1 8 10-12h-9l1-8z'],
  copy: ['M9 9h12v12H9z', 'M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1'],
  check: ['M20 6 9 17l-5-5'],
  wifi: ['M5 12.55a11 11 0 0 1 14.08 0', 'M8.53 16.11a6 6 0 0 1 6.95 0', 'M12 20h.01', 'M1.42 9a16 16 0 0 1 21.16 0'],
  wifiOff: ['M1 1l22 22', 'M16.72 11.06A10.94 10.94 0 0 1 19 12.55', 'M5 12.55a10.94 10.94 0 0 1 5.17-2.39', 'M10.71 5.05A16 16 0 0 1 22.58 9', 'M1.42 9a15.91 15.91 0 0 1 4.7-2.88', 'M8.53 16.11a6 6 0 0 1 6.95 0', 'M12 20h.01'],
  eye: ['M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z', c(12, 12, 3)],
  globe: [c(12, 12, 10), 'M2 12h20', 'M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z'],
  mountain: ['M8 3l4 8 5-5 5 15H2L8 3z'],
  tree: ['M12 2 7 9h3l-4 6h5v7h2v-7h5l-4-6h3L12 2z'],
  box: ['M21 8l-9-5-9 5v8l9 5 9-5V8z', 'M3 8l9 5 9-5', 'M12 13v9'],
  info: [c(12, 12, 10), 'M12 16v-4', 'M12 8h.01'],
  castle: ['M4 22V8h2V4h2v2h2V4h4v2h2V4h2v4h2v14', 'M4 22h16', 'M10 22v-5a2 2 0 0 1 4 0v5'],
  flame: ['M12 22c4.4 0 7-2.8 7-6.5 0-4-3-6-4.5-9C13 4 13 2 13 2s-6 3.5-6 9c-1-1-1.5-2.5-1.5-2.5S4 11 4 15.5C4 19.2 7.6 22 12 22z'],
  drop: ['M12 2.7s6.5 7 6.5 12a6.5 6.5 0 0 1-13 0c0-5 6.5-12 6.5-12z'],
  sparkle: ['M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9L12 3z', 'M19 15l.9 2.1L22 18l-2.1.9L19 21l-.9-2.1L16 18l2.1-.9L19 15z'],
  list: ['M8 6h13', 'M8 12h13', 'M8 18h13', 'M3 6h.01', 'M3 12h.01', 'M3 18h.01'],
  crosshair: [c(12, 12, 8), 'M12 2v4', 'M12 18v4', 'M2 12h4', 'M18 12h4'],
  maximize: ['M8 3H5a2 2 0 0 0-2 2v3', 'M21 8V5a2 2 0 0 0-2-2h-3', 'M3 16v3a2 2 0 0 0 2 2h3', 'M16 21h3a2 2 0 0 0 2-2v-3'],
  heart: ['M20.8 4.6a5.5 5.5 0 0 0-7.8 0L12 5.7l-1-1.1a5.5 5.5 0 0 0-7.8 7.8l1 1L12 21l7.8-7.6 1-1a5.5 5.5 0 0 0 0-7.8z'],
  pickaxe: ['M14 10 3 21', 'M15 4c3 1 5 3 6 6', 'M14 3c4 0 8 4 8 8', 'M13 5l6 6'],
  portal: ['M5 3h14v18H5z', 'M9 7c2 2 4 2 6 0', 'M9 12c2 2 4 2 6 0', 'M9 17c2 2 4 2 6 0'],
  chest: ['M3 8h18v11H3z', 'M3 8l2-4h14l2 4', 'M3 13h18', 'M10 11h4v4h-4z'],
  sword: ['M14.5 3 21 3l0 6.5L9 21l-3-3L14.5 3z', 'M6 18l-3 3', 'M5 15l4 4'],
  wheat: ['M12 22V8', 'M12 8c-3 0-4-3-4-5 3 0 4 2 4 5z', 'M12 8c3 0 4-3 4-5-3 0-4 2-4 5z', 'M12 13c-3 0-4-2-4-4 3 0 4 1 4 4z', 'M12 13c3 0 4-2 4-4-3 0-4 1-4 4z'],
  tower: ['M7 22V8l-2-2V3h3v2h2V3h4v2h2V3h3v3l-2 2v14', 'M7 22h10', 'M10 22v-4h4v4', 'M9 11h6'],
  anchor: [c(12, 5, 2.5), 'M12 7.5V22', 'M5 12H3a9 9 0 0 0 18 0h-2', 'M8 12h8'],
  skull: ['M12 2a8 8 0 0 0-8 8c0 3 2 5 3 6v3h10v-3c1-1 3-3 3-6a8 8 0 0 0-8-8z', c(9, 11, 1.4), c(15, 11, 1.4), 'M10 19v2', 'M14 19v2'],
  gem: ['M6 3h12l4 6-10 12L2 9l4-6z', 'M2 9h20', 'M9 3l3 6 3-6', 'M12 9l0 12'],
  fish: ['M2 12s4-6 10-6c5 0 8 4 10 6-2 2-5 6-10 6C6 18 2 12 2 12z', c(16, 11, 0.9), 'M6 12c2-1 4-1 6 0'],
  tent: ['M12 3 2 20h20L12 3z', 'M12 3v17', 'M9 20l3-6 3 6'],
  bed: ['M3 18v-8h18v8', 'M3 14h18', 'M3 10V6', 'M7 10v-2h5v2'],
  mushroom: ['M4 11a8 8 0 0 1 16 0z', 'M10 11v6a2 2 0 0 0 4 0v-6', c(9, 7, 0.8), c(14, 8, 0.8)],
  snowflake: ['M12 2v20', 'M4 6l16 12', 'M20 6 4 18', 'M12 6l-2-2', 'M12 6l2-2', 'M12 18l-2 2', 'M12 18l2 2'],
  volcano: ['M8 8h8l5 13H3L8 8z', 'M9 8c0-3 1-5 3-6 2 1 3 3 3 6', 'M10 13l2 3 2-3'],
  bridge: ['M2 16h20', 'M4 16v-4a8 8 0 0 1 16 0v4', 'M8 16v-3', 'M12 16v-5', 'M16 16v-3', 'M2 20h20'],
  gate: ['M4 22V8a8 8 0 0 1 16 0v14', 'M4 22h16', 'M12 8v14', 'M8 12v6', 'M16 12v6'],
  treasure: ['M3 9h18v11H3z', 'M3 9l3-5h12l3 5', c(12, 14, 2), 'M12 12v-1'],
  banner: ['M6 2v20', 'M6 3h12l-3 4 3 4H6'],
  cactus: ['M10 22V8a2 2 0 0 1 4 0v14', 'M10 12H7a2 2 0 0 1-2-2V7', 'M14 14h3a2 2 0 0 0 2-2V9', 'M8 22h8'],
  map: ['M9 3 3 5v16l6-2 6 2 6-2V3l-6 2-6-2z', 'M9 3v16', 'M15 5v16'],
  ruler: ['M3 17 17 3l4 4L7 21l-4-4z', 'M7 13l2 2', 'M10 10l2 2', 'M13 7l2 2'],
  edit: ['M12 20h9', 'M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4 12.5-12.5z'],
  undo: ['M3 7v6h6', 'M3 13a9 9 0 1 0 3-7.7L3 8'],
  redo: ['M21 7v6h-6', 'M21 13a9 9 0 1 1-3-7.7L21 8'],
  trash: ['M3 6h18', 'M8 6V4h8v2', 'M6 6l1 15h10l1-15', 'M10 11v6', 'M14 11v6'],
  polygon: ['M12 3 21 9l-3 11H6L3 9l9-6z'],
  circle: [c(12, 12, 9)],
  rect: ['M4 5h16v14H4z'],
  line: ['M4 18 18 6', c(4, 18, 1.6), c(18, 6, 1.6)],
  hole: ['M12 3 21 9l-3 11H6L3 9l9-6z', c(12, 12, 3)],
  waypoint: ['M12 2 15 9l7 .5-5.5 4.5L18 21l-6-3.5L6 21l1.5-7L2 9.5 9 9l3-7z'],
  measure: ['M3 17 17 3l4 4L7 21l-4-4z', 'M7 13l2 2', 'M10 10l2 2', 'M13 7l2 2'],
  logout: ['M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4', 'M16 17l5-5-5-5', 'M21 12H9'],
  login: ['M15 3h4a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-4', 'M10 17l5-5-5-5', 'M15 12H3'],
  move: ['M12 2v20', 'M2 12h20', 'M9 5l3-3 3 3', 'M9 19l3 3 3-3', 'M5 9l-3 3 3 3', 'M19 9l3 3-3 3'],
  vertex: [c(12, 12, 3), 'M12 2v4', 'M12 18v4', 'M2 12h4', 'M18 12h4'],
  bold: ['M7 4h6a3.5 3.5 0 0 1 0 7H7z', 'M7 11h7a3.5 3.5 0 0 1 0 7H7z'],
  italic: ['M19 4h-9', 'M14 20H5', 'M15 4 9 20'],
  palette: ['M12 2a10 10 0 0 0 0 20c1.5 0 2-1 2-2 0-1.5-1-2-1-3 0-1 1-2 2-2h2a4 4 0 0 0 4-4c0-5-4-9-9-9z', c(7.5, 11, 1), c(11, 7.5, 1), c(15.5, 10, 1)],
  minimap: ['M3 5h18v14H3z', 'M14 12h5v5h-5z', 'M3 9h6'],
  orbit: [c(12, 12, 3), 'M20.5 12a8.5 8.5 0 1 1-5.2-7.83', 'M21 3v5h-5'],
  command: ['M9 6a3 3 0 1 0-3 3h12a3 3 0 1 0-3-3v12a3 3 0 1 0 3-3H6a3 3 0 1 0 3 3V6z'],
  settings: [c(12, 12, 3), 'M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z'],
  wind: ['M9.59 4.59A2 2 0 1 1 11 8H2', 'M12.59 19.41A2 2 0 1 0 14 16H2', 'M17.73 7.73A2.5 2.5 0 1 1 19.5 12H2'],
  sidebar: ['M3 3h18v18H3z', 'M9 3v18'],
};

/** Curated icons offered in the editor's point-marker icon picker. */
export const MARKER_ICONS: string[] = [
  'pin', 'star', 'flag', 'home', 'castle', 'tower', 'shield', 'banner',
  'mountain', 'tree', 'drop', 'flame', 'volcano', 'snowflake', 'cactus', 'mushroom',
  'compass', 'target', 'crosshair', 'sparkle', 'gem', 'treasure', 'chest', 'box',
  'sword', 'pickaxe', 'skull', 'heart', 'portal', 'gate', 'bridge', 'tent',
  'bed', 'wheat', 'fish', 'anchor', 'road', 'map', 'waypoint', 'zap'
];

export function iconSvg(name: string, size = 18, cls = ''): string {
  // Names and sizes can come from plugin/editor data: own keys only, numeric size only.
  const paths = hasIcon(name) ? ICON_PATHS[name] : ICON_PATHS.pin;
  const d = paths.map(p => `<path d="${p}"/>`).join('');
  const px = Number.isFinite(+size) ? Math.min(256, Math.max(1, +size)) : 18;
  cls = cls.replace(/[^\w -]/g, '');
  return `<svg class="icon ${cls}" width="${px}" height="${px}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${d}</svg>`;
}

const path2dCache = new Map<string, Path2D[]>();
export function iconPath2D(name: string): Path2D[] {
  let hit = path2dCache.get(name);
  if (!hit) {
    hit = (hasIcon(name) ? ICON_PATHS[name] : ICON_PATHS.pin).map(d => new Path2D(d));
    path2dCache.set(name, hit);
  }
  return hit;
}

export function hasIcon(name: string): boolean { return typeof name === 'string' && Object.prototype.hasOwnProperty.call(ICON_PATHS, name); }