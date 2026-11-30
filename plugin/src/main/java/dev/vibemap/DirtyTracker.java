package dev.vibemap;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.util.ArrayList;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Consumer;
import org.bukkit.Chunk;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockState;
import org.bukkit.event.EventHandler;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockBreakEvent;
import org.bukkit.event.block.BlockBurnEvent;
import org.bukkit.event.block.BlockExplodeEvent;
import org.bukkit.event.block.BlockFadeEvent;
import org.bukkit.event.block.BlockFormEvent;
import org.bukkit.event.block.BlockFromToEvent;
import org.bukkit.event.block.BlockGrowEvent;
import org.bukkit.event.block.BlockMultiPlaceEvent;
import org.bukkit.event.block.BlockPlaceEvent;
import org.bukkit.event.block.BlockPistonExtendEvent;
import org.bukkit.event.block.BlockPistonRetractEvent;
import org.bukkit.event.block.BlockSpreadEvent;
import org.bukkit.event.block.EntityBlockFormEvent;
import org.bukkit.event.block.LeavesDecayEvent;
import org.bukkit.event.entity.EntityChangeBlockEvent;
import org.bukkit.event.entity.EntityExplodeEvent;
import org.bukkit.event.world.ChunkPopulateEvent;
import org.bukkit.event.world.StructureGrowEvent;
import org.bukkit.event.world.WorldSaveEvent;

/**
 * Collects dirty chunk coordinates from world events. Event handlers run on the main thread and do
 * O(1) work: they add a packed {@code long} to a concurrent set. A repeating async task drains the sets
 * and sends {@code dirty} batches of at most {@link #MAX_BATCH} chunks.
 */
public final class DirtyTracker implements Listener {

    /** Maximum chunks per {@code dirty} message. */
    public static final int MAX_BATCH = 4096;

    private final Map<String, Set<Long>> dirty = new ConcurrentHashMap<>();
    private final Consumer<JsonObject> sink;

    /**
     * @param sink receives protocol messages (must not block)
     */
    public DirtyTracker(Consumer<JsonObject> sink) {
        this.sink = sink;
    }

    /**
     * Packs chunk coordinates into one long: x in the high 32 bits, z in the low 32 bits.
     *
     * @param cx chunk x
     * @param cz chunk z
     * @return the packed key
     */
    public static long pack(int cx, int cz) {
        return ((long) cx << 32) | (cz & 0xFFFFFFFFL);
    }

    /** @return chunk x of a packed key */
    public static int unpackX(long key) {
        return (int) (key >> 32);
    }

    /** @return chunk z of a packed key */
    public static int unpackZ(long key) {
        return (int) key;
    }

    /**
     * Marks one chunk dirty.
     *
     * @param world the world
     * @param cx    chunk x
     * @param cz    chunk z
     */
    public void mark(World world, int cx, int cz) {
        dirty.computeIfAbsent(world.getName(), k -> ConcurrentHashMap.newKeySet()).add(pack(cx, cz));
    }

    private void markBlock(Block b) {
        mark(b.getWorld(), b.getX() >> 4, b.getZ() >> 4);
    }

    private void markBlocks(List<Block> blocks) {
        for (Block b : blocks) {
            markBlock(b);
        }
    }

    /**
     * Drains every world's set into {@code dirty} messages. Called from an async task.
     */
    public void drain() {
        for (Map.Entry<String, Set<Long>> en : dirty.entrySet()) {
            List<Long> batch = takeUpTo(en.getValue(), MAX_BATCH);
            while (!batch.isEmpty()) {
                JsonArray chunks = new JsonArray();
                for (long k : batch) {
                    JsonArray c = new JsonArray();
                    c.add(unpackX(k));
                    c.add(unpackZ(k));
                    chunks.add(c);
                }
                sink.accept(Protocol.dirty(en.getKey(), chunks));
                batch = takeUpTo(en.getValue(), MAX_BATCH);
            }
        }
    }

    /**
     * Removes up to {@code max} keys from a set and returns them.
     *
     * @param set the set
     * @param max the maximum count
     * @return the removed keys
     */
    static List<Long> takeUpTo(Set<Long> set, int max) {
        List<Long> out = new ArrayList<>();
        Iterator<Long> it = set.iterator();
        while (it.hasNext() && out.size() < max) {
            long k = it.next();
            it.remove();
            out.add(k);
        }
        return out;
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onPlace(BlockPlaceEvent e) {
        markBlock(e.getBlock());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onMultiPlace(BlockMultiPlaceEvent e) {
        for (BlockState s : e.getReplacedBlockStates()) {
            markBlock(s.getBlock());
        }
        markBlock(e.getBlock());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onBreak(BlockBreakEvent e) {
        markBlock(e.getBlock());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onBurn(BlockBurnEvent e) {
        markBlock(e.getBlock());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onBlockExplode(BlockExplodeEvent e) {
        markBlocks(e.blockList());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onEntityExplode(EntityExplodeEvent e) {
        markBlocks(e.blockList());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onFade(BlockFadeEvent e) {
        markBlock(e.getBlock());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onForm(BlockFormEvent e) {
        markBlock(e.getBlock());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onEntityForm(EntityBlockFormEvent e) {
        markBlock(e.getBlock());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onGrow(BlockGrowEvent e) {
        markBlock(e.getBlock());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onSpread(BlockSpreadEvent e) {
        markBlock(e.getBlock());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onLeavesDecay(LeavesDecayEvent e) {
        markBlock(e.getBlock());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onPistonExtend(BlockPistonExtendEvent e) {
        markBlock(e.getBlock());
        markBlocks(e.getBlocks());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onPistonRetract(BlockPistonRetractEvent e) {
        markBlock(e.getBlock());
        markBlocks(e.getBlocks());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onStructureGrow(StructureGrowEvent e) {
        Chunk c = e.getLocation().getChunk();
        mark(e.getWorld(), c.getX(), c.getZ());
        for (BlockState s : e.getBlocks()) {
            markBlock(s.getBlock());
        }
    }

    /** Fluid flow: the destination block is the one that changes. */
    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onFromTo(BlockFromToEvent e) {
        markBlock(e.getToBlock());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onEntityChange(EntityChangeBlockEvent e) {
        markBlock(e.getBlock());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onChunkPopulate(ChunkPopulateEvent e) {
        Chunk c = e.getChunk();
        mark(e.getWorld(), c.getX(), c.getZ());
    }

    @EventHandler(priority = EventPriority.MONITOR, ignoreCancelled = true)
    public void onWorldSave(WorldSaveEvent e) {
        sink.accept(Protocol.saved(e.getWorld().getName()));
    }
}
