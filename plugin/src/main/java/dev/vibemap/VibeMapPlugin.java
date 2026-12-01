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

    /** Plugin version reported to the daemon. */
    public static final String VERSION = "0.1.0";
    /** Owner name for the built-in widgets. */
    static final String OWNER = "VibeMAP";

    /** Latest progress reported by the daemon for one world. */
    record Progress(long done, long total, double rate) {
    }

    private final Map<String, Progress> progress = new ConcurrentHashMap<>();
    private final Map<Long, CommandSender> pendingReplies = new ConcurrentHashMap<>();
    /** Players waiting for an editor login link, by command id. */
    private final Map<Long, Player> pendingEditorLinks = new ConcurrentHashMap<>();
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
        public void onProgress(String world, long done, long total, double rate) {
            progress.put(world, new Progress(done, total, rate));
        }

        @Override
        public void onReply(long id, boolean ok, String message) {
            runOnMain(() -> {
                Player editorPlayer = pendingEditorLinks.remove(id);
                if (editorPlayer != null) {
                    // The message is the login URL. It is shown only to the player who asked.
                    if (ok) {
                        editorPlayer.sendMessage(EditorLink.message(message));
                    } else {
                        editorPlayer.sendMessage("[VibeMAP] error: " + message);
                    }
                    return;
                }
                CommandSender s = pendingReplies.remove(id);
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

        getLogger().info("VibeMAP " + VERSION + " enabled; web output " + settings.outDir());
    }

    @Override
    public void onDisable() {
        if (daemon != null) {
            daemon.shutdown();
        }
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
        return Protocol.hello(VERSION, settings.outDir(), settings.bind(), settings.port(), settings.mode(),
                palette, worlds, settings.ui(), settings.renderThreads(), settings.publicUrl());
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
            sendCommand(s, "render_full", args);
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
            sendCommand(s, "render_radius", args);
        }
    }

    void commandPause(CommandSender s) {
        sendCommand(s, "pause", new JsonObject());
    }

    void commandResume(CommandSender s) {
        sendCommand(s, "resume", new JsonObject());
    }

    void commandStatus(CommandSender s) {
        int[] c = hub.counts();
        boolean up = daemon.isConnected();
        String url = daemon.url();
        reply(s, "v" + VERSION + ", daemon " + (up ? "connected" : "not running")
                + (up && url != null ? " at " + url : ""));
        reply(s, "layers " + c[0] + ", markers " + c[1] + ", widgets " + c[2]);
        for (Map.Entry<String, Progress> en : progress.entrySet()) {
            Progress p = en.getValue();
            reply(s, en.getKey() + ": " + p.done() + "/" + p.total() + " (" + String.format("%.1f", p.rate()) + "/s)");
        }
        if (up) {
            sendCommand(s, "status", new JsonObject());
        }
    }

    void commandReload(CommandSender s) {
        reloadConfig();
        settings = Settings.from(getConfig(), getDataFolder().toPath());
        players = newPlayerTracker();
        hello = buildHello();
        updateBuiltinWidgets();
        JsonArray sync = hub.syncOps();
        if (daemon.isConnected() && !sync.isEmpty()) {
            daemon.send(Protocol.markers(sync));
        }
        reply(s, "configuration reloaded; web, world and render settings apply after the daemon restarts");
    }

    /** Asks the daemon for a one-time editor login link for {@code s}, a player. */
    void commandEditor(CommandSender s) {
        if (!(s instanceof Player player)) {
            reply(s, "only players can open the editor");
            return;
        }
        if (!daemon.isConnected()) {
            reply(s, "the daemon is not running");
            return;
        }
        JsonObject args = new JsonObject();
        args.addProperty("player", player.getName());
        args.addProperty("uuid", player.getUniqueId().toString());
        long id = nextCommandId.getAndIncrement();
        pendingEditorLinks.put(id, player);
        daemon.send(Protocol.command(id, "editor_link", args));
        reply(s, "preparing your editor link...");
    }

    private void sendCommand(CommandSender s, String cmd, JsonObject args) {
        if (!daemon.isConnected()) {
            reply(s, "the daemon is not running");
            return;
        }
        long id = nextCommandId.getAndIncrement();
        pendingReplies.put(id, s);
        daemon.send(Protocol.command(id, cmd, args));
        reply(s, "sent " + cmd + " (command " + id + ")");
    }

    private static void reply(CommandSender s, String msg) {
        s.sendMessage("[VibeMAP] " + msg);
    }
}
