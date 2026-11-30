// Tiny stroke icon set (24×24 grid). Shared between DOM (SVG) and canvas (Path2D).

const c = (cx: number, cy: number, r: number) =>
  `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${r * 2} 0a${r} ${r} 0 1 0 ${-r * 2} 0`;

export const ICON_PATHS: Record<string, string[]> = {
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
  pickaxe: ['M14 10 3 21', 'M15 4c3 1 5 3 6 6', 'M14 3c4 0 8 4 8 8', 'M13 5l6 6']
};

export function iconSvg(name: string, size = 18, cls = ''): string {
  const paths = ICON_PATHS[name] ?? ICON_PATHS.pin;
  const d = paths.map(p => `<path d="${p}"/>`).join('');
  return `<svg class="icon ${cls}" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${d}</svg>`;
}

const path2dCache = new Map<string, Path2D[]>();
export function iconPath2D(name: string): Path2D[] {
  let hit = path2dCache.get(name);
  if (!hit) {
    hit = (ICON_PATHS[name] ?? ICON_PATHS.pin).map(d => new Path2D(d));
    path2dCache.set(name, hit);
  }
  return hit;
}

export function hasIcon(name: string): boolean { return name in ICON_PATHS; }