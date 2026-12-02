import type {
  Settings, WorldMarkers, Widget, LiveHandlers, Delta, Player, TilesEvent, ConnectionStatus,
  MarkerOp, EditorLogin, EditorMe, EditorOpsResult, EditorWidget
} from './types';
import type { TileImage } from './renderer';

export interface EditorApi {
  login(token: string): Promise<EditorLogin>;
  me(session: string): Promise<EditorMe>;
  logout(session: string): Promise<void>;
  ops(session: string, ops: MarkerOp[]): Promise<EditorOpsResult>;
  /** Every widget, shown or hidden. */
  widgets(session: string): Promise<EditorWidget[]>;
  /** Shows or hides a widget on the public map. */
  setWidgetVisible(session: string, id: string, visible: boolean): Promise<void>;
}

export interface Backend {
  kind: ConnectionStatus;
  settings: Settings;
  /** Present when the editor API is available (live daemon or mock). */
  editor: EditorApi | null;
  markers(world: string): Promise<WorldMarkers>;
  widgets(): Promise<Widget[]>;
  subscribe(h: LiveHandlers): void;
  loadTile(world: string, lod: number, tx: number, tz: number, version: number): Promise<TileImage | null>;
  /** 16-bit height samples (v = height − min_y + 1). Absent when heights are off. */
  loadHeightTile?(world: string, lod: number, tx: number, tz: number): Promise<Uint16Array | null>;
  dispose(): void;
}

async function fetchJson<T>(url: string, timeoutMs = 3000): Promise<T> {
  const ctl = new AbortController();
  const t = setTimeout(() => ctl.abort(), timeoutMs);
  try {
    const res = await fetch(url, { signal: ctl.signal, cache: 'no-cache' });
    if (!res.ok) throw new Error(`${res.status} ${url}`);
    return await res.json() as T;
  } finally { clearTimeout(t); }
}

async function postJson<T>(url: string, body: unknown, session?: string, timeoutMs = 8000): Promise<T> {
  const ctl = new AbortController();
  const t = setTimeout(() => ctl.abort(), timeoutMs);
  try {
    const headers: Record<string, string> = { 'Content-Type': 'application/json' };
    if (session) headers.Authorization = `Bearer ${session}`;
    const res = await fetch(url, { method: 'POST', headers, body: JSON.stringify(body), signal: ctl.signal });
    if (!res.ok) {
      let msg = `${res.status}`;
      try { const j = await res.json() as { message?: string; error?: string }; msg = j.message ?? j.error ?? msg; } catch { /* no body */ }
      throw new Error(msg);
    }
    if (res.status === 204) return undefined as T;
    return await res.json() as T;
  } finally { clearTimeout(t); }
}

class HttpEditorApi implements EditorApi {
  login(token: string): Promise<EditorLogin> { return postJson<EditorLogin>('api/editor/login', { token }); }
  me(session: string): Promise<EditorMe> {
    return fetchJsonAuth<EditorMe>('api/editor/me', session);
  }
  logout(session: string): Promise<void> { return postJson<void>('api/editor/logout', {}, session); }
  ops(session: string, ops: MarkerOp[]): Promise<EditorOpsResult> {
    return postJson<EditorOpsResult>('api/editor/ops', { ops }, session);
  }
  widgets(session: string): Promise<EditorWidget[]> {
    return fetchJsonAuth<EditorWidget[]>('api/editor/widgets', session);
  }
  async setWidgetVisible(session: string, id: string, visible: boolean): Promise<void> {
    await postJson<unknown>('api/editor/widgets', { id, visible }, session);
  }
}

async function fetchJsonAuth<T>(url: string, session: string): Promise<T> {
  const res = await fetch(url, { headers: { Authorization: `Bearer ${session}` }, cache: 'no-cache' });
  if (!res.ok) throw new Error(`${res.status}`);
  return await res.json() as T;
}

/** Real daemon (SSE) or static hosting (polling players.json). */
class HttpBackend implements Backend {
  kind: ConnectionStatus;
  settings: Settings;
  editor: EditorApi | null;
  private live: boolean;
  private es: EventSource | null = null;
  private pollTimer: ReturnType<typeof setInterval> | null = null;
  private handlers: LiveHandlers = {};
  private markerRev = -1;
  private widgetRev = -1;
  private format: string;

  constructor(settings: Settings, live: boolean) {
    this.settings = settings;
    this.live = live;
    this.kind = live ? 'connecting' : 'static';
    this.format = settings.format === 'png' ? 'png' : 'webp';
    this.editor = live && settings.editor === true ? new HttpEditorApi() : null;
  }

  markers(world: string): Promise<WorldMarkers> {
    return fetchJson<WorldMarkers>(`api/markers/${encodeURIComponent(world)}`)
      .catch(() => fetchJson<WorldMarkers>(`markers/${encodeURIComponent(world)}.json`))
      .catch(() => ({ layers: [], markers: [] }));
  }

  widgets(): Promise<Widget[]> {
    return fetchJson<Widget[]>('api/widgets')
      .catch(() => fetchJson<Widget[]>('widgets.json'))
      .catch(() => []);
  }

  async loadTile(world: string, lod: number, tx: number, tz: number, version: number): Promise<TileImage | null> {
    const v = version > 0 ? `?v=${version}` : '';
    const url = `tiles/${encodeURIComponent(world)}/${lod}/${tx}_${tz}.${this.format}${v}`;
    const res = await fetch(url);
    if (!res.ok) return null;
    const blob = await res.blob();
    return createImageBitmap(blob);
  }

  private heightWorkers: Worker[] = [];
  private heightJobs = new Map<number, (data: Uint16Array | null) => void>();
  private heightSeq = 0;

  async loadHeightTile(world: string, lod: number, tx: number, tz: number): Promise<Uint16Array | null> {
    if (this.settings.heights !== true) return null;
    const url = `tiles/${encodeURIComponent(world)}/${lod}/${tx}_${tz}.h.png`;
    const res = await fetch(url);
    if (!res.ok) return null;
    const buffer = await res.arrayBuffer();
    if (typeof DecompressionStream === 'undefined') return decodeHeight8Bit(buffer);
    if (!this.heightWorkers.length) {
      for (let i = 0; i < 2; i++) {
        const wk = new Worker(new URL('./png16.worker.ts', import.meta.url), { type: 'module' });
        wk.onmessage = (ev: MessageEvent<{ id: number; data: ArrayBuffer | null }>) => {
          const cb = this.heightJobs.get(ev.data.id);
          this.heightJobs.delete(ev.data.id);
          cb?.(ev.data.data ? new Uint16Array(ev.data.data) : null);
        };
        wk.onerror = () => { /* failed decode → tile stays missing */ };
        this.heightWorkers.push(wk);
      }
    }
    return new Promise(resolve => {
      const id = this.heightSeq++;
      this.heightJobs.set(id, resolve);
      this.heightWorkers[id % this.heightWorkers.length].postMessage({ id, buffer }, [buffer]);
    });
  }

  subscribe(h: LiveHandlers): void {
    this.handlers = h;
    if (!this.live) { this.startPolling(); return; }
    let opened = false;
    const es = new EventSource('api/live');
    this.es = es;
    es.onopen = () => { opened = true; this.kind = 'live'; h.status?.('live'); };
    const unwrap = (raw: unknown): unknown => {
      if (raw && typeof raw === 'object' && 'event' in raw && 'data' in raw) {
        return (raw as { data: unknown }).data;
      }
      return raw;
    };
    const on = (name: string, fn: (data: unknown) => void) => {
      es.addEventListener(name, (ev: MessageEvent) => {
        try { fn(unwrap(JSON.parse(ev.data))); } catch { /* malformed frame */ }
      });
    };
    on('players', d => h.players?.(d as Player[]));
    on('tiles', d => h.tiles?.(d as TilesEvent));
    on('markers', d => this.checkRev(d as Delta, 'marker', () => h.markers?.(d as Delta)));
    on('widgets', d => this.checkRev(d as Delta, 'widget', () => h.widgets?.(d as Delta)));
    on('resync', () => { this.markerRev = -1; this.widgetRev = -1; h.resync?.(); });
    es.addEventListener('message', (ev: MessageEvent) => {
      try {
        const msg = JSON.parse(ev.data) as { event?: string; data?: unknown };
        if (msg.event === 'players') h.players?.(msg.data as Player[]);
        else if (msg.event === 'tiles') h.tiles?.(msg.data as TilesEvent);
        else if (msg.event === 'markers') this.checkRev(msg.data as Delta, 'marker', () => h.markers?.(msg.data as Delta));
        else if (msg.event === 'widgets') this.checkRev(msg.data as Delta, 'widget', () => h.widgets?.(msg.data as Delta));
        else if (msg.event === 'resync') h.resync?.();
      } catch { /* ignore */ }
    });
    es.onerror = () => {
      if (!opened) {
        es.close(); this.es = null;
        this.startPolling();
      } else {
        h.status?.('connecting');
      }
    };
  }

  private checkRev(d: Delta, which: 'marker' | 'widget', apply: () => void): void {
    const last = which === 'marker' ? this.markerRev : this.widgetRev;
    if (last >= 0 && d.rev > last + 1) {
      this.handlers.resync?.();
    } else {
      apply();
    }
    if (which === 'marker') this.markerRev = d.rev; else this.widgetRev = d.rev;
  }

  private startPolling(): void {
    this.kind = 'static';
    this.handlers.status?.('static');
    const poll = () => {
      fetchJson<Player[]>('players.json', 2000)
        .then(p => this.handlers.players?.(p))
        .catch(() => { /* static file may not exist yet */ });
    };
    poll();
    this.pollTimer = setInterval(poll, 1000);
  }

  dispose(): void {
    this.es?.close();
    if (this.pollTimer) clearInterval(this.pollTimer);
    this.heightWorkers.forEach(w => w.terminate());
  }
}

/** Fallback when DecompressionStream is unavailable: 8-bit canvas decode ×257. */
async function decodeHeight8Bit(buffer: ArrayBuffer): Promise<Uint16Array | null> {
  try {
    const bmp = await createImageBitmap(new Blob([buffer], { type: 'image/png' }));
    const cnv = document.createElement('canvas');
    cnv.width = bmp.width; cnv.height = bmp.height;
    const ctx = cnv.getContext('2d', { willReadFrequently: true })!;
    ctx.drawImage(bmp, 0, 0);
    bmp.close();
    const px = ctx.getImageData(0, 0, cnv.width, cnv.height).data;
    const out = new Uint16Array(cnv.width * cnv.height);
    for (let i = 0; i < out.length; i++) out[i] = px[i * 4 + 3] === 0 ? 0 : px[i * 4] * 257;
    return out;
  } catch { return null; }
}

export async function createBackend(): Promise<Backend> {
  // The public demo (GitHub Pages) is built with VITE_DEMO=1 and never looks for a server.
  if (import.meta.env.VITE_DEMO === '1' || new URLSearchParams(location.search).has('mock')) {
    const { createMockBackend } = await import('./mock');
    return createMockBackend();
  }
  try {
    const settings = await fetchJson<Settings>('api/settings', 2500);
    return new HttpBackend(settings, true);
  } catch { /* daemon not reachable */ }
  try {
    const settings = await fetchJson<Settings>('settings.json', 2500);
    return new HttpBackend(settings, false);
  } catch { /* no static export either */ }
  const { createMockBackend } = await import('./mock');
  return createMockBackend();
}