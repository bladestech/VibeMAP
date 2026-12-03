#!/usr/bin/env python3
"""Fair full-render benchmark of web-map plugins on the local Paper server (bench/server).

Every renderer runs the same way:
  * only that renderer (plus spark, for tick timings) is in plugins/;
  * the same JVM flags, the same world, fresh render output before the first run;
  * the render is started by its own full-render command and timed from that command to the
    renderer's own "finished" console line (the console is read live, timestamps are monotonic);
  * CPU time and memory of the server process and its children (VibeMAP's daemon) are sampled
    every second, and spark's tick durations every 10 seconds while the render runs.

Usage:
  python bench/run-bench.py setup <renderer>            start once so the plugin writes its config
  python bench/run-bench.py run <renderer> [--runs 3]   timed full renders, results to bench/results/

Results: bench/results/<date>-<renderer>.json. Every result records the renderer version, the
server version and the machine.
"""
import argparse, datetime, json, os, platform, queue, re, shutil, subprocess, sys, threading, time
from pathlib import Path

import psutil

BENCH = Path(__file__).resolve().parent
SERVER = BENCH / "server"
PLUGINS = SERVER / "plugins"
JARS = BENCH / "jars"
RESULTS = BENCH / "results"
JVM = ["java", "-Xms4G", "-Xmx4G", "-jar", "paper.jar", "--nogui"]
WORLD = "world"

RENDERERS = {
    "vibemap": {
        "jar": JARS / "vibemap" / "VibeMAP-0.3.1.jar", "version": "VibeMAP 0.3.1",
        "data": ["VibeMAP"], "output": ["VibeMAP/web"],
        # With fresh output the daemon's startup pass renders every world first (a few seconds, no
        # console line when done): wait for the daemon, let that pass finish, then time forced renders.
        "ready": re.compile(r"VibeMAP daemon .* ready at", re.I),
        "start_cmd": "vibemap render world",
        "done": re.compile(r"\[VibeMAP\] Full render of world finished", re.I),
        "settle_after_ready": 60,
    },
    "squaremap": {
        "jar": PLUGINS.parent / "plugins-off" / "squaremap-paper-mc26.3-1.4.4.jar", "version": "squaremap 1.4.4",
        "data": ["squaremap"], "output": ["squaremap/web"],
        "ready": re.compile(r"Done \("),
        "start_cmd": "squaremap fullrender minecraft:overworld",
        "done": re.compile(r"Finished rendering map", re.I),
        "settle_after_ready": 10,
    },
    "bluemap": {
        "jar": JARS / "bluemap" / "bluemap-5.30-paper.jar", "version": "BlueMap 5.30",
        "data": ["BlueMap"], "output": ["../bluemap/web/maps"],  # BlueMap writes to server/bluemap
        "ready": re.compile(r"Done \("),
        # BlueMap starts updating every map on boot: cancel that, then time a forced update.
        "after_ready": ["bluemap tasks cancel all"],
        "start_cmd": "bluemap force-update world",
        # BlueMap logs nothing when a render ends: poll its status until the threads are idle,
        # after having seen the map being updated.
        "poll_cmd": "bluemap",
        "busy": re.compile(r"being updated|progress:", re.I),
        "done": re.compile(r"render-threads? (is|are) idle", re.I),
        "settle_after_ready": 20,
    },
    "dynmap": {
        "jar": JARS / "dynmap" / "Dynmap-CE-3.9.0-spigot.jar", "version": "Dynmap-CE 3.9.0",
        "data": ["dynmap"], "output": ["dynmap/web/tiles"],
        "ready": re.compile(r"Done \("),
        "start_cmd": "dynmap fullrender world",
        # One line when every map of the world is done: "Full render of maps [flat, surface, cave] of 'world' completed - ..."
        "done": re.compile(r"Full render of maps? .*of 'world' completed", re.I),
        "settle_after_ready": 10,
    },
    "pl3xmap": {
        "jar": JARS / "pl3xmap" / "Pl3xMap-26.3-557.jar", "version": "Pl3xMap 26.3-557",
        "data": ["Pl3xMap"], "output": ["Pl3xMap/web/tiles"],
        "ready": re.compile(r"Done \("),
        # Pl3xMap renders the whole world by itself on boot (about 10 s here): let that finish, then
        # time a forced full render. It logs nothing when done, so "map status" is polled every
        # 0.25 s; the finish is therefore known to within a quarter second.
        "start_cmd": "map fullrender world",
        "poll_cmd": "map status", "poll_interval": 0.25,
        "busy": re.compile(r"Actively running renderers|chk: \d+/", re.I),
        "done": re.compile(r"Renderers are idle", re.I),
        "settle_after_ready": 60,
    },
}
KNOWN_JARS = re.compile(r"(?i)^(vibemap|squaremap|bluemap|dynmap|pl3xmap).*\.jar$")


def stage_plugins(name: str) -> None:
    """Leave only the renderer under test (plus spark) in plugins/."""
    off = SERVER / "plugins-off"
    off.mkdir(exist_ok=True)
    for f in PLUGINS.glob("*.jar"):
        if KNOWN_JARS.match(f.name) or f.name.lower().startswith("chunky"):
            shutil.move(str(f), off / f.name)
    jar = Path(RENDERERS[name]["jar"])
    src = jar if jar.exists() else off / jar.name
    shutil.copy2(src, PLUGINS / jar.name)


class Server:
    def __init__(self, log_path: Path):
        self.proc = subprocess.Popen(JVM, cwd=SERVER, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace", bufsize=1)
        self.lines: "queue.Queue[tuple[float, str]]" = queue.Queue()
        self.log = open(log_path, "w", encoding="utf-8")
        self.t0 = time.monotonic()
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.proc.stdout:
            t = time.monotonic()
            self.log.write(f"{t - self.t0:10.3f} {line}")
            self.log.flush()
            self.lines.put((t, line.rstrip("\n")))

    def send(self, cmd: str) -> float:
        t = time.monotonic()
        self.proc.stdin.write(cmd + "\n")
        self.proc.stdin.flush()
        return t

    def wait_for(self, pattern: re.Pattern, timeout: float, on_line=None) -> tuple[float, str]:
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            try:
                t, line = self.lines.get(timeout=0.5)
            except queue.Empty:
                if self.proc.poll() is not None:
                    raise RuntimeError("server exited")
                continue
            if on_line:
                on_line(t, line)
            # Match on the text without colour codes: some plugins colour single words.
            if pattern.search(ANSI_RE.sub("", line)):
                return t, line
        raise TimeoutError(pattern.pattern)

    def stop(self):
        try:
            self.send("stop")
            self.proc.wait(timeout=180)
        except Exception:
            self.proc.kill()
        self.log.close()


class Sampler:
    """Samples CPU and memory of the server JVM and its children once a second."""

    def __init__(self, pid: int):
        self.root = psutil.Process(pid)
        self.samples: list[dict] = []
        self._stop = threading.Event()
        threading.Thread(target=self._run, daemon=True).start()

    def _run(self):
        while not self._stop.is_set():
            try:
                procs = [self.root] + self.root.children(recursive=True)
                row = {"t": time.monotonic(), "jvm_rss": self.root.memory_info().rss, "children_rss": 0,
                       "jvm_cpu": sum(self.root.cpu_times()[:2]), "children_cpu": 0.0}
                for p in procs[1:]:
                    try:
                        row["children_rss"] += p.memory_info().rss
                        row["children_cpu"] += sum(p.cpu_times()[:2])
                    except psutil.Error:
                        pass
                self.samples.append(row)
            except psutil.Error:
                pass
            self._stop.wait(1.0)

    def cpu_now(self) -> tuple[float, float]:
        """User+system CPU seconds of the JVM and of its children, read right now."""
        jvm = sum(self.root.cpu_times()[:2])
        kids = 0.0
        for p in self.root.children(recursive=True):
            try:
                kids += sum(p.cpu_times()[:2])
            except psutil.Error:
                pass
        return jvm, kids

    def window(self, t0: float, t1: float) -> dict:
        rows = [s for s in self.samples if t0 - 1.5 <= s["t"] <= t1 + 1.5]
        if len(rows) < 2:
            return {}
        first, last = rows[0], rows[-1]
        return {
            "jvm_peak_rss_mb": round(max(r["jvm_rss"] for r in rows) / 2**20),
            "children_peak_rss_mb": round(max(r["children_rss"] for r in rows) / 2**20),
            "jvm_cpu_s": round(last["jvm_cpu"] - first["jvm_cpu"], 1),
            "children_cpu_s": round(last["children_cpu"] - first["children_cpu"], 1),
        }

    def stop(self):
        self._stop.set()


TICK_RE = re.compile(r"Tick durations", re.I)
ANSI_RE = re.compile(r"\[[0-9;]*m")
# spark: "min/med/95%ile/max" for the last 10 s, then for the last minute, after a ']' prefix.
TICK_VALUES_RE = re.compile(r"(\d+(?:\.\d+)?)/(\d+(?:\.\d+)?)/(\d+(?:\.\d+)?)/(\d+(?:\.\d+)?)")


def dir_size(paths) -> int:
    total = 0
    for p in paths:
        p = PLUGINS / p
        if p.is_file():
            total += p.stat().st_size
        elif p.exists():
            for f in p.rglob("*"):
                if f.is_file():
                    total += f.stat().st_size
    return total


def clean_output(name: str):
    for p in RENDERERS[name]["output"]:
        p = PLUGINS / p
        if p.exists():
            shutil.rmtree(p)
    if name == "vibemap":
        for p in ["VibeMAP/web/state", "VibeMAP/web/tiles", "VibeMAP/paused"]:
            p = PLUGINS / p
            if p.is_dir():
                shutil.rmtree(p)
            elif p.exists():
                p.unlink()


def machine() -> dict:
    cpu = "unknown"
    try:
        out = subprocess.run(["powershell", "-NoProfile", "-Command", "(Get-CimInstance Win32_Processor).Name"],
                             capture_output=True, text=True, timeout=20).stdout.strip()
        cpu = out or cpu
    except Exception:
        pass
    return {"cpu": cpu, "logical_cores": psutil.cpu_count(), "physical_cores": psutil.cpu_count(logical=False),
            "ram_gb": round(psutil.virtual_memory().total / 2**30), "os": platform.platform()}


def server_version() -> str:
    for f in sorted((SERVER / "versions").glob("*/paper-*.jar")):
        return f"Paper {f.stem.removeprefix('paper-')}"
    return "Paper (unknown build)"


IDLE_CPU = 8.0          # % of all cores, averaged over the check, outside the bench server
IDLE_NET = 512 * 1024   # bytes/s, sent + received
IDLE_SECONDS = 60


def wait_until_idle(exclude_pid: int | None = None, max_wait: float = 3 * 3600) -> dict:
    """Blocks until the machine has been quiet for IDLE_SECONDS: other processes use under
    IDLE_CPU % CPU and the network moves under IDLE_NET bytes/s. Returns the readings."""
    deadline = time.monotonic() + max_wait
    ncpu = psutil.cpu_count()
    while True:
        own = set()
        if exclude_pid:
            try:
                root = psutil.Process(exclude_pid)
                own = {root.pid, *(c.pid for c in root.children(recursive=True))}
            except psutil.Error:
                pass
        own_cpu0 = sum(sum(psutil.Process(p).cpu_times()[:2]) for p in own if psutil.pid_exists(p))
        net0 = psutil.net_io_counters()
        psutil.cpu_percent(None)
        time.sleep(IDLE_SECONDS)
        total = psutil.cpu_percent(None)
        own_cpu1 = sum(sum(psutil.Process(p).cpu_times()[:2]) for p in own if psutil.pid_exists(p))
        net1 = psutil.net_io_counters()
        own_pct = (own_cpu1 - own_cpu0) / IDLE_SECONDS / ncpu * 100
        other = max(0.0, total - own_pct)
        net = (net1.bytes_sent + net1.bytes_recv - net0.bytes_sent - net0.bytes_recv) / IDLE_SECONDS
        reading = {"other_cpu_pct": round(other, 1), "net_bytes_per_s": round(net), "seconds": IDLE_SECONDS}
        if other < IDLE_CPU and net < IDLE_NET:
            return reading
        print(f"waiting for an idle machine: other CPU {other:.1f}%, network {net / 1024:.0f} KiB/s", flush=True)
        if time.monotonic() > deadline:
            raise TimeoutError("machine never went idle")


def setup(name: str, cmds: list[str], linger: float):
    """Untimed: starts the server with the renderer so it writes its config, optionally sends
    commands (to learn their console output), and stops."""
    stage_plugins(name)
    RESULTS.mkdir(exist_ok=True)
    srv = Server(RESULTS / f"setup-{name}.log")
    try:
        srv.wait_for(re.compile(r"Done \("), 600)
        time.sleep(15)
        for c in cmds:
            srv.send(c)
            time.sleep(5)
        time.sleep(linger)
    finally:
        srv.stop()
    print(f"setup done; log: {RESULTS / f'setup-{name}.log'}")


def run(name: str, runs: int, max_minutes: float, args):
    cfg = RENDERERS[name]
    if args.start_cmd:
        cfg["start_cmd"] = args.start_cmd
    if args.done:
        cfg["done"] = re.compile(args.done, re.I)
    if args.ready:
        cfg["ready"] = re.compile(args.ready, re.I)
    if not cfg["start_cmd"] or not cfg["done"]:
        sys.exit(f"{name}: start command or finish pattern unknown; pass --start-cmd/--done")
    stage_plugins(name)
    clean_output(name)
    RESULTS.mkdir(exist_ok=True)
    date = datetime.date.today().isoformat()
    srv = Server(RESULTS / f"{date}-{name}.raw")
    sampler = Sampler(srv.proc.pid)
    result = {"renderer": cfg["version"], "server": server_version(), "jvm": " ".join(JVM[:3]),
              "world": "bench world: seed vibemap, central 7x7 regions, 49 regions, 50,176 chunks, 445 MB",
              "date": date, "machine": machine(), "command": cfg["start_cmd"], "runs": []}
    try:
        srv.wait_for(cfg["ready"], 1800)
        for c in cfg.get("after_ready", []):
            srv.send(c)
            time.sleep(2)
        time.sleep(cfg["settle_after_ready"])
        for i in range(runs):
            ticks: list[list[float]] = []
            stop_ticks = threading.Event()

            def poll_spark():
                while not stop_ticks.wait(10):
                    srv.send("spark tps")

            expect = {"tick": False}

            def on_line(t, line, ticks=ticks, expect=expect):
                clean = ANSI_RE.sub("", line)
                if TICK_RE.search(clean):
                    expect["tick"] = True
                    return
                if expect["tick"]:
                    expect["tick"] = False
                    m = TICK_VALUES_RE.search(clean)
                    if m:
                        # last 10 s: min, median, 95th percentile, max (ms)
                        ticks.append([round(t - t0, 1)] + [float(x) for x in m.groups()])

            idle = wait_until_idle(srv.proc.pid)
            print(f"idle: {idle}", flush=True)
            threading.Thread(target=poll_spark, daemon=True).start()
            cpu0 = sampler.cpu_now()
            t0 = srv.send(cfg["start_cmd"])
            timeout = max_minutes * 60 * 1.5 + 600
            if cfg.get("poll_cmd"):
                stop_poll = threading.Event()

                def poll_status():
                    while not stop_poll.wait(cfg.get("poll_interval", 2)):
                        srv.send(cfg["poll_cmd"])

                threading.Thread(target=poll_status, daemon=True).start()
                srv.wait_for(cfg["busy"], 300, on_line)
                t1, line = srv.wait_for(cfg["done"], timeout, on_line)
                stop_poll.set()
            else:
                t1, line = srv.wait_for(cfg["done"], timeout, on_line)
            cpu1 = sampler.cpu_now()
            stop_ticks.set()
            secs = t1 - t0
            time.sleep(1.5)  # let the 1 Hz memory sampler record a reading after the finish
            run_row = {"seconds": round(secs, 2), "idle_before": idle, "finish_line": line.strip()[-200:], **sampler.window(t0, t1),
                       "jvm_cpu_s": round(cpu1[0] - cpu0[0], 2), "children_cpu_s": round(cpu1[1] - cpu0[1], 2),
                       "output_bytes": dir_size(cfg["output"]), "tick_samples": ticks[:400]}
            result["runs"].append(run_row)
            print(f"{name} run {i + 1}: {secs:.2f} s", flush=True)
            if secs > max_minutes * 60:
                result["note"] = f"single run: one run took over {max_minutes:.0f} minutes"
                break
            time.sleep(20)
    finally:
        sampler.stop()
        srv.stop()
    secs = sorted(r["seconds"] for r in result["runs"])
    result["median_seconds"] = secs[len(secs) // 2] if secs else None
    out = RESULTS / f"{date}-{name}.json"
    out.write_text(json.dumps(result, indent=2))
    print(f"wrote {out}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", choices=["setup", "run"])
    ap.add_argument("renderer", choices=list(RENDERERS))
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--max-minutes", type=float, default=30)
    ap.add_argument("--start-cmd")
    ap.add_argument("--done")
    ap.add_argument("--ready")
    ap.add_argument("--cmd", action="append", default=[], help="setup: console command to send")
    ap.add_argument("--linger", type=float, default=15, help="setup: seconds to wait after the commands")
    args = ap.parse_args()
    if args.mode == "setup":
        setup(args.renderer, args.cmd, args.linger)
    else:
        run(args.renderer, args.runs, args.max_minutes, args)


if __name__ == "__main__":
    main()
