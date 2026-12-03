# Benchmarks

Full-render comparison of VibeMAP with other Minecraft web map plugins on one machine. Every number
names the renderer version it was recorded with.

## Latest results

Recorded 2026-12-03. AMD Ryzen 5 5600 (6 cores, 12 threads), 16 GB RAM, Windows 11, Paper 26.3,
server JVM `-Xms4G -Xmx4G`. World: seed `vibemap`, a 3,584-block square around spawn (the central
7×7 regions of a world pregenerated with Chunky), 50,176 chunks in 49 region files, 445 MB.
Default settings for every renderer. Median of three runs.

| Renderer | Runs | Median | Chunks/s | CPU time | Peak server memory |
| --- | --- | --- | --- | --- | --- |
| **VibeMAP 0.3.1** | 0.70, 0.75, 0.70 s | **0.70 s** | **71,680** | 5.2 s (daemon) | 2.0 GB + 593 MB daemon |
| squaremap 1.4.4 | 4.73, 3.92, 3.91 s | 3.92 s | 12,800 | 30 s | 3.5 GB |
| Pl3xMap 26.3-557 | 14.3, 12.7, 13.0 s | 13.0 s | 3,857 | 61 s | 4.4 GB |
| BlueMap 5.30 | not measured yet | | | | |

Raw results: [results/](results/) (one JSON per renderer, with every run, the idle reading before it,
tick samples and the renderer's own "finished" line).

Notes:

- These tools make different maps. squaremap and Pl3xMap render top-down 2D maps like VibeMAP;
  BlueMap builds full 3D models, which is much more work per chunk.
- Each Pl3xMap run spent 4 to 5.5 s after the command before it touched the first chunk; that wait
  is part of the time an admin sees.
- The server uses a fixed 4 GB heap, so its memory figure mostly shows how much of that heap a
  render touched.
- dynmap is left out for now: its default setup renders three maps per world, and a full render of
  this world would take about 5.5 hours here.
- squaremap, Pl3xMap and BlueMap can be tuned for more speed (more threads, fewer maps); these are
  the settings a new install gets. VibeMAP renders in a separate native process, which keeps load off
  the server's own threads but means it uses CPU outside the server's limits.

## Method

1. One renderer at a time: [`run-bench.py`](run-bench.py) leaves only it and spark (for tick
   timings) in the bench server's `plugins/` folder.
2. Output is cleared before the first run; configs are the defaults apart from a free web port.
   BlueMap is limited to the Overworld so every tool renders the same world.
3. Before each run the script waits until the rest of the machine is idle (other CPU under 8% and
   network under 512 KiB/s for a full minute) and records that reading.
4. The clock runs from the renderer's own full-render command to its own "finished" message on the
   server console. Pl3xMap and BlueMap log nothing when done, so their status commands are polled
   (every 0.25 s and 2 s) and the clock stops at the first idle reply. Pl3xMap renders the world by
   itself on startup; that finishes before the timed run.
5. Three runs per renderer, median reported; a run over 30 minutes is done once and marked.
6. CPU time is read from the operating system at the start and at the finish, summed over all cores.

## Running it

The bench server (`server/`), worlds (`worlds/`) and plugin jars (`jars/<renderer>/`) are not in git.
With them in place:

```shell
python bench/run-bench.py run vibemap     # or squaremap, pl3xmap, bluemap, dynmap
python bench/summarize.py                 # writes site/data/benchmarks.json for the website
```

`python bench/run-bench.py setup <renderer>` starts the server untimed so a renderer writes its
default config. Needs Python 3 with `psutil`.

[RESULTS.md](RESULTS.md) holds an earlier, informal VibeMAP-vs-squaremap comparison from
2026-12-01 on the full 148,225-chunk world, made with an unreleased build.
