// Sun model shared by the hillshade, the 3D sky and the terrain dock.
// Azimuth: 0° = north, 90° = east. Elevation: degrees above the horizon.

export interface SunState { az: number; el: number; night: number }

/** Minecraft day ticks → sun (or moon) position. Day 0..12000, night 12000..24000. */
export function sunFromTicks(ticks: number): SunState {
  const t = ((ticks % 24000) + 24000) % 24000;
  const day = t < 12000;
  const p = day ? t / 12000 : (t - 12000) / 12000;
  const az = (day ? 90 + p * 180 : 270 + p * 180) % 360;
  const el = Math.sin(p * Math.PI) * (day ? 65 : 45);
  // Smooth night blend across dusk/dawn (±1200 ticks around the boundaries).
  let night: number;
  if (t >= 12000 && t < 13200) night = (t - 12000) / 1200;
  else if (t >= 13200 && t < 22800) night = 1;
  else if (t >= 22800) night = 1 - (t - 22800) / 1200;
  else night = 0;
  return { az, el: Math.max(4, el), night };
}

/** Unit vector toward the light. World axes: +x east, +y up, +z south. */
export function sunDir(azDeg: number, elDeg: number): [number, number, number] {
  const az = azDeg * Math.PI / 180, el = elDeg * Math.PI / 180;
  const ce = Math.cos(el);
  return [Math.sin(az) * ce, Math.sin(el), -Math.cos(az) * ce];
}

export interface SkyState {
  top: [number, number, number];
  horizon: [number, number, number];
  light: [number, number, number];
  ambient: number;
  night: number;
}

const mix3 = (a: [number, number, number], b: [number, number, number], t: number): [number, number, number] =>
  [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];

/** Sky gradient + light colour for a sun elevation and night factor. */
export function skyForSun(elDeg: number, night: number): SkyState {
  const twilight = Math.max(0, 1 - elDeg / 20) * (1 - night);
  let top: [number, number, number] = [0.16, 0.38, 0.70];
  let hor: [number, number, number] = [0.66, 0.82, 0.94];
  let light: [number, number, number] = [0.92, 0.88, 0.78];
  if (twilight > 0) {
    hor = mix3(hor, [0.98, 0.55, 0.28], twilight * 0.85);
    top = mix3(top, [0.30, 0.26, 0.48], twilight * 0.6);
    light = mix3(light, [1.05, 0.58, 0.32], twilight * 0.8);
  }
  if (night > 0) {
    top = mix3(top, [0.012, 0.025, 0.07], night);
    hor = mix3(hor, [0.05, 0.08, 0.16], night);
    light = mix3(light, [0.30, 0.40, 0.68], night);
  }
  const ambient = 0.55 - night * 0.24;
  const k = 1 - night * 0.68;
  return { top, horizon: hor, light: [light[0] * k, light[1] * k, light[2] * k], ambient, night };
}