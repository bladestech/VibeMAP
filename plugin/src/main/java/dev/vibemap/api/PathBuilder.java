package dev.vibemap.api;

import com.google.gson.JsonObject;
import java.util.ArrayList;
import java.util.List;

/**
 * Particles travelling along a line: carts on a rail line, traffic on a road, mana along a ley
 * line.
 *
 * <pre>{@code
 * api.path("rail-east", "world")
 *     .points(List.of(new Pos(0, 0), new Pos(800, 40), new Pos(1600, 0)))
 *     .speed(8).spacing(40).bothWays(true)
 *     .color("#ffb224").size(4).trail(6)
 *     .update();
 * }</pre>
 */
public final class PathBuilder extends EffectBuilder<PathBuilder> {

    /** Most points accepted. */
    public static final int MAX_POINTS = 10_000;

    private List<Pos> points = List.of();
    private float speed = 4;
    private float spacing = 24;
    private boolean reverse;
    private boolean bothWays;
    private boolean closed;

    PathBuilder(MarkerHub hub, String owner, String id, String world) {
        super(hub, owner, id, world);
    }

    /**
     * @param points at least 2, at most {@value #MAX_POINTS}; copied
     * @return this builder
     */
    public PathBuilder points(List<Pos> points) {
        if (points == null || points.size() < 2 || points.size() > MAX_POINTS) {
            throw new IllegalArgumentException("a path needs 2.." + MAX_POINTS + " points");
        }
        for (Pos p : points) {
            if (!Double.isFinite(p.x()) || !Double.isFinite(p.z())) {
                throw new IllegalArgumentException("points must be finite");
            }
        }
        this.points = new ArrayList<>(points);
        return this;
    }

    /**
     * @param blocksPerSecond travel speed along the path
     * @return this builder
     */
    public PathBuilder speed(float blocksPerSecond) {
        this.speed = range(blocksPerSecond, -10_000, 10_000, "speed");
        return this;
    }

    /**
     * @param blocks distance between consecutive particles, at least 0.5 (default 24)
     * @return this builder
     */
    public PathBuilder spacing(float blocks) {
        this.spacing = range(blocks, 0.5f, 100_000, "spacing");
        return this;
    }

    /**
     * @param reverse travel from the last point to the first
     * @return this builder
     */
    public PathBuilder reverse(boolean reverse) {
        this.reverse = reverse;
        return this;
    }

    /**
     * @param bothWays particles in both directions, like two lanes
     * @return this builder
     */
    public PathBuilder bothWays(boolean bothWays) {
        this.bothWays = bothWays;
        return this;
    }

    /**
     * @param closed join the last point back to the first (a loop)
     * @return this builder
     */
    public PathBuilder closed(boolean closed) {
        this.closed = closed;
        return this;
    }

    @Override
    void writeKind(JsonObject e) {
        if (points.size() < 2) {
            throw new IllegalStateException("path '" + id + "' needs points()");
        }
        e.addProperty("type", "path");
        e.add("points", Json.posArray(points));
        e.addProperty("speed", speed);
        e.addProperty("spacing", spacing);
        e.addProperty("reverse", reverse);
        e.addProperty("both_ways", bothWays);
        e.addProperty("closed", closed);
    }
}
