// Wire types mirroring crates/vibemap-markers and crates/vibemap-web (snake_case JSON).

export interface Pos { x: number; z: number }
export type Color = string;

export interface Style {
  stroke?: Color | null;
  stroke_width?: number | null;
  stroke_opacity?: number | null;
  fill?: Color | null;
  fill_opacity?: number | null;
  z_index?: number;
  min_zoom?: number | null;
  max_zoom?: number | null;
}

export interface Category {
  id: string;
  label: string;
  icon?: string | null;
  default_visible?: boolean;
  children?: Category[];
}

export interface Layer {
  id: string;
  label: string;
  world: string;
  priority?: number;
  default_visible?: boolean;
  categories?: Category[];
  owner?: string | null;
  /** Nested layers: parent layer id in the same world (editor contract). */
  parent?: string | null;
  /** Editor-created layers are editable; plugin layers are read-only in the editor. */
  editable?: boolean;
}

export type Shape =
  | { type: 'point'; pos: Pos; icon?: string | null }
  | { type: 'polygon'; points: Pos[]; holes?: Pos[][] }
  | { type: 'polyline'; points: Pos[] }
  | { type: 'circle'; center: Pos; radius: number }
  | { type: 'rect'; min: Pos; max: Pos };

export interface Marker {
  id: string;
  layer: string;
  category?: string | null;
  label?: string | null;
  tooltip?: string | null;
  popup?: RichText | null;
  style?: Style;
  // flattened shape
  type: Shape['type'];
  pos?: Pos;
  icon?: string | null;
  points?: Pos[];
  holes?: Pos[][];
  center?: Pos;
  radius?: number;
  min?: Pos;
  max?: Pos;
}

export type RichText = Span[];
export interface Span {
  text: string;
  bold?: boolean;
  italic?: boolean;
  color?: Color | null;
  link?: string | null;
  newline?: boolean;
}

export type Corner = 'top_left' | 'top_right' | 'bottom_left' | 'bottom_right';
export type Anchor =
  | { type: 'screen'; corner: Corner; offset?: [number, number] }
  | { type: 'world'; world: string; pos: Pos };

export type WeatherState = 'clear' | 'rain' | 'thunder';

export type Component =
  | { type: 'text'; text: RichText }
  | { type: 'key_value'; key: string; value: string }
  | { type: 'progress'; value: number; label?: string | null; color?: Color | null }
  | { type: 'icon'; icon: string; size?: number | null }
  | { type: 'clock'; world: string; ticks: number; ticking?: boolean }
  | { type: 'weather'; world: string; state: WeatherState }
  | { type: 'list'; items: RichText[] }
  | { type: 'divider' };

export interface Widget {
  id: string;
  title?: string | null;
  anchor: Anchor;
  components: Component[];
  closable?: boolean;
  owner?: string | null;
}

export type MarkerOp =
  | { op: 'upsert_layer'; layer: Layer }
  | { op: 'remove_layer'; id: string }
  | { op: 'upsert_marker'; marker: Marker }
  | { op: 'remove_marker'; layer: string; id: string }
  | { op: 'set_markers'; layer: string; markers: Marker[] }
  | { op: 'upsert_widget'; widget: Widget }
  | { op: 'remove_widget'; id: string }
  | { op: 'upsert_effect'; effect: Effect }
  | { op: 'remove_effect'; id: string }
  | { op: 'remove_owner'; owner: string };

export interface WorldMarkers { layers: Layer[]; markers: Marker[]; effects?: Effect[] }

// ---- particle effects (vibemap-markers/src/effects.rs) ----
export interface ColorStop { at: number; color: Color }
export interface ParticleLook {
  color?: Color | null;
  ramp?: ColorStop[];
  size?: number | null;
  opacity?: number | null;
  trail?: number | null;
  density?: number | null;
  speed_scale?: number | null;
  glow?: boolean;
}
interface EffectBase {
  id: string;
  world: string;
  label?: string | null;
  default_visible?: boolean;
  owner?: string | null;
  min_zoom?: number | null;
  max_zoom?: number | null;
  look?: ParticleLook;
}
export interface FieldEffect extends EffectBase {
  type: 'field'; min: Pos; max: Pos; cols: number; rows: number; u: number[]; v: number[];
}
export interface EmitterEffect extends EffectBase {
  type: 'emitter'; pos: Pos; rate: number; lifetime?: number; direction?: number; spread?: number;
  speed?: number; speed_jitter?: number; drift?: [number, number]; radius?: number;
}
export interface PathEffect extends EffectBase {
  type: 'path'; points: Pos[]; speed?: number; spacing?: number; reverse?: boolean; both_ways?: boolean; closed?: boolean;
}
export type Effect = FieldEffect | EmitterEffect | PathEffect;
export interface Delta { rev: number; world?: string | null; ops: MarkerOp[] }

export interface WorldInfo {
  name: string;
  dimension: string;
  spawn: [number, number, number];
  tile_bounds?: [number, number, number, number] | null;
  /** Minimum world Y; height-tile samples are v = height − min_y + 1 (0 = no data). */
  min_y?: number;
}

export interface Settings {
  version: string;
  tile_size: number;
  max_lod: number;
  format: string;
  worlds: WorldInfo[];
  ui?: Record<string, unknown>;
  /** True when the editor API is available on this server. */
  editor?: boolean;
  /** True when 16-bit height tiles (`*.h.png`) are served for 3D / relief. */
  heights?: boolean;
}

export interface Player {
  uuid: string;
  name: string;
  world: string;
  x: number; y: number; z: number;
  yaw: number;
  health?: number;
  armor?: number;
}

export interface TilesEvent { world: string; tiles: [number, number, number][]; version: number }

export interface LiveHandlers {
  players?: (players: Player[]) => void;
  tiles?: (ev: TilesEvent) => void;
  markers?: (delta: Delta) => void;
  widgets?: (delta: Delta) => void;
  resync?: () => void;
  status?: (status: ConnectionStatus) => void;
}

export type ConnectionStatus = 'connecting' | 'live' | 'static' | 'mock' | 'offline';

// ---------- editor (docs/EDITOR.md contract) ----------
export interface EditorLogin { session: string; player: string; expires_at: number }
export interface EditorMe { player: string; expires_at: number }
export interface EditorOpError { index: number; message: string }
export interface EditorOpsResult { rev: number; errors: EditorOpError[] }
/** A widget as the editor lists it: shown on the public map or hidden. */
export interface EditorWidget { id: string; title?: string | null; owner?: string | null; visible: boolean }

// ---------- personal waypoints (localStorage) ----------
export interface Waypoint {
  id: string;
  name: string;
  color: string;
  icon: string;
  world: string;
  x: number;
  z: number;
}

/** A pin carried in the URL hash: `#world;x;z;zoom;pin=x,z,Name`. */
export interface HashPin { x: number; z: number; name: string }