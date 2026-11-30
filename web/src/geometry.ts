// Shared geometry: areas, perimeters, snapping and shape interrogation.
// Used by the editor, the measure tool and the marker overlay.
import type { Marker, Pos } from './types';
import { clamp } from './util';

export function pointInRing(x: number, z: number, ring: Pos[]): boolean {
  let inside = false;
  for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
    const a = ring[i], b = ring[j];
    if ((a.z > z) !== (b.z > z) && x < ((b.x - a.x) * (z - a.z)) / (b.z - a.z) + a.x) inside = !inside;
  }
  return inside;
}

export function distToSegment(x: number, z: number, a: Pos, b: Pos): number {
  const p = closestOnSegment(x, z, a, b);
  return Math.hypot(x - p.x, z - p.z);
}

export function closestOnSegment(x: number, z: number, a: Pos, b: Pos): Pos {
  const dx = b.x - a.x, dz = b.z - a.z;
  const l2 = dx * dx + dz * dz;
  if (l2 === 0) return { x: a.x, z: a.z };
  const t = clamp(((x - a.x) * dx + (z - a.z) * dz) / l2, 0, 1);
  return { x: a.x + t * dx, z: a.z + t * dz };
}

/** Signed shoelace area of a ring (positive = counter-clockwise in x/z). */
export function ringSignedArea(ring: Pos[]): number {
  let a = 0;
  for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
    a += (ring[j].x + ring[i].x) * (ring[j].z - ring[i].z);
  }
  return a / 2;
}

export function ringArea(ring: Pos[]): number { return Math.abs(ringSignedArea(ring)); }

export function ringPerimeter(ring: Pos[], closed: boolean): number {
  let p = 0;
  for (let i = 0; i < ring.length - 1; i++) p += Math.hypot(ring[i + 1].x - ring[i].x, ring[i + 1].z - ring[i].z);
  if (closed && ring.length > 2) p += Math.hypot(ring[0].x - ring[ring.length - 1].x, ring[0].z - ring[ring.length - 1].z);
  return p;
}

export function polygonArea(points: Pos[], holes?: Pos[][]): number {
  let a = ringArea(points);
  if (holes) for (const h of holes) a -= ringArea(h);
  return Math.max(0, a);
}

/** Area in blocks² for any closed shape (0 for points/polylines). */
export function shapeArea(m: Marker): number {
  if (m.type === 'polygon' && m.points) return polygonArea(m.points, m.holes);
  if (m.type === 'rect' && m.min && m.max) return Math.abs((m.max.x - m.min.x) * (m.max.z - m.min.z));
  if (m.type === 'circle' && m.center) return Math.PI * (m.radius ?? 0) ** 2;
  return 0;
}

/** Perimeter / length in blocks. */
export function shapePerimeter(m: Marker): number {
  if (m.type === 'polygon' && m.points) {
    let p = ringPerimeter(m.points, true);
    if (m.holes) for (const h of m.holes) p += ringPerimeter(h, true);
    return p;
  }
  if (m.type === 'polyline' && m.points) return ringPerimeter(m.points, false);
  if (m.type === 'rect' && m.min && m.max) return 2 * (Math.abs(m.max.x - m.min.x) + Math.abs(m.max.z - m.min.z));
  if (m.type === 'circle' && m.center) return 2 * Math.PI * (m.radius ?? 0);
  return 0;
}

export function shapeCentroid(m: Marker): Pos {
  if (m.type === 'point' && m.pos) return m.pos;
  if (m.type === 'circle' && m.center) return m.center;
  if (m.type === 'rect' && m.min && m.max) return { x: (m.min.x + m.max.x) / 2, z: (m.min.z + m.max.z) / 2 };
  const pts = m.points;
  if (pts && pts.length) {
    // Area-weighted centroid for closed rings; mean for open lines.
    if (m.type === 'polygon' && pts.length > 2) {
      let a = 0, cx = 0, cz = 0;
      for (let i = 0, j = pts.length - 1; i < pts.length; j = i++) {
        const f = pts[j].x * pts[i].z - pts[i].x * pts[j].z;
        a += f; cx += (pts[j].x + pts[i].x) * f; cz += (pts[j].z + pts[i].z) * f;
      }
      if (Math.abs(a) > 1e-9) { a *= 0.5; return { x: cx / (6 * a), z: cz / (6 * a) }; }
    }
    let x = 0, z = 0;
    for (const p of pts) { x += p.x; z += p.z; }
    return { x: x / pts.length, z: z / pts.length };
  }
  return { x: 0, z: 0 };
}

export function shapeBBox(m: Marker): [number, number, number, number] {
  let minX = Infinity, minZ = Infinity, maxX = -Infinity, maxZ = -Infinity;
  const eat = (p: Pos) => {
    if (p.x < minX) minX = p.x; if (p.x > maxX) maxX = p.x;
    if (p.z < minZ) minZ = p.z; if (p.z > maxZ) maxZ = p.z;
  };
  if (m.type === 'point' && m.pos) eat(m.pos);
  else if (m.type === 'circle' && m.center) {
    const r = m.radius ?? 0;
    minX = m.center.x - r; maxX = m.center.x + r; minZ = m.center.z - r; maxZ = m.center.z + r;
  } else if (m.type === 'rect' && m.min && m.max) { eat(m.min); eat(m.max); }
  else if (m.points) { for (const p of m.points) eat(p); if (m.holes) for (const h of m.holes) for (const p of h) eat(p); }
  if (!Number.isFinite(minX)) return [0, 0, 0, 0];
  return [minX, minZ, maxX, maxZ];
}

/** Every editable vertex of a shape (outer ring + holes), in order. */
export function markerVertices(m: Marker): Pos[] {
  if (m.type === 'point' && m.pos) return [m.pos];
  if (m.type === 'circle' && m.center) return [m.center];
  if (m.type === 'rect' && m.min && m.max) return [m.min, { x: m.max.x, z: m.min.z }, m.max, { x: m.min.x, z: m.max.z }];
  const out: Pos[] = [];
  if (m.points) out.push(...m.points);
  if (m.holes) for (const h of m.holes) out.push(...h);
  return out;
}

export interface SnapTarget { vertices: Pos[]; edges: [Pos, Pos][]; circle: { center: Pos; radius: number } | null }

export function snapTargets(m: Marker): SnapTarget {
  const t: SnapTarget = { vertices: [], edges: [], circle: null };
  if (m.type === 'point' && m.pos) { t.vertices = [m.pos]; return t; }
  if (m.type === 'circle' && m.center) { t.circle = { center: m.center, radius: m.radius ?? 0 }; t.vertices = [m.center]; return t; }
  if (m.type === 'rect' && m.min && m.max) {
    const a = m.min, b = { x: m.max.x, z: m.min.z }, c = m.max, d = { x: m.min.x, z: m.max.z };
    t.vertices = [a, b, c, d]; t.edges = [[a, b], [b, c], [c, d], [d, a]]; return t;
  }
  const rings: Pos[][] = [];
  if (m.points) rings.push(m.points);
  if (m.holes) rings.push(...m.holes);
  const closed = m.type === 'polygon';
  for (const r of rings) {
    t.vertices.push(...r);
    for (let i = 0; i < r.length - 1; i++) t.edges.push([r[i], r[i + 1]]);
    if (closed && r.length > 2) t.edges.push([r[r.length - 1], r[0]]);
  }
  return t;
}

export interface SnapHit { pos: Pos; kind: 'vertex' | 'edge' | 'circle'; markerId: string }

/**
 * Snap a world point to the nearest vertex or edge of any candidate shape.
 * `tol` is in world blocks. Returns the closest hit within tolerance, or null.
 */
export function findSnap(markers: Marker[], wx: number, wz: number, tol: number, excludeId?: string): SnapHit | null {
  let best: SnapHit | null = null;
  let bestD = tol;
  for (const m of markers) {
    if (m.id === excludeId) continue;
    const t = snapTargets(m);
    for (const v of t.vertices) {
      const d = Math.hypot(v.x - wx, v.z - wz);
      if (d < bestD) { bestD = d; best = { pos: { x: v.x, z: v.z }, kind: 'vertex', markerId: m.id }; }
    }
    for (const [a, b] of t.edges) {
      const p = closestOnSegment(wx, wz, a, b);
      const d = Math.hypot(p.x - wx, p.z - wz);
      if (d < bestD) { bestD = d; best = { pos: p, kind: 'edge', markerId: m.id }; }
    }
    if (t.circle) {
      const { center, radius } = t.circle;
      const dx = wx - center.x, dz = wz - center.z;
      const len = Math.hypot(dx, dz) || 1;
      const p = { x: center.x + (dx / len) * radius, z: center.z + (dz / len) * radius };
      const d = Math.abs(len - radius);
      if (d < bestD) { bestD = d; best = { pos: p, kind: 'circle', markerId: m.id }; }
    }
  }
  return best;
}

/** Format an area in blocks² with sensible units (blocks², then km² for huge areas). */
export function formatArea(a: number): string {
  if (a >= 1e6) return `${(a / 1e6).toFixed(2)} km²`;
  if (a >= 10000) return `${Math.round(a).toLocaleString('en-US')} blocks²`;
  return `${a.toFixed(a < 100 ? 1 : 0)} blocks²`;
}

export function formatLength(l: number): string {
  if (l >= 1000) return `${(l / 1000).toFixed(2)} km`;
  return `${l.toFixed(l < 100 ? 1 : 0)} blocks`;
}