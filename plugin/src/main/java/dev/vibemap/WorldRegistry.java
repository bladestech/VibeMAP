package dev.vibemap;

import com.google.gson.JsonObject;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import org.bukkit.Location;
import org.bukkit.NamespacedKey;
import org.bukkit.World;

/**
 * Resolves region directories and builds {@code hello} world entries. Pure path logic lives in
 * {@link #regionCandidates}, {@link #resolveRegionDir} and {@link #enabledWorld}, which tests can call
 * without a server. {@link #helloWorld} reads Bukkit state and must run on the main thread.
 */
public final class WorldRegistry {

    private WorldRegistry() {
    }

    /**
     * Candidate region directories in probe order (ARCHITECTURE.md section 3).
     *
     * @param worldFolder the world folder
     * @param key         the dimension key, or null when unknown
     * @return candidates in order; the first may be absent when the key is null
     */
    public static List<Path> regionCandidates(Path worldFolder, NamespacedKey key) {
        List<Path> out = new ArrayList<>(4);
        if (key != null) {
            out.add(worldFolder.resolve("dimensions").resolve(key.getNamespace()).resolve(key.getKey()).resolve("region"));
        }
        out.add(worldFolder.resolve("region"));
        out.add(worldFolder.resolve("DIM-1").resolve("region"));
        out.add(worldFolder.resolve("DIM1").resolve("region"));
        return out;
    }

    /**
     * Returns the first existing candidate, or the first candidate when none exists yet.
     *
     * @param worldFolder the world folder
     * @param key         the dimension key, or null
     * @return the region directory
     */
    public static Path resolveRegionDir(Path worldFolder, NamespacedKey key) {
        List<Path> candidates = regionCandidates(worldFolder, key);
        for (Path p : candidates) {
            if (Files.isDirectory(p)) {
                return p;
            }
        }
        return candidates.get(0);
    }

    /**
     * Decides whether a world is enabled by the {@code worlds} config value.
     *
     * @param configValue the raw config value: "*" (or null) for all, or a list of names
     * @param worldName   the world name
     * @return true when the world is enabled
     */
    public static boolean enabledWorld(Object configValue, String worldName) {
        if (configValue == null) {
            return true;
        }
        if (configValue instanceof List<?> list) {
            return list.stream().anyMatch(o -> worldName.equals(String.valueOf(o)));
        }
        return "*".equals(String.valueOf(configValue)) || worldName.equals(String.valueOf(configValue));
    }

    /**
     * Builds one {@code hello} world entry from a loaded world. Main thread only.
     *
     * @param world the Bukkit world
     * @return the entry
     */
    public static JsonObject helloWorld(World world) {
        NamespacedKey key = world.getKey();
        Path folder = world.getWorldFolder().toPath();
        Path region = resolveRegionDir(folder, key);
        int minY = world.getMinHeight();
        int height = world.getMaxHeight() - minY;
        Location spawn = world.getSpawnLocation();
        int[] sp = {spawn.getBlockX(), spawn.getBlockY(), spawn.getBlockZ()};
        return Protocol.helloWorld(world.getName(), key == null ? "minecraft:overworld" : key.asString(),
                region.toAbsolutePath().toString(), minY, height, sp);
    }
}
