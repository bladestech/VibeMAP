package dev.vibemap.api;

import com.google.gson.JsonObject;

/**
 * A position in world block coordinates. Only x and z are used: VibeMAP is a top-down map.
 *
 * @param x block x coordinate
 * @param z block z coordinate
 */
public record Pos(double x, double z) {

    /** Validates that both coordinates are finite. */
    public Pos {
        if (!Double.isFinite(x) || !Double.isFinite(z)) {
            throw new IllegalArgumentException("non-finite position: " + x + ", " + z);
        }
    }

    /**
     * Creates a position.
     *
     * @param x block x coordinate
     * @param z block z coordinate
     * @return the position
     */
    public static Pos of(double x, double z) {
        return new Pos(x, z);
    }

    /** Serialises to the Rust {@code Pos} shape: x and z fields. */
    JsonObject toJson() {
        JsonObject o = new JsonObject();
        o.addProperty("x", x);
        o.addProperty("z", z);
        return o;
    }
}
