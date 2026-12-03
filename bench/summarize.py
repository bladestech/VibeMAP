#!/usr/bin/env python3
"""Turns bench/results/<date>-<renderer>.json into site/data/benchmarks.json for the website.

The newest result per renderer is used. A renderer without results is published as "pending",
never with made-up numbers. Every entry carries the renderer's version and the date it was
recorded on; the site shows both next to every number.
"""
import json, re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RESULTS = ROOT / "bench" / "results"
OUT = ROOT / "site" / "data" / "benchmarks.json"
CHUNKS = 50_176

# What each renderer produces with its default settings, so readers can judge the work done.
PROFILES = {
    "vibemap": {
        "name": "VibeMAP", "url": "https://github.com/bladestech/VibeMAP",
        "produces": "Top-down 2D map with texture-realistic colours and biome blending, 7 zoom levels "
                    "(WebP), plus height tiles for the 3D view and relief shading",
        "where": "A native daemon outside the server process reads the region files",
        "threads": "All cores (12 here)",
    },
    "squaremap": {
        "name": "squaremap", "url": "https://github.com/jpenilla/squaremap",
        "produces": "Top-down 2D map in the vanilla map style with biome blending, 4 zoom levels (PNG)",
        "where": "Inside the server JVM, through Paper's chunk system",
        "threads": "Default (scales with cores)",
    },
    "bluemap": {
        "name": "BlueMap", "url": "https://github.com/BlueMap-Minecraft/BlueMap",
        "produces": "Full 3D models of the terrain (hires tiles) plus lowres tiles for distant views; "
                    "perspective, flat and free-flight views",
        "where": "Inside the server JVM, reading region files itself",
        "threads": "2 render threads (default)",
    },
    "pl3xmap": {
        "name": "Pl3xMap", "url": "https://github.com/granny/Pl3xMap",
        "produces": "Top-down 2D map (vintage_story renderer, the default) with biome blending and "
                    "translucent water, 4 zoom levels (PNG)",
        "where": "Inside the server JVM",
        "threads": "Half the CPU threads (6 here, default)",
    },
    "dynmap": {
        "name": "dynmap", "url": "https://github.com/webbukkit/dynmap",
        "produces": "Three maps per world by default: flat (top-down), surface (isometric 3D-style) "
                    "and cave, each with its own zoom levels",
        "where": "Inside the server JVM",
        "threads": "Default (full renders use few threads unless parallelrendercnt is set)",
    },
}
# Observations from reading the raw console logs, shown next to the runs.
NOTES = {
    "pl3xmap": "Each run spent 4 to 5.5 s after the command before Pl3xMap touched the first chunk; "
               "the rendering itself took about 8.4 s. Both are part of the time an admin waits.",
}
# dynmap is left out for now: a default full render (three maps) takes hours here.
ORDER = ["vibemap", "squaremap", "pl3xmap", "bluemap"]


def latest(renderer: str):
    files = sorted(RESULTS.glob(f"????-??-??-{renderer}.json"))
    return json.loads(files[-1].read_text()) if files else None


def median(xs):
    xs = sorted(x for x in xs if x is not None)
    return xs[len(xs) // 2] if xs else None


def entry(rid: str) -> dict:
    prof = PROFILES[rid]
    r = latest(rid)
    base = {"id": rid, **prof}
    if not r or not r.get("runs"):
        return {**base, "status": "pending"}
    runs = r["runs"]
    secs = r["median_seconds"]
    ticks = [t for run in runs for t in run.get("tick_samples", [])]
    return {
        **base,
        "status": "measured",
        "version": r["renderer"],
        "recorded": r["date"],
        "server": r["server"],
        "command": r["command"],
        "runs_seconds": [run["seconds"] for run in runs],
        "median_seconds": secs,
        "chunks_per_second": round(CHUNKS / secs) if secs else None,
        # spark tick durations over 10 s windows while rendering: [t, min, median, p95, max] ms
        "tick_p95_ms": max((t[3] for t in ticks), default=None),
        "tick_max_ms": max((t[4] for t in ticks), default=None),
        "tick_median_ms": median([t[2] for t in ticks]),
        "jvm_peak_mb": max((run.get("jvm_peak_rss_mb", 0) for run in runs), default=None),
        "daemon_peak_mb": max((run.get("children_peak_rss_mb", 0) for run in runs), default=None),
        "cpu_seconds": median([run.get("jvm_cpu_s", 0) + run.get("children_cpu_s", 0) for run in runs]),
        "output_mb": round(max(run.get("output_bytes", 0) for run in runs) / 2**20, 1),
        "note": " ".join(x for x in (r.get("note"), NOTES.get(rid)) if x) or None,
        "machine": r["machine"],
    }


def main():
    entries = [entry(rid) for rid in ORDER]
    measured = [e for e in entries if e["status"] == "measured"]
    machine = measured[0]["machine"] if measured else None
    data = {
        "world": {"chunks": CHUNKS, "regions": 49, "size": "445 MB",
                  "description": "Overworld, seed \"vibemap\", a 3,584-block square around spawn (the central 7×7 regions of a world pregenerated with Chunky)"},
        "server": measured[0]["server"] if measured else "Paper 26.3",
        "machine": machine,
        "renderers": entries,
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(data, indent=2))
    print(f"wrote {OUT}: " + ", ".join(f"{e['id']}={e['status']}" for e in entries))


if __name__ == "__main__":
    main()
