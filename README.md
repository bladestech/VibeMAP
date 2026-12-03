<div align="center">

<img width="160" height="160" alt="VibeMAP" src="docs/brand/logo-256.png" />

# VibeMAP

**A fast, live, top-down web map for Minecraft servers. Openly vibecoded.**

[![Release](https://img.shields.io/github/v/release/bladestech/VibeMAP?include_prereleases&label=release&color=1c8c32&logo=github&style=for-the-badge&labelColor=1f2328)](https://github.com/bladestech/VibeMAP/releases)
[![Minecraft](https://img.shields.io/badge/Minecraft-26.1%2B-1c8c32?style=for-the-badge&labelColor=1f2328&logo=data:image/svg%2bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAxNiAxNiIgc2hhcGUtcmVuZGVyaW5nPSJjcmlzcEVkZ2VzIj48cmVjdCB3aWR0aD0iMTYiIGhlaWdodD0iMTYiIGZpbGw9IiM4YTVhM2IiLz48cmVjdCB3aWR0aD0iMTYiIGhlaWdodD0iNSIgZmlsbD0iIzZhYWEzYSIvPjxyZWN0IHg9IjIiIHk9IjUiIHdpZHRoPSIyIiBoZWlnaHQ9IjIiIGZpbGw9IiM2YWFhM2EiLz48cmVjdCB4PSI3IiB5PSI1IiB3aWR0aD0iMiIgaGVpZ2h0PSIzIiBmaWxsPSIjNmFhYTNhIi8+PHJlY3QgeD0iMTIiIHk9IjUiIHdpZHRoPSIyIiBoZWlnaHQ9IjIiIGZpbGw9IiM2YWFhM2EiLz48cmVjdCB4PSI0IiB5PSIxMCIgd2lkdGg9IjIiIGhlaWdodD0iMiIgZmlsbD0iIzZiNDMyOSIvPjxyZWN0IHg9IjEwIiB5PSIxMiIgd2lkdGg9IjIiIGhlaWdodD0iMiIgZmlsbD0iIzZiNDMyOSIvPjxyZWN0IHg9IjEyIiB5PSI4IiB3aWR0aD0iMSIgaGVpZ2h0PSIxIiBmaWxsPSIjYTc3NzRmIi8+PHJlY3QgeD0iMiIgeT0iMTMiIHdpZHRoPSIxIiBoZWlnaHQ9IjEiIGZpbGw9IiNhNzc3NGYiLz48L3N2Zz4=)](#minecraft-versions)
[![Java](https://img.shields.io/badge/Java-25-1c8c32?logo=openjdk&style=for-the-badge&labelColor=1f2328)](#minecraft-versions)
[![Rust](https://img.shields.io/badge/Rust-daemon-1c8c32?logo=rust&style=for-the-badge&labelColor=1f2328)](ARCHITECTURE.md)
[![Build](https://img.shields.io/github/actions/workflow/status/bladestech/VibeMAP/ci.yml?branch=main&label=build&logo=githubactions&style=for-the-badge&labelColor=1f2328)](https://github.com/bladestech/VibeMAP/actions/workflows/ci.yml)
[![License](https://img.shields.io/github/license/bladestech/VibeMAP?color=1c8c32&logo=opensourceinitiative&style=for-the-badge&labelColor=1f2328)](LICENSE)

[![Live demo](https://img.shields.io/badge/Live%20demo-2ea043?style=for-the-badge&logo=googlemaps&logoColor=white)](https://bladestech.github.io/VibeMAP/demo/)
[![Website](https://img.shields.io/badge/Website-2ea043?style=for-the-badge&logo=googlechrome&logoColor=white)](https://bladestech.github.io/VibeMAP/)
[![Download](https://img.shields.io/badge/Download-2ea043?style=for-the-badge&logo=data:image/svg%2bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAxNiAxNiI+PHBhdGggZmlsbD0iI2ZmZiIgZD0iTTcgMWgydjdsMi41LTIuNSAxLjQgMS40TDggMTEuOCAzLjEgNi45bDEuNC0xLjRMNyA4eiIvPjxwYXRoIGZpbGw9IiNmZmYiIGQ9Ik0yIDEyaDJ2MS41aDhWMTJoMnYzLjVIMnoiLz48L3N2Zz4=)](https://github.com/bladestech/VibeMAP/releases/latest)
[![Getting started](https://img.shields.io/badge/Getting%20started-2ea043?style=for-the-badge&logo=data:image/svg%2bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAxNiAxNiI+PHBhdGggZmlsbD0iI2ZmZiIgZD0iTTQgMmwxMCA2LTEwIDZ6Ii8+PC9zdmc+)](#quick-install)
[![Docs](https://img.shields.io/badge/Docs-2ea043?style=for-the-badge&logo=data:image/svg%2bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAxNiAxNiI+PHBhdGggZmlsbD0iI2ZmZiIgZmlsbC1ydWxlPSJldmVub2RkIiBkPSJNMyAxaDdsNCA0djEwSDN6TTkuNSAxLjhWNS41aDMuN3pNNSA3LjVoNnYxLjNINXpNNSAxMGg2djEuM0g1ek01IDEyLjVoNHYxLjNINXoiLz48L3N2Zz4=)](#documentation)
[![Changelog](https://img.shields.io/badge/Changelog-2ea043?style=for-the-badge&logo=data:image/svg%2bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAxNiAxNiI+PHJlY3QgZmlsbD0iI2ZmZiIgeD0iMS41IiB5PSIyLjUiIHdpZHRoPSIyIiBoZWlnaHQ9IjIiIHJ4PSIuNSIvPjxyZWN0IGZpbGw9IiNmZmYiIHg9IjUiIHk9IjIuNSIgd2lkdGg9IjkuNSIgaGVpZ2h0PSIyIiByeD0iLjUiLz48cmVjdCBmaWxsPSIjZmZmIiB4PSIxLjUiIHk9IjciIHdpZHRoPSIyIiBoZWlnaHQ9IjIiIHJ4PSIuNSIvPjxyZWN0IGZpbGw9IiNmZmYiIHg9IjUiIHk9IjciIHdpZHRoPSI5LjUiIGhlaWdodD0iMiIgcng9Ii41Ii8+PHJlY3QgZmlsbD0iI2ZmZiIgeD0iMS41IiB5PSIxMS41IiB3aWR0aD0iMiIgaGVpZ2h0PSIyIiByeD0iLjUiLz48cmVjdCBmaWxsPSIjZmZmIiB4PSI1IiB5PSIxMS41IiB3aWR0aD0iNyIgaGVpZ2h0PSIyIiByeD0iLjUiLz48L3N2Zz4=)](CHANGELOG.md)

</div>

VibeMAP is a live web map for Paper and its forks, such as Purpur, in the spirit of squaremap.
A small Java plugin feeds a native Rust daemon that renders straight from the region files,
outside the server process, and serves the map itself: texture-realistic colours, live players,
a 3D terrain view and an admin map editor.

**[Try the live demo](https://bladestech.github.io/VibeMAP/demo/)**: the real UI in your browser,
on a procedural world with simulated players, particle effects and a working editor (changes
stay in your tab).

It is fast. Full render of the same 50,176-chunk world on one machine, default settings, median
of three runs (recorded 2026-12-03 on a Ryzen 5 5600, Paper 26.3):

| Renderer | Full render | Chunks per second |
| --- | --- | --- |
| **VibeMAP 0.3.1** | **0.70 s** | **71,680** |
| squaremap 1.4.4 | 3.92 s | 12,800 |
| Pl3xMap 26.3-557 | 13.0 s | 3,857 |

These tools don't all draw the same kind of map, and your hardware and world will give different
numbers. The method, raw results and caveats are in [bench/](bench/README.md); BlueMap is still to
be measured. For a feature-by-feature comparison, including where the others are the better
choice, see the [comparison page](https://bladestech.github.io/VibeMAP/compare.html) on the
[project website](https://bladestech.github.io/VibeMAP/).

> [!IMPORTANT]
> **VibeMAP is vibecoded, and says so.** Claude Opus designed, reviewed, integrated and
> benchmarked it; Claude Haiku subagents wrote most modules against fixed specs and tests; Qwen4-Max
> designed and built the web UI (its briefs are in [docs/ui-briefs](docs/ui-briefs)). A human
> steers it. Read the code before trusting it, and open an issue when it's wrong.

## Features

<table>
<tr>
<td width="50%" valign="top">

**🗺️ A map that looks like the game**<br>
Texture-realistic block colours with biome tints and blending, water depth and vanilla-style
height shading. No flat palette.

</td>
<td width="50%" valign="top">

**⚡ Absurdly fast rendering**<br>
Region files are read directly by a native daemon. Only changed chunks re-render, and the
7-level zoom pyramid is rebuilt in memory.

</td>
</tr>
<tr>
<td valign="top">

**🏔️ 3D terrain**<br>
Switch to 3D and the camera swings in and slowly orbits; grab the map to take over. The sun
follows server time. A 2D relief hillshade uses the same height data.

</td>
<td valign="top">

**🟢 Live**<br>
Players move smoothly, changed tiles crossfade in, and markers and widgets update instantly over
Server-Sent Events.

</td>
</tr>
<tr>
<td valign="top">

**✏️ Admin map editor**<br>
Lives at `/editor`, behind a login: `/vibemap editor` gives a one-time code (also from the
console). Admins build their own nested layers
(countries, islands, cities, alliances, anything) and draw areas, lines and markers with snapping.

</td>
<td valign="top">

**🔎 Search, measure and waypoints**<br>
Find players, places, layers or coordinates, measure distances and areas, keep personal
waypoints and share links to any view.

</td>
</tr>
<tr>
<td valign="top">

**🧩 A module API**<br>
Other plugins draw layers with nested categories, markers, areas, lines and circles, plus live
widgets such as a clock, weather or custom panels. Admins choose which widgets visitors see in
the editor; the built-in clock and weather start hidden.

</td>
<td valign="top">

**📦 Easy to host**<br>
One jar with both native daemons inside and a built-in web server, or static files for nginx
or a CDN. Works on phones too.

</td>
</tr>
</table>

## Quick install

1. Download the latest `VibeMAP-*.jar` from the
   [releases](https://github.com/bladestech/VibeMAP/releases/latest). **The jar is all you need:**
   both native daemons are inside it and the plugin starts the right one for you.
2. Put it in your server's `plugins` folder and start the server.
3. Open `http://<your-server>:8100/`. The map renders in the background and fills in live.

Settings (bind address, port, worlds, zoom levels, tile format, public URL) are in
`plugins/VibeMAP/config.yml`.

The separate `vibemap-*-linux-x86_64` and `vibemap-*-windows-x86_64.exe` downloads are optional:
the same program on its own, for rendering a world without a server
(`vibemap render <world> --out <dir>`, then `vibemap serve --out <dir>` or any static host).

## Minecraft versions

| Minecraft | Java | Server | Platforms |
| --- | --- | --- | --- |
| **26.1 and newer** | 25 | Paper, Purpur | Windows x86_64, Linux x86_64 |

ARM servers aren't supported yet.

## Commands and permissions

| Command | Permission (default: op) |
| --- | --- |
| `/vibemap render <world> [radius]`, `status`, `pause`, `resume`, `reload` | `vibemap.admin` |
| `/vibemap editor`: a one-time login for the editor at `<map>/editor` (console: `/vibemap editor [name]`) | `vibemap.editor` |

Players with `vibemap.hidden` never appear on the live map.

`/vibemap render world` force re-renders the whole world. `/vibemap render world 500` re-renders
the regions within 500 blocks of you, or of the world spawn when run from the console. Normal map
updates need neither: changed chunks re-render on their own. While a render runs, whoever started
it sees a progress bar with an estimate of the time left, and gets a summary when it finishes; the
console logs every 10%.

`/vibemap pause` stops tile updates (for example during a build event or heavy load): the map keeps
its current tiles, changes are remembered, and a running render holds where it is. `/vibemap resume`
catches up. The pause survives restarts, and `/vibemap status` shows it.

Nether worlds are drawn below the bedrock roof, so the map shows the floor, lava lakes and
fortresses instead of a flat roof.

## Branding

Make the map your server's own in the `ui:` section of `plugins/VibeMAP/config.yml`, then run
`/vibemap reload`:

```yaml
ui:
  title: Skyhaven SMP
  tagline: SURVIVAL · SINCE 2024     # "" hides it
  logo: logo.png                     # a file in plugins/VibeMAP/web/branding/, or an https:// URL
  favicon: ""                        # empty = the logo
  accent: "#ff7a1a"                  # buttons, highlights and selections
  link: https://discord.gg/yourinvite
```

## Themes and embedding

Viewers can switch between two UI styles in the Settings menu (remembered per browser):

- **Default** — translucent glass chrome with `Auto`, `Light` and `Dark` appearance options.
- **Lite** — flat matte carbon with emerald accents (or your server's `ui.accent` branding colour)
  and zero transparency, blur or glow effects.

To embed a live map on your server website or wiki, add `?embed` to the map URL in an `<iframe>`:

```html
<iframe
  src="https://map.yourserver.example/?embed&scroll=ctrl"
  width="100%"
  height="480"
  style="border:0;border-radius:12px"
  loading="lazy">
</iframe>
```

Embed mode defaults to **Lite** (without changing the visitor's saved full-map theme), skips the
splash screen, keeps world-anchored widgets while hiding corner HUD widgets, and condenses controls
into a slim top bar (world switcher, floating Layers menu and `2D | 3D`) plus a compact zoom bar
and 3D north compass. Standard `#world;x;z;zoom;3d=pitch,yaw` hashes work too.

| Query parameter | Effect |
| --- | --- |
| `?embed` / `?embed=1` | Enable reduced-HUD embed mode (Lite theme by default) |
| `?style=default` / `?style=lite` | Override UI theme without modifying `localStorage` |
| `?scroll=ctrl` | Require `Ctrl + scroll` to zoom so scrolling the host page isn't hijacked |
| `?scroll=off` | Disable mouse-wheel zoom completely |
| `?orbit=1` | Start a slow 3D orbit automatically when opening a `#...;3d=pitch,yaw` view |
| `?widgets=1` | Also show corner HUD widgets inside an embed |

## Running it on a public server

- Put the map behind a reverse proxy with **HTTPS** (nginx, Caddy) if anyone uses the editor, and
  set `web.public-url` so editor links point at it. See [SECURITY.md](SECURITY.md).
- For big audiences, set `web.mode: static` (or `both`) and serve the files from nginx or a CDN.
- `region-file-compression=lz4` in Paper's `server.properties` makes renders faster still.

## Moving from squaremap?

If you already run squaremap-compatible plugins (claims, towns, warps, weather, etc.), or you are
a developer wanting to preview how your existing squaremap integration looks inside VibeMAP before
writing a native hook, try **[VibeMAP-SMbridge](https://github.com/bladestech/VibeMAP-SMbridge)** —
an optional, experimental separate addon jar that implements `squaremap-api` on top of
`VibeMapAPI` (and automatically skips plugins that already support VibeMAP natively).

## For plugin developers

Add the API from [JitPack](https://jitpack.io/#bladestech/VibeMAP) as a compile-only dependency:

```kotlin
repositories { maven("https://jitpack.io") }
dependencies { compileOnly("com.github.bladestech:VibeMAP:v0.4.0") }
```

```java
VibeMapAPI api = VibeMapAPI.get().forPlugin(this);
MapLayer towns = api.layer("towns").label("Towns").world("world").update();
towns.point("spawn", 0, 0).label("Spawn").tooltip("The hub").update();
```

Layers, categories, markers, popups, widgets and [particle effects](docs/EFFECTS.md) are all
declarative, thread-safe and removed automatically when your plugin disables. The
**[API guide](docs/API.md)** covers setup, every builder and a complete example.

## Documentation

| Using it | How it works |
| --- | --- |
| [Quick install](#quick-install) | [Architecture](ARCHITECTURE.md) |
| [Commands and permissions](#commands-and-permissions) | [Admin editor](docs/EDITOR.md) |
| [Themes and website embedding](#themes-and-embedding) | [3D terrain](docs/TERRAIN3D.md) |
| [Public servers](#running-it-on-a-public-server) and [security](SECURITY.md) | [Benchmarks](bench/README.md) |
| [Changelog](CHANGELOG.md) · [Plugin API guide](docs/API.md) | [Particle effects API](docs/EFFECTS.md) |

<details>
<summary><b>Building from source</b></summary>

<br>

You need Rust (stable), Node.js 24 and Java 25.

```shell
cd web && npm ci && npm run build && cd ..   # the UI is embedded in the binary
cargo build --release -p vibemap              # target/release/vibemap
cd plugin && ./gradlew build                  # put natives in plugin/natives/<os>-x86_64/ first
```

The standalone CLI renders without a server: `vibemap render <world> --out <dir>`, then
`vibemap serve --out <dir>`. The web UI can be developed against a mock world with
`cd web && npm run dev`.

The project website in `site/` is plain HTML with no build step: preview it with
`python -m http.server 8090 --directory site`.

</details>

## License

VibeMAP is released under the [MIT License](LICENSE). Copyright (c) 2026 VibeMAP contributors.
