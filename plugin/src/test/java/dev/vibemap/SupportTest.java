package dev.vibemap;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;

/** Pure helpers: native selection, extraction, region probing, dirty packing, palette tints. */
class SupportTest {

    @TempDir
    Path tmp;

    @Test
    void nativeTargetPerOs() {
        assertEquals("natives/windows-x86_64/vibemap.exe",
                NativeBinary.forOs("Windows 11").orElseThrow().resourcePath());
        assertEquals("vibemap", NativeBinary.forOs("Linux").orElseThrow().fileName());
        assertTrue(NativeBinary.forOs("Mac OS X").isEmpty());
    }

    @Test
    void sha256MatchesKnownVector() {
        assertEquals("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
                NativeBinary.sha256("abc".getBytes(StandardCharsets.UTF_8)));
    }

    @Test
    void installOnlyWritesWhenContentDiffers() throws IOException {
        Path target = tmp.resolve("bin").resolve("vibemap");
        byte[] data = "payload".getBytes(StandardCharsets.UTF_8);
        assertTrue(NativeBinary.installIfChanged(data, target));
        assertFalse(NativeBinary.installIfChanged(data, target));
        assertTrue(NativeBinary.installIfChanged("other".getBytes(StandardCharsets.UTF_8), target));
        assertEquals("other", Files.readString(target));
        assertFalse(Files.exists(target.resolveSibling("vibemap.tmp")));
    }

    @Test
    void regionDirPrefersDimensionLayoutWhenPresent() throws IOException {
        Path world = tmp.resolve("world");
        assertEquals(world.resolve("dimensions/minecraft/overworld/region"),
                WorldRegistry.resolveRegionDir(world, new org.bukkit.NamespacedKey("minecraft", "overworld")));
        Files.createDirectories(world.resolve("region"));
        assertEquals(world.resolve("region"),
                WorldRegistry.resolveRegionDir(world, new org.bukkit.NamespacedKey("minecraft", "overworld")));
        Files.createDirectories(world.resolve("dimensions/minecraft/overworld/region"));
        assertEquals(world.resolve("dimensions/minecraft/overworld/region"),
                WorldRegistry.resolveRegionDir(world, new org.bukkit.NamespacedKey("minecraft", "overworld")));
    }

    @Test
    void regionDirFindsLegacyNetherFolders() throws IOException {
        Path world = tmp.resolve("world_nether");
        Files.createDirectories(world.resolve("DIM-1/region"));
        assertEquals(world.resolve("DIM-1/region"), WorldRegistry.resolveRegionDir(world, null));
        Path world2 = tmp.resolve("end");
        assertEquals(world2.resolve("region"), WorldRegistry.resolveRegionDir(world2, null));
        List<Path> candidates = WorldRegistry.regionCandidates(world2, null);
        assertEquals(3, candidates.size());
        assertEquals(world2.resolve("DIM1/region"), candidates.get(2));
    }

    @Test
    void enabledWorldsFromConfigValue() {
        assertTrue(WorldRegistry.enabledWorld("*", "anything"));
        assertTrue(WorldRegistry.enabledWorld(null, "anything"));
        assertTrue(WorldRegistry.enabledWorld(List.of("world", "end"), "end"));
        assertFalse(WorldRegistry.enabledWorld(List.of("world"), "end"));
        assertTrue(WorldRegistry.enabledWorld("world", "world"));
    }

    @Test
    void packedChunkKeysRoundTripIncludingNegatives() {
        int[][] samples = {{0, 0}, {-1, -1}, {123456, -654321}, {Integer.MIN_VALUE, Integer.MAX_VALUE}, {-7, 9}};
        for (int[] s : samples) {
            long k = DirtyTracker.pack(s[0], s[1]);
            assertEquals(s[0], DirtyTracker.unpackX(k));
            assertEquals(s[1], DirtyTracker.unpackZ(k));
        }
    }

    @Test
    void takeUpToBatchesAndEmptiesSet() {
        Set<Long> set = new LinkedHashSet<>();
        for (int i = 0; i < 10; i++) {
            set.add(DirtyTracker.pack(i, i));
        }
        List<Long> first = DirtyTracker.takeUpTo(set, 4);
        assertEquals(4, first.size());
        assertEquals(6, set.size());
        List<Long> rest = new ArrayList<>(DirtyTracker.takeUpTo(set, 100));
        assertEquals(6, rest.size());
        assertTrue(set.isEmpty());
        assertTrue(DirtyTracker.takeUpTo(set, 5).isEmpty());
    }

    @Test
    void tintRulesFollowSpec() {
        assertEquals("grass", PaletteExporter.tintFor("grass_block"));
        assertEquals("grass", PaletteExporter.tintFor("sugar_cane"));
        assertEquals("foliage", PaletteExporter.tintFor("oak_leaves"));
        assertEquals("none", PaletteExporter.tintFor("cherry_leaves"));
        assertEquals("none", PaletteExporter.tintFor("pale_oak_leaves"));
        assertEquals("none", PaletteExporter.tintFor("azalea_leaves"));
        assertEquals("none", PaletteExporter.tintFor("flowering_azalea_leaves"));
        assertEquals("foliage", PaletteExporter.tintFor("vine"));
        assertEquals("water", PaletteExporter.tintFor("water"));
        assertEquals("none", PaletteExporter.tintFor("stone"));
    }

    @Test
    void mapColourAlphaRules() {
        assertArrayEquals(new int[] {0, 0, 0, 0}, PaletteExporter.rgba(null));
        assertArrayEquals(new int[] {0, 0, 0, 0}, PaletteExporter.rgba(org.bukkit.Color.fromARGB(0, 9, 9, 9)));
        assertArrayEquals(new int[] {0, 0, 0, 0}, PaletteExporter.rgba(org.bukkit.Color.BLACK));
        assertArrayEquals(new int[] {125, 126, 127, 255}, PaletteExporter.rgba(org.bukkit.Color.fromRGB(125, 126, 127)));
    }

    private static void assertArrayEquals(int[] expected, int[] actual) {
        org.junit.jupiter.api.Assertions.assertArrayEquals(expected, actual);
    }
}
