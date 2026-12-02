// VibeMAP icon set: 24×24 grid, round 1.75 strokes, shared between DOM (SVG) and canvas (Path2D).
//
// Each icon is a list of path strings. Plain strings are strokes. Strings starting with `@` are
// the tint layer: filled with the icon colour at low opacity (even-odd, so holes stay open),
// drawn under the strokes. Icon names are part of the plugin API: never rename or remove one.

const r2 = (n: number) => Math.round(n * 100) / 100;
const c = (cx: number, cy: number, r: number) =>
  `M${r2(cx - r)} ${r2(cy)}a${r} ${r} 0 1 0 ${r2(r * 2)} 0a${r} ${r} 0 1 0 ${r2(-r * 2)} 0z`;
const pt = (cx: number, cy: number, r: number, deg: number) => {
  const a = (deg - 90) * Math.PI / 180;
  return `${r2(cx + r * Math.cos(a))} ${r2(cy + r * Math.sin(a))}`;
};
/** Rounded-corner rectangle. */
const rr = (x: number, y: number, w: number, h: number, r: number) =>
  `M${x + r} ${y}h${w - 2 * r}a${r} ${r} 0 0 1 ${r} ${r}v${h - 2 * r}a${r} ${r} 0 0 1 ${-r} ${r}` +
  `h${-(w - 2 * r)}a${r} ${r} 0 0 1 ${-r} ${-r}v${-(h - 2 * r)}a${r} ${r} 0 0 1 ${r} ${-r}z`;
/** Regular star with `n` points. */
function star(cx: number, cy: number, ro: number, ri: number, n = 5): string {
  let d = '';
  for (let i = 0; i < n * 2; i++) d += (i ? 'L' : 'M') + pt(cx, cy, i % 2 ? ri : ro, i * 180 / n);
  return d + 'z';
}
/** Gear outline: `n` teeth between radii `ri` and `ro`. */
function gear(cx: number, cy: number, ro: number, ri: number, n: number): string {
  const step = 360 / n, top = step * 0.2, base = step * 0.3;
  let d = '';
  for (let i = 0; i < n; i++) {
    const a = i * step;
    d += (i ? 'L' : 'M') + pt(cx, cy, ri, a - base) + 'L' + pt(cx, cy, ro, a - top) + 'L' + pt(cx, cy, ro, a + top) +
      'L' + pt(cx, cy, ri, a + base) + `A${ri} ${ri} 0 0 1 ` + pt(cx, cy, ri, a + step - base);
  }
  return d + 'z';
}
/** `n` short rays between radii `r0` and `r1`. */
function rays(cx: number, cy: number, r0: number, r1: number, n: number, offset = 0): string[] {
  const out: string[] = [];
  for (let i = 0; i < n; i++) out.push(`M${pt(cx, cy, r0, offset + i * 360 / n)}L${pt(cx, cy, r1, offset + i * 360 / n)}`);
  return out;
}
/** Six-armed snowflake with a V on each arm. */
function snowflake(): string[] {
  const out: string[] = [];
  for (let i = 0; i < 6; i++) {
    const a = i * 60;
    out.push(`M12 12L${pt(12, 12, 9, a)}`);
    out.push(`M${pt(12, 12, 8.4, a - 18)}L${pt(12, 12, 6, a)}L${pt(12, 12, 8.4, a + 18)}`);
  }
  return out;
}

const ruler = [
  '@M14.6 3.4l6 6a1.4 1.4 0 0 1 0 2l-9.2 9.2a1.4 1.4 0 0 1-2 0l-6-6a1.4 1.4 0 0 1 0-2l9.2-9.2a1.4 1.4 0 0 1 2 0z',
  'M14.6 3.4l6 6a1.4 1.4 0 0 1 0 2l-9.2 9.2a1.4 1.4 0 0 1-2 0l-6-6a1.4 1.4 0 0 1 0-2l9.2-9.2a1.4 1.4 0 0 1 2 0z',
  'M7.4 12.6l1.8 1.8', 'M10.2 9.8l1.2 1.2', 'M13 7l1.8 1.8'
];
const polygon = 'M12 3.5l8.5 6.2-3.2 10H6.7L3.5 9.7z';
const pinShape = 'M12 21.2s-7-5.9-7-11.7a7 7 0 0 1 14 0c0 5.8-7 11.7-7 11.7z';

export const ICON_PATHS: Record<string, string[]> = {
  // ---- navigation and chrome ----
  map: ['@M9 4.2l6 2.4V20l-6-2.4z', 'M3.5 6.4 9 4.2l6 2.4 5.5-2.2v13.4L15 20l-6-2.4-5.5 2.2z', 'M9 4.2v13.4', 'M15 6.6V20'],
  layers: ['@M12 3.5 20.5 8 12 12.5 3.5 8z', 'M12 3.5 20.5 8 12 12.5 3.5 8z', 'M3.5 12 12 16.5 20.5 12', 'M3.5 16 12 20.5 20.5 16'],
  users: ['@' + c(9, 8, 3.2), c(9, 8, 3.2), 'M3 19.5c0-3.3 2.7-5.5 6-5.5s6 2.2 6 5.5', 'M15.5 4.9a3.2 3.2 0 0 1 0 6.2', 'M17.5 14.3c2 .7 3.5 2.6 3.5 5.2'],
  search: ['@' + c(10.5, 10.5, 6.5), c(10.5, 10.5, 6.5), 'M15.3 15.3 20.5 20.5'],
  settings: ['@' + gear(12, 12, 9.4, 7.1, 8) + c(12, 12, 3), gear(12, 12, 9.4, 7.1, 8), c(12, 12, 3)],
  sidebar: ['@M4.5 4h4.5v16H4.5A1.5 1.5 0 0 1 3 18.5v-13A1.5 1.5 0 0 1 4.5 4z', rr(3, 4, 18, 16, 2), 'M9 4v16'],
  widgets: ['@' + rr(13, 3.5, 7.5, 7.5, 1.6), rr(3.5, 3.5, 7.5, 7.5, 1.6), rr(13, 3.5, 7.5, 7.5, 1.6), rr(3.5, 13, 7.5, 7.5, 1.6), rr(13, 13, 7.5, 7.5, 1.6)],
  minimap: ['@' + rr(12.5, 11, 6, 5, 1), rr(3, 5, 18, 14, 2), rr(12.5, 11, 6, 5, 1)],
  monitor: ['@' + rr(3, 4, 18, 12, 2), rr(3, 4, 18, 12, 2), 'M8.5 20.5h7', 'M12 16v4.5'],
  maximize: ['M8.5 3.5H5.5a2 2 0 0 0-2 2v3', 'M20.5 8.5v-3a2 2 0 0 0-2-2h-3', 'M3.5 15.5v3a2 2 0 0 0 2 2h3', 'M15.5 20.5h3a2 2 0 0 0 2-2v-3'],
  link: ['M10 13.5a4.5 4.5 0 0 0 6.4.4l2.8-2.8a4.5 4.5 0 0 0-6.4-6.4l-1.4 1.4', 'M14 10.5a4.5 4.5 0 0 0-6.4-.4l-2.8 2.8a4.5 4.5 0 0 0 6.4 6.4l1.4-1.4'],
  copy: ['@' + rr(8.5, 8.5, 12, 12, 2), rr(8.5, 8.5, 12, 12, 2), 'M5.5 15.5h-.5a1.5 1.5 0 0 1-1.5-1.5V5a1.5 1.5 0 0 1 1.5-1.5h9A1.5 1.5 0 0 1 15.5 5v.5'],
  list: ['M9 6.5h11.5', 'M9 12h11.5', 'M9 17.5h11.5', '@' + c(4.8, 6.5, 1.3) + c(4.8, 12, 1.3) + c(4.8, 17.5, 1.3), c(4.8, 6.5, 1.3), c(4.8, 12, 1.3), c(4.8, 17.5, 1.3)],
  command: ['M9 6a3 3 0 1 0-3 3h12a3 3 0 1 0-3-3v12a3 3 0 1 0 3-3H6a3 3 0 1 0 3 3V6z'],
  plus: ['M12 5v14', 'M5 12h14'],
  minus: ['M5 12h14'],
  x: ['M17.5 6.5l-11 11', 'M6.5 6.5l11 11'],
  check: ['M4.5 12.5l4.8 4.8L19.5 7'],
  chevron: ['M6.5 9.5 12 15l5.5-5.5'],
  info: ['@' + c(12, 12, 9), c(12, 12, 9), 'M12 11v5.5', 'M12 7.8v.1'],
  home: ['@M6 9.4 12 4.6l6 4.8V19a1 1 0 0 1-1 1h-3.5v-5h-3v5H7a1 1 0 0 1-1-1z', 'M3.5 11 12 4l8.5 7', 'M6 9.4V19a1 1 0 0 0 1 1h3.5v-5h3v5H17a1 1 0 0 0 1-1V9.4'],
  logout: ['M10 4H6.5A2.5 2.5 0 0 0 4 6.5v11A2.5 2.5 0 0 0 6.5 20H10', 'M15.5 8l4 4-4 4', 'M19.5 12H9.5'],
  login: ['M14 4h3.5A2.5 2.5 0 0 1 20 6.5v11a2.5 2.5 0 0 1-2.5 2.5H14', 'M10 8l4 4-4 4', 'M14 12H4'],
  eye: ['@' + c(12, 12, 3), 'M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z', c(12, 12, 3)],
  sun: ['@' + c(12, 12, 4), c(12, 12, 4), ...rays(12, 12, 6.8, 9, 8)],
  moon: ['@M19.5 14.6A8 8 0 1 1 9.4 4.5a6.4 6.4 0 0 0 10.1 10.1z', 'M19.5 14.6A8 8 0 1 1 9.4 4.5a6.4 6.4 0 0 0 10.1 10.1z'],
  wifi: ['M5.2 12.4a10 10 0 0 1 13.6 0', 'M8.4 15.7a5.4 5.4 0 0 1 7.2 0', 'M2 9.2a14.7 14.7 0 0 1 20 0', '@' + c(12, 19, 1.2), c(12, 19, 1.2)],
  wifiOff: ['M3.5 3.5l17 17', 'M2 9.2a14.7 14.7 0 0 1 4.4-2.8', 'M10.6 5.2A14.7 14.7 0 0 1 22 9.2', 'M5.2 12.4a10 10 0 0 1 4.2-2.3', 'M16 10.7a10 10 0 0 1 2.8 1.7', 'M8.4 15.7a5.4 5.4 0 0 1 7.2 0', '@' + c(12, 19, 1.2), c(12, 19, 1.2)],
  clock: ['@' + c(12, 12, 9), c(12, 12, 9), 'M12 7.5V12l3 2'],
  globe: ['@' + c(12, 12, 9), c(12, 12, 9), 'M3 12h18', 'M12 3c2.4 2.4 3.6 5.4 3.6 9s-1.2 6.6-3.6 9c-2.4-2.4-3.6-5.4-3.6-9S9.6 5.4 12 3z'],
  orbit: ['@' + c(12, 12, 2.6), c(12, 12, 2.6), 'M20 12a8 8 0 1 1-3.3-6.5', 'M17.3 2.6l-.6 2.9 2.9.6'],
  compass: ['@M15.5 8.5l-2 5-5 2 2-5z', c(12, 12, 9), 'M15.5 8.5l-2 5-5 2 2-5z'],
  target: ['@' + c(12, 12, 4.5), c(12, 12, 8.5), c(12, 12, 4.5), c(12, 12, 1)],
  crosshair: [c(12, 12, 7.5), 'M12 2.5v4', 'M12 17.5v4', 'M2.5 12h4', 'M17.5 12h4', '@' + c(12, 12, 1.4), c(12, 12, 1.4)],
  waypoint: ['@' + pinShape, pinShape, star(12, 9.9, 3.6, 1.6)],

  // ---- editor tools ----
  edit: ['@M14.6 6.2l3.2 3.2L8.2 19 4 20l1-4.2z', 'M4 20l1-4.2L15.6 5.2a2.2 2.2 0 0 1 3.2 3.2L8.2 19z', 'M13.8 7l3.2 3.2'],
  undo: ['M8.5 13.5 4 9l4.5-4.5', 'M4 9h10.5a5.5 5.5 0 0 1 0 11H11'],
  redo: ['M15.5 13.5 20 9l-4.5-4.5', 'M20 9H9.5a5.5 5.5 0 0 0 0 11H13'],
  trash: ['@M6 6.5h12l-.9 12.6a2 2 0 0 1-2 1.9H8.9a2 2 0 0 1-2-1.9z', 'M4 6.5h16', 'M9.5 6.5V4.8a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v1.7', 'M6 6.5l.9 12.6A2 2 0 0 0 8.9 21h6.2a2 2 0 0 0 2-1.9L18 6.5', 'M10 10.5v6', 'M14 10.5v6'],
  polygon: ['@' + polygon, polygon],
  circle: ['@' + c(12, 12, 8.5), c(12, 12, 8.5)],
  rect: ['@' + rr(4, 5, 16, 14, 1.5), rr(4, 5, 16, 14, 1.5)],
  line: ['M6.4 17.6 17.6 6.4', '@' + c(5, 19, 2) + c(19, 5, 2), c(5, 19, 2), c(19, 5, 2)],
  hole: ['@' + polygon + c(12, 12.4, 3.2), polygon, c(12, 12.4, 3.2)],
  vertex: ['M6.2 16.8l3.6-7.1', 'M12.1 7.6l5.4-1.5', '@M3.5 17h3v3h-3zM9 6.5h3v3H9zM17.5 4h3v3h-3z', 'M3.5 17h3v3h-3z', 'M9 6.5h3v3H9z', 'M17.5 4h3v3h-3z'],
  move: ['M12 3v18', 'M3 12h18', 'M9.5 5.5 12 3l2.5 2.5', 'M9.5 18.5 12 21l2.5-2.5', 'M5.5 9.5 3 12l2.5 2.5', 'M18.5 9.5 21 12l-2.5 2.5'],
  ruler,
  measure: ruler,
  bold: ['M7 5h5.5a3.5 3.5 0 0 1 0 7H7z', 'M7 12h6.5a3.5 3.5 0 0 1 0 7H7z'],
  italic: ['M18 5h-7', 'M13 19H6', 'M14.5 5l-5 14'],
  palette: [
    '@' + c(7.8, 11.2, 1.2) + c(10.6, 7.6, 1.2) + c(15, 8, 1.2),
    'M12 3.5a8.5 8.5 0 0 0 0 17c1.2 0 1.8-.8 1.8-1.7 0-1.2-.9-1.6-.9-2.5 0-.9.8-1.6 1.7-1.6H17a3.5 3.5 0 0 0 3.5-3.5c0-4.3-3.8-7.7-8.5-7.7z',
    c(7.8, 11.2, 1.2), c(10.6, 7.6, 1.2), c(15, 8, 1.2)
  ],
  wind: ['M3 8.5h9.5a2.5 2.5 0 1 0-2.5-2.5', 'M3 12.5h14.5a2.5 2.5 0 1 1-2.5 2.5', 'M3 16.5h6.5'],

  // ---- map symbols (also the marker icon set) ----
  pin: ['@' + pinShape + c(12, 9.5, 2.6), pinShape, c(12, 9.5, 2.6)],
  star: ['@' + star(12, 12.6, 9.2, 4.2), star(12, 12.6, 9.2, 4.2)],
  flag: ['@M5.5 4.6c2.4-1.4 4.4-1.4 6.8 0s4.4 1.4 6.8 0v9c-2.4 1.4-4.4 1.4-6.8 0s-4.4-1.4-6.8 0z', 'M5.5 21V4', 'M5.5 4.6c2.4-1.4 4.4-1.4 6.8 0s4.4 1.4 6.8 0v9c-2.4 1.4-4.4 1.4-6.8 0s-4.4-1.4-6.8 0'],
  shield: ['@M12 3l7.5 2.8v5.7c0 4.6-3.2 8-7.5 9.5-4.3-1.5-7.5-4.9-7.5-9.5V5.8z', 'M12 3l7.5 2.8v5.7c0 4.6-3.2 8-7.5 9.5-4.3-1.5-7.5-4.9-7.5-9.5V5.8z', 'M12 3v18'],
  banner: ['@M7 3.5h10V20l-5-3.5L7 20z', 'M4.5 3.5h15', 'M7 3.5V20l5-3.5 5 3.5V3.5', c(12, 9.5, 2)],
  road: ['@M8.2 3h7.6L20 21H4z', 'M8.2 3 4 21', 'M15.8 3 20 21', 'M12 4.5v2', 'M12 10v2.5', 'M12 16.5v3'],
  castle: [
    '@M4 21V7h3v2h2.5V7h5v2H17V7h3v14zM10 21v-4a2 2 0 0 1 4 0v4z',
    'M4 21V7h3v2h2.5V7h5v2H17V7h3v14z', 'M10 21v-4a2 2 0 0 1 4 0v4', 'M2.5 21h19'
  ],
  tower: [
    '@M7.5 21 9 10.5h6L16.5 21z',
    'M7.5 21 9 10.5h6L16.5 21', 'M6.5 10.5h11', 'M7 10.5V4.5h2.3v2h1.6v-2h2.2v2h1.6v-2H17v6', 'M11 14h2v2.5h-2z', 'M5.5 21h13'
  ],
  gate: ['@M4.5 21V10a7.5 7.5 0 0 1 15 0v11z', 'M4.5 21V10a7.5 7.5 0 0 1 15 0v11', 'M4.5 21h15', 'M8.5 21v-9.5', 'M12 21V8.5', 'M15.5 21v-9.5', 'M4.5 15h15'],
  bridge: ['@M4 16v-3.5a8 8 0 0 1 16 0V16z', 'M2 16h20', 'M4 16v-3.5a8 8 0 0 1 16 0V16', 'M8 16v-4', 'M12 16v-6', 'M16 16v-4', 'M2 20h20'],
  tent: ['@M3 20 12 4l9 16zM9.5 20 12 14.5 14.5 20z', 'M3 20 12 4l9 16z', 'M9.5 20 12 14.5 14.5 20', 'M10.4 4.5 12 4l1.6.5'],
  bed: ['@M3 13.5h18V17H3z', 'M3 19.5v-12', 'M3 17h18v2.5', 'M21 17v-3.5H3', 'M3 13.5h6v-3H6.5A2.5 2.5 0 0 0 4 13'],
  mountain: ['@M2.5 19.5 9 8.5l3.2 5.6L15 9.5l6.5 10z', 'M2.5 19.5 9 8.5l3.2 5.6L15 9.5l6.5 10z', 'M7 12l2 1.2 1.6-1.4'],
  volcano: ['@M3 20.5 8.5 10h7L21 20.5z', 'M3 20.5 8.5 10h7L21 20.5z', 'M8.5 10c1.2.8 2.3 1.1 3.5 1.1s2.3-.3 3.5-1.1', 'M12 11.1v2.6', 'M10.2 7.2c-1-1.2-.6-2.8.9-3.3', 'M13.8 7.2c1-1.2.6-2.8-.9-3.3'],
  tree: ['@M12 2.5 6.5 9.5h3L5 15.5h14l-4.5-6h3z', 'M12 2.5 6.5 9.5h3L5 15.5h14l-4.5-6h3z', 'M12 15.5V21'],
  cactus: ['@M10 21V5.5a2 2 0 0 1 4 0V21z', 'M10 21V5.5a2 2 0 0 1 4 0V21', 'M10 13H8a2.5 2.5 0 0 1-2.5-2.5V8', 'M14 15.5h2a2.5 2.5 0 0 0 2.5-2.5V10', 'M6.5 21h11'],
  mushroom: ['@M3.5 12a8.5 8.5 0 0 1 17 0z' + c(9, 8.6, 1.2) + c(14.6, 7.6, 1.4), 'M3.5 12a8.5 8.5 0 0 1 17 0z', 'M9.5 12v5.5a2.5 2.5 0 0 0 5 0V12', c(9, 8.6, 1.2), c(14.6, 7.6, 1.4)],
  wheat: ['M12 21.5V9', 'M12 9C9.3 9 8.3 6.5 8.3 4.5 11 4.5 12 6.5 12 9z', 'M12 9c2.7 0 3.7-2.5 3.7-4.5C13 4.5 12 6.5 12 9z', 'M12 14c-2.7 0-3.7-2-3.7-4 2.7 0 3.7 1.6 3.7 4z', 'M12 14c2.7 0 3.7-2 3.7-4-2.7 0-3.7 1.6-3.7 4z', 'M12 18.5c-2.7 0-3.7-2-3.7-4 2.7 0 3.7 1.6 3.7 4z', 'M12 18.5c2.7 0 3.7-2 3.7-4-2.7 0-3.7 1.6-3.7 4z'],
  drop: ['@M12 3s6.5 7 6.5 11.5a6.5 6.5 0 0 1-13 0C5.5 10 12 3 12 3z', 'M12 3s6.5 7 6.5 11.5a6.5 6.5 0 0 1-13 0C5.5 10 12 3 12 3z', 'M8.8 14.6a3.2 3.2 0 0 0 2.4 2.9'],
  flame: ['@M12 21.5c4.2 0 7-2.8 7-6.6 0-3.9-2.8-5.8-4.3-8.6-.9-1.7-.8-3.8-.8-3.8s-5.7 3.2-5.7 8.6c-.9-.9-1.4-2.4-1.4-2.4S5 11 5 14.9c0 3.8 2.8 6.6 7 6.6z', 'M12 21.5c4.2 0 7-2.8 7-6.6 0-3.9-2.8-5.8-4.3-8.6-.9-1.7-.8-3.8-.8-3.8s-5.7 3.2-5.7 8.6c-.9-.9-1.4-2.4-1.4-2.4S5 11 5 14.9c0 3.8 2.8 6.6 7 6.6z', 'M12 21.5c-1.7 0-3-1.2-3-3 0-1.9 1.6-2.9 3-5 1.4 2.1 3 3.1 3 5 0 1.8-1.3 3-3 3z'],
  snowflake: snowflake(),
  cloud: ['@M7 18.5a4.5 4.5 0 0 1-.6-9A6 6 0 0 1 17.8 8a4.3 4.3 0 0 1-.3 10.5z', 'M7 18.5a4.5 4.5 0 0 1-.6-9A6 6 0 0 1 17.8 8a4.3 4.3 0 0 1-.3 10.5z'],
  zap: ['@M13.5 2.5 4.5 13.5H12l-1.5 8 9-11H12z', 'M13.5 2.5 4.5 13.5H12l-1.5 8 9-11H12z'],
  sparkle: [
    '@M10.5 4.5c.6 4.5 1.9 5.8 6.5 6.5-4.6.7-5.9 2-6.5 6.5-.6-4.5-1.9-5.8-6.5-6.5 4.6-.7 5.9-2 6.5-6.5z',
    'M10.5 4.5c.6 4.5 1.9 5.8 6.5 6.5-4.6.7-5.9 2-6.5 6.5-.6-4.5-1.9-5.8-6.5-6.5 4.6-.7 5.9-2 6.5-6.5z',
    'M18.5 14.5c.3 1.9.8 2.4 2.5 2.7-1.7.3-2.2.8-2.5 2.7-.3-1.9-.8-2.4-2.5-2.7 1.7-.3 2.2-.8 2.5-2.7z'
  ],
  gem: ['@M7 4h10l4 5.5H3z', 'M7 4h10l4 5.5L12 20.5 3 9.5z', 'M3 9.5h18', 'M9.5 4 8.2 9.5 12 20.5l3.8-11L14.5 4'],
  heart: ['@M12 20.2s-8.5-5-8.5-11A4.7 4.7 0 0 1 12 6.4a4.7 4.7 0 0 1 8.5 2.8c0 6-8.5 11-8.5 11z', 'M12 20.2s-8.5-5-8.5-11A4.7 4.7 0 0 1 12 6.4a4.7 4.7 0 0 1 8.5 2.8c0 6-8.5 11-8.5 11z'],
  skull: [
    '@M12 3a7.5 7.5 0 0 0-7.5 7.5c0 2.6 1.3 4.5 3 5.6V19a1 1 0 0 0 1 1h7a1 1 0 0 0 1-1v-2.9c1.7-1.1 3-3 3-5.6A7.5 7.5 0 0 0 12 3z' + c(9, 11, 1.7) + c(15, 11, 1.7),
    'M12 3a7.5 7.5 0 0 0-7.5 7.5c0 2.6 1.3 4.5 3 5.6V19a1 1 0 0 0 1 1h7a1 1 0 0 0 1-1v-2.9c1.7-1.1 3-3 3-5.6A7.5 7.5 0 0 0 12 3z',
    c(9, 11, 1.7), c(15, 11, 1.7), 'M10.5 17v3', 'M13.5 17v3'
  ],
  sword: ['@M20.5 3.5v3.2L10.6 16.6l-3.2-3.2L17.3 3.5z', 'M20.5 3.5v3.2L10.6 16.6l-3.2-3.2L17.3 3.5z', 'M6.3 12.3l5.4 5.4', 'M8.4 15.6 5 19', c(4.2, 19.8, 1)],
  pickaxe: ['@M10.2 3.6Q19.8 4.2 20.4 13.8L10.2 3.6z', 'M10.2 3.6Q19.8 4.2 20.4 13.8L10.2 3.6z', 'M3.5 20.5 15.3 8.7'],
  portal: ['@M12 3c4 0 6.5 4 6.5 9s-2.5 9-6.5 9-6.5-4-6.5-9S8 3 12 3z', 'M12 3c4 0 6.5 4 6.5 9s-2.5 9-6.5 9-6.5-4-6.5-9S8 3 12 3z', 'M12 8c2.1 0 3.2 1.7 3.2 3.9 0 2.1-1.4 3.8-3.2 3.8-1.5 0-2.5-1.1-2.5-2.4 0-1.2.9-2 1.9-2 .9 0 1.5.6 1.5 1.4'],
  chest: ['@M3.5 10h17v9.5a1 1 0 0 1-1 1h-15a1 1 0 0 1-1-1z', 'M3.5 10h17v9.5a1 1 0 0 1-1 1h-15a1 1 0 0 1-1-1z', 'M3.5 10V7.5a3 3 0 0 1 3-3h11a3 3 0 0 1 3 3V10', 'M10.5 8.8h3v3.4h-3z'],
  treasure: [
    '@M3.5 12h17v7.5a1 1 0 0 1-1 1h-15a1 1 0 0 1-1-1z',
    'M3.5 12h17v7.5a1 1 0 0 1-1 1h-15a1 1 0 0 1-1-1z', 'M3.5 12a8.5 4.5 0 0 1 17 0', 'M10.5 11h3v3.5h-3z',
    'M18.5 2.5l.6 1.4 1.4.6-1.4.6-.6 1.4-.6-1.4-1.4-.6 1.4-.6z', 'M5.5 3.5l.4 1 1 .4-1 .4-.4 1-.4-1-1-.4 1-.4z'
  ],
  box: ['@M3 7.5l9 4.5v9l-9-4.5z', 'M21 7.5 12 3 3 7.5v9L12 21l9-4.5z', 'M3 7.5l9 4.5 9-4.5', 'M12 12v9'],
  anchor: [c(12, 5, 2), 'M12 7v14', 'M4.5 13a7.5 7.5 0 0 0 15 0', 'M3 13h3', 'M18 13h3', 'M8.5 10.5h7'],
  fish: ['@M5 12c2-3.4 5.2-5.5 8.8-5.5 3.5 0 6.2 2.3 7.4 5.5-1.2 3.2-3.9 5.5-7.4 5.5-3.6 0-6.8-2.1-8.8-5.5z', 'M5 12c2-3.4 5.2-5.5 8.8-5.5 3.5 0 6.2 2.3 7.4 5.5-1.2 3.2-3.9 5.5-7.4 5.5-3.6 0-6.8-2.1-8.8-5.5z', 'M5 12 2.5 8.5v7z', 'M11 8.9c.9 2 .9 4.2 0 6.2', 'M16.8 10.9v.1'],
};

/** Curated icons offered in the editor's point-marker icon picker. */
export const MARKER_ICONS: string[] = [
  'pin', 'star', 'flag', 'home', 'castle', 'tower', 'shield', 'banner',
  'mountain', 'tree', 'drop', 'flame', 'volcano', 'snowflake', 'cactus', 'mushroom',
  'compass', 'target', 'crosshair', 'sparkle', 'gem', 'treasure', 'chest', 'box',
  'sword', 'pickaxe', 'skull', 'heart', 'portal', 'gate', 'bridge', 'tent',
  'bed', 'wheat', 'fish', 'anchor', 'road', 'map', 'waypoint', 'zap'
];

/** Stroke width of large DOM icons, in grid units. */
export const ICON_STROKE = 1.75;
/** Opacity of the tint layer. */
export const ICON_TINT = 0.24;
/** Thinnest stroke on screen, in CSS px: thinner lines break up on 1x displays. */
const MIN_STROKE_PX = 1.5;
/** Smallest icon that gets the tint layer; below it the tint smudges the outline. */
const TINT_MIN_PX = 20;

/**
 * Rendered size, stroke (grid units) and tint for a requested icon size. Small sizes are rounded
 * to even pixels so icons centre on whole pixels in even-sized buttons, and their strokes are
 * kept at least {@link MIN_STROKE_PX} on screen so lines cover whole pixels instead of smearing.
 */
export function iconMetrics(size: number): { px: number; stroke: number; tint: boolean } {
  let px = Number.isFinite(+size) ? Math.min(256, Math.max(1, +size)) : 18;
  if (px < 32) px = Math.max(2, Math.round(px / 2) * 2);
  const strokePx = Math.max(MIN_STROKE_PX, px * ICON_STROKE / 24);
  return { px, stroke: Math.round(strokePx * 24 / px * 100) / 100, tint: px >= TINT_MIN_PX };
}

export function iconSvg(name: string, size = 18, cls = ''): string {
  // Names and sizes can come from plugin/editor data: own keys only, numeric size only.
  const paths = hasIcon(name) ? ICON_PATHS[name] : ICON_PATHS.pin;
  const { px, stroke, tint } = iconMetrics(size);
  let d = '';
  for (const p of paths) {
    if (p.charCodeAt(0) !== 64 /* @ */) d += `<path d="${p}"/>`;
    else if (tint) d += `<path d="${p.slice(1)}" fill="currentColor" fill-opacity="${ICON_TINT}" fill-rule="evenodd" stroke="none"/>`;
  }
  cls = cls.replace(/[^\w -]/g, '');
  return `<svg class="icon ${cls}" width="${px}" height="${px}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="${stroke}" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${d}</svg>`;
}

/** Canvas paths of an icon: the tint layer (fill even-odd) and the strokes. */
export interface IconPaths { fill: Path2D[]; stroke: Path2D[] }

const path2dCache = new Map<string, IconPaths>();
export function iconPaths2D(name: string): IconPaths {
  let hit = path2dCache.get(name);
  if (!hit) {
    hit = { fill: [], stroke: [] };
    for (const d of hasIcon(name) ? ICON_PATHS[name] : ICON_PATHS.pin) {
      if (d.charCodeAt(0) === 64) hit.fill.push(new Path2D(d.slice(1)));
      else hit.stroke.push(new Path2D(d));
    }
    path2dCache.set(name, hit);
  }
  return hit;
}

/**
 * Draws an icon on a canvas whose transform maps the 24×24 grid. Uses the current `strokeStyle`
 * for both layers; the tint is drawn at `tint` × the current alpha.
 */
export function drawIcon(ctx: CanvasRenderingContext2D, name: string, tint = 0.28): void {
  const { fill, stroke } = iconPaths2D(name);
  if (fill.length) {
    const a = ctx.globalAlpha;
    ctx.globalAlpha = a * tint;
    ctx.fillStyle = ctx.strokeStyle;
    for (const p of fill) ctx.fill(p, 'evenodd');
    ctx.globalAlpha = a;
  }
  for (const p of stroke) ctx.stroke(p);
}

export function hasIcon(name: string): boolean { return typeof name === 'string' && Object.prototype.hasOwnProperty.call(ICON_PATHS, name); }
