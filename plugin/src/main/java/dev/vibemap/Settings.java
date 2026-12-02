package dev.vibemap;

import com.google.gson.JsonObject;
import java.io.File;
import java.nio.file.Path;
import org.bukkit.configuration.file.FileConfiguration;

/**
 * Typed view of {@code config.yml}. Created on the main thread from the plugin configuration; values
 * are immutable so the async tasks can read a consistent snapshot.
 *
 * @param bind            web bind address
 * @param port            web port
 * @param mode            "server", "static" or "both"
 * @param worlds          raw value: "*" (or null) for all worlds, or a list of names
 * @param outDir          absolute output directory
 * @param renderThreads   render thread count, 0 = auto
 * @param maxLod          maximum zoom level
 * @param format          tile format, "webp" or "png"
 * @param downloadClient  whether to download the client jar for palette colours
 * @param hideInvisible   hide invisible players from the live map
 * @param hideSpectators  hide spectators from the live map
 * @param clockWidget     create the clock widget per world
 * @param weatherWidget   create the weather widget per world
 * @param uiTitle         title shown in the UI
 * @param branding        branding options for the UI (ui.tagline, logo, favicon, accent, link)
 * @param defaultWorld    world shown first, or empty
 * @param binaryOverride  development path to a daemon binary, or empty
 * @param publicUrl       public base URL for editor links (web.public-url), or empty
 * @param editorLoginMinutes lifetime of editor login codes (web.editor-login-minutes, 1-60)
 */
public record Settings(
        String bind, int port, String mode, Object worlds, String outDir, int renderThreads, int maxLod,
        String format, boolean downloadClient, boolean hideInvisible, boolean hideSpectators,
        boolean clockWidget, boolean weatherWidget, String uiTitle, JsonObject branding, String defaultWorld,
        String binaryOverride,
        String publicUrl,
        int editorLoginMinutes) {

    /**
     * Reads the settings, applying defaults for missing keys.
     *
     * @param c          the plugin configuration
     * @param dataFolder the plugin data folder
     * @return the settings
     */
    public static Settings from(FileConfiguration c, Path dataFolder) {
        Object worlds = c.get("worlds");
        String out = c.getString("web.out-dir", "web");
        File outFile = new File(out);
        Path outPath = outFile.isAbsolute() ? outFile.toPath() : dataFolder.resolve(out);
        return new Settings(
                c.getString("web.bind", "0.0.0.0"),
                c.getInt("web.port", 8100),
                c.getString("web.mode", "server"),
                worlds,
                outPath.toAbsolutePath().normalize().toString(),
                Math.max(0, c.getInt("render.threads", 0)),
                c.getInt("render.max-lod", 6),
                c.getString("render.format", "webp"),
                c.getBoolean("palette.download-client-jar", false),
                c.getBoolean("players.hide-invisible", true),
                c.getBoolean("players.hide-spectators", false),
                c.getBoolean("widgets.clock", true),
                c.getBoolean("widgets.weather", true),
                c.getString("ui.title", "VibeMAP"),
                branding(c),
                c.getString("ui.default-world", ""),
                c.getString("daemon.binary-override", ""),
                c.getString("web.public-url", "").trim(),
                Math.max(1, Math.min(60, c.getInt("web.editor-login-minutes", 5))));
    }

    /**
     * Branding keys passed to the web UI as-is (trimmed, empty ones left out). The UI validates
     * them before use: text is never HTML, links must be http(s), the accent must be #rrggbb, and
     * images are either a file name in {@code <out-dir>/branding/} or an http(s) URL.
     */
    private static JsonObject branding(FileConfiguration c) {
        JsonObject o = new JsonObject();
        for (String key : new String[] {"tagline", "logo", "favicon", "accent", "link"}) {
            String v = c.getString("ui." + key);
            // Tagline may be set to "" on purpose to hide it.
            if (v != null && (key.equals("tagline") || !v.isBlank())) {
                o.addProperty(key, v.trim());
            }
        }
        return o;
    }

    /** @return the free-form UI options sent in {@code hello} */
    public JsonObject ui() {
        JsonObject o = branding.deepCopy();
        o.addProperty("title", uiTitle);
        if (defaultWorld != null && !defaultWorld.isEmpty()) {
            o.addProperty("default_world", defaultWorld);
        }
        o.addProperty("max_lod", maxLod);
        o.addProperty("format", format);
        return o;
    }
}
