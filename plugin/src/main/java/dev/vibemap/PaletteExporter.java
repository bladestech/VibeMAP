package dev.vibemap;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import io.papermc.paper.registry.RegistryAccess;
import io.papermc.paper.registry.RegistryKey;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.Set;
import org.bukkit.Color;
import org.bukkit.Registry;
import org.bukkit.block.Biome;
import org.bukkit.block.BlockType;
import org.bukkit.block.data.BlockData;

/**
 * Exports {@code palette.json} (ARCHITECTURE.md section 4.3) from the server's own block map colours
 * and biome registry. {@link #build()} reads Bukkit state and runs on the main thread; {@link #write}
 * does file IO and must run off the main thread.
 */
public final class PaletteExporter {

    /** Schema version written into the palette. */
    public static final int VERSION = 1;

    private static final Set<String> FOLIAGE_EXCLUDED_LEAVES = Set.of(
            "cherry", "azalea", "flowering_azalea", "pale_oak");
    private static final Set<String> GRASS = Set.of(
            "grass_block", "short_grass", "tall_grass", "fern", "large_fern", "sugar_cane");

    private PaletteExporter() {
    }

    /**
     * Returns the tint kind for a block name (without namespace).
     *
     * @param name block name, for example {@code oak_leaves}
     * @return "grass", "foliage", "water" or "none"
     */
    public static String tintFor(String name) {
        if (GRASS.contains(name)) {
            return "grass";
        }
        if (name.equals("vine")) {
            return "foliage";
        }
        if (name.endsWith("_leaves")) {
            String base = name.substring(0, name.length() - "_leaves".length());
            return FOLIAGE_EXCLUDED_LEAVES.contains(base) ? "none" : "foliage";
        }
        if (name.equals("water")) {
            return "water";
        }
        return "none";
    }

    /**
     * Converts a Bukkit map colour to RGBA. Alpha 0 (or the RGB 0,0,0 "none" colour) means invisible.
     *
     * @param c the map colour, possibly null
     * @return {r, g, b, a}
     */
    public static int[] rgba(Color c) {
        if (c == null || c.getAlpha() == 0 || (c.getRed() == 0 && c.getGreen() == 0 && c.getBlue() == 0)) {
            return new int[] {0, 0, 0, 0};
        }
        return new int[] {c.getRed(), c.getGreen(), c.getBlue(), 255};
    }

    /**
     * Builds the palette JSON. Main thread only.
     *
     * @return the palette object
     */
    public static JsonObject build() {
        JsonObject root = new JsonObject();
        root.addProperty("version", VERSION);
        JsonObject blocks = new JsonObject();
        for (BlockType type : Registry.BLOCK) {
            String key = type.getKey().asString();
            int[] c;
            try {
                BlockData data = type.createBlockData();
                c = rgba(data.getMapColor());
            } catch (RuntimeException e) {
                c = new int[] {0, 0, 0, 0};
            }
            JsonObject entry = new JsonObject();
            JsonArray rgba = new JsonArray();
            for (int v : c) {
                rgba.add(v);
            }
            entry.add("rgba", rgba);
            entry.addProperty("tint", tintFor(type.getKey().getKey()));
            blocks.add(key, entry);
        }
        root.add("blocks", blocks);

        JsonObject biomes = new JsonObject();
        for (Biome biome : biomeRegistry()) {
            JsonObject b = new JsonObject();
            b.add("grass", triple(145, 189, 89));
            b.add("foliage", triple(119, 171, 47));
            b.add("water", triple(63, 118, 228));
            biomes.add(biome.getKey().asString(), b);
        }
        root.add("biomes", biomes);
        return root;
    }

    private static Iterable<Biome> biomeRegistry() {
        try {
            return RegistryAccess.registryAccess().getRegistry(RegistryKey.BIOME);
        } catch (RuntimeException e) {
            return Registry.BIOME;
        }
    }

    private static JsonArray triple(int r, int g, int b) {
        JsonArray a = new JsonArray();
        a.add(r);
        a.add(g);
        a.add(b);
        return a;
    }

    /**
     * Writes the palette atomically (temporary file, then move) and records the server version in a
     * sidecar file so the next start can skip the export.
     *
     * @param palette     the palette object
     * @param target      palette.json
     * @param sidecar     sidecar file holding the Minecraft version
     * @param mcVersion   the server's Minecraft version
     * @throws IOException on write failure
     */
    public static void write(JsonObject palette, Path target, Path sidecar, String mcVersion) throws IOException {
        Files.createDirectories(target.getParent());
        Path tmp = target.resolveSibling(target.getFileName() + ".tmp");
        Files.writeString(tmp, palette.toString(), StandardCharsets.UTF_8);
        Files.move(tmp, target, StandardCopyOption.REPLACE_EXISTING);
        Files.writeString(sidecar, mcVersion, StandardCharsets.UTF_8);
    }

    /**
     * @param target  palette.json
     * @param sidecar sidecar file
     * @param mcVersion the current Minecraft version
     * @return true when the palette is missing or was exported by a different server version
     */
    public static boolean needsExport(Path target, Path sidecar, String mcVersion) {
        if (!Files.isRegularFile(target) || !Files.isRegularFile(sidecar)) {
            return true;
        }
        try {
            return !Files.readString(sidecar, StandardCharsets.UTF_8).trim().equals(mcVersion);
        } catch (IOException e) {
            return true;
        }
    }
}
