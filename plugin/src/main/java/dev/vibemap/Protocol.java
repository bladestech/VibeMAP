package dev.vibemap;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonPrimitive;
import java.util.List;

/**
 * Builders for plugin to daemon protocol v1 (ARCHITECTURE.md section 5). Every message has a "t" tag.
 * Mirrors {@code crates/vibemap/src/protocol.rs}; change both together.
 */
public final class Protocol {

    /** Protocol version sent in {@code hello}. */
    public static final int VERSION = 1;

    private Protocol() {
    }

    /**
     * @param plugin_version plugin version string
     * @param outDir         absolute output directory
     * @param bind           web bind address
     * @param port           web port
     * @param mode           "server", "static" or "both"
     * @param paletteFile    absolute palette path, or null
     * @param worlds         world entries built by {@link WorldRegistry}
     * @param ui             free-form UI options forwarded to /api/settings
     * @param renderThreads  render thread count, 0 = auto
     * @return the hello message
     */
    /**
     * Builds the {@code ui} message: new UI options (branding) after a config reload.
     *
     * @param ui the options, as in {@code hello}
     * @return the message
     */
    public static JsonObject ui(JsonObject ui) {
        JsonObject o = tag("ui");
        o.add("ui", ui);
        return o;
    }

    public static JsonObject hello(String pluginVersion, String outDir, String bind, int port, String mode,
                                   String paletteFile, List<JsonObject> worlds, JsonObject ui, int renderThreads) {
        return hello(pluginVersion, outDir, bind, port, mode, paletteFile, worlds, ui, renderThreads, null);
    }

    /**
     * Builds the hello message including the optional public URL used for editor links.
     *
     * @param publicUrl public base URL (web.public-url), or null/empty to let the daemon use its own URL
     * @return the hello message
     * @see #hello(String, String, String, int, String, String, List, JsonObject, int)
     */
    public static JsonObject hello(String pluginVersion, String outDir, String bind, int port, String mode,
                                   String paletteFile, List<JsonObject> worlds, JsonObject ui, int renderThreads,
                                   String publicUrl) {
        JsonObject o = tag("hello");
        o.addProperty("protocol", VERSION);
        o.addProperty("plugin_version", pluginVersion);
        o.addProperty("out_dir", outDir);
        JsonObject web = new JsonObject();
        web.addProperty("bind", bind);
        web.addProperty("port", port);
        web.addProperty("mode", mode);
        if (publicUrl != null && !publicUrl.isEmpty()) {
            web.addProperty("public_url", publicUrl);
        }
        o.add("web", web);
        if (paletteFile != null) {
            o.addProperty("palette_path", paletteFile);
        }
        JsonArray ws = new JsonArray();
        for (JsonObject w : worlds) {
            ws.add(w);
        }
        o.add("worlds", ws);
        o.add("ui", ui);
        o.addProperty("render_threads", renderThreads);
        return o;
    }

    /**
     * Builds one hello world entry.
     *
     * @param name      Bukkit world name
     * @param dimension dimension key, for example {@code minecraft:overworld}
     * @param regionDir absolute region directory
     * @param minY      minimum build height
     * @param height    world height (max minus min)
     * @param spawn     spawn point x, y, z
     * @return the world object
     */
    public static JsonObject helloWorld(String name, String dimension, String regionDir, int minY, int height, int[] spawn) {
        JsonObject w = new JsonObject();
        w.addProperty("name", name);
        w.addProperty("dimension", dimension);
        w.addProperty("region_dir", regionDir);
        w.addProperty("min_y", minY);
        w.addProperty("height", height);
        JsonArray sp = new JsonArray();
        for (int v : spawn) {
            sp.add(v);
        }
        w.add("spawn", sp);
        return w;
    }

    /**
     * @param world  world name
     * @param chunks chunk coordinates as {@code [cx, cz]} pairs
     * @return the dirty message
     */
    public static JsonObject dirty(String world, JsonArray chunks) {
        JsonObject o = tag("dirty");
        o.addProperty("world", world);
        o.add("chunks", chunks);
        return o;
    }

    /**
     * @param world world name
     * @return the saved message
     */
    public static JsonObject saved(String world) {
        JsonObject o = tag("saved");
        o.addProperty("world", world);
        return o;
    }

    /**
     * @param players player entries from {@link #player}
     * @return the players message
     */
    public static JsonObject players(JsonArray players) {
        JsonObject o = tag("players");
        o.add("players", players);
        return o;
    }

    /**
     * @param uuid   player uuid
     * @param name   player name
     * @param world  world name
     * @param x      block x
     * @param y      block y
     * @param z      block z
     * @param yaw    yaw in degrees
     * @param health health points
     * @param armor  armor value
     * @return one player entry
     */
    public static JsonObject player(String uuid, String name, String world, double x, double y, double z,
                                    float yaw, float health, float armor) {
        JsonObject p = new JsonObject();
        p.addProperty("uuid", uuid);
        p.addProperty("name", name);
        p.addProperty("world", world);
        p.addProperty("x", x);
        p.addProperty("y", y);
        p.addProperty("z", z);
        p.addProperty("yaw", yaw);
        p.addProperty("health", health);
        p.addProperty("armor", armor);
        return p;
    }

    /**
     * @param world   world name
     * @param time    day time in ticks, 0..23999
     * @param weather "clear", "rain" or "thunder"
     * @return the world_info message
     */
    public static JsonObject worldInfo(String world, int time, String weather) {
        JsonObject o = tag("world_info");
        o.addProperty("world", world);
        o.addProperty("time", time);
        o.addProperty("weather", weather);
        return o;
    }

    /**
     * @param ops MarkerOp objects
     * @return the markers message
     */
    public static JsonObject markers(JsonArray ops) {
        JsonObject o = tag("markers");
        o.add("ops", ops);
        return o;
    }

    /**
     * @param id   command id, echoed in the reply
     * @param cmd  "render_full", "render_radius", "pause", "resume", "status" or "editor_link"
     * @param args command arguments
     * @return the command message
     */
    public static JsonObject command(long id, String cmd, JsonObject args) {
        JsonObject o = tag("command");
        o.addProperty("id", id);
        o.addProperty("cmd", cmd);
        o.add("args", args);
        return o;
    }

    /** @return the shutdown message */
    public static JsonObject shutdown() {
        return tag("shutdown");
    }

    private static JsonObject tag(String t) {
        JsonObject o = new JsonObject();
        o.add("t", new JsonPrimitive(t));
        return o;
    }

    /** @return the "t" field of a message, or null when missing */
    public static String typeOf(JsonObject msg) {
        JsonElement e = msg.get("t");
        return e == null || !e.isJsonPrimitive() ? null : e.getAsString();
    }
}
