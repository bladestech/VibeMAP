package dev.vibemap.api;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;

/**
 * Common settings of a particle effect: a {@link FieldBuilder vector field}, an
 * {@link EmitterBuilder emitter} or a {@link PathBuilder path}. The web map simulates and draws
 * the particles; the server only sends the description, so an effect costs nothing per tick once
 * sent. Call {@link #update()} again whenever it changes (e.g. new wind data): updates of one
 * effect made within the same tick are coalesced into one.
 *
 * <p>Directions use map axes: +x is east, +z is south. Speeds are blocks per second.
 *
 * @param <B> the concrete builder type, for chaining
 */
public abstract class EffectBuilder<B extends EffectBuilder<B>> {

    final MarkerHub hub;
    final String owner;
    final String id;
    final String world;
    private String label;
    private boolean visible = true;
    private Float minZoom;
    private Float maxZoom;
    private final JsonObject look = new JsonObject();
    private final JsonArray ramp = new JsonArray();
    private float lastStop = Float.NEGATIVE_INFINITY;

    EffectBuilder(MarkerHub hub, String owner, String id, String world) {
        this.hub = hub;
        this.owner = owner;
        this.id = Json.id(id, "effect");
        this.world = Json.id(world, "world");
    }

    @SuppressWarnings("unchecked")
    private B self() {
        return (B) this;
    }

    static float range(float v, float lo, float hi, String what) {
        if (!Float.isFinite(v) || v < lo || v > hi) {
            throw new IllegalArgumentException(what + " must be within " + lo + ".." + hi + ": " + v);
        }
        return v;
    }

    /**
     * @param label name shown in the map's effects list
     * @return this builder
     */
    public B label(String label) {
        this.label = label;
        return self();
    }

    /**
     * @param visible whether the effect starts switched on for viewers (default true)
     * @return this builder
     */
    public B defaultVisible(boolean visible) {
        this.visible = visible;
        return self();
    }

    /**
     * Shows the effect only within a zoom range, on the same scale as marker styles: zoom is
     * log2(screen pixels per block), so 0 = 1 pixel per block, 2 = 4 pixels per block (zoomed in)
     * and -2 = 4 blocks per pixel (zoomed out).
     *
     * @param min lowest zoom, inclusive
     * @param max highest zoom, inclusive
     * @return this builder
     */
    public B zoomRange(float min, float max) {
        this.minZoom = range(min, -64, 64, "min zoom");
        this.maxZoom = range(max, -64, 64, "max zoom");
        return self();
    }

    /**
     * @param color particle colour, {@code #rrggbb} or {@code #rrggbbaa} (ignored once a ramp is set)
     * @return this builder
     */
    public B color(String color) {
        look.addProperty("color", Json.color(color));
        return self();
    }

    /**
     * Adds a colour stop. Fields colour by speed (blocks/s), emitters by age (0 born .. 1 dies),
     * paths by position along the path (0 .. 1). Add stops in ascending order, at most 16.
     *
     * @param at the value this colour belongs to
     * @param color {@code #rrggbb} or {@code #rrggbbaa}
     * @return this builder
     */
    public B colorStop(float at, String color) {
        if (!Float.isFinite(at) || at < lastStop) {
            throw new IllegalArgumentException("colour stops must be finite and ascending: " + at);
        }
        if (ramp.size() >= 16) {
            throw new IllegalArgumentException("at most 16 colour stops");
        }
        lastStop = at;
        JsonObject stop = new JsonObject();
        stop.addProperty("at", at);
        stop.addProperty("color", Json.color(color));
        ramp.add(stop);
        return self();
    }

    /**
     * @param px particle width in screen pixels, 0.25..32
     * @return this builder
     */
    public B size(float px) {
        look.addProperty("size", range(px, 0.25f, 32, "size"));
        return self();
    }

    /**
     * @param opacity 0..1
     * @return this builder
     */
    public B opacity(float opacity) {
        look.addProperty("opacity", range(opacity, 0, 1, "opacity"));
        return self();
    }

    /**
     * @param samples trail length in samples: 0 draws dots, up to 32 draws long streaks
     * @return this builder
     */
    public B trail(int samples) {
        look.addProperty("trail", (int) range(samples, 0, 32, "trail"));
        return self();
    }

    /**
     * @param density multiplier on the number of particles, 0..4 (default 1)
     * @return this builder
     */
    public B density(float density) {
        look.addProperty("density", range(density, 0, 4, "density"));
        return self();
    }

    /**
     * @param scale multiplier on how fast particles appear to move, 0..20 (default 1). Real wind
     *     speeds look sluggish on a map; 4..10 reads well.
     * @return this builder
     */
    public B speedScale(float scale) {
        look.addProperty("speed_scale", range(scale, 0, 20, "speed scale"));
        return self();
    }

    /**
     * @param glow soft additive glow (sparks, magic, portals)
     * @return this builder
     */
    public B glow(boolean glow) {
        look.addProperty("glow", glow);
        return self();
    }

    /** Writes the kind-specific fields ({@code type} and its data). */
    abstract void writeKind(JsonObject effect);

    /** Creates or replaces the effect on the map. */
    public void update() {
        JsonObject e = new JsonObject();
        e.addProperty("id", id);
        e.addProperty("world", world);
        if (label != null) {
            e.addProperty("label", label);
        }
        e.addProperty("default_visible", visible);
        if (owner != null) {
            e.addProperty("owner", owner);
        }
        if (minZoom != null) {
            e.addProperty("min_zoom", minZoom);
            e.addProperty("max_zoom", maxZoom);
        }
        writeKind(e);
        JsonObject l = look.deepCopy();
        if (!ramp.isEmpty()) {
            l.add("ramp", ramp.deepCopy());
        }
        e.add("look", l);
        hub.upsertEffect(id, e, owner);
    }
}
