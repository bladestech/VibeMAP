package dev.vibemap;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import dev.vibemap.api.Component;
import dev.vibemap.api.Corner;
import dev.vibemap.api.MarkerHub;
import dev.vibemap.api.VibeMapAPI;
import dev.vibemap.api.WeatherState;
import io.papermc.paper.plugin.lifecycle.event.types.LifecycleEvents;
import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicLong;
import java.util.logging.Level;
import org.bukkit.Bukkit;
import org.bukkit.World;
import org.bukkit.command.CommandSender;
import org.bukkit.entity.Player;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.server.PluginDisableEvent;
import org.bukkit.plugin.ServicePriority;
import org.bukkit.plugin.java.JavaPlugin;

/**
 * VibeMAP: a live top-down web map for Paper/Purpur 26.x, vibecoded. Supervises the native Rust daemon
 * and forwards dirty chunks, player positions and marker mutations to it over newline-delimited JSON.
 * Main-thread work is limited to O(1) event handling and small snapshots; IO runs on other threads.
 */
public final class VibeMapPlugin extends JavaPlugin implements Listener {

    /** @return this plugin's version, from its paper-plugin.yml (filled in by the build) */
    String version() {
        return getPluginMeta().getVersion();
    }
    /** Owner name for the built-in widgets. */
    static final String OWNER = "VibeMAP";

    /** Latest progress reported by the daemon for one world. */
    record Progress(long done, long total, double rate) {
    }

    private final Map<String, Progress> progress = new ConcurrentHashMap<>();
    private final Map<Long, CommandSender> pendingReplies = new ConcurrentHashMap<>();
    /** Senders waiting for a readable {@code status} reply, by command id. */
    private final Map<Long, CommandSender> pendingStatus = new ConcurrentHashMap<>();
    private final RenderTracker renders = new RenderTracker(getLogger());
    /** Command ids whose successful reply is not echoed (the render tracker reports instead). */
    private final Set<Long> quietOnSuccess = ConcurrentHashMap.newKeySet();
    /** Tile updates paused with /vibemap pause; remembered across restarts in {@code paused}. */
    private volatile boolean paused;
    /** Who asked for an editor login, and the name it is for, by command id. */
    private record EditorRequest(CommandSender sender, String name) {
    }

    private final Map<Long, EditorRequest> pendingEditorLinks = new ConcurrentHashMap<>();
    private final AtomicLong nextCommandId = new AtomicLong(1);
    private final CompletableFuture<Void> paletteReady = new CompletableFuture<>();
    private final Set<String> builtinWidgetIds = new HashSet<>();

    private volatile Settings settings;
    private volatile JsonObject hello;
    private volatile Path binary;
    private volatile MarkerHub hub;
    private volatile DaemonProcess daemon;
    private volatile DirtyTracker dirty;
    private volatile PlayerTracker players;

    private final DaemonProcess.Listener daemonListener = new DaemonProcess.Listener() {
        @Override
        public void onReady(String version, String url) {
            // Logged by DaemonProcess; nothing else to do on the main thread.
        }

        @Override
        public void onProgress(String world, long done, long total, double rate, long job) {
            progress.put(world, new Progress(done, total, rate));
            if (job >= 0) {
                runOnMain(() -> renders.progress(job, done, total, rate));
            }
        }

        @Override
        public void onRenderDone(long job, String world, long regions, long rendered, long chunks, double secs,
                                 boolean cancelled, String error) {
            runOnMain(() -> renders.done(job, regions, rendered, chunks, secs, cancelled, error));
        }

        @Override
        public void onDisconnected() {
            runOnMain(renders::daemonLost);
        }

        @Override
        public void onReply(long id, boolean ok, String message) {
            runOnMain(() -> {
                EditorRequest editor = pendingEditorLinks.remove(id);
                if (editor != null) {
                    // The login is shown only to whoever asked.
                    EditorLink link = ok ? EditorLink.parse(message) : null;
                    if (link == null) {
                        editor.sender().sendMessage("[VibeMAP] error: " + (ok ? "unexpected reply from the daemon" : message));
                    } else if (editor.sender() instanceof Player p) {
                        p.sendMessage(link.message());
                    } else {
                        for (String line : link.consoleLines(editor.name())) {
                            editor.sender().sendMessage("[VibeMAP] " + line);
                        }
                    }
                    return;
                }
                CommandSender status = pendingStatus.remove(id);
                if (status != null) {
                    sendDaemonStatus(status, ok, message);
                    return;
                }
                if (!ok) {
                    renders.rejected(id);
                }
                CommandSender s = pendingReplies.remove(id);
                if (quietOnSuccess.remove(id) && ok) {
                    return;
                }
                if (s != null) {
                    s.sendMessage(ok ? "[VibeMAP] " + message : "[VibeMAP] error: " + message);
                }
            });
        }
    };

    @Override
    public void onEnable() {
        saveDefaultConfig();
        settings = Settings.from(getConfig(), getDataFolder().toPath());
        paused = java.nio.file.Files.exists(pausedFile());
        hub = new MarkerHub();
        getServer().getServicesManager().register(VibeMapAPI.class, hub.api(null), this, ServicePriority.Normal);

        daemon = new DaemonProcess(getLogger(), getDataFolder().toPath(), this::resolveBinary,
                () -> hello, hub::syncOps, paletteReady, daemonListener);
        dirty = new DirtyTracker(daemon::send);
        players = newPlayerTracker();
        hello = buildHello();

        preparePalette();
        daemon.start();

        getServer().getPluginManager().registerEvents(dirty, this);
        getServer().getPluginManager().registerEvents(this, this);
        getLifecycleManager().registerEventHandler(LifecycleEvents.COMMANDS,
                event -> event.registrar().register(new CommandHandler(this).build(),
                        "VibeMAP admin commands", List.of("vmap")));

        var sched = getServer().getScheduler();
        sched.runTaskTimerAsynchronously(this, this::flushMarkers, 1L, 1L);
        sched.runTaskTimerAsynchronously(this, () -> dirty.drain(), 20L, 20L);
        sched.runTaskTimer(this, this::tickPlayers, 10L, 10L);
        sched.runTaskTimer(this, this::tickWorldInfo, 20L, 20L);
        sched.runTaskTimer(this, this::updateBuiltinWidgets, 100L, 100L);
        updateBuiltinWidgets();

        prepareBrandingFolder();
        getLogger().info("VibeMAP " + version() + " enabled; web output " + settings.outDir());
    }

    /** Creates {@code <out-dir>/branding/} with a short readme, where custom logos go. */
    private void prepareBrandingFolder() {
        java.nio.file.Path dir = java.nio.file.Path.of(settings.outDir(), "branding");
        try {
            java.nio.file.Files.createDirectories(dir);
            java.nio.file.Path readme = dir.resolve("README.txt");
            if (!java.nio.file.Files.exists(readme)) {
                java.nio.file.Files.writeString(readme, """
                        Put your own logo or favicon here (png, jpg, webp, gif, svg or ico), then set
                        ui.logo / ui.favicon in plugins/VibeMAP/config.yml to the file name, for example:

                          ui:
                            logo: logo.png

                        and run /vibemap reload. Square images of at least 128x128 look best.
                        """);
            }
        } catch (java.io.IOException e) {
            getLogger().warning("Could not create the branding folder " + dir + ": " + e.getMessage());
        }
    }

    @Override
    public void onDisable() {
        if (daemon != null) {
            daemon.shutdown();
        }
    }

    @EventHandler
    public void onJoin(org.bukkit.event.player.PlayerJoinEvent event) {
        renders.rejoined(event.getPlayer());
    }

    @EventHandler
    public void onPluginDisable(PluginDisableEvent event) {
        MarkerHub h = hub;
        if (h != null) {
            h.removeOwner(event.getPlugin().getName());
        }
    }

    /**
     * Enabled worlds that are currently loaded. Main thread only.
     *
     * @return the worlds
     */
    List<World> enabledWorlds() {
        List<World> out = new ArrayList<>();
        for (World w : Bukkit.getWorlds()) {
            if (WorldRegistry.enabledWorld(settings.worlds(), w.getName())) {
                out.add(w);
            }
        }
        return out;
    }

    /** @return names of enabled loaded worlds, for tab completion */
    List<String> enabledWorldNames() {
        List<String> names = new ArrayList<>();
        for (World w : enabledWorlds()) {
            names.add(w.getName());
        }
        return names;
    }

    private JsonObject buildHello() {
        List<JsonObject> worlds = new ArrayList<>();
        for (World w : enabledWorlds()) {
            worlds.add(WorldRegistry.helloWorld(w));
        }
        String palette = getDataFolder().toPath().resolve("palette.json").toAbsolutePath().toString();
        JsonObject h = Protocol.hello(version(), settings.outDir(), settings.bind(), settings.port(), settings.mode(),
                palette, worlds, settings.ui(), settings.renderThreads(), settings.publicUrl());
        h.getAsJsonObject("web").addProperty("editor_login_minutes", settings.editorLoginMinutes());
        if (paused) {
            h.addProperty("paused", true);
        }
        return h;
    }

    private java.nio.file.Path pausedFile() {
        return getDataFolder().toPath().resolve("paused");
    }

    /** Remembers the pause state (a marker file) so it survives restarts, and tells the daemon. */
    private void setPaused(CommandSender s, boolean on) {
        paused = on;
        try {
            if (on) {
                java.nio.file.Files.writeString(pausedFile(),
                        "Tile updates are paused. Run /vibemap resume (or delete this file) to continue.\n");
            } else {
                java.nio.file.Files.deleteIfExists(pausedFile());
            }
        } catch (java.io.IOException e) {
            getLogger().warning("Could not save the pause state: " + e.getMessage());
        }
        hello = buildHello();
        renders.setPaused(on);
        if (daemon.isConnected()) {
            daemon.send(Protocol.command(nextCommandId.getAndIncrement(), on ? "pause" : "resume", new JsonObject()));
        }
        reply(s, on
                ? "tile updates paused: the map keeps its current tiles, changes are remembered, and a running"
                        + " render holds where it is. /vibemap resume continues; this survives restarts."
                : "tile updates resumed: remembered changes and held renders continue now");
    }

    private PlayerTracker newPlayerTracker() {
        return new PlayerTracker(daemon::send, settings.hideInvisible(), settings.hideSpectators());
    }

    /** Writes palette.json off the main thread when it is missing or the server version changed. */
    private void preparePalette() {
        Path palette = getDataFolder().toPath().resolve("palette.json");
        Path sidecar = getDataFolder().toPath().resolve("palette.mcversion");
        String mc = Bukkit.getMinecraftVersion();
        if (!PaletteExporter.needsExport(palette, sidecar, mc)) {
            paletteReady.complete(null);
            return;
        }
        if (settings.downloadClient()) {
            getLogger().warning("palette.download-client-jar is not implemented yet; using the server palette");
        }
        JsonObject data = PaletteExporter.build();
        getServer().getScheduler().runTaskAsynchronously(this, () -> {
            try {
                PaletteExporter.write(data, palette, sidecar, mc);
                getLogger().info("exported palette for Minecraft " + mc);
            } catch (IOException e) {
                getLogger().log(Level.SEVERE, "could not write palette.json", e);
            } finally {
                paletteReady.complete(null);
            }
        });
    }

    /** Finds or extracts the daemon binary. Runs on the daemon supervisor thread (blocking IO). */
    private Path resolveBinary() {
        Path cached = binary;
        if (cached != null) {
            return cached;
        }
        String override = settings.binaryOverride();
        if (override != null && !override.isBlank()) {
            Path p = Path.of(override);
            if (Files.isRegularFile(p)) {
                binary = p;
                return p;
            }
            getLogger().severe("daemon.binary-override does not exist: " + override);
            return null;
        }
        Optional<NativeBinary.Target> target = NativeBinary.forOs(System.getProperty("os.name"));
        if (target.isEmpty()) {
            getLogger().severe("no native VibeMAP daemon for OS '" + System.getProperty("os.name")
                    + "'; the map is disabled but the plugin stays loaded");
            return null;
        }
        try (InputStream in = getResource(target.get().resourcePath())) {
            if (in == null) {
                getLogger().severe("this build has no native daemon (" + target.get().resourcePath()
                        + "); the map is disabled but the plugin stays loaded");
                return null;
            }
            byte[] data = NativeBinary.readAll(in);
            Path dest = getDataFolder().toPath().resolve("bin").resolve(target.get().fileName());
            try {
                NativeBinary.installIfChanged(data, dest);
            } catch (IOException e) {
                if (!Files.isRegularFile(dest)) {
                    getLogger().log(Level.SEVERE, "could not install the daemon binary", e);
                    return null;
                }
                getLogger().warning("could not update the daemon binary, using the existing copy: " + e.getMessage());
            }
            if (!System.getProperty("os.name").toLowerCase(java.util.Locale.ROOT).contains("win")) {
                dest.toFile().setExecutable(true);
            }
            binary = dest;
            return dest;
        } catch (IOException e) {
            getLogger().log(Level.SEVERE, "could not read the bundled daemon", e);
            return null;
        }
    }

    private void flushMarkers() {
        JsonArray ops = hub.drainOps();
        if (ops != null) {
            daemon.send(Protocol.markers(ops));
        }
    }

    private void tickPlayers() {
        if (daemon.isConnected()) {
            players.sendPlayers();
        }
    }

    private void tickWorldInfo() {
        if (daemon.isConnected()) {
            players.sendWorldInfo(enabledWorlds());
        }
    }

    /** Creates or refreshes the built-in clock and weather widgets. Main thread only. */
    void updateBuiltinWidgets() {
        VibeMapAPI api = hub.api(OWNER);
        Set<String> wanted = new HashSet<>();
        for (World w : enabledWorlds()) {
            String name = w.getName();
            if (settings.clockWidget()) {
                String id = "vibemap-clock-" + name;
                wanted.add(id);
                api.widget(id).title("Time (" + name + ")").corner(Corner.TOP_RIGHT)
                        .add(Component.clock(name, (int) Math.floorMod(w.getTime(), 24000L), true))
                        .update();
            }
            if (settings.weatherWidget()) {
                String id = "vibemap-weather-" + name;
                wanted.add(id);
                api.widget(id).title("Weather (" + name + ")").corner(Corner.TOP_RIGHT)
                        .add(Component.weather(name, weatherState(w)))
                        .update();
            }
        }
        for (String id : builtinWidgetIds) {
            if (!wanted.contains(id)) {
                hub.removeWidget(id);
            }
        }
        builtinWidgetIds.clear();
        builtinWidgetIds.addAll(wanted);
    }

    private static WeatherState weatherState(World w) {
        if (w.isThundering()) {
            return WeatherState.THUNDER;
        }
        return w.hasStorm() ? WeatherState.RAIN : WeatherState.CLEAR;
    }

    private void runOnMain(Runnable r) {
        try {
            getServer().getScheduler().runTask(this, r);
        } catch (RuntimeException e) {
            // Plugin already disabled: nothing left to notify.
        }
    }

    // ---- command implementations (main thread) ----

    void commandRender(CommandSender s, String world, Integer radius) {
        if (!daemon.isConnected()) {
            reply(s, "the daemon is not running");
            return;
        }
        if (!enabledWorldNames().contains(world)) {
            reply(s, "world '" + world + "' is not loaded or not enabled");
            return;
        }
        JsonObject args = new JsonObject();
        args.addProperty("world", world);
        if (radius == null) {
            long id = sendCommand(s, "render_full", args, false);
            if (id >= 0) {
                renders.start(id, s, world, "Full render");
                reply(s, "full render of " + world + " queued; "
                        + (s instanceof Player ? "progress shows in the bar at the top" : "progress is logged here every 10%"));
            }
        } else {
            // The daemon needs a centre: the sender's position when they stand in that world,
            // otherwise the world spawn (console, or a player in another world).
            double x = 0;
            double z = 0;
            if (s instanceof Player p && p.getWorld().getName().equals(world)) {
                x = p.getLocation().getX();
                z = p.getLocation().getZ();
            } else {
                World w = Bukkit.getWorld(world);
                if (w != null) {
                    x = w.getSpawnLocation().getX();
                    z = w.getSpawnLocation().getZ();
                }
            }
            args.addProperty("x", x);
            args.addProperty("z", z);
            args.addProperty("radius", radius);
            long id = sendCommand(s, "render_radius", args, false);
            if (id >= 0) {
                renders.start(id, s, world, "Radius render (" + radius + " blocks)");
                reply(s, "radius render of " + world + " queued around " + Math.round(x) + ", " + Math.round(z)
                        + (s instanceof Player ? "; progress shows in the bar at the top" : ""));
            }
        }
    }

    void commandPause(CommandSender s) {
        if (paused) {
            reply(s, "tile updates are already paused; /vibemap resume continues");
            return;
        }
        setPaused(s, true);
    }

    void commandResume(CommandSender s) {
        if (!paused) {
            reply(s, "tile updates are not paused");
            return;
        }
        setPaused(s, false);
    }

    void commandStatus(CommandSender s) {
        int[] c = hub.counts();
        boolean up = daemon.isConnected();
        String url = daemon.url();
        reply(s, "v" + version() + ", daemon " + (up ? "connected" : "not running")
                + (up && url != null ? " at " + url : ""));
        reply(s, "layers " + c[0] + ", markers " + c[1] + ", widgets " + c[2]);
        reply(s, "tile updates: " + (paused ? "PAUSED (/vibemap resume)" : "running"));
        for (String line : renders.statusLines()) {
            reply(s, line);
        }
        if (up) {
            long id = nextCommandId.getAndIncrement();
            pendingStatus.put(id, s);
            daemon.send(Protocol.command(id, "status", new JsonObject()));
        }
    }

    void commandReload(CommandSender s) {
        reloadConfig();
        settings = Settings.from(getConfig(), getDataFolder().toPath());
        players = newPlayerTracker();
        hello = buildHello();
        updateBuiltinWidgets();
        if (daemon.isConnected()) {
            // Branding and other UI options apply without a daemon restart.
            daemon.send(Protocol.ui(settings.ui()));
        }
        JsonArray sync = hub.syncOps();
        if (daemon.isConnected() && !sync.isEmpty()) {
            daemon.send(Protocol.markers(sync));
        }
        reply(s, "configuration reloaded; branding applies on the next page load, web, world and render"
                + " settings after the daemon restarts");
    }

    /**
     * Asks the daemon for a one-time editor login. Players always log in as themselves; the
     * console (or a command block) names who the edits are credited to, "Console" by default.
     *
     * @param name the name to log in as, or null
     */
    void commandEditor(CommandSender s, String name) {
        Player player = s instanceof Player p ? p : null;
        if (player != null && name != null && !name.equals(player.getName())) {
            reply(s, "players log in as themselves; only the console can choose a name");
            return;
        }
        String as = player != null ? player.getName() : (name == null ? "Console" : name);
        if (!as.matches("[A-Za-z0-9_.-]{1,32}")) {
            reply(s, "names are 1-32 letters, digits, '_', '.' or '-'");
            return;
        }
        if (!daemon.isConnected()) {
            reply(s, "the daemon is not running");
            return;
        }
        JsonObject args = new JsonObject();
        args.addProperty("player", as);
        if (player != null) {
            args.addProperty("uuid", player.getUniqueId().toString());
        }
        long id = nextCommandId.getAndIncrement();
        pendingEditorLinks.put(id, new EditorRequest(s, as));
        daemon.send(Protocol.command(id, "editor_link", args));
        reply(s, "preparing an editor login...");
    }

    private void sendCommand(CommandSender s, String cmd, JsonObject args) {
        sendCommand(s, cmd, args, true);
    }

    /**
     * Sends a daemon command; its reply goes to {@code s}.
     *
     * @return the command id, or -1 when the daemon isn't running
     */
    private long sendCommand(CommandSender s, String cmd, JsonObject args, boolean echoReply) {
        if (!daemon.isConnected()) {
            reply(s, "the daemon is not running");
            return -1;
        }
        long id = nextCommandId.getAndIncrement();
        pendingReplies.put(id, s);
        if (!echoReply) {
            // Only failures are worth echoing; success is reported by the render tracker.
            quietOnSuccess.add(id);
        }
        daemon.send(Protocol.command(id, cmd, args));
        return id;
    }

    /** Readable {@code status} reply: {"paused", "busy", "done", "total", "rate"}. */
    private void sendDaemonStatus(CommandSender s, boolean ok, String message) {
        if (!ok) {
            reply(s, "daemon status failed: " + message);
            return;
        }
        try {
            JsonObject st = com.google.gson.JsonParser.parseString(message).getAsJsonObject();
            boolean busy = st.has("busy") && !st.get("busy").isJsonNull();
            if (!busy) {
                reply(s, "renderer: idle");
                return;
            }
            long done = st.get("done").getAsLong();
            long total = st.get("total").getAsLong();
            long pct = total > 0 ? done * 100 / total : 0;
            reply(s, "renderer: working on " + st.get("busy").getAsString() + ", " + pct + "% ("
                    + RenderTracker.fmt(done) + "/" + RenderTracker.fmt(total) + " regions, "
                    + RenderTracker.fmt(Math.round(st.get("rate").getAsDouble())) + " chunks/s)"
                    + (st.has("paused") && st.get("paused").getAsBoolean() ? ", held by pause" : ""));
        } catch (RuntimeException e) {
            reply(s, "daemon status: " + message);
        }
    }

    private static void reply(CommandSender s, String msg) {
        s.sendMessage("[VibeMAP] " + msg);
    }
}
