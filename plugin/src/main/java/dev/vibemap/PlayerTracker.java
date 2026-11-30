package dev.vibemap;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.util.List;
import java.util.function.Consumer;
import org.bukkit.Bukkit;
import org.bukkit.GameMode;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeInstance;
import org.bukkit.entity.Player;

/**
 * Builds the {@code players} and {@code world_info} snapshots. Runs on the main thread (Bukkit state
 * is read there); the resulting JSON is only enqueued for the daemon.
 */
public final class PlayerTracker {

    /** Permission that hides a player from the live map. */
    public static final String HIDDEN_PERMISSION = "vibemap.hidden";

    private final Consumer<JsonObject> sink;
    private final boolean hideInvisible;
    private final boolean hideSpectators;

    /**
     * @param sink           receives protocol messages
     * @param hideInvisible  hide players with the invisibility effect
     * @param hideSpectators hide players in spectator mode
     */
    public PlayerTracker(Consumer<JsonObject> sink, boolean hideInvisible, boolean hideSpectators) {
        this.sink = sink;
        this.hideInvisible = hideInvisible;
        this.hideSpectators = hideSpectators;
    }

    /** Snapshots online players and sends one {@code players} message. Main thread only. */
    public void sendPlayers() {
        JsonArray arr = new JsonArray();
        for (Player p : Bukkit.getOnlinePlayers()) {
            if (isHidden(p)) {
                continue;
            }
            Location l = p.getLocation();
            arr.add(Protocol.player(p.getUniqueId().toString(), p.getName(), l.getWorld().getName(),
                    l.getX(), l.getY(), l.getZ(), l.getYaw(), (float) p.getHealth(), armor(p)));
        }
        sink.accept(Protocol.players(arr));
    }

    /**
     * Sends one {@code world_info} message per world. Main thread only.
     *
     * @param worlds the enabled worlds
     */
    public void sendWorldInfo(List<World> worlds) {
        for (World w : worlds) {
            sink.accept(Protocol.worldInfo(w.getName(), (int) Math.floorMod(w.getTime(), 24000L),
                    weatherOf(w)));
        }
    }

    /**
     * @param w the world
     * @return "thunder", "rain" or "clear"
     */
    public static String weatherOf(World w) {
        if (w.isThundering()) {
            return "thunder";
        }
        return w.hasStorm() ? "rain" : "clear";
    }

    boolean isHidden(Player p) {
        if (p.hasPermission(HIDDEN_PERMISSION)) {
            return true;
        }
        if (hideInvisible && p.isInvisible()) {
            return true;
        }
        return hideSpectators && p.getGameMode() == GameMode.SPECTATOR;
    }

    private static float armor(Player p) {
        AttributeInstance a = p.getAttribute(Attribute.ARMOR);
        return a == null ? 0f : (float) a.getValue();
    }
}
