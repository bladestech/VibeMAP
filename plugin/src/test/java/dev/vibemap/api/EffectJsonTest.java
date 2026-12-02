package dev.vibemap.api;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.util.List;
import org.junit.jupiter.api.Test;

/**
 * Particle effect builders. The expected JSON strings are also parsed by the Rust
 * {@code vibemap-markers} tests ({@code java_wire_format_parses}), so both sides agree.
 */
class EffectJsonTest {

    static final String FIELD = """
            {"op":"upsert_effect","effect":{"id":"wind","world":"world","label":"Wind","default_visible":true,
             "owner":"Weather","type":"field","min":{"x":-100.0,"z":-50.0},"max":{"x":100.0,"z":50.0},
             "cols":2,"rows":2,"u":[1.0,1.0,1.0,1.0],"v":[0.0,0.0,0.0,0.0],
             "look":{"trail":12,"speed_scale":6.0,"ramp":[{"at":0.0,"color":"#ffffff"},{"at":8.0,"color":"#34d562"}]}}}""";

    static final String EMITTER = """
            {"op":"upsert_effect","effect":{"id":"smoke","world":"world","default_visible":true,"type":"emitter",
             "pos":{"x":5.0,"z":-7.0},"rate":12.0,"lifetime":4.0,"direction":270.0,"spread":40.0,"speed":3.0,
             "speed_jitter":1.0,"drift":[1.5,0.0],"radius":0.0,"look":{"size":3.0,"glow":true}}}""";

    static final String PATH = """
            {"op":"upsert_effect","effect":{"id":"rail","world":"world","default_visible":false,
             "min_zoom":-2.0,"max_zoom":3.0,"type":"path",
             "points":[{"x":0.0,"z":0.0},{"x":800.0,"z":40.0}],"speed":8.0,"spacing":40.0,"reverse":false,
             "both_ways":true,"closed":false,"look":{"color":"#ffb224"}}}""";

    private static JsonObject op(JsonArray ops, int i) {
        return ops.get(i).getAsJsonObject();
    }

    @Test
    void fieldSerialises() {
        MarkerHub hub = new MarkerHub();
        hub.api("Weather").field("wind", "world").label("Wind").bounds(-100, -50, 100, 50)
                .uniform(1, 0).colorStop(0, "#ffffff").colorStop(8, "#34d562").speedScale(6).trail(12)
                .update();
        JsonArray ops = hub.drainOps();
        assertEquals(1, ops.size());
        // uniform(1, 0): cos(0) = 1 east, sin(0) = 0.
        assertEquals(JsonParser.parseString(FIELD), op(ops, 0));
    }

    @Test
    void emitterAndPathSerialise() {
        MarkerHub hub = new MarkerHub();
        hub.api(null).emitter("smoke", "world").at(5, -7).rate(12).lifetime(4).direction(270).spread(40)
                .speed(3, 1).drift(1.5f, 0).size(3).glow(true).update();
        hub.api(null).path("rail", "world").points(List.of(Pos.of(0, 0), Pos.of(800, 40))).speed(8).spacing(40)
                .bothWays(true).color("#ffb224").defaultVisible(false).zoomRange(-2, 3).update();
        JsonArray ops = hub.drainOps();
        assertEquals(JsonParser.parseString(EMITTER), op(ops, 0));
        assertEquals(JsonParser.parseString(PATH), op(ops, 1));
    }

    @Test
    void sampleFillsCellCentres() {
        MarkerHub hub = new MarkerHub();
        hub.api(null).field("f", "world").bounds(0, 0, 40, 20)
                .sample(4, 2, (x, z, out) -> { out[0] = (float) x; out[1] = (float) z; }).update();
        JsonObject e = op(hub.drainOps(), 0).getAsJsonObject("effect");
        // Cell centres are 5, 15, 25, 35 across and 5, 15 down.
        assertEquals(JsonParser.parseString("[5.0,15.0,25.0,35.0,5.0,15.0,25.0,35.0]"), e.get("u"));
        assertEquals(JsonParser.parseString("[5.0,5.0,5.0,5.0,15.0,15.0,15.0,15.0]"), e.get("v"));
    }

    @Test
    void repeatedUpdatesWithinATickAreCoalesced() {
        MarkerHub hub = new MarkerHub();
        VibeMapAPI api = hub.api(null);
        api.layer("L").world("world").update();
        api.field("wind", "world").bounds(0, 0, 10, 10).uniform(1, 0).update();
        api.emitter("e", "world").at(0, 0).update();
        api.field("wind", "world").bounds(0, 0, 10, 10).uniform(9, 0).update();
        JsonArray ops = hub.drainOps();
        assertEquals(3, ops.size());
        assertEquals("upsert_layer", op(ops, 0).get("op").getAsString());
        assertEquals("e", op(ops, 1).getAsJsonObject("effect").get("id").getAsString());
        // Only the newest wind is left, and it moved to the end.
        assertEquals(9.0, op(ops, 2).getAsJsonObject("effect").getAsJsonArray("u").get(0).getAsDouble(), 1e-6);
    }

    @Test
    void removeEffectOwnerCleanupAndResync() {
        MarkerHub hub = new MarkerHub();
        hub.api("Weather").field("wind", "world").bounds(0, 0, 10, 10).uniform(1, 0).update();
        hub.api(null).emitter("keep", "world").at(0, 0).update();
        hub.drainOps();

        JsonArray sync = hub.syncOps();
        assertEquals(2, sync.size());
        assertEquals("upsert_effect", op(sync, 0).get("op").getAsString());

        hub.api(null).removeEffect("keep");
        hub.api(null).removeEffect("unknown");
        JsonArray ops = hub.drainOps();
        assertEquals(1, ops.size());
        assertEquals(JsonParser.parseString("{\"op\":\"remove_effect\",\"id\":\"keep\"}"), op(ops, 0));

        hub.removeOwner("Weather");
        hub.drainOps();
        assertEquals(0, hub.syncOps().size());
        assertNull(hub.drainOps());
    }

    @Test
    void validationRejectsBadInput() {
        VibeMapAPI api = new MarkerHub().api(null);
        assertThrows(IllegalArgumentException.class, () -> api.field("", "world"));
        assertThrows(IllegalArgumentException.class, () -> api.field("f", "world").bounds(10, 0, 0, 10));
        assertThrows(IllegalArgumentException.class,
                () -> api.field("f", "world").grid(1, 4, new float[4], new float[4]));
        assertThrows(IllegalArgumentException.class,
                () -> api.field("f", "world").grid(2, 2, new float[3], new float[4]));
        assertThrows(IllegalArgumentException.class,
                () -> api.field("f", "world").grid(2, 2, new float[] {0, 0, 0, Float.NaN}, new float[4]));
        assertThrows(IllegalArgumentException.class,
                () -> api.field("f", "world").grid(300, 300, new float[90_000], new float[90_000]));
        assertThrows(IllegalStateException.class, () -> api.field("f", "world").sample(2, 2, (x, z, o) -> { }));
        assertThrows(IllegalStateException.class, () -> api.field("f", "world").update());
        assertThrows(IllegalStateException.class, () -> api.emitter("e", "world").update());
        assertThrows(IllegalStateException.class, () -> api.path("p", "world").update());
        assertThrows(IllegalArgumentException.class, () -> api.emitter("e", "world").rate(5000));
        assertThrows(IllegalArgumentException.class, () -> api.emitter("e", "world").spread(400));
        assertThrows(IllegalArgumentException.class, () -> api.path("p", "world").points(List.of(Pos.of(0, 0))));
        assertThrows(IllegalArgumentException.class, () -> api.path("p", "world").spacing(0));
        assertThrows(IllegalArgumentException.class, () -> api.emitter("e", "world").trail(40));
        assertThrows(IllegalArgumentException.class, () -> api.emitter("e", "world").color("green"));
        assertThrows(IllegalArgumentException.class,
                () -> api.emitter("e", "world").colorStop(5, "#ffffff").colorStop(1, "#000000"));
    }
}
