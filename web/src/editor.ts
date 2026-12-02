import type { Camera } from './camera';
import type { MarkerOverlay } from './overlay';
import type { EditorApi } from './api';
import type { Layer, Marker, MarkerOp, Pos, Style, EditorOpsResult, EditorWidget } from './types';
import { clamp, uid, cssVar, parseColor, rgba } from './util';
import {
  findSnap, shapeArea, shapePerimeter, shapeCentroid, markerVertices, snapTargets,
  formatArea, formatLength, type SnapHit
} from './geometry';
import { toast } from './ui';

export type Tool = 'select' | 'polygon' | 'hole' | 'polyline' | 'circle' | 'rect' | 'point';

export interface EditorHost {
  world(): string;
  layers(): Layer[];
  markers(): Marker[];
  visibleMarkers(): Marker[];
  cam: Camera;
  overlay: MarkerOverlay;
  editorApi(): EditorApi | null;
  /** Optimistic local application of ops (replaces object references). */
  applyOps(ops: MarkerOp[]): void;
  /** Rebuild visible items (data changed). */
  refresh(): void;
  /** Repaint overlay without rebuilding items (cursor / snap / selection). */
  invalidate(): void;
  /** Working geometry shown in place of a marker while dragging. */
  previewFor(m: Marker): Marker | null;
  openSheet(marker: Marker | null): void;
  stateChanged(): void;
  pulse(pos: Pos): void;
}

interface RingDraft { kind: 'ring'; tool: 'polygon' | 'polyline' | 'hole'; points: Pos[]; cursor: Pos; holeTarget?: string }
interface CircleDraft { kind: 'circle'; center: Pos; cursor: Pos }
interface RectDraft { kind: 'rect'; a: Pos; b: Pos }
type Draft = RingDraft | CircleDraft | RectDraft;

type Drag =
  | { kind: 'vertex'; id: string; index: number; ring: 'outer' | number; start: Marker; moved: boolean }
  | { kind: 'insert'; id: string; index: number; ring: 'outer' | number; start: Marker; moved: boolean }
  | { kind: 'move'; id: string; start: Marker; origin: Pos; cursor: Pos; moved: boolean }
  | { kind: 'radius'; id: string; start: Marker; moved: boolean };

interface UndoEntry { undo: MarkerOp[]; redo: MarkerOp[]; label: string }

const clone = <T,>(v: T): T => JSON.parse(JSON.stringify(v)) as T;
const dist = (a: Pos, b: Pos) => Math.hypot(a.x - b.x, a.z - b.z);

/**
 * Admin map editor: session auth, drawing tools, vertex/edge editing, snapping,
 * per-session undo/redo and optimistic ops with rollback. Renders its handles and
 * drafts through the shared overlay's extra pass; consumes single-pointer gestures
 * through the input interceptor while wheel zoom and space/middle-drag pan still work.
 */
/** Handle hit radii in CSS px; fingers get a bigger target than a mouse. */
const COARSE = typeof matchMedia === 'function' && matchMedia('(pointer: coarse)').matches;
const VERT_HIT = COARSE ? 22 : 13;
const EDGE_HIT = COARSE ? 18 : 11;
/** Shift-drawing locks segments to multiples of this angle. */
const ANGLE_STEP = Math.PI / 4;
/** Ctrl+D copies are offset by this many blocks so the copy is visible. */
const DUP_OFFSET = 16;

export class EditorController {
  private host: EditorHost;
  session: { token: string; player: string; expires: number } | null = null;
  tool: Tool = 'select';
  activeLayerId: string | null = null;
  selectedId: string | null = null;
  snapEnabled = true;
  private altHeld = false;
  private shiftHeld = false;
  /** Id of a just-created shape whose property sheet should focus the name field. */
  focusNameFor: string | null = null;
  /** Last pointer position in world space, so a Shift press can refresh the preview. */
  private lastWorld: Pos | null = null;
  private draft: Draft | null = null;
  private drag: Drag | null = null;
  private preview: Marker | null = null;
  private snap: SnapHit | null = null;
  private hoverHandle = -1;
  private undoStack: UndoEntry[] = [];
  private redoStack: UndoEntry[] = [];
  private keyHandler: (e: KeyboardEvent) => void;
  private keyUpHandler: (e: KeyboardEvent) => void;

  constructor(host: EditorHost) {
    this.host = host;
    this.keyHandler = e => this.onKey(e);
    this.keyUpHandler = e => {
      if (e.key === 'Alt') this.altHeld = false;
      if (e.key === 'Shift') { this.shiftHeld = false; this.refreshCursor(); }
    };
    window.addEventListener('keydown', this.keyHandler, true);
    window.addEventListener('keyup', this.keyUpHandler, true);
  }

  dispose(): void {
    window.removeEventListener('keydown', this.keyHandler, true);
    window.removeEventListener('keyup', this.keyUpHandler, true);
  }

  get active(): boolean { return this.session !== null; }
  get selected(): Marker | null {
    if (!this.selectedId) return null;
    return this.host.markers().find(m => m.id === this.selectedId) ?? null;
  }
  get canUndo(): boolean { return this.undoStack.length > 0; }
  get canRedo(): boolean { return this.redoStack.length > 0; }
  get drawing(): boolean { return this.draft !== null; }

  /** Every widget with whether it is on the public map. */
  async widgetList(): Promise<EditorWidget[]> {
    const api = this.host.editorApi();
    if (!api || !this.session) return [];
    return api.widgets(this.session.token);
  }

  /** Shows or hides a widget on the public map. */
  async setWidgetVisible(id: string, visible: boolean): Promise<boolean> {
    const api = this.host.editorApi();
    if (!api || !this.session) return false;
    try {
      await api.setWidgetVisible(this.session.token, id, visible);
      return true;
    } catch (e) {
      toast(`Could not change the widget: ${(e as Error).message}`, 'x');
      return false;
    }
  }

  /** Why the last login failed, for the login dialog. */
  lastError: string | null = null;

  // ---------- session ----------
  /** `quiet` = the caller shows the error itself (the login dialog). */
  async login(token: string, quiet = false): Promise<boolean> {
    const api = this.host.editorApi();
    this.lastError = null;
    if (!api) { this.lastError = 'The editor is not enabled on this server.'; if (!quiet) toast(this.lastError, 'x'); return false; }
    try {
      const r = await api.login(token.trim());
      this.session = { token: r.session, player: r.player, expires: r.expires_at };
      try { sessionStorage.setItem('vibemap.editor', JSON.stringify(this.session)); } catch { /* private */ }
      this.ensureActiveLayer();
      this.host.stateChanged();
      toast(`Editing as ${r.player}`, 'edit');
      return true;
    } catch (e) {
      const msg = (e as Error).message;
      this.lastError = /expired|invalid/i.test(msg)
        ? 'That code is wrong, already used or expired. Run /vibemap editor for a new one.'
        : /too many/i.test(msg) ? 'Too many failed logins. Wait a minute and try again.' : `Login failed: ${msg}`;
      if (!quiet) toast(this.lastError, 'x');
      return false;
    }
  }

  /** Restore a saved session on boot (validates with /me). */
  async restore(): Promise<void> {
    const api = this.host.editorApi();
    if (!api) return;
    let saved: { token: string; player: string; expires: number } | null = null;
    try { saved = JSON.parse(sessionStorage.getItem('vibemap.editor') ?? 'null'); } catch { saved = null; }
    if (!saved || !saved.token) return;
    if (saved.expires * 1000 < Date.now()) { this.clearSession(); return; }
    try {
      const me = await api.me(saved.token);
      this.session = { token: saved.token, player: me.player, expires: me.expires_at };
      this.ensureActiveLayer();
      this.host.stateChanged();
    } catch { this.clearSession(); }
  }

  async logout(): Promise<void> {
    const api = this.host.editorApi();
    const token = this.session?.token;
    this.cancelDraft();
    this.drag = null; this.preview = null;
    this.clearSession();
    this.selectedId = null;
    this.host.openSheet(null);
    this.host.refresh();
    this.host.stateChanged();
    if (api && token) { try { await api.logout(token); } catch { /* best effort */ } }
    toast('Left the editor', 'logout');
  }

  private clearSession(): void {
    this.session = null;
    this.undoStack = []; this.redoStack = [];
    try { sessionStorage.removeItem('vibemap.editor'); } catch { /* private */ }
  }

  /** Pick a sensible default editor layer for new shapes. */
  ensureActiveLayer(): void {
    const editable = this.host.layers().filter(l => l.owner === 'editor' && l.world === this.host.world());
    if (this.activeLayerId && editable.some(l => l.id === this.activeLayerId)) return;
    this.activeLayerId = editable.length ? editable[editable.length - 1].id : null;
  }

  setActiveLayer(id: string | null): void {
    this.activeLayerId = id;
    this.host.stateChanged();
  }

  // ---------- tools ----------
  setTool(t: Tool): void {
    if (this.tool === t) return;
    this.cancelDraft();
    this.tool = t;
    if (t !== 'select') { this.selectedId = null; this.host.openSheet(null); }
    this.host.invalidate();
    this.host.stateChanged();
  }

  toggleSnap(): void { this.snapEnabled = !this.snapEnabled; this.host.stateChanged(); }

  select(id: string | null): void {
    this.selectedId = id;
    this.host.openSheet(id ? this.selected : null);
    this.host.invalidate();
    this.host.stateChanged();
  }

  /** Called by main when the map is clicked in select mode with no gesture consumed. */
  clickSelect(sx: number, sy: number): boolean {
    if (!this.active || this.tool !== 'select') return false;
    const hit = this.host.overlay.hitTest(sx, sy, this.host.cam);
    if (hit && this.isEditable(hit)) { this.select(hit.id); return true; }
    if (hit) { this.select(null); return false; } // read-only: let popup show
    this.select(null);
    return true;
  }

  isEditable(m: Marker): boolean {
    const l = this.host.layers().find(x => x.id === m.layer);
    return !!l && l.owner === 'editor';
  }

  // ---------- gesture interceptor ----------
  down(sx: number, sy: number, e: PointerEvent): boolean {
    if (!this.active) return false;
    const cam = this.host.cam;
    const w = cam.screenToWorld(sx, sy);
    if (e.altKey) this.altHeld = true;
    this.shiftHeld = e.shiftKey;
    if (this.tool === 'select') return this.selectDown(sx, sy, w);
    if (!this.activeLayerId) { toast('Create or pick an editor layer first', 'info'); return false; }
    const p = this.placePoint(w);
    if (this.tool === 'point') { this.createPoint(p); return true; }
    if (this.tool === 'circle') { this.draft = { kind: 'circle', center: p, cursor: p }; this.host.invalidate(); return true; }
    if (this.tool === 'rect') { this.draft = { kind: 'rect', a: p, b: p }; this.host.invalidate(); return true; }
    // ring tools
    if (this.draft && this.draft.kind === 'ring') {
      const pts = this.draft.points;
      const near = (q: Pos | undefined): boolean =>
        !!q && Math.hypot(cam.worldToScreenX(q.x) - sx, cam.worldToScreenY(q.z) - sy) <= VERT_HIT;
      // Click the first corner to close an area/hole, or the last point again to end a line.
      const closes = this.draft.tool !== 'polyline' ? pts.length >= 3 && near(pts[0]) : pts.length >= 2 && near(pts[pts.length - 1]);
      if (closes) { this.finishRing(); return true; }
      pts.push(p);
      this.draft.cursor = p;
    } else {
      const holeTarget = this.tool === 'hole' ? this.selectedId ?? undefined : undefined;
      if (this.tool === 'hole' && !holeTarget) { toast('Select a polygon to cut a hole into', 'info'); return false; }
      this.draft = { kind: 'ring', tool: this.tool as 'polygon' | 'polyline' | 'hole', points: [p], cursor: p, holeTarget };
    }
    this.host.invalidate();
    this.host.stateChanged();
    return true;
  }

  /** Point and corner tools place on a click; dragging pans the map instead. */
  wantsTap(): boolean {
    return this.active && (this.tool === 'point' || this.tool === 'polygon' || this.tool === 'polyline' || this.tool === 'hole');
  }

  tap(sx: number, sy: number, e: PointerEvent): boolean {
    return this.down(sx, sy, e);
  }

  move(sx: number, sy: number, e: PointerEvent): void {
    if (!this.active) return;
    const cam = this.host.cam;
    const w = cam.screenToWorld(sx, sy);
    this.altHeld = e.altKey;
    this.shiftHeld = e.shiftKey;
    this.lastWorld = w;
    if (this.tool !== 'select') document.querySelector('.map')?.classList.remove('handle-hover');
    if (this.drag) { this.dragMove(w); return; }
    if (this.draft) {
      const p = this.placePoint(w);
      if (this.draft.kind === 'ring') this.draft.cursor = p;
      else if (this.draft.kind === 'circle') this.draft.cursor = p;
      else this.draft.b = p;
      this.snap = this.snapEnabled && !this.altHeld ? findSnap(this.snapCandidates(), w.x, w.z, 11 / cam.scale, undefined) : null;
      this.host.invalidate();
      return;
    }
    if (this.tool === 'select') {
      this.hoverHandle = this.handleAt(sx, sy);
      document.querySelector('.map')?.classList.toggle('handle-hover', this.hoverHandle >= 0);
      this.snap = null;
      this.host.invalidate();
      return;
    }
    this.snap = this.snapEnabled && !this.altHeld ? findSnap(this.snapCandidates(), w.x, w.z, 11 / cam.scale) : null;
    this.host.invalidate();
  }

  up(sx: number, sy: number, _e: PointerEvent): void {
    if (!this.active) return;
    const cam = this.host.cam;
    const w = cam.screenToWorld(sx, sy);
    if (this.drag) { this.dragEnd(); return; }
    if (this.draft) {
      if (this.draft.kind === 'circle') {
        const r = dist(this.draft.center, this.placePoint(w));
        if (r > 0.5) this.commitCircle(this.draft.center, r);
        this.draft = null; this.host.invalidate(); this.host.stateChanged();
      } else if (this.draft.kind === 'rect') {
        const b = this.placePoint(w);
        const a = this.draft.a;
        if (Math.abs(a.x - b.x) > 0.5 && Math.abs(a.z - b.z) > 0.5) this.commitRect(a, b);
        this.draft = null; this.host.invalidate(); this.host.stateChanged();
      }
      // ring drafts stay open until double-click / Enter
    }
  }

  dbl(sx: number, sy: number): boolean {
    if (!this.active) return false;
    if (this.draft && this.draft.kind === 'ring') { this.finishRing(); return true; }
    if (this.tool === 'select') {
      const hit = this.host.overlay.hitTest(sx, sy, this.host.cam);
      if (hit && this.isEditable(hit)) { this.select(hit.id); return true; }
    }
    return false;
  }

  cancel(): void { this.cancelDraft(); this.drag = null; this.preview = null; this.host.refresh(); }

  private cancelDraft(): void {
    if (this.draft) { this.draft = null; this.host.invalidate(); this.host.stateChanged(); }
  }

  // ---------- placement & snapping ----------
  private snapCandidates(): Marker[] {
    return this.host.visibleMarkers().filter(m => m.type !== 'point' || m.id !== this.selectedId);
  }

  private placePoint(w: Pos): Pos {
    // Shift: lock the segment from the previous corner to 45° steps (straight borders).
    const anchor = this.shiftHeld ? this.angleAnchor() : null;
    if (anchor) {
      const dx = w.x - anchor.x, dz = w.z - anchor.z;
      const len = Math.hypot(dx, dz);
      const a = Math.round(Math.atan2(dz, dx) / ANGLE_STEP) * ANGLE_STEP;
      return { x: Math.round(anchor.x + Math.cos(a) * len), z: Math.round(anchor.z + Math.sin(a) * len) };
    }
    if (this.snapEnabled && !this.altHeld) {
      const hit = findSnap(this.snapCandidates(), w.x, w.z, 11 / this.host.cam.scale, this.drag?.id);
      // Corners snap exactly; a point projected onto an edge rounds to whole blocks.
      if (hit) return hit.kind === 'vertex' ? { x: hit.pos.x, z: hit.pos.z } : { x: Math.round(hit.pos.x), z: Math.round(hit.pos.z) };
      return { x: Math.round(w.x), z: Math.round(w.z) };
    }
    return { x: w.x, z: w.z };
  }

  /** The corner a Shift-locked segment starts from: the last placed corner while drawing,
   *  or the previous corner of the ring while dragging one. */
  private angleAnchor(): Pos | null {
    if (this.draft && this.draft.kind === 'ring') return this.draft.points[this.draft.points.length - 1] ?? null;
    const d = this.drag;
    if (d && d.kind === 'vertex') {
      const ring = this.ringOf(d.start, d.ring);
      if (ring && ring.length > 1) return ring[(d.index - 1 + ring.length) % ring.length];
    }
    return null;
  }

  // ---------- select-mode handles ----------
  private handleAt(sx: number, sy: number): number {
    const m = this.selected;
    if (!m || !this.isEditable(m)) return -1;
    const cam = this.host.cam;
    const verts = this.handleVertices(m);
    for (let i = 0; i < verts.length; i++) {
      const hx = cam.worldToScreenX(verts[i].x), hy = cam.worldToScreenY(verts[i].z);
      if (Math.hypot(hx - sx, hy - sy) <= VERT_HIT) return i;
    }
    // edge midpoints (insert) encoded as 1000 + edgeIndex
    const edges = this.handleEdges(m);
    for (let i = 0; i < edges.length; i++) {
      const mx = (edges[i][0].x + edges[i][1].x) / 2, mz = (edges[i][0].z + edges[i][1].z) / 2;
      const hx = cam.worldToScreenX(mx), hy = cam.worldToScreenY(mz);
      if (Math.hypot(hx - sx, hy - sy) <= EDGE_HIT) return 1000 + i;
    }
    return -1;
  }

  /** Ordered handle vertices with a parallel descriptor of where they live. */
  private handleVertices(m: Marker): Pos[] {
    if (m.type === 'circle' && m.center) {
      const r = m.radius ?? 0;
      return [m.center, { x: m.center.x + r, z: m.center.z }];
    }
    return markerVertices(m);
  }

  private handleEdges(m: Marker): [Pos, Pos][] {
    if (m.type === 'polygon' || m.type === 'polyline') return snapTargets(m).edges;
    if (m.type === 'rect' && m.min && m.max) return snapTargets(m).edges;
    return [];
  }

  private selectDown(sx: number, sy: number, w: Pos): boolean {
    const cam = this.host.cam;
    const sel = this.selected;
    if (sel && this.isEditable(sel)) {
      const h = this.handleAt(sx, sy);
      if (h >= 1000) {
        const edges = this.handleEdges(sel);
        const ei = h - 1000;
        if (ei < edges.length) {
          const start = clone(sel);
          const insert = this.insertVertex(sel, ei, { x: w.x, z: w.z });
          if (insert) {
            this.drag = { kind: 'insert', id: sel.id, index: insert.index, ring: insert.ring, start, moved: false };
            this.preview = insert.marker;
            this.host.refresh();
            return true;
          }
        }
      } else if (h >= 0) {
        const verts = this.handleVertices(sel);
        if (h < verts.length) {
          if (sel.type === 'circle' && h === 1) {
            this.drag = { kind: 'radius', id: sel.id, start: clone(sel), moved: false };
          } else {
            const loc = this.vertexLocation(sel, h);
            if (loc) {
              this.drag = { kind: 'vertex', id: sel.id, index: loc.index, ring: loc.ring, start: clone(sel), moved: false };
            }
          }
          if (this.drag) { this.preview = clone(sel); this.host.refresh(); return true; }
        }
      }
    }
    const hit = this.host.overlay.hitTest(sx, sy, cam);
    // Only an already-selected shape moves when dragged; otherwise the drag pans the map
    // (big areas would make panning impossible) and a click selects via clickSelect().
    if (hit && this.isEditable(hit) && hit.id === this.selectedId) {
      this.drag = { kind: 'move', id: hit.id, start: clone(hit), origin: { x: w.x, z: w.z }, cursor: { x: w.x, z: w.z }, moved: false };
      this.preview = clone(hit);
      this.host.refresh();
      return true;
    }
    return false;
  }

  /** Map a handle index to its ring + index within the marker. */
  private vertexLocation(m: Marker, handle: number): { ring: 'outer' | number; index: number } | null {
    if (m.type === 'point') return { ring: 'outer', index: 0 };
    if (m.type === 'circle') return { ring: 'outer', index: 0 };
    if (m.type === 'rect') return { ring: 'outer', index: handle };
    const outer = m.points?.length ?? 0;
    if (handle < outer) return { ring: 'outer', index: handle };
    let acc = outer;
    if (m.holes) for (let hi = 0; hi < m.holes.length; hi++) {
      const len = m.holes[hi].length;
      if (handle < acc + len) return { ring: hi, index: handle - acc };
      acc += len;
    }
    return null;
  }

  private ringOf(m: Marker, ring: 'outer' | number): Pos[] | null {
    if (ring === 'outer') return m.points ?? null;
    return m.holes?.[ring] ?? null;
  }

  private insertVertex(m: Marker, edgeIndex: number, at: Pos): { marker: Marker; index: number; ring: 'outer' | number } | null {
    const edges = this.handleEdges(m);
    if (edgeIndex >= edges.length) return null;
    const [a] = edges[edgeIndex];
    const out = clone(m);
    // find which ring + position the edge's start vertex belongs to
    if (out.type === 'rect' && out.min && out.max) {
      // rect: convert to polygon-like editing by moving the nearest corner pair — simpler: ignore insert on rect
      return null;
    }
    const rings: { ring: 'outer' | number; pts: Pos[] }[] = [];
    if (out.points) rings.push({ ring: 'outer', pts: out.points });
    if (out.holes) out.holes.forEach((h, i) => rings.push({ ring: i, pts: h }));
    for (const { ring, pts } of rings) {
      const closed = out.type === 'polygon';
      const n = pts.length;
      const lim = closed ? n : n - 1;
      for (let i = 0; i < lim; i++) {
        const p = pts[i];
        if (p.x === a.x && p.z === a.z) {
          const np = this.placePoint(at);
          pts.splice(i + 1, 0, np);
          return { marker: out, index: i + 1, ring };
        }
      }
    }
    return null;
  }

  private dragMove(w: Pos): void {
    const d = this.drag!;
    const base = clone(d.start);
    const p = this.placePoint(w);
    if (d.kind === 'move') {
      // Whole blocks, so moved shapes stay on the block grid (Alt: free).
      const free = this.altHeld || !this.snapEnabled;
      const dx = free ? w.x - d.origin.x : Math.round(w.x - d.origin.x);
      const dz = free ? w.z - d.origin.z : Math.round(w.z - d.origin.z);
      if (Math.abs(dx) > 0.01 || Math.abs(dz) > 0.01) d.moved = true;
      const shift = (q: Pos): Pos => ({ x: q.x + dx, z: q.z + dz });
      if (base.type === 'point' && base.pos) base.pos = shift(base.pos);
      else if (base.type === 'circle' && base.center) base.center = shift(base.center);
      else if (base.type === 'rect' && base.min && base.max) { base.min = shift(base.min); base.max = shift(base.max); }
      else {
        if (base.points) base.points = base.points.map(shift);
        if (base.holes) base.holes = base.holes.map(h => h.map(shift));
      }
      this.preview = base;
    } else if (d.kind === 'vertex') {
      d.moved = true;
      if (base.type === 'point' && base.pos) base.pos = p;
      else if (base.type === 'circle' && base.center) base.center = p;
      else if (base.type === 'rect' && base.min && base.max) {
        const corners = [base.min, { x: base.max.x, z: base.min.z }, base.max, { x: base.min.x, z: base.max.z }];
        corners[d.index] = p;
        base.min = { x: Math.min(corners[0].x, corners[2].x), z: Math.min(corners[0].z, corners[2].z) };
        base.max = { x: Math.max(corners[0].x, corners[2].x), z: Math.max(corners[0].z, corners[2].z) };
      } else {
        const ring = this.ringOf(base, d.ring);
        if (ring && d.index < ring.length) ring[d.index] = p;
      }
      this.preview = base;
    } else if (d.kind === 'insert') {
      d.moved = true;
      const ring = this.ringOf(base, d.ring);
      if (ring) ring.splice(d.index, 0, p);
      this.preview = base;
    } else if (d.kind === 'radius') {
      d.moved = true;
      if (base.type === 'circle' && base.center) base.radius = Math.max(1, dist(base.center, w));
      this.preview = base;
    }
    this.host.refresh();
  }

  private dragEnd(): void {
    const d = this.drag!;
    this.drag = null;
    const final = this.preview;
    this.preview = null;
    if (!d.moved || !final) {
      // pure click: keep selection, restore original geometry
      this.host.refresh();
      return;
    }
    const before = d.start;
    this.commitEdit(before, final, d.kind === 'move' ? 'Move shape' : 'Edit shape');
  }

  // ---------- commits ----------
  private defaultStyle(): Style {
    return { stroke: '#34d562', stroke_width: 2, stroke_opacity: 1, fill: '#34d562', fill_opacity: 0.18, z_index: 10 };
  }

  private newMarker(partial: Partial<Marker> & { type: Marker['type'] }): Marker {
    const layer = this.activeLayerId!;
    return {
      id: uid('m'), layer, category: null,
      label: null, tooltip: null, popup: null,
      style: this.defaultStyle(),
      ...partial
    } as Marker;
  }

  private createPoint(p: Pos): void {
    const m = this.newMarker({ type: 'point', pos: p, icon: 'pin', label: 'New marker' });
    this.pushCreate(m);
    this.setTool('select');
    this.select(m.id);
    this.host.pulse(p);
  }

  /** Context-menu action: drop a point marker at a world position. */
  placeMarkerHere(p: Pos): void {
    if (!this.activeLayerId) { toast('Create or pick an editor layer first', 'info'); return; }
    this.setTool('select');
    this.createPoint({ x: Math.round(p.x), z: Math.round(p.z) });
  }

  private commitCircle(center: Pos, radius: number): void {
    const m = this.newMarker({ type: 'circle', center, radius: Math.round(radius), label: 'New circle' });
    this.pushCreate(m);
    this.setTool('select');
    this.select(m.id);
  }

  private commitRect(a: Pos, b: Pos): void {
    const min = { x: Math.min(a.x, b.x), z: Math.min(a.z, b.z) };
    const max = { x: Math.max(a.x, b.x), z: Math.max(a.z, b.z) };
    const m = this.newMarker({ type: 'rect', min, max, label: 'New area' });
    this.pushCreate(m);
    this.setTool('select');
    this.select(m.id);
  }

  private finishRing(): void {
    const d = this.draft;
    if (!d || d.kind !== 'ring') return;
    this.draft = null;
    // Drop consecutive duplicates (double-click adds the finishing vertex twice).
    const pts: Pos[] = [];
    for (const p of d.points) {
      const last = pts[pts.length - 1];
      if (!last || last.x !== p.x || last.z !== p.z) pts.push({ x: p.x, z: p.z });
    }
    if (d.tool === 'polygon' && pts.length > 1) {
      const f = pts[0], l = pts[pts.length - 1];
      if (f.x === l.x && f.z === l.z) pts.pop();
    }
    d.points = pts;
    if (d.tool === 'hole') {
      const target = this.host.markers().find(m => m.id === d.holeTarget);
      if (!target || target.type !== 'polygon' || !this.isEditable(target)) { toast('Hole target missing', 'x'); this.host.invalidate(); return; }
      if (d.points.length < 3) { toast('A hole needs at least 3 points', 'info'); this.host.invalidate(); this.host.stateChanged(); return; }
      const before = clone(target);
      const after = clone(target);
      after.holes = [...(after.holes ?? []), d.points.map(p => ({ ...p }))];
      this.commitEdit(before, after, 'Add hole');
      this.setTool('select');
      this.select(after.id);
      this.host.invalidate(); this.host.stateChanged();
      return;
    }
    const minPts = d.tool === 'polygon' ? 3 : 2;
    if (d.points.length < minPts) { toast(`A ${d.tool} needs at least ${minPts} points`, 'info'); this.host.invalidate(); this.host.stateChanged(); return; }
    const m = d.tool === 'polygon'
      ? this.newMarker({ type: 'polygon', points: d.points.map(p => ({ ...p })), label: 'New area' })
      : this.newMarker({ type: 'polyline', points: d.points.map(p => ({ ...p })), label: 'New line', style: { ...this.defaultStyle(), fill_opacity: 0 } });
    this.pushCreate(m);
    this.setTool('select');
    this.select(m.id);
    this.host.invalidate(); this.host.stateChanged();
  }

  private pushCreate(m: Marker): void {
    // A new shape opens its sheet with the name field focused; selecting an existing one
    // doesn't, so Delete/arrows/Ctrl+Z keep acting on the shape.
    this.focusNameFor = m.id;
    const redo: MarkerOp[] = [{ op: 'upsert_marker', marker: clone(m) }];
    const undo: MarkerOp[] = [{ op: 'remove_marker', layer: m.layer, id: m.id }];
    this.runOps(redo, { undo, redo, label: 'Create shape' });
  }

  private commitEdit(before: Marker, after: Marker, label: string): void {
    const redo: MarkerOp[] = [{ op: 'upsert_marker', marker: clone(after) }];
    const undo: MarkerOp[] = [{ op: 'upsert_marker', marker: clone(before) }];
    this.runOps(redo, { undo, redo, label });
  }

  /** A copy of a shape moved by whole blocks. */
  private shifted(m: Marker, dx: number, dz: number): Marker {
    const out = clone(m);
    const s = (q: Pos): Pos => ({ x: q.x + dx, z: q.z + dz });
    if (out.pos) out.pos = s(out.pos);
    if (out.center) out.center = s(out.center);
    if (out.min) out.min = s(out.min);
    if (out.max) out.max = s(out.max);
    if (out.points) out.points = out.points.map(s);
    if (out.holes) out.holes = out.holes.map(h => h.map(s));
    return out;
  }

  /** Arrow keys: move the selected shape by whole blocks (one undo step per press). */
  nudgeSelected(dx: number, dz: number): void {
    const m = this.selected;
    if (!m || !this.isEditable(m)) return;
    this.commitEdit(m, this.shifted(m, dx, dz), 'Nudge');
  }

  /** Ctrl+D: copy the selected shape next to the original and select the copy. */
  duplicateSelected(): void {
    const m = this.selected;
    if (!m || !this.isEditable(m)) return;
    const copy = this.shifted(m, DUP_OFFSET, DUP_OFFSET);
    copy.id = uid('m');
    if (copy.label) copy.label = `${copy.label} copy`;
    this.pushCreate(copy);
    this.select(copy.id);
    toast('Duplicated', 'check');
  }

  /** Re-run hover with the last pointer position (Shift pressed/released mid-draw). */
  private refreshCursor(): void {
    if (!this.lastWorld || !this.draft) return;
    const cam = this.host.cam;
    const s = { x: cam.worldToScreenX(this.lastWorld.x), y: cam.worldToScreenY(this.lastWorld.z) };
    this.move(s.x, s.y, { altKey: this.altHeld, shiftKey: this.shiftHeld } as PointerEvent);
  }

  /** Apply ops optimistically, send to server, roll back on error. */
  private async runOps(ops: MarkerOp[], entry: UndoEntry): Promise<void> {
    const api = this.host.editorApi();
    if (!api || !this.session) { toast('Not signed in to the editor', 'x'); return; }
    const snapshot = this.snapshotFor(ops);
    this.host.applyOps(ops);
    this.undoStack.push(entry);
    this.redoStack = [];
    this.host.stateChanged();
    try {
      const res: EditorOpsResult = await api.ops(this.session.token, ops);
      if (res.errors.length) {
        const msg = res.errors.map(e => e.message).join('; ');
        this.rollback(snapshot);
        this.undoStack.pop();
        toast(`Rejected: ${msg}`, 'x');
      }
    } catch (e) {
      this.rollback(snapshot);
      this.undoStack.pop();
      toast(`Save failed: ${(e as Error).message}`, 'x');
    } finally {
      this.host.stateChanged();
    }
  }

  /** Capture current state of everything the ops touch, for rollback. */
  private snapshotFor(ops: MarkerOp[]): MarkerOp[] {
    const inv: MarkerOp[] = [];
    const layers = this.host.layers();
    const markers = this.host.markers();
    const touchedLayers = new Set<string>();
    for (const op of ops) {
      if (op.op === 'upsert_marker') {
        const old = markers.find(m => m.id === op.marker.id && m.layer === op.marker.layer);
        inv.push(old ? { op: 'upsert_marker', marker: clone(old) } : { op: 'remove_marker', layer: op.marker.layer, id: op.marker.id });
      } else if (op.op === 'remove_marker') {
        const old = markers.find(m => m.id === op.id && m.layer === op.layer);
        if (old) inv.push({ op: 'upsert_marker', marker: clone(old) });
      } else if (op.op === 'upsert_layer') {
        const old = layers.find(l => l.id === op.layer.id);
        inv.push(old ? { op: 'upsert_layer', layer: clone(old) } : { op: 'remove_layer', id: op.layer.id });
        touchedLayers.add(op.layer.id);
      } else if (op.op === 'remove_layer') {
        for (const id of this.descendantIds(op.id)) {
          const l = layers.find(x => x.id === id);
          if (l) inv.push({ op: 'upsert_layer', layer: clone(l) });
          for (const m of markers.filter(m => m.layer === id)) inv.push({ op: 'upsert_marker', marker: clone(m) });
        }
      } else if (op.op === 'set_markers') {
        for (const m of markers.filter(m => m.layer === op.layer)) inv.push({ op: 'upsert_marker', marker: clone(m) });
        touchedLayers.add(op.layer);
      }
    }
    void touchedLayers;
    return inv.reverse();
  }

  private rollback(inv: MarkerOp[]): void {
    this.host.applyOps(inv);
    this.host.refresh();
  }

  private descendantIds(root: string): string[] {
    const layers = this.host.layers();
    const out = [root];
    const queue = [root];
    while (queue.length) {
      const cur = queue.shift()!;
      for (const l of layers) if (l.parent === cur && !out.includes(l.id)) { out.push(l.id); queue.push(l.id); }
    }
    return out;
  }

  // ---------- public mutations used by the UI ----------
  deleteSelected(): void {
    const m = this.selected;
    if (!m || !this.isEditable(m)) return;
    const undo: MarkerOp[] = [{ op: 'upsert_marker', marker: clone(m) }];
    const redo: MarkerOp[] = [{ op: 'remove_marker', layer: m.layer, id: m.id }];
    this.selectedId = null;
    this.host.openSheet(null);
    this.runOps(redo, { undo, redo, label: 'Delete shape' });
    this.host.stateChanged();
  }

  deleteVertex(): void {
    const m = this.selected;
    if (!m || !this.isEditable(m)) return;
    const h = this.hoverHandle;
    if (h < 0 || h >= 1000) { toast('Hover a vertex handle first', 'info'); return; }
    const loc = this.vertexLocation(m, h);
    if (!loc) return;
    const before = clone(m);
    const after = clone(m);
    if (after.type === 'polygon' || after.type === 'polyline') {
      const ring = this.ringOf(after, loc.ring);
      if (!ring) return;
      const min = after.type === 'polygon' ? 3 : 2;
      if (ring.length <= min) { toast(`A ${after.type} needs at least ${min} points`, 'info'); return; }
      ring.splice(loc.index, 1);
      if (loc.ring !== 'outer' && after.holes && after.holes[loc.ring].length < 3) after.holes.splice(loc.ring, 1);
    } else return;
    this.commitEdit(before, after, 'Delete vertex');
  }

  updateSelected(patch: Partial<Marker>): void {
    const m = this.selected;
    if (!m || !this.isEditable(m)) return;
    const before = clone(m);
    const after = { ...clone(m), ...patch } as Marker;
    this.commitEdit(before, after, 'Edit properties');
  }

  createLayer(label: string, parent: string | null, color: string): Layer | null {
    const world = this.host.world();
    const id = uid('layer');
    const layer: Layer = {
      id, label, world, owner: 'editor', editable: true,
      parent: parent ?? null, priority: 20, default_visible: true,
      categories: []
    };
    const redo: MarkerOp[] = [{ op: 'upsert_layer', layer }];
    const undo: MarkerOp[] = [{ op: 'remove_layer', id }];
    this.runOps(redo, { undo, redo, label: 'Create layer' });
    this.activeLayerId = id;
    void color;
    this.host.stateChanged();
    return layer;
  }

  renameLayer(id: string, label: string): void {
    const l = this.host.layers().find(x => x.id === id);
    if (!l || l.owner !== 'editor') return;
    const before = clone(l);
    const after = { ...clone(l), label };
    this.runOps([{ op: 'upsert_layer', layer: after }], {
      undo: [{ op: 'upsert_layer', layer: before }], redo: [{ op: 'upsert_layer', layer: after }], label: 'Rename layer'
    });
  }

  reparentLayer(id: string, parent: string | null): void {
    const l = this.host.layers().find(x => x.id === id);
    if (!l || l.owner !== 'editor') return;
    if (parent && this.descendantIds(id).includes(parent)) { toast('That would create a cycle', 'x'); return; }
    const before = clone(l);
    const after = { ...clone(l), parent };
    this.runOps([{ op: 'upsert_layer', layer: after }], {
      undo: [{ op: 'upsert_layer', layer: before }], redo: [{ op: 'upsert_layer', layer: after }], label: 'Reorder layer'
    });
  }

  setLayerPriority(id: string, priority: number): void {
    const l = this.host.layers().find(x => x.id === id);
    if (!l || l.owner !== 'editor') return;
    const before = clone(l);
    const after = { ...clone(l), priority };
    this.runOps([{ op: 'upsert_layer', layer: after }], {
      undo: [{ op: 'upsert_layer', layer: before }], redo: [{ op: 'upsert_layer', layer: after }], label: 'Reorder layer'
    });
  }

  /** Delete a layer and all descendants (with their markers). */
  deleteLayer(id: string): { layers: number; markers: number } {
    const ids = this.descendantIds(id);
    const layers = this.host.layers();
    const markers = this.host.markers();
    const undo: MarkerOp[] = [];
    for (const lid of ids) {
      const l = layers.find(x => x.id === lid);
      if (l) undo.push({ op: 'upsert_layer', layer: clone(l) });
      for (const m of markers.filter(m => m.layer === lid)) undo.push({ op: 'upsert_marker', marker: clone(m) });
    }
    const redo: MarkerOp[] = ids.map(lid => ({ op: 'remove_layer', id: lid } as MarkerOp));
    const count = markers.filter(m => ids.includes(m.layer)).length;
    if (this.activeLayerId && ids.includes(this.activeLayerId)) this.activeLayerId = null;
    if (this.selectedId && ids.includes(this.selected?.layer ?? '')) { this.selectedId = null; this.host.openSheet(null); }
    this.runOps(redo, { undo, redo, label: 'Delete layer' });
    this.ensureActiveLayer();
    this.host.stateChanged();
    return { layers: ids.length, markers: count };
  }

  undo(): void {
    const e = this.undoStack.pop();
    if (!e) return;
    this.redoStack.push(e);
    this.host.applyOps(e.undo);
    this.host.refresh();
    this.host.stateChanged();
    void this.sendSilent(e.undo);
    toast(`Undo: ${e.label}`, 'undo');
  }

  redo(): void {
    const e = this.redoStack.pop();
    if (!e) return;
    this.undoStack.push(e);
    this.host.applyOps(e.redo);
    this.host.refresh();
    this.host.stateChanged();
    void this.sendSilent(e.redo);
    toast(`Redo: ${e.label}`, 'redo');
  }

  private async sendSilent(ops: MarkerOp[]): Promise<void> {
    const api = this.host.editorApi();
    if (!api || !this.session) return;
    try { await api.ops(this.session.token, ops); }
    catch { toast('Sync failed — changes may not persist', 'x'); }
  }

  // ---------- keyboard ----------
  private onKey(e: KeyboardEvent): void {
    if (!this.active || this.host.cam.mode3d) return;
    const t = e.target as HTMLElement | null;
    if (t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.tagName === 'SELECT' || t.isContentEditable)) return;
    if (e.key === 'Alt') { this.altHeld = true; return; }
    if (e.key === 'Shift') { this.shiftHeld = true; this.refreshCursor(); return; }
    const mod = e.ctrlKey || e.metaKey;
    if (mod && (e.key === 'd' || e.key === 'D') && this.tool === 'select' && this.selectedId) {
      e.preventDefault(); e.stopPropagation(); this.duplicateSelected(); return;
    }
    // Arrow keys nudge the selected shape (Shift: 10 blocks) instead of panning.
    const nudge: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
    if (!mod && nudge[e.key] && this.tool === 'select' && this.selectedId && !this.drag) {
      e.preventDefault(); e.stopPropagation();
      const step = e.shiftKey ? 10 : 1;
      this.nudgeSelected(nudge[e.key][0] * step, nudge[e.key][1] * step);
      return;
    }
    if (mod && (e.key === 'z' || e.key === 'Z')) {
      e.preventDefault(); e.stopPropagation();
      if (e.shiftKey) this.redo(); else this.undo();
      return;
    }
    if (mod && (e.key === 'y' || e.key === 'Y')) { e.preventDefault(); e.stopPropagation(); this.redo(); return; }
    if (e.key === 'Escape') {
      if (this.draft) { e.preventDefault(); e.stopPropagation(); this.cancelDraft(); return; }
      if (this.selectedId) { e.preventDefault(); e.stopPropagation(); this.select(null); return; }
    }
    if (e.key === 'Enter' && this.draft && this.draft.kind === 'ring') {
      e.preventDefault(); e.stopPropagation(); this.finishRing(); return;
    }
    if ((e.key === 'Backspace' || e.key === 'Delete')) {
      if (this.draft && this.draft.kind === 'ring') {
        e.preventDefault(); e.stopPropagation();
        this.draft.points.pop();
        if (this.draft.points.length === 0) this.cancelDraft();
        this.host.invalidate(); this.host.stateChanged();
        return;
      }
      if (this.tool === 'select' && this.selectedId) {
        e.preventDefault(); e.stopPropagation();
        if (this.hoverHandle >= 0 && this.hoverHandle < 1000) this.deleteVertex();
        else this.deleteSelected();
        return;
      }
    }
    // tool shortcuts
    const shortcuts: Record<string, Tool> = { v: 'select', p: 'polygon', l: 'polyline', c: 'circle', r: 'rect', m: 'point', h: 'hole' };
    const key = e.key.toLowerCase();
    if (!mod && shortcuts[key] && !this.draft) {
      e.preventDefault(); e.stopPropagation();
      this.setTool(shortcuts[key]);
    }
  }

  // ---------- rendering (extra overlay pass) ----------
  drawExtra(ctx: CanvasRenderingContext2D, cam: Camera): void {
    if (!this.active) return;
    const grass = cssVar('--grass') || '#34d562';
    const amber = cssVar('--amber') || '#ffb224';
    const diamond = cssVar('--diamond') || '#3ee6d8';
    const red = cssVar('--redstone') || '#ff5c5c';
    const X = (x: number) => cam.worldToScreenX(x);
    const Y = (z: number) => cam.worldToScreenY(z);

    // draft
    if (this.draft) {
      ctx.save();
      ctx.lineJoin = 'round'; ctx.lineCap = 'round';
      if (this.draft.kind === 'ring') {
        const pts = this.draft.points;
        const cur = this.draft.cursor;
        ctx.beginPath();
        pts.forEach((p, i) => i === 0 ? ctx.moveTo(X(p.x), Y(p.z)) : ctx.lineTo(X(p.x), Y(p.z)));
        ctx.lineTo(X(cur.x), Y(cur.z));
        if (this.draft.tool === 'polygon' && pts.length >= 2) { ctx.lineTo(X(pts[0].x), Y(pts[0].z)); }
        ctx.strokeStyle = rgba(parseColor(this.draft.tool === 'hole' ? red : grass)!, 0.95);
        ctx.lineWidth = 2;
        ctx.setLineDash([6, 4]);
        ctx.stroke();
        ctx.setLineDash([]);
        if (this.draft.tool !== 'polyline' && pts.length >= 2) {
          ctx.fillStyle = rgba(parseColor(this.draft.tool === 'hole' ? red : grass)!, 0.12);
          ctx.fill();
        }
        for (const p of pts) this.dot(ctx, X(p.x), Y(p.z), 5, grass);
        // Once an area can close, the first corner grows into a target (click it to finish).
        if (this.draft.tool !== 'polyline' && pts.length >= 3) {
          const f = pts[0];
          const fx = X(f.x), fy = Y(f.z);
          const onIt = Math.hypot(X(cur.x) - fx, Y(cur.z) - fy) <= VERT_HIT;
          ctx.beginPath(); ctx.arc(fx, fy, onIt ? 11 : 8, 0, Math.PI * 2);
          ctx.strokeStyle = rgba(parseColor(amber)!, onIt ? 1 : 0.7); ctx.lineWidth = 2.5; ctx.stroke();
        }
        this.dot(ctx, X(cur.x), Y(cur.z), 4, amber);
        const live = this.liveRingMetrics(pts, cur, this.draft.tool === 'polygon');
        this.badge(ctx, X(cur.x) + 14, Y(cur.z) - 14, live);
      } else if (this.draft.kind === 'circle') {
        const c = this.draft.center, r = dist(c, this.draft.cursor);
        ctx.beginPath();
        ctx.arc(X(c.x), Y(c.z), Math.max(1, r * cam.scale), 0, Math.PI * 2);
        ctx.fillStyle = rgba(parseColor(grass)!, 0.12); ctx.fill();
        ctx.strokeStyle = rgba(parseColor(grass)!, 0.95); ctx.lineWidth = 2; ctx.setLineDash([6, 4]); ctx.stroke(); ctx.setLineDash([]);
        ctx.beginPath(); ctx.moveTo(X(c.x), Y(c.z)); ctx.lineTo(X(this.draft.cursor.x), Y(this.draft.cursor.z));
        ctx.strokeStyle = rgba(parseColor(amber)!, 0.8); ctx.lineWidth = 1.5; ctx.stroke();
        this.dot(ctx, X(c.x), Y(c.z), 4, grass);
        this.badge(ctx, X(this.draft.cursor.x) + 14, Y(this.draft.cursor.z) - 14, `r ${formatLength(r)} · ${formatArea(Math.PI * r * r)}`);
      } else {
        const a = this.draft.a, b = this.draft.b;
        const x = Math.min(X(a.x), X(b.x)), y = Math.min(Y(a.z), Y(b.z));
        const w = Math.abs(X(a.x) - X(b.x)), h = Math.abs(Y(a.z) - Y(b.z));
        ctx.fillStyle = rgba(parseColor(grass)!, 0.12); ctx.fillRect(x, y, w, h);
        ctx.strokeStyle = rgba(parseColor(grass)!, 0.95); ctx.lineWidth = 2; ctx.setLineDash([6, 4]); ctx.strokeRect(x, y, w, h); ctx.setLineDash([]);
        this.dot(ctx, X(a.x), Y(a.z), 4, grass); this.dot(ctx, X(b.x), Y(b.z), 4, grass);
        const area = Math.abs((a.x - b.x) * (a.z - b.z));
        this.badge(ctx, X(b.x) + 14, Y(b.z) - 14, formatArea(area));
      }
      ctx.restore();
    }

    // selected shape handles
    const sel = this.preview ?? this.selected;
    if (sel && this.isEditable(sel) && this.tool === 'select') {
      ctx.save();
      const verts = this.handleVertices(sel);
      const edges = this.handleEdges(sel);
      const dia = parseColor(diamond)!;
      // Edge midpoints: drag to add a corner. A "+" so they read as "insert".
      edges.forEach(([a, b], i) => {
        const mx = X((a.x + b.x) / 2), my = Y((a.z + b.z) / 2);
        const hot = 1000 + i === this.hoverHandle;
        const r = hot ? 7 : 5.5;
        ctx.beginPath(); ctx.arc(mx, my, r + 1.5, 0, Math.PI * 2);
        ctx.fillStyle = 'rgba(5,11,7,0.78)'; ctx.fill();
        ctx.beginPath(); ctx.arc(mx, my, r, 0, Math.PI * 2);
        ctx.fillStyle = hot ? amber : rgba(dia, 0.95); ctx.fill();
        ctx.strokeStyle = '#070e09'; ctx.lineWidth = 1.6;
        ctx.beginPath();
        ctx.moveTo(mx - r * 0.5, my); ctx.lineTo(mx + r * 0.5, my);
        ctx.moveTo(mx, my - r * 0.5); ctx.lineTo(mx, my + r * 0.5);
        ctx.stroke();
      });
      // Corners: big round grips with a dark outline so they show on any terrain.
      verts.forEach((v, i) => {
        const hx = X(v.x), hy = Y(v.z);
        const hot = i === this.hoverHandle;
        const r = (hot ? 9 : 7) + (COARSE ? 2 : 0);
        if (hot) {
          ctx.beginPath(); ctx.arc(hx, hy, r + 6, 0, Math.PI * 2);
          ctx.fillStyle = rgba(parseColor(amber)!, 0.22); ctx.fill();
        }
        ctx.beginPath(); ctx.arc(hx, hy, r + 2, 0, Math.PI * 2);
        ctx.fillStyle = 'rgba(5,11,7,0.82)'; ctx.fill();
        ctx.beginPath(); ctx.arc(hx, hy, r, 0, Math.PI * 2);
        ctx.fillStyle = '#ffffff'; ctx.fill();
        ctx.lineWidth = 2.5;
        ctx.strokeStyle = rgba(parseColor(hot ? amber : diamond)!, 1);
        ctx.stroke();
      });
      if (sel.type === 'circle' && sel.center) {
        const r = sel.radius ?? 0;
        ctx.beginPath(); ctx.arc(X(sel.center.x), Y(sel.center.z), Math.max(1, r * cam.scale), 0, Math.PI * 2);
        ctx.strokeStyle = rgba(parseColor(diamond)!, 0.7); ctx.lineWidth = 1.5; ctx.setLineDash([4, 4]); ctx.stroke(); ctx.setLineDash([]);
      }
      const c = shapeCentroid(sel);
      const a = shapeArea(sel), p = shapePerimeter(sel);
      const txt = a > 0 ? `${formatArea(a)} · ${formatLength(p)}` : formatLength(p);
      if (txt && txt !== '0 blocks') this.badge(ctx, X(c.x), Y(c.z) - 18, txt);
      ctx.restore();
    }

    // snap indicator
    if (this.snap && (this.draft || this.tool !== 'select')) {
      const sx = X(this.snap.pos.x), sy = Y(this.snap.pos.z);
      ctx.save();
      const col = this.snap.kind === 'vertex' ? amber : this.snap.kind === 'circle' ? diamond : grass;
      ctx.strokeStyle = rgba(parseColor(col)!, 1);
      ctx.lineWidth = 2;
      ctx.beginPath(); ctx.arc(sx, sy, 8, 0, Math.PI * 2); ctx.stroke();
      ctx.beginPath();
      ctx.moveTo(sx - 12, sy); ctx.lineTo(sx - 5, sy);
      ctx.moveTo(sx + 5, sy); ctx.lineTo(sx + 12, sy);
      ctx.moveTo(sx, sy - 12); ctx.lineTo(sx, sy - 5);
      ctx.moveTo(sx, sy + 5); ctx.lineTo(sx, sy + 12);
      ctx.stroke();
      ctx.restore();
    }

    this.drawHint(ctx, cam);
  }

  /** What the keys and clicks do right now, as a pill above the bottom bar. */
  private hintText(narrow: boolean): string {
    const d = this.draft;
    if (d && d.kind === 'ring') {
      const finish = d.tool === 'polyline' ? 'click the last point again' : 'click the first corner';
      return narrow
        ? `Tap to add · ${finish} to finish`
        : `Click to add corners · ${finish} or Enter to finish · Backspace undoes · Shift locks angles`;
    }
    if (d) return narrow ? 'Drag to size' : 'Drag to size · Esc cancels';
    if (this.drag) return narrow ? '' : 'Shift locks angles · Alt places freely';
    if (this.tool === 'select') {
      if (this.selected && this.isEditable(this.selected)) {
        return narrow
          ? 'Drag corners · drag + to add one'
          : 'Drag corners · drag + to add one · Delete removes · arrows nudge · Ctrl+D duplicates';
      }
      return narrow ? 'Tap a shape to edit it' : 'Click a shape to edit it · drag to move the map';
    }
    if (this.tool === 'point') return narrow ? 'Tap to place a marker' : 'Click to place a marker · drag to move the map';
    if (this.tool === 'rect' || this.tool === 'circle') return narrow ? 'Drag to draw' : 'Drag to draw · Space + drag moves the map';
    return narrow ? 'Tap to place the first corner' : 'Click to place the first corner · drag to move the map';
  }

  /** #app, for the sidebar inset (looked up once). */
  private appElCache: HTMLElement | null | undefined;
  private get appEl(): HTMLElement | null {
    if (this.appElCache === undefined) this.appElCache = document.getElementById('app');
    return this.appElCache;
  }

  private drawHint(ctx: CanvasRenderingContext2D, cam: Camera): void {
    const narrow = cam.width < 900;
    let text = this.hintText(narrow);
    if (!text) return;
    ctx.save();
    ctx.font = '600 11.5px system-ui, sans-serif';
    // Wide screens: centre in the free map area (right of the sidebar rail/panel; the
    // inline --left-inset is a cheap read, no style recalc) and stay clear of the
    // bottom-left widgets and the minimap (~270px each side).
    const inset = narrow ? 0 : Math.max(0, parseFloat(this.appEl?.style.getPropertyValue('--sidebar-inset') ?? '') || 0);
    const free = cam.width - inset;
    const room = Math.max(160, free - (narrow ? 24 : 540 - inset / 2));
    // Too long for the free strip (sidebar panel open): use the short wording.
    if (!narrow && ctx.measureText(text).width + 22 > room) text = this.hintText(true) || text;
    const w = Math.min(ctx.measureText(text).width + 22, room);
    const h = 26;
    const cx = inset + free / 2;
    const x = cx - w / 2;
    const y = cam.height - (narrow ? 112 : 96);
    ctx.fillStyle = 'rgba(7,14,9,0.86)';
    ctx.strokeStyle = 'rgba(52,213,98,0.38)';
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.roundRect(x, y, w, h, 13);
    ctx.fill(); ctx.stroke();
    ctx.fillStyle = '#e4f1e7';
    ctx.textAlign = 'center'; ctx.textBaseline = 'middle';
    ctx.fillText(text, cx, y + h / 2, w - 16);
    ctx.restore();
  }

  private liveRingMetrics(pts: Pos[], cur: Pos, closed: boolean): string {
    const all = [...pts, cur];
    if (all.length < 2) return '';
    const peri = shapePerimeter({ id: '', layer: '', type: closed ? 'polygon' : 'polyline', points: all });
    if (closed && all.length >= 3) {
      const area = shapeArea({ id: '', layer: '', type: 'polygon', points: all });
      return `${formatArea(area)} · ${formatLength(peri)}`;
    }
    return formatLength(peri);
  }

  private dot(ctx: CanvasRenderingContext2D, x: number, y: number, r: number, color: string): void {
    ctx.beginPath(); ctx.arc(x, y, r, 0, Math.PI * 2);
    ctx.fillStyle = rgba(parseColor(color)!, 1); ctx.fill();
    ctx.lineWidth = 1.5; ctx.strokeStyle = 'rgba(5,11,7,0.85)'; ctx.stroke();
  }

  private badge(ctx: CanvasRenderingContext2D, x: number, y: number, text: string): void {
    if (!text) return;
    ctx.save();
    ctx.font = '600 11px system-ui, sans-serif';
    const w = ctx.measureText(text).width + 14;
    const bx = clamp(x, 6, this.host.cam.width - w - 6);
    const by = clamp(y, 18, this.host.cam.height - 8);
    ctx.fillStyle = 'rgba(7,14,9,0.88)';
    ctx.strokeStyle = 'rgba(52,213,98,0.42)';
    ctx.lineWidth = 1;
    const r = 6;
    ctx.beginPath();
    ctx.moveTo(bx + r, by - 14);
    ctx.arcTo(bx + w, by - 14, bx + w, by + 4, r);
    ctx.arcTo(bx + w, by + 4, bx, by + 4, r);
    ctx.arcTo(bx, by + 4, bx, by - 14, r);
    ctx.arcTo(bx, by - 14, bx + w, by - 14, r);
    ctx.closePath(); ctx.fill(); ctx.stroke();
    ctx.fillStyle = '#e4f1e7';
    ctx.textBaseline = 'middle'; ctx.textAlign = 'left';
    ctx.fillText(text, bx + 7, by - 5);
    ctx.restore();
  }

  /** Working preview used by main.refreshVisible. */
  previewFor(m: Marker): Marker | null {
    if (this.preview && this.preview.id === m.id) return this.preview;
    return null;
  }
}