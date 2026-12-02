package dev.vibemap;

import java.time.Duration;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.UUID;
import java.util.logging.Logger;
import net.kyori.adventure.bossbar.BossBar;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import org.bukkit.Bukkit;
import org.bukkit.command.CommandSender;
import org.bukkit.entity.Player;

/**
 * Follows the renders started with {@code /vibemap render} and keeps whoever started them
 * informed: a boss bar with progress and an ETA for players, a console line every 10%, and a
 * summary when the render finishes, fails or stops. Main thread only.
 */
final class RenderTracker {

    /** One tracked render, keyed by the daemon command id. */
    private static final class Job {
        final String world;
        final String what;
        /** The player who asked, or null when it came from the console. */
        final UUID player;
        long started;
        long done;
        long total;
        double rate;
        int lastLoggedTenth = -1;
        BossBar bar;

        Job(String world, String what, UUID player) {
            this.world = world;
            this.what = what;
            this.player = player;
        }

        String title() {
            return what + " of " + world;
        }
    }

    private final Logger log;
    private final Map<Long, Job> jobs = new LinkedHashMap<>();
    private boolean paused;

    RenderTracker(Logger log) {
        this.log = log;
    }

    /**
     * Starts tracking a render the daemon accepted.
     *
     * @param id     daemon command id (the job id in progress messages)
     * @param sender who asked
     * @param world  world name
     * @param what   "Full render" or "Radius render"
     */
    void start(long id, CommandSender sender, String world, String what) {
        Job job = new Job(world, what, sender instanceof Player p ? p.getUniqueId() : null);
        jobs.put(id, job);
        Player p = player(job);
        if (p != null) {
            job.bar = BossBar.bossBar(barName(job), 0f, BossBar.Color.GREEN, BossBar.Overlay.NOTCHED_10);
            p.showBossBar(job.bar);
        }
        log.info("[VibeMAP] " + job.title() + " queued by " + sender.getName());
    }

    /** The daemon rejected the command: stop tracking it. */
    void rejected(long id) {
        Job job = jobs.remove(id);
        if (job != null) {
            hide(job);
        }
    }

    void progress(long id, long done, long total, double rate) {
        Job job = jobs.get(id);
        if (job == null) {
            return;
        }
        if (job.started == 0) {
            job.started = System.nanoTime();
            send(job, job.title() + " started");
        }
        job.done = done;
        job.total = total;
        job.rate = rate;
        int tenth = total > 0 ? (int) (done * 10 / total) : 0;
        if (tenth != job.lastLoggedTenth && tenth < 10) {
            job.lastLoggedTenth = tenth;
            log.info("[VibeMAP] " + job.title() + ": " + describe(job));
        }
        if (job.bar != null) {
            job.bar.progress(total > 0 ? Math.min(1f, (float) done / total) : 0f);
            job.bar.name(barName(job));
        }
    }

    void done(long id, long regions, long rendered, long chunks, double secs, boolean cancelled, String error) {
        Job job = jobs.remove(id);
        if (job == null) {
            return;
        }
        hide(job);
        String msg;
        if (error != null && !error.isEmpty()) {
            msg = job.title() + " failed: " + error;
        } else if (cancelled) {
            msg = job.title() + " stopped after " + duration(secs) + " (the daemon shut down); run it again to finish";
        } else {
            msg = job.title() + " finished: " + fmt(regions) + " regions (" + fmt(rendered) + " re-rendered), "
                    + fmt(chunks) + " chunks in " + duration(secs);
        }
        log.info("[VibeMAP] " + msg);
        Player p = player(job);
        if (p != null) {
            p.sendMessage(Component.text("[VibeMAP] " + msg,
                    error != null || cancelled ? NamedTextColor.RED : NamedTextColor.GREEN));
        }
    }

    /** Tile updates paused or resumed: bars say so. */
    void setPaused(boolean paused) {
        this.paused = paused;
        for (Job job : jobs.values()) {
            if (job.bar != null) {
                job.bar.name(barName(job));
                job.bar.color(paused ? BossBar.Color.YELLOW : BossBar.Color.GREEN);
            }
        }
    }

    /** The daemon went away: running renders can't report back any more. */
    void daemonLost() {
        for (Job job : jobs.values()) {
            hide(job);
            send(job, job.title() + " was interrupted because the daemon stopped; run it again when it is back");
        }
        jobs.clear();
    }

    /** Players rejoining see the bar of a render they started. */
    void rejoined(Player p) {
        for (Job job : jobs.values()) {
            if (job.bar != null && p.getUniqueId().equals(job.player)) {
                p.showBossBar(job.bar);
            }
        }
    }

    /** @return one status line per tracked render */
    List<String> statusLines() {
        List<String> out = new ArrayList<>();
        for (Job job : jobs.values()) {
            out.add(job.title() + ": " + (job.started == 0 ? (paused ? "waiting (paused)" : "queued") : describe(job)));
        }
        return out;
    }

    private Component barName(Job job) {
        String state;
        if (job.started == 0) {
            state = paused ? "waiting, tile updates paused" : "queued";
        } else {
            state = describe(job) + (paused ? " · paused" : "");
        }
        return Component.text("VibeMAP · " + job.title() + " · " + state);
    }

    /** "42% · 1,234/2,900 regions · 3,100 chunks/s · ~1m 20s left" */
    private static String describe(Job job) {
        StringBuilder b = new StringBuilder();
        long pct = job.total > 0 ? job.done * 100 / job.total : 0;
        b.append(pct).append("% · ").append(fmt(job.done)).append('/').append(fmt(job.total)).append(" regions");
        if (job.rate > 0) {
            b.append(" · ").append(fmt(Math.round(job.rate))).append(" chunks/s");
        }
        if (job.done > 0 && job.total > job.done && job.started != 0) {
            double elapsed = (System.nanoTime() - job.started) / 1e9;
            double left = elapsed / job.done * (job.total - job.done);
            b.append(" · ~").append(duration(left)).append(" left");
        }
        return b.toString();
    }

    private void send(Job job, String msg) {
        Player p = player(job);
        if (p != null) {
            p.sendMessage("[VibeMAP] " + msg);
        }
    }

    private static Player player(Job job) {
        return job.player == null ? null : Bukkit.getPlayer(job.player);
    }

    private static void hide(Job job) {
        Player p = player(job);
        if (p != null && job.bar != null) {
            p.hideBossBar(job.bar);
        }
    }

    static String fmt(long n) {
        return String.format(Locale.ROOT, "%,d", n);
    }

    /** "45s", "3m 05s", "1h 12m". */
    static String duration(double secs) {
        long s = Math.max(0, Math.round(secs));
        Duration d = Duration.ofSeconds(s);
        if (s < 60) {
            return s + "s";
        }
        if (s < 3600) {
            return String.format(Locale.ROOT, "%dm %02ds", d.toMinutes(), d.toSecondsPart());
        }
        return String.format(Locale.ROOT, "%dh %02dm", d.toHours(), d.toMinutesPart());
    }
}
