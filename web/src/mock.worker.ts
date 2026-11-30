/// <reference lib="webworker" />
// Dev-only mock terrain: procedural biome-ish tiles rendered off-thread.
import { heightAt, moistureAt, worldSeed, SEA_LEVEL, type WorldSeed } from './noise';

interface Job { id: number; world: string; lod: number; tx: number; tz: number; kind?: 'color' | 'height' }

const SIZE = 512;
const MIN_Y = -64;

function hash2(x: number, z: number, seed: number): number {
  let h = seed ^ Math.imul(x, 374761393) ^ Math.imul(z, 668265263);
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}

function render(job: Job): ArrayBuffer {
  const w = worldSeed(job.world);
  const step = Math.pow(2, job.lod);
  const baseX = job.tx * SIZE * step, baseZ = job.tz * SIZE * step;
  const out = new Uint8ClampedArray(SIZE * SIZE * 4);
  const north = new Float64Array(SIZE);

  for (let pz = 0; pz < SIZE; pz++) {
    const wz = baseZ + pz * step;
    for (let px = 0; px < SIZE; px++) {
      const wx = baseX + px * step;
      const h = heightAt(wx, wz, w);
      const hn = pz === 0 ? heightAt(wx, wz - step, w) : north[px];
      north[px] = h;
      const i = (pz * SIZE + px) * 4;
      let r = 0, g = 0, b = 0, a = 255;

      if (w.kind === 'overworld') {
        colorOverworld(wx, wz, h, w, out, i);
        r = out[i]; g = out[i + 1]; b = out[i + 2];
      } else if (w.kind === 'nether') {
        colorNether(wx, wz, h, w, out, i);
        r = out[i]; g = out[i + 1]; b = out[i + 2];
      } else {
        if (h < 40) { out[i + 3] = 0; continue; }
        const t = Math.min(1, (h - 40) / 60);
        const j = (hash2(wx | 0, wz | 0, 7) - 0.5) * 14;
        r = 214 + t * 10 + j; g = 216 + t * 8 + j; b = 158 + t * 20 + j * 0.6;
      }

      // Squaremap-style north-neighbour shading.
      const diff = hn - h;
      const shade = Math.max(0.66, Math.min(1.36, 1 + diff * (0.09 / Math.max(1, step * 0.5))));
      out[i] = r * shade; out[i + 1] = g * shade; out[i + 2] = b * shade; out[i + 3] = a;
    }
  }
  return out.buffer;
}

function colorOverworld(wx: number, wz: number, h: number, w: WorldSeed, out: Uint8ClampedArray, i: number): void {
  const j = (hash2(wx | 0, wz | 0, 3) - 0.5) * 12;
  if (h < SEA_LEVEL) {
    const depth = Math.min(1, (SEA_LEVEL - h) / 22);
    const shallow = Math.max(0, 1 - (SEA_LEVEL - h) / 4);
    out[i] = 24 - depth * 4 + shallow * 44 + j * 0.4;
    out[i + 1] = 62 - depth * 10 + shallow * 74 + j * 0.4;
    out[i + 2] = 140 - depth * 12 + shallow * 66 + j * 0.5;
    return;
  }
  if (h < SEA_LEVEL + 3) {
    out[i] = 219 + j; out[i + 1] = 211 + j; out[i + 2] = 160 + j;
    return;
  }
  const m = moistureAt(wx, wz, w);
  if (h > 108) { out[i] = 240 + j * 0.5; out[i + 1] = 244 + j * 0.5; out[i + 2] = 248 + j * 0.5; return; }
  if (h > 94) {
    const alt = (h - 94) * 1.1;
    out[i] = 122 + alt + j; out[i + 1] = 122 + alt * 0.95 + j; out[i + 2] = 128 + alt * 0.85 + j;
    return;
  }
  if (m < 0.36 && h < 84) { out[i] = 202 + j; out[i + 1] = 184 + j; out[i + 2] = 122 + j; return; }
  // Grass: moisture blends plains → forest; canopy noise adds texture.
  const canopy = hash2((wx / 7) | 0, (wz / 7) | 0, 11) > 0.72 && m > 0.52 ? 1 : 0;
  const t = Math.min(1, Math.max(0, (m - 0.36) / 0.4));
  out[i] = 145 - t * 42 - canopy * 26 + j;
  out[i + 1] = 189 - t * 44 - canopy * 30 + j;
  out[i + 2] = 89 - t * 22 - canopy * 16 + j;
}

function colorNether(wx: number, wz: number, h: number, w: WorldSeed, out: Uint8ClampedArray, i: number): void {
  const j = (hash2(wx | 0, wz | 0, 5) - 0.5) * 20;
  if (h < 50) {
    const glow = 0.75 + hash2((wx / 9) | 0, (wz / 9) | 0, 9) * 0.25;
    out[i] = 255 * glow; out[i + 1] = (120 + glow * 60); out[i + 2] = 28;
    return;
  }
  const m = moistureAt(wx, wz, w);
  if (m < 0.38) { out[i] = 96 + j; out[i + 1] = 74 + j; out[i + 2] = 62 + j; return; }
  const vein = hash2((wx / 5) | 0, (wz / 5) | 0, 13) > 0.9;
  out[i] = 118 + j + (vein ? 40 : 0);
  out[i + 1] = 46 + j * 0.6 + (vein ? 20 : 0);
  out[i + 2] = 46 + j * 0.6;
}

/** Height samples through the same noise field: v = round(h) − min_y + 1, 0 = void. */
function renderHeight(job: Job): ArrayBuffer {
  const w = worldSeed(job.world);
  const step = Math.pow(2, job.lod);
  const baseX = job.tx * SIZE * step, baseZ = job.tz * SIZE * step;
  const out = new Uint16Array(SIZE * SIZE);
  for (let pz = 0; pz < SIZE; pz++) {
    const wz = baseZ + pz * step;
    for (let px = 0; px < SIZE; px++) {
      const wx = baseX + px * step;
      const h = heightAt(wx, wz, w);
      if (w.kind === 'end' && h < 40) continue; // void → 0
      out[pz * SIZE + px] = Math.max(1, Math.round(h) - MIN_Y + 1);
    }
  }
  return out.buffer;
}

self.onmessage = (ev: MessageEvent<Job>) => {
  const job = ev.data;
  const buffer = job.kind === 'height' ? renderHeight(job) : render(job);
  (self as unknown as Worker).postMessage({ id: job.id, buffer }, [buffer]);
};