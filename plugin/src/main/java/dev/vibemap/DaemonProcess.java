package dev.vibemap;

import com.google.gson.Gson;
import com.google.gson.GsonBuilder;
import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.io.BufferedReader;
import java.io.BufferedWriter;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStreamWriter;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.function.Supplier;
import java.util.logging.Level;
import java.util.logging.Logger;

/**
 * Supervises the native {@code vibemap daemon} process.
 *
 * <p>A supervisor thread spawns the process, then runs one writer thread (drains the shared outbox
 * into stdin), one stdout reader (dispatches {@code ready}, {@code progress}, {@code reply} and
 * {@code log}) and one stderr pipe. When the process exits it restarts with exponential backoff
 * (1 s, 2 s, 4 s, ... capped at 60 s) and re-sends {@code hello} plus a full marker sync. Nothing here
 * touches the Bukkit main thread: {@link #send} only enqueues.
 */
public final class DaemonProcess {

    /** Receives daemon events on the reader thread. Implementations must marshal to the main thread. */
    public interface Listener {
        /**
         * @param version daemon version
         * @param url     the URL the web UI is served on
         */
        void onReady(String version, String url);

        /**
         * @param world world name
         * @param done  regions done
         * @param total total regions
         * @param rate  recent rate in chunks per second
         * @param job   command id of the render this belongs to, or -1 for routine passes
         */
        void onProgress(String world, long done, long total, double rate, long job);

        /**
         * A render started with a command finished, stopped or failed.
         *
         * @param job       command id
         * @param world     world name
         * @param regions   regions in the pass
         * @param rendered  regions that were re-rendered
         * @param chunks    chunks rendered
         * @param secs      duration in seconds
         * @param cancelled whether it stopped early (daemon shutdown)
         * @param error     error text, or null
         */
        default void onRenderDone(long job, String world, long regions, long rendered, long chunks, double secs,
                                  boolean cancelled, String error) {
        }

        /** The daemon process exited (it is restarted with backoff unless the plugin is stopping). */
        default void onDisconnected() {
        }

        /**
         * @param id      command id
         * @param ok      whether the command succeeded
         * @param message human-readable result
         */
        void onReply(long id, boolean ok, String message);
    }

    /** Backoff bounds for restarts. */
    static final long BACKOFF_MIN_MS = 1_000L;
    static final long BACKOFF_MAX_MS = 60_000L;
    /** A run this long counts as healthy and resets the backoff. */
    static final long HEALTHY_RUN_MS = 60_000L;

    private static final Gson GSON = new GsonBuilder().disableHtmlEscaping().create();

    private final Logger log;
    private final Path dataFolder;
    private final Supplier<Path> binaryResolver;
    private final Supplier<JsonObject> helloSupplier;
    private final Supplier<JsonArray> syncSupplier;
    private final CompletableFuture<?> prerequisite;
    private final Listener listener;
    private final BlockingQueue<JsonObject> outbox = new LinkedBlockingQueue<>();

    private volatile Process process;
    private volatile boolean connected;
    private volatile boolean stopping;
    private volatile String version;
    private volatile String url;
    private Thread supervisor;

    /**
     * @param log            plugin logger
     * @param dataFolder     plugin data folder, used as the daemon working directory
     * @param binaryResolver resolves (and extracts) the daemon executable; returns null when none exists
     * @param helloSupplier  builds the hello message (cached on the main thread)
     * @param syncSupplier   builds the full marker sync ops
     * @param prerequisite   completes when files the daemon needs (palette) are written
     * @param listener       receives daemon events
     */
    public DaemonProcess(Logger log, Path dataFolder, Supplier<Path> binaryResolver,
                         Supplier<JsonObject> helloSupplier, Supplier<JsonArray> syncSupplier,
                         CompletableFuture<?> prerequisite, Listener listener) {
        this.log = log;
        this.dataFolder = dataFolder;
        this.binaryResolver = binaryResolver;
        this.helloSupplier = helloSupplier;
        this.syncSupplier = syncSupplier;
        this.prerequisite = prerequisite;
        this.listener = listener;
    }

    /** Starts the supervisor thread. */
    public synchronized void start() {
        if (supervisor != null) {
            return;
        }
        supervisor = new Thread(this::superviseLoop, "VibeMAP-daemon-supervisor");
        supervisor.setDaemon(true);
        supervisor.start();
    }

    /**
     * Enqueues a message for stdin. Never blocks. Dropped when the daemon is not connected; the next
     * start replays the full state anyway.
     *
     * @param msg the protocol message
     */
    public void send(JsonObject msg) {
        if (connected) {
            outbox.offer(msg);
        }
    }

    /** @return true when a daemon process is running and accepting messages */
    public boolean isConnected() {
        return connected;
    }

    /** @return the daemon's reported URL, or null before {@code ready} */
    public String url() {
        return url;
    }

    /** @return the daemon's reported version, or null before {@code ready} */
    public String version() {
        return version;
    }

    /**
     * Sends {@code shutdown}, waits up to 5 seconds for a clean exit, then force-destroys the process.
     * Blocks the calling thread for at most about 5 seconds, so call it from onDisable only.
     */
    public void shutdown() {
        stopping = true;
        Process p = process;
        if (p != null && p.isAlive()) {
            outbox.clear();
            outbox.offer(Protocol.shutdown());
            try {
                if (!p.waitFor(5, TimeUnit.SECONDS)) {
                    log.warning("daemon did not exit within 5 s; destroying it");
                    p.destroyForcibly();
                    p.waitFor(2, TimeUnit.SECONDS);
                }
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
                p.destroyForcibly();
            }
        }
        connected = false;
    }

    private void superviseLoop() {
        long backoff = BACKOFF_MIN_MS;
        try {
            prerequisite.get(30, TimeUnit.SECONDS);
        } catch (Exception e) {
            log.warning("palette not ready before daemon start: " + e);
        }
        while (!stopping) {
            Path bin = binaryResolver.get();
            if (bin == null) {
                log.severe("no daemon binary available; VibeMAP stays loaded but the map is disabled");
                return;
            }
            long started = System.nanoTime();
            Process p;
            try {
                p = new ProcessBuilder(bin.toString(), "daemon")
                        .directory(dataFolder.toFile())
                        .start();
            } catch (IOException e) {
                log.log(Level.SEVERE, "failed to start daemon " + bin, e);
                sleep(backoff);
                backoff = Math.min(BACKOFF_MAX_MS, backoff * 2);
                continue;
            }
            process = p;
            version = null;
            url = null;
            outbox.clear();
            outbox.offer(helloSupplier.get());
            JsonArray sync = syncSupplier.get();
            if (!sync.isEmpty()) {
                outbox.offer(Protocol.markers(sync));
            }
            connected = true;
            Thread writer = new Thread(() -> writeLoop(p), "VibeMAP-daemon-writer");
            Thread reader = new Thread(() -> readLoop(p), "VibeMAP-daemon-stdout");
            Thread err = new Thread(() -> stderrLoop(p), "VibeMAP-daemon-stderr");
            writer.setDaemon(true);
            reader.setDaemon(true);
            err.setDaemon(true);
            writer.start();
            reader.start();
            err.start();

            int code;
            try {
                code = p.waitFor();
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
                break;
            }
            connected = false;
            listener.onDisconnected();
            if (stopping) {
                break;
            }
            log.warning("daemon exited with code " + code + "; restarting in " + backoff + " ms");
            if (System.nanoTime() - started > HEALTHY_RUN_MS * 1_000_000L) {
                backoff = BACKOFF_MIN_MS;
            }
            sleep(backoff);
            backoff = Math.min(BACKOFF_MAX_MS, backoff * 2);
        }
    }

    private void writeLoop(Process p) {
        try (BufferedWriter w = new BufferedWriter(new OutputStreamWriter(p.getOutputStream(), StandardCharsets.UTF_8))) {
            while (p.isAlive()) {
                JsonObject msg = outbox.poll(200, TimeUnit.MILLISECONDS);
                if (msg == null) {
                    continue;
                }
                w.write(GSON.toJson(msg));
                w.write('\n');
                while (true) {
                    JsonObject next = outbox.poll();
                    if (next == null) {
                        break;
                    }
                    w.write(GSON.toJson(next));
                    w.write('\n');
                }
                w.flush();
            }
        } catch (IOException e) {
            log.fine("daemon stdin closed: " + e.getMessage());
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }

    private void readLoop(Process p) {
        try (BufferedReader r = new BufferedReader(new InputStreamReader(p.getInputStream(), StandardCharsets.UTF_8))) {
            String line;
            while ((line = r.readLine()) != null) {
                handleLine(line);
            }
        } catch (IOException e) {
            log.fine("daemon stdout closed: " + e.getMessage());
        }
    }

    private void stderrLoop(Process p) {
        try (BufferedReader r = new BufferedReader(new InputStreamReader(p.getErrorStream(), StandardCharsets.UTF_8))) {
            String line;
            while ((line = r.readLine()) != null) {
                if (line.contains("ERROR") || line.contains("WARN") || line.contains("panic")) {
                    log.warning("[daemon] " + line);
                } else {
                    log.fine("[daemon] " + line);
                }
            }
        } catch (IOException e) {
            log.fine("daemon stderr closed: " + e.getMessage());
        }
    }

    /**
     * Parses and dispatches one stdout line. Package-private for tests.
     *
     * @param line one JSON line from the daemon
     */
    void handleLine(String line) {
        if (line.isBlank()) {
            return;
        }
        JsonObject msg;
        try {
            msg = JsonParser.parseString(line).getAsJsonObject();
        } catch (RuntimeException e) {
            log.fine("ignoring malformed daemon line: " + line);
            return;
        }
        switch (Protocol.typeOf(msg) == null ? "" : Protocol.typeOf(msg)) {
            case "ready" -> {
                version = str(msg, "version");
                url = str(msg, "url");
                log.info("VibeMAP daemon " + version + " ready at " + url);
                listener.onReady(version, url);
            }
            case "progress" -> listener.onProgress(str(msg, "world"), lng(msg, "done"), lng(msg, "total"),
                    msg.has("rate") ? msg.get("rate").getAsDouble() : 0.0, msg.has("job") ? lng(msg, "job") : -1);
            case "render_done" -> listener.onRenderDone(lng(msg, "job"), str(msg, "world"), lng(msg, "regions"),
                    lng(msg, "rendered"), lng(msg, "chunks"), msg.has("secs") ? msg.get("secs").getAsDouble() : 0.0,
                    msg.has("cancelled") && msg.get("cancelled").getAsBoolean(),
                    msg.has("error") && !msg.get("error").isJsonNull() ? msg.get("error").getAsString() : null);
            case "reply" -> listener.onReply(lng(msg, "id"), msg.has("ok") && msg.get("ok").getAsBoolean(),
                    str(msg, "message"));
            case "log" -> logDaemon(str(msg, "level"), str(msg, "msg"));
            default -> log.fine("unknown daemon message: " + line);
        }
    }

    private void logDaemon(String level, String text) {
        Level l = switch (level == null ? "" : level.toLowerCase(java.util.Locale.ROOT)) {
            case "error" -> Level.SEVERE;
            case "warn", "warning" -> Level.WARNING;
            case "debug" -> Level.FINE;
            case "trace" -> Level.FINEST;
            default -> Level.INFO;
        };
        log.log(l, "[daemon] " + text);
    }

    private static String str(JsonObject o, String key) {
        return o.has(key) && o.get(key).isJsonPrimitive() ? o.get(key).getAsString() : "";
    }

    private static long lng(JsonObject o, String key) {
        return o.has(key) && o.get(key).isJsonPrimitive() ? o.get(key).getAsLong() : 0L;
    }

    private static void sleep(long ms) {
        try {
            Thread.sleep(ms);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }
}
