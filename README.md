<p align="center"><img src="docs/brand/logo-256.png" alt="VibeMAP logo" width="128" height="128"></p>

# VibeMAP

A fast, top-down live web map for **Paper / Purpur 26.x** Minecraft servers, in the spirit of
squaremap. A small Java plugin feeds a native Rust daemon that renders straight from the region
files, outside the server process, and serves the map itself.

**Roughly 10× faster than squaremap** on a full render: a 148,000-chunk world takes 2.2 s instead of
about 21 s on a Ryzen 5 5600 ([method and numbers](bench/RESULTS.md)).

## Honesty notice: this project is vibecoded

VibeMAP was built mostly by AI:
- **Architecture, interfaces, review, integration and benchmarks:** Claude Opus
- **Most module implementations:** Claude Haiku subagents, working in parallel against fixed specs and tests
- **Web UI design and implementation:** Qwen4-Max via qoder-cli (the briefs are in [docs/ui-briefs](docs/ui-briefs))

A human steers it. Read the code before trusting it, and open an issue when it's wrong.

## Features

- **Texture-realistic colours** with biome tints, water depth, vanilla-style height shading and
  biome blending
- **Incremental rendering**: only chunks whose timestamps changed are re-rendered; a 7-level zoom
  pyramid is rebuilt in memory
- **3D terrain mode**: switch to 3D and the camera swings in and slowly orbits; grab the map to
  take over. Live sun position synced to server time, adjustable height and atmosphere
- **2D relief hillshade** from the same height tiles
- **Live updates** over Server-Sent Events: player positions, changed tiles (crossfaded in),
  markers and widgets
- **Admin map editor**: `/vibemap editor` sends an admin a one-time login link. Admins create
  nested layers of their own (countries, islands, cities, alliances, anything) and draw areas,
  lines, circles and rectangles with snapping, or place custom markers
- **Search** (players, places, layers, coordinates), **measure**, **minimap** and personal
  **waypoints** with share links
- **Module API** for other plugins: layers with nested categories, markers, areas, lines, circles,
  and live **widgets** (clock, weather, custom panels)
- One native binary with a built-in web server, or static files for nginx or a CDN
- Standalone CLI: `vibemap render <world> --out <dir>` without a server

## Requirements

- Paper or Purpur **26.1+**, Java 25
- Windows x86_64 or Linux x86_64 (the Linux binary is static musl). No ARM builds yet.

## Install

1. Download `VibeMAP-<version>.jar` from the [releases](https://github.com/bladestech/VibeMAP/releases)
   and put it in `plugins/`. Both native daemons are inside the jar.
2. Start the server. The map is at `http://<server>:8100/` and renders in the background.
3. Edit `plugins/VibeMAP/config.yml` (bind address, port, worlds, max zoom level, tile format,
   public URL) and restart.

### Commands and permissions

| Command | Permission (default: op) |
|---|---|
| `/vibemap render <world> [radius]`, `status`, `pause`, `resume`, `reload` | `vibemap.admin` |
| `/vibemap editor`: get a one-time editor login link | `vibemap.editor` |

Players with `vibemap.hidden` never appear on the live map.

### Running it on a public server

- Put the map behind a reverse proxy with **HTTPS** (nginx, Caddy) if anyone uses the editor:
  editor sessions are bearer tokens and plain HTTP exposes them. Set `web.public-url` to the
  public address so editor links point at it.
- For very large audiences, use `web.mode: static` (or `both`) and let nginx or a CDN serve the
  tiles.
- Faster renders: `region-file-compression=lz4` in Paper's `server.properties` makes chunk
  decompression several times cheaper (at the cost of bigger region files).

## For plugin developers

```java
VibeMapAPI api = VibeMapAPI.get().forPlugin(this);
MapLayer towns = api.layer("towns").label("Towns").world("world").update();
towns.point("spawn", 0, 0).label("Spawn").tooltip("The hub").update();
```

Everything a plugin creates is removed when it disables. See the `dev.vibemap.api` package for
layers, categories, shapes and widgets.

## Building from source

```sh
cd web && npm ci && npm run build && cd ..   # the UI is embedded in the binary
cargo build --release -p vibemap              # target/release/vibemap
cd plugin && ./gradlew build                  # put natives in plugin/natives/<os>-x86_64/ first
```

The web UI can be developed against a mock world: `cd web && npm run dev`.

## Docs

- [ARCHITECTURE.md](ARCHITECTURE.md): crates, protocol, plugin, performance principles
- [docs/EDITOR.md](docs/EDITOR.md) and [docs/TERRAIN3D.md](docs/TERRAIN3D.md)
- [CHANGELOG.md](CHANGELOG.md), [SECURITY.md](SECURITY.md)

## License

MIT, see [LICENSE](LICENSE).
