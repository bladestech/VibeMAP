# VibeMAP

An absurdly efficient, top-down web map for **Paper / Purpur 26.x** Minecraft servers, in the spirit
of squaremap. Rendering is done in Rust, outside the server process, straight from the region files.

## Honesty notice: this project is vibecoded

VibeMAP was built mostly by AI:
- **Architecture, interfaces, review and integration:** Claude Opus
- **Most module implementations:** Claude Haiku subagents, working in parallel against fixed specs and tests
- **Web UI design and implementation:** Qwen4-Max via qoder-cli

A human steers it. Read the code before trusting it, and file issues when it's wrong.

## Status

Early development. See [ARCHITECTURE.md](ARCHITECTURE.md) for the design.

## Features (planned for v1)

- Top-down surface map with biome tints, water depth and height shading
- Incremental rendering: only changed chunks are re-rendered, driven by region file timestamps
- Single native binary with a built-in web server, or static files for nginx/CDN hosting
- Live player positions and tile updates over Server-Sent Events
- Module API: other plugins can draw layers, nested categories, markers, areas, lines, circles and
  live **widgets** (clock, weather, custom panels)
- Standalone CLI: `vibemap render <world> --out <dir>`

## License

MIT
