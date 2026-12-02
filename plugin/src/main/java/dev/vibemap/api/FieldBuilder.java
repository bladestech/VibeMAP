package dev.vibemap.api;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;

/**
 * A vector field: a grid of velocities over a rectangle that particles stream through, like a
 * wind map. Keep the grid coarse (16×16 to 64×64 is plenty; the map interpolates between cells).
 *
 * <pre>{@code
 * api.field("wind", "world")
 *     .label("Wind")
 *     .bounds(-2048, -2048, 2048, 2048)
 *     .sample(32, 32, (x, z, out) -> { out[0] = windX(x, z); out[1] = windZ(x, z); })
 *     .colorStop(0, "#ffffff80").colorStop(8, "#34d562")
 *     .speedScale(6).trail(12)
 *     .update();
 * }</pre>
 */
public final class FieldBuilder extends EffectBuilder<FieldBuilder> {

    /** Computes the velocity at a world position into {@code out[0]} (x) and {@code out[1]} (z). */
    @FunctionalInterface
    public interface Sampler {
        /**
         * @param x block x of the cell centre
         * @param z block z of the cell centre
         * @param out write the x velocity to out[0] and the z velocity to out[1], blocks/s
         */
        void sample(double x, double z, float[] out);
    }

    /** Largest grid accepted, in cells. */
    public static final int MAX_CELLS = 65_536;

    private double minX = Double.NaN;
    private double minZ;
    private double maxX;
    private double maxZ;
    private int cols;
    private int rows;
    private float[] u;
    private float[] v;

    FieldBuilder(MarkerHub hub, String owner, String id, String world) {
        super(hub, owner, id, world);
    }

    /**
     * @param minX west edge
     * @param minZ north edge
     * @param maxX east edge, greater than minX
     * @param maxZ south edge, greater than minZ
     * @return this builder
     */
    public FieldBuilder bounds(double minX, double minZ, double maxX, double maxZ) {
        if (!(Double.isFinite(minX) && Double.isFinite(minZ) && Double.isFinite(maxX) && Double.isFinite(maxZ))
            || maxX <= minX || maxZ <= minZ) {
            throw new IllegalArgumentException("field bounds must be finite with max east and south of min");
        }
        this.minX = minX;
        this.minZ = minZ;
        this.maxX = maxX;
        this.maxZ = maxZ;
        return this;
    }

    /**
     * Sets the grid directly. Cell {@code (col, row)} is at index {@code row * cols + col}; rows
     * run north to south, columns west to east. The arrays are copied.
     *
     * @param cols columns, at least 2
     * @param rows rows, at least 2
     * @param u east-west velocity per cell (+ = east), blocks/s
     * @param v north-south velocity per cell (+ = south), blocks/s
     * @return this builder
     */
    public FieldBuilder grid(int cols, int rows, float[] u, float[] v) {
        checkSize(cols, rows);
        int n = cols * rows;
        if (u == null || v == null || u.length != n || v.length != n) {
            throw new IllegalArgumentException("u and v need cols*rows = " + n + " values each");
        }
        for (int i = 0; i < n; i++) {
            speed(u[i]);
            speed(v[i]);
        }
        this.cols = cols;
        this.rows = rows;
        this.u = u.clone();
        this.v = v.clone();
        return this;
    }

    /**
     * Fills the grid by sampling at each cell centre. Call {@link #bounds} first.
     *
     * @param cols columns, at least 2
     * @param rows rows, at least 2
     * @param sampler computes the velocity at a position
     * @return this builder
     */
    public FieldBuilder sample(int cols, int rows, Sampler sampler) {
        if (Double.isNaN(minX)) {
            throw new IllegalStateException("call bounds() before sample()");
        }
        checkSize(cols, rows);
        float[] nu = new float[cols * rows];
        float[] nv = new float[cols * rows];
        float[] out = new float[2];
        double cw = (maxX - minX) / cols;
        double ch = (maxZ - minZ) / rows;
        for (int r = 0; r < rows; r++) {
            for (int c = 0; c < cols; c++) {
                out[0] = 0;
                out[1] = 0;
                sampler.sample(minX + (c + 0.5) * cw, minZ + (r + 0.5) * ch, out);
                int i = r * cols + c;
                nu[i] = speed(out[0]);
                nv[i] = speed(out[1]);
            }
        }
        this.cols = cols;
        this.rows = rows;
        this.u = nu;
        this.v = nv;
        return this;
    }

    /**
     * A uniform field: the same velocity everywhere (a steady wind).
     *
     * @param speed blocks/s
     * @param directionDeg direction it blows towards: 0 = east, 90 = south
     * @return this builder
     */
    public FieldBuilder uniform(float speed, float directionDeg) {
        double a = Math.toRadians(directionDeg);
        float ux = (float) (Math.cos(a) * speed);
        float vz = (float) (Math.sin(a) * speed);
        return grid(2, 2, new float[] {ux, ux, ux, ux}, new float[] {vz, vz, vz, vz});
    }

    private static void checkSize(int cols, int rows) {
        if (cols < 2 || rows < 2 || (long) cols * rows > MAX_CELLS) {
            throw new IllegalArgumentException("grid must be at least 2x2 and at most " + MAX_CELLS + " cells");
        }
    }

    private static float speed(float s) {
        if (!Float.isFinite(s) || Math.abs(s) > 10_000) {
            throw new IllegalArgumentException("velocities must be finite and within +-10000: " + s);
        }
        return s;
    }

    @Override
    void writeKind(JsonObject e) {
        if (Double.isNaN(minX) || u == null) {
            throw new IllegalStateException("field '" + id + "' needs bounds() and grid()/sample()/uniform()");
        }
        e.addProperty("type", "field");
        e.add("min", new Pos(minX, minZ).toJson());
        e.add("max", new Pos(maxX, maxZ).toJson());
        e.addProperty("cols", cols);
        e.addProperty("rows", rows);
        JsonArray ua = new JsonArray(u.length);
        JsonArray va = new JsonArray(v.length);
        for (int i = 0; i < u.length; i++) {
            ua.add(round(u[i]));
            va.add(round(v[i]));
        }
        e.add("u", ua);
        e.add("v", va);
    }

    /** Three decimals is far below what a particle can show, and keeps the JSON small. */
    private static float round(float f) {
        return Math.round(f * 1000f) / 1000f;
    }
}
