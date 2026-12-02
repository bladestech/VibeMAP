package dev.vibemap.api;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;

/**
 * Particles that spawn around a point and fly off: chimney smoke, volcano ash, portal sparks.
 *
 * <pre>{@code
 * api.emitter("forge-smoke", "world")
 *     .at(120, -340)
 *     .rate(12).lifetime(4)
 *     .direction(270).spread(40).speed(3, 1)
 *     .drift(1.5f, 0)
 *     .colorStop(0, "#c8c8c8").colorStop(1, "#c8c8c800")
 *     .size(3).update();
 * }</pre>
 */
public final class EmitterBuilder extends EffectBuilder<EmitterBuilder> {

    private Pos pos;
    private float rate = 10;
    private float lifetime = 2;
    private float direction;
    private float spread = 360;
    private float speed = 4;
    private float jitter;
    private float driftX;
    private float driftZ;
    private float radius;

    EmitterBuilder(MarkerHub hub, String owner, String id, String world) {
        super(hub, owner, id, world);
    }

    /**
     * @param x block x
     * @param z block z
     * @return this builder
     */
    public EmitterBuilder at(double x, double z) {
        return at(new Pos(x, z));
    }

    /**
     * @param pos where particles spawn
     * @return this builder
     */
    public EmitterBuilder at(Pos pos) {
        if (!Double.isFinite(pos.x()) || !Double.isFinite(pos.z())) {
            throw new IllegalArgumentException("position must be finite");
        }
        this.pos = pos;
        return this;
    }

    /**
     * @param perSecond particles per second, 0..2000
     * @return this builder
     */
    public EmitterBuilder rate(float perSecond) {
        this.rate = range(perSecond, 0, 2000, "rate");
        return this;
    }

    /**
     * @param seconds how long each particle lives, 0.05..120
     * @return this builder
     */
    public EmitterBuilder lifetime(float seconds) {
        this.lifetime = range(seconds, 0.05f, 120, "lifetime");
        return this;
    }

    /**
     * @param degrees launch direction: 0 = east, 90 = south, 180 = west, 270 = north
     * @return this builder
     */
    public EmitterBuilder direction(float degrees) {
        if (!Float.isFinite(degrees)) {
            throw new IllegalArgumentException("direction must be finite");
        }
        this.direction = degrees;
        return this;
    }

    /**
     * @param degrees spread around the direction, 0..360 (360 = every direction, the default)
     * @return this builder
     */
    public EmitterBuilder spread(float degrees) {
        this.spread = range(degrees, 0, 360, "spread");
        return this;
    }

    /**
     * @param blocksPerSecond launch speed
     * @param jitter each particle gets speed ± jitter
     * @return this builder
     */
    public EmitterBuilder speed(float blocksPerSecond, float jitter) {
        this.speed = range(blocksPerSecond, 0, 10_000, "speed");
        this.jitter = range(jitter, 0, 10_000, "speed jitter");
        return this;
    }

    /**
     * Constant acceleration, e.g. a breeze bending smoke sideways.
     *
     * @param x blocks/s² towards east
     * @param z blocks/s² towards south
     * @return this builder
     */
    public EmitterBuilder drift(float x, float z) {
        this.driftX = range(x, -10_000, 10_000, "drift");
        this.driftZ = range(z, -10_000, 10_000, "drift");
        return this;
    }

    /**
     * @param blocks spawn anywhere within this distance of the position (default 0)
     * @return this builder
     */
    public EmitterBuilder radius(float blocks) {
        this.radius = range(blocks, 0, 100_000, "radius");
        return this;
    }

    @Override
    void writeKind(JsonObject e) {
        if (pos == null) {
            throw new IllegalStateException("emitter '" + id + "' needs at()");
        }
        e.addProperty("type", "emitter");
        e.add("pos", pos.toJson());
        e.addProperty("rate", rate);
        e.addProperty("lifetime", lifetime);
        e.addProperty("direction", direction);
        e.addProperty("spread", spread);
        e.addProperty("speed", speed);
        e.addProperty("speed_jitter", jitter);
        JsonArray d = new JsonArray(2);
        d.add(driftX);
        d.add(driftZ);
        e.add("drift", d);
        e.addProperty("radius", radius);
    }
}
