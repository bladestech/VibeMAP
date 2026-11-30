import type {
  Settings, WorldMarkers, Widget, LiveHandlers, Delta, Player, TilesEvent, ConnectionStatus
} from './types';
import type { TileImage } from './renderer';

export interface Backend {
  kind: ConnectionStatus;
  settings: Settings;
  markers(world: string): Promise<WorldMarkers>;
  widgets(): Promise<Widget[]>;
  subscribe(h: LiveHandlers): void;
  loadTile(world: string, lod: number, tx: number, tz: number, version: number): Promise<TileImage | null>;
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

/** Real daemon (SSE) or static hosting (polling players.json). */
class HttpBackend implements Backend {
  kind: ConnectionStatus;
  settings: Settings;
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
  }
}

export async function createBackend(): Promise<Backend> {
  if (new URLSearchParams(location.search).has('mock')) {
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