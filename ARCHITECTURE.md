# VibeMAP Architecture

> VibeMAP is an absurdly efficient, open-source, top-down web map for Paper/Purpur 26.x servers.
> It is openly vibecoded: designed and reviewed by Claude Opus, implemented largely by Claude Haiku
> subagents, with the web UI designed and built by Qwen4-Max via qodercli.

This document is the **contract** between components. If you are implementing a module, the
interfaces here (and the stub signatures in the code) are fixed unless the architect changes them.

## 1. Big picture

```
┌──────────────── Paper / Purpur 26.x server (JVM, Java 25) ────────────────┐
│  VibeMAP plugin (Java, small)                                              │
│   - listens for block/chunk changes  → batches dirty chunk coords          │
│   - samples player positions          → every 500 ms                        │
│   - public API for other plugins      → layers, markers, shapes, widgets    │
│   - extracts + supervises native daemon, restarts with backoff             │
└───────────────┬────────────────────────────────────────────────────────────┘
                │ stdin/stdout, newline-delimited JSON (protocol §5)
┌───────────────▼────────────────────────────────────────────────────────────┐
│  vibemap daemon (Rust, native binary, separate process)                    │
│   anvil → nbt → world → render → tiles on disk (WebP)                      │
│   web: axum HTTP server (UI, tiles, settings, markers, SSE live feed)      │
└───────────────┬────────────────────────────────────────────────────────────┘
                │ HTTP + SSE
┌───────────────▼──────────────┐
│ Web UI (TypeScript, WebGL2)  │  custom viewer, springy & smooth
└──────────────────────────────┘
```

The renderer never asks the server to load chunks. It reads region files (`.mca`) straight from disk.
The plugin's dirty-chunk events are **hints**. The source of truth is the per-chunk timestamp in the
region file header, compared against the timestamp we last rendered.

The same binary also runs standalone: `vibemap render <world-dir> --out <dir>` renders a world with no
server, used for tests, benchmarks and offline users.

## 2. Repository layout

```
Cargo.toml                 workspace
crates/
  vibemap-nbt/             zero-copy NBT reader
  vibemap-anvil/           region file access + decompression
  vibemap-palette/         block/biome colour tables, heuristics, colorgen
  vibemap-world/           chunk decoding: block/biome/height access
  vibemap-render/          column walk, shading, tinting, pyramid, encoding
  vibemap-markers/         layer/marker/widget model shared by daemon + web
  vibemap-web/             axum server + SSE + static UI embedding
  vibemap/                 binary: CLI, daemon, scheduler, render state
plugin/                    Gradle (Kotlin DSL) Paper plugin, Java 25
web/                       Vite + TypeScript UI (built into web/dist, embedded in binary)
bench/                     benchmark scripts and results
.github/workflows/         CI: linux-musl x86_64 + windows-msvc x86_64, plugin jar bundling natives
```

## 3. World layout (26.x)

Region directories are resolved by probing, in order:
1. `<world>/dimensions/<namespace>/<key>/region` (26.1+ vanilla layout)
2. `<world>/region`, `<world>/DIM-1/region`, `<world>/DIM1/region` (legacy / Paper per-world folders)

When running under the plugin, it sends the resolved region dir explicitly.

## 4. Rust crates: responsibilities and interfaces

General rules for all crates:
- `#![forbid(unsafe_code)]` in every library crate (anvil included: it reads region files instead of mapping them).
- No panics on malformed input: corrupt chunks return `Err` and get skipped with a log line.
- Reuse buffers. The hot path should not allocate per chunk once warmed up.
- Every crate has unit tests with synthetic data. No real world files in the repo.

### 4.1 `vibemap-nbt`
Big-endian, uncompressed NBT over a borrowed `&[u8]`. Lazy: compounds are slices; `get(name)` scans
and skips unrelated tags without allocating. Long arrays are exposed as raw big-endian byte slices with an
iterator/indexing helper (`LongArray<'a>`), never copied. Strings are Java "modified UTF-8"; expose as
`&[u8]` with a lossless `to_str()` for the ASCII fast path.

### 4.2 `vibemap-anvil`
- `Region::open(path)` parses the 8 KiB header (1024 locations, 1024 timestamps) and reads chunks
  with positioned reads; `Region::open_buffered(path, buf)` reads the whole file in one call (used for
  full renders). No mmap: Windows can't resize a mapped file and Linux can SIGBUS when the server
  truncates one, and the crate is `forbid(unsafe_code)`.
- zlib/gzip inflate uses libdeflate (whole-buffer, ~1.6× faster than streaming zlib-rs on chunk data).
- `region.timestamp(cx, cz) -> u32`, `region.chunk_present(cx, cz)`.
- `region.read_chunk(cx, cz, &mut Decompressor, &mut Vec<u8>) -> Result<Option<()>>` decompresses into a caller-owned buffer.
- Compression types: 1 gzip, 2 zlib, 3 none, 4 LZ4 (lz4-java `LZ4Block` framing), +128 = external `c.<x>.<z>.mcc` file. 127 (custom) → error.
- Region coordinates are parsed from file names `r.<x>.<z>.mca`.

### 4.3 `vibemap-palette`
- A **palette file** (JSON, schema below) maps block names → RGBA + tint kind, and biome names → grass/foliage/water tints.
- At load, block names are interned into a dense `BlockId(u16)`. `Palette::block(name) -> BlockId`. Unknown names fall back to a name heuristic (e.g. `*_log` → bark brown, `*leaves` → foliage tint) and are cached.
- `Palette::color(BlockId) -> BlockColor { rgba: [u8;4], tint: Tint }` is a flat array index. `Tint ∈ {None, Grass, Foliage, Water}`.
- Special flags derived from colours: alpha 0 = invisible (walk past it), alpha 255 = opaque, otherwise translucent (blend and continue).
- Producers of palette files:
  1. **Plugin exporter** (Java): `BlockData#getMapColor()` for every block plus biome tints from the registry. Always available, no licensing issues.
  2. **`vibemap colorgen --client-jar <jar>`**: average texture colours from the user's own client jar (nicer looking). Opt-in download in plugin config (`palette.download-client-jar`).
  3. **Built-in fallback** compiled into the binary (hand-written table for common blocks + heuristics) for standalone CLI use.

Palette JSON:
```json
{ "version": 1,
  "blocks": { "minecraft:stone": { "rgba": [125,125,125,255], "tint": "none" } },
  "biomes": { "minecraft:plains": { "grass": [145,189,89], "foliage": [119,171,47], "water": [63,118,228] } } }
```

### 4.4 `vibemap-world`
Decodes one chunk's NBT into a `Chunk` view (DataVersion, xPos/zPos, Status, sections, Heightmaps).
Only `Status == "minecraft:full"` chunks render. Sections keep **packed** block data plus a local
palette→`BlockId` map. Unpacking is lazy per access. Biomes come from 4×4×4 cells with their own palette.
- `chunk.surface_y(x, z) -> i32` from `WORLD_SURFACE` heightmap (9 bits/entry, no spanning, value = top non-air y + 1 − min_y).
- `chunk.block(x, y, z) -> BlockId`, `chunk.biome(x, y, z) -> BiomeId`.
- Packed long arrays: bits per entry = max(4, ceil(log2(palette_len))) for blocks, max(1, …) for biomes. Entries never span longs (1.16+ format).
- A reusable `ChunkDecoder` holds scratch buffers.

### 4.5 `vibemap-render`
- **Column walk**: from `surface_y − 1` downward. Invisible → continue. Water → count depth (cap 24), then blend water tint over the floor colour by depth. Translucent → alpha-blend, continue (cap 8). Opaque → stop.
- **Ceiling** (`RenderOptions::ceiling`): for dimensions with a roof (the Nether, ceiling 127) a column whose surface is above the ceiling starts at the first open block below it, so the map shows the floor. The daemon records each world's render options in `<out>/state/<world>.render-opts` and re-renders a world once when they change.
- **Height tiles**: next to each colour tile, a 16-bit `.h.png` of terrain heights feeds the 3D view and the 2D relief (see [docs/TERRAIN3D.md](docs/TERRAIN3D.md)).
- **Shading** (squaremap-like): compare height with the column to the north. Higher = brighter, lower = darker, equal = neutral. Needs one overscan row from the north neighbour chunk, including across region borders.
- **Tiles**: lod 0 = 1 block per pixel, 512×512 = one region. lod k covers 2^k regions per side, downscaled to 512×512 (box filter that ignores transparent pixels). Default max lod = 6.
- Tile path: `<out>/tiles/<world>/<lod>/<tx>_<tz>.webp`.
- Incremental: re-render only dirty chunks into the existing lod-0 tile (decode → patch → encode), then rebuild the ancestor chain.
- Encoding: lossless WebP (`image-webp`, pure Rust) by default, PNG optional.

### 4.6 `vibemap-markers`
The model behind the module API, shared by daemon and web server. Serde types:
- **Layer**: `id`, `label`, `world`, `priority`, `default_visible`, `categories: Vec<Category>` (a tree: categories have child categories), `markers`.
- **Marker** (every marker has `id`, `category` (path, optional), `label`, `tooltip`, `popup` (rich text subset), `style`):
  `Point { pos, icon }`, `Polygon { points, holes }` (areas), `Polyline { points }`, `Circle { center, radius }`, `Rect { min, max }`.
- **Style**: stroke colour/width/opacity, fill colour/opacity, z-index, min/max zoom.
- **Widget** (custom window on the map, e.g. a clock or weather): `id`, `title`, `anchor` (corner + offset, or world-anchored pos), `components: Vec<Component>`, `closable`, `owner`. Components are a **declarative, safe** set: `Text`, `KeyValue`, `Progress`, `Icon`, `Clock { world, ticks, ticking }`, `Weather { world, state }`, `List`, `Divider`. There is no arbitrary HTML/JS, so the UI renders widgets with consistent styling and animation. Admins show or hide each widget in the editor; built-in widgets (owner `VibeMAP`) start hidden, other plugins' widgets start shown, and hidden ones are never sent to viewers (see [docs/EDITOR.md](docs/EDITOR.md)).
- **Effect** (moving particles, see [docs/EFFECTS.md](docs/EFFECTS.md)): `id`, `world`, `label`, `owner`, zoom range, a `look`, and one of `Field { min, max, cols, rows, u, v }`, `Emitter { pos, rate, lifetime, direction, spread, speed, drift, radius }`, `Path { points, speed, spacing, reverse, both_ways, closed }`. The browser simulates them; deltas go to the effect's world.
- A `MarkerStore` applies ops (`upsert_layer`, `remove_layer`, `upsert_marker`, `remove_marker`, `set_markers`, `upsert_widget`, `remove_widget`, `upsert_effect`, `remove_effect`, `remove_owner`) and emits deltas. It is persisted to `markers.json` (with the editor's widget visibility choices) so the map works after a restart.

### 4.7 `vibemap-web`
axum + tokio. Routes:
- `GET /` and static assets: the UI, embedded via `rust-embed` from `web/dist`. Any other path without a file extension (including the editor page, `/editor`) serves the UI too.
- `GET /api/settings`: worlds, spawn, max lod, tile size, format, UI options (branding), `editor`, `heights`.
- `GET /tiles/{world}/{lod}/{x}_{z}.{ext}`: from disk, `ETag` + `Cache-Control`.
- `GET /branding/{file}`: server branding images from `<out>/branding/` (image types only, 4 MiB cap).
- `GET /api/markers/{world}`: layers + markers snapshot. `GET /api/widgets`: shown widgets. `GET /api/players`: player snapshot.
- `GET /api/live` (SSE): events `players`, `tiles` (invalidated tile keys, so clients crossfade in fresh tiles), `markers` (deltas), `widgets` (deltas).
- `/api/editor/*`: login, session, ops and widget visibility for the admin editor ([docs/EDITOR.md](docs/EDITOR.md)).
- **Static mode** (`web.mode = "static"`): writes `settings.json`, `markers/<world>.json`, `widgets.json` and `players.json` (every 1 s) into the output dir for nginx/CDN hosting. The UI falls back to polling when SSE is unavailable.

### 4.8 `vibemap` (binary)
Subcommands: `render <world-dir> --out <dir> [--world-name n] [--dimension d] [--threads N] [--palette f] [--format webp|png] [--max-lod k] [--force] [--no-heights]`,
`daemon` (configured by the plugin's `hello` on stdin), `serve --out <dir> [--bind addr]`,
`colorgen --client-jar <jar> -o palette.json`, `bench <world-dir>`.
- **Scheduler**: rayon pool for rendering, tokio runtime for web + protocol I/O.
- **Render state**: `<out>/state/<world>.bin` holds per-region `[u32; 1024]` last-rendered chunk timestamps. On startup, a full scan compares the state against region headers and queues stale chunks.
- **Pause**: while tile updates are paused, dirty hints accumulate and a running pass holds between region batches; resuming continues where it was.
- **Dirty handling**: dirty hints are recorded. Every `recheck_interval` (default 5 s) the region headers of hinted regions are re-read, and chunks whose timestamp advanced are rendered.

## 5. Plugin ⇄ daemon protocol (v1)

Newline-delimited JSON on the daemon's stdin (plugin → daemon) and stdout (daemon → plugin).
stderr = free-form logs. Every message has `"t"` (type).

Plugin → daemon:
| t | fields |
|---|---|
| `hello` | `protocol: 1`, `plugin_version`, `out_dir`, `web: {bind, port, mode, public_url?, editor_login_minutes?}`, `palette_path`, `worlds: [{name, dimension, region_dir, min_y, height, spawn: [x,y,z]}]`, `ui`, `render_threads`, `paused?` |
| `dirty` | `world`, `chunks: [[cx,cz], …]` (batched, ≤ 1/s) |
| `saved` | `world` (autosave finished, recheck now) |
| `players` | `players: [{uuid, name, world, x, y, z, yaw, health, armor}]` (every 500 ms) |
| `world_info` | `world`, `time`, `weather: "clear"|"rain"|"thunder"` (every 1 s, drives built-in clock/weather widgets) |
| `markers` | `ops: [MarkerOp, …]` (§4.6) |
| `ui` | `ui` (branding and UI options after `/vibemap reload`) |
| `command` | `id`, `cmd: "render_full"|"render_radius"|"pause"|"resume"|"status"|"editor_link"`, `args` |
| `shutdown` | — |

Daemon → plugin:
| t | fields |
|---|---|
| `ready` | `protocol: 1`, `version`, `url` |
| `progress` | `world`, `done`, `total`, `rate`, `job?` (the command id of a forced render) |
| `render_done` | `job`, `world`, `regions`, `rendered`, `chunks`, `secs`, `cancelled`, `error?` (end of a forced render) |
| `reply` | `id`, `ok`, `message` (`editor_link`: JSON `{url, code, minutes}`) |
| `log` | `level`, `msg` |

## 6. Plugin (Java, Paper 26.x API, Java 25)
- `paper-plugin.yml`, compiled against `paper-api 26.1.2`. Purpur works because it is Paper-API compatible.
- Natives are bundled at `natives/{windows-x86_64/vibemap.exe, linux-x86_64/vibemap}`, extracted to the data folder (by hash), spawned, and supervised with exponential-backoff restarts.
- Dirty events: block place/break/burn/explode/fade/form/grow/spread, pistons, structure grow, fluid flow, entity change block, chunk populate/generate. Collected into a concurrent set and flushed every 1 s.
- Commands: `/vibemap render <world> [radius]` (with a progress boss bar for whoever started it), `/vibemap status`, `/vibemap pause|resume` (the pause survives restarts), `/vibemap reload`, `/vibemap editor [name]`.
- **Public API** (`plugin/api`, its own Gradle module published on JitPack as `com.github.bladestech:VibeMAP` and bundled into the plugin jar; guide in [docs/API.md](docs/API.md); `VibeMapAPI` via Bukkit `ServicesManager`): builders for layers, categories, markers (point/area/line/circle/rect), widgets and particle effects. Calls are thread-safe and coalesced into `markers` ops.
- Palette export on first start (and when the server version changes): `palette.json` from map colours + biome registry.

## 7. Performance principles
1. Never touch the server main thread for rendering. The plugin does O(1) work per event.
2. Whole-file region reads + parallel decompression, per-thread reusable buffers.
3. Skip, don't parse: NBT traversal skips unneeded subtrees; sections unpack lazily.
4. Heightmaps let us jump straight to the surface.
5. Incremental everything: timestamp-diffed chunks, patched tiles, ancestor-only pyramid rebuilds.
6. Benchmarks (`cargo bench` + `bench/`) on a fixed world gate performance regressions.
