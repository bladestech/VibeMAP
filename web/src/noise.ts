// Shared procedural terrain field: used by the mock tile worker and by mock data
// placement so markers/players sit on plausible ground. Deterministic per world seed.

export const SEA_LEVEL = 62;

function hash2(x: number, z: number, seed: number): number {
  let h = seed ^ Math.imul(x, 374761393) ^ Math.imul(z, 668265263);
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}

function smooth(t: number): number { return t * t * (3 - 2 * t); }

export function valueNoise(x: number, z: number, seed: number): number {
  const xi = Math.floor(x), zi = Math.floor(z);
  const xf = x - xi, zf = z - zi;
  const a = hash2(xi, zi, seed), b = hash2(xi + 1, zi, seed);
  const c = hash2(xi, zi + 1, seed), d = hash2(xi + 1, zi + 1, seed);
  const u = smooth(xf), v = smooth(zf);
  return a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v;
}

export function fbm(x: number, z: number, seed: number, octaves: number): number {
  let sum = 0, amp = 0.5, freq = 1, norm = 0;
  for (let i = 0; i < octaves; i++) {
    sum += valueNoise(x * freq, z * freq, seed + i * 1013) * amp;
    norm += amp; amp *= 0.5; freq *= 2.03;
  }
  return sum / norm;
}

export interface WorldSeed { seed: number; kind: 'overworld' | 'nether' | 'end' }

export function worldSeed(world: string): WorldSeed {
  if (world.includes('nether')) return { seed: 91721, kind: 'nether' };
  if (world.includes('end')) return { seed: 55107, kind: 'end' };
  return { seed: 1337, kind: 'overworld' };
}

/** Surface height in blocks for a world column. */
export function heightAt(x: number, z: number, w: WorldSeed): number {
  const continent = fbm(x / 2600, z / 2600, w.seed, 4);
  const hills = fbm(x / 340, z / 340, w.seed + 77, 5);
  const detail = fbm(x / 64, z / 64, w.seed + 191, 3);
  const ridge = Math.abs(fbm(x / 900, z / 900, w.seed + 313, 4) - 0.5) * 2;
  if (w.kind === 'nether') {
    const h = 16 + continent * 64 + hills * 22 + detail * 6;
    return h;
  }
  if (w.kind === 'end') {
    const island = fbm(x / 1500, z / 1500, w.seed, 4);
    const base = island > 0.52 ? 58 + (island - 0.52) * 160 + hills * 10 : 8;
    return base + detail * 3;
  }
  let h = 8 + continent * 90 + hills * 22 + detail * 4 + (1 - ridge) * 8;
  // Carve a river-ish valley through the map for character.
  const river = Math.abs(fbm(x / 1800 + 40, z / 1800, w.seed + 999, 3) - 0.5);
  if (river < 0.012) h = Math.min(h, SEA_LEVEL - 3 + river * 200);
  return h;
}

export function moistureAt(x: number, z: number, w: WorldSeed): number {
  return fbm(x / 1400 + 90, z / 1400 - 40, w.seed + 4242, 3);
}

export function isLand(x: number, z: number, w: WorldSeed): boolean {
  if (w.kind === 'end') return heightAt(x, z, w) > 40;
  if (w.kind === 'nether') return heightAt(x, z, w) > 50;
  return heightAt(x, z, w) > SEA_LEVEL + 1;
}