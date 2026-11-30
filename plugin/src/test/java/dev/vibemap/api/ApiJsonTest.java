package dev.vibemap.api;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import org.junit.jupiter.api.Test;

/**
 * Checks that the public builders serialise to exactly the JSON the Rust {@code vibemap-markers}
 * serde types accept. Expected strings mirror that crate's field names and tagging.
 */
class ApiJsonTest {

    private static void assertJson(String expected, JsonElement actual) {
        assertEquals(JsonParser.parseString(expected), actual);
    }

    private static JsonObject op(JsonArray ops, int index) {
        return ops.get(index).getAsJsonObject();
    }

    @Test
    void layerAndPointSerialiseToMarkerOps() {
        MarkerHub hub = new MarkerHub();
        VibeMapAPI api = hub.api(null);
        MapLayer towns = api.layer("towns").label("Towns").world("world").priority(10)
                .category("capitals", "Capitals", c -> c.icon("star").child("royal", "Royal"))
                .update();
        towns.point("spawn", 10, -20).label("Spawn").tooltip("Hub").category("capitals/royal").icon("star").update();

        JsonArray ops = hub.drainOps();
        assertEquals(2, ops.size());
        assertJson("""
                {"op":"upsert_layer","layer":{"id":"towns","label":"Towns","world":"world","priority":10,
                 "default_visible":true,"categories":[{"id":"capitals","label":"Capitals","icon":"star",
                 "default_visible":true,"children":[{"id":"royal","label":"Royal","default_visible":true,
                 "children":[]}]}]}}""", op(ops, 0));
        assertJson("""
                {"op":"upsert_marker","marker":{"id":"spawn","layer":"towns","category":"capitals/royal",
                 "type":"point","pos":{"x":10.0,"z":-20.0},"icon":"star","label":"Spawn","tooltip":"Hub",
                 "style":{"z_index":0}}}""", op(ops, 1));
    }

    @Test
    void nestedLayerCarriesParentAndEditableFlag() {
        MarkerHub hub = new MarkerHub();
        VibeMapAPI api = hub.api(null);
        api.layer("countries").label("Countries").world("world").update();
        api.layer("counties").label("Counties").world("world").parent("countries").update();
        api.layer("cities").label("Cities").world("world").parent(null).editable(true).update();
        JsonArray ops = hub.drainOps();
        assertEquals(3, ops.size());
        // A top-level layer keeps the exact JSON shape: no parent and no editable key.
        assertJson("""
                {"op":"upsert_layer","layer":{"id":"countries","label":"Countries","world":"world","priority":0,
                 "default_visible":true,"categories":[]}}""", op(ops, 0));
        assertJson("""
                {"op":"upsert_layer","layer":{"id":"counties","label":"Counties","world":"world","priority":0,
                 "default_visible":true,"categories":[],"parent":"countries"}}""", op(ops, 1));
        assertJson("""
                {"op":"upsert_layer","layer":{"id":"cities","label":"Cities","world":"world","priority":0,
                 "default_visible":true,"categories":[],"editable":true}}""", op(ops, 2));
    }

    @Test
    void polygonWithHoleAndStyleFlattensShapeIntoMarker() {
        MarkerHub hub = new MarkerHub();
        MapLayer l = hub.api(null).layer("areas").world("world").update();
        l.polygon("area", Pos.of(0, 0), Pos.of(10, 0), Pos.of(10, 10))
                .hole(Pos.of(2, 2), Pos.of(3, 2), Pos.of(3, 3))
                .fill("#ff000080").stroke("#000000").strokeWidth(2f).zIndex(5)
                .popup(RichText.of("Area ").bold("one"))
                .update();
        JsonArray ops = hub.drainOps();
        assertJson("""
                {"op":"upsert_marker","marker":{"id":"area","layer":"areas","type":"polygon",
                 "points":[{"x":0.0,"z":0.0},{"x":10.0,"z":0.0},{"x":10.0,"z":10.0}],
                 "holes":[[{"x":2.0,"z":2.0},{"x":3.0,"z":2.0},{"x":3.0,"z":3.0}]],
                 "popup":[{"text":"Area "},{"text":"one","bold":true}],
                 "style":{"stroke":"#000000","stroke_width":2.0,"fill":"#ff000080","z_index":5}}}""",
                op(ops, 1));
    }

    @Test
    void circleRectAndPolylineShapes() {
        MarkerHub hub = new MarkerHub();
        MapLayer l = hub.api(null).layer("shapes").world("world").update();
        l.circle("c1", Pos.of(5, 5), 3.5).update();
        l.rect("r1", Pos.of(-1, -2), Pos.of(4, 6)).minZoom(-1f).maxZoom(3f).update();
        l.polyline("p1", Pos.of(0, 0), Pos.of(1, 1)).strokeOpacity(0.5f).update();
        JsonArray ops = hub.drainOps();
        assertJson("""
                {"op":"upsert_marker","marker":{"id":"c1","layer":"shapes","type":"circle",
                 "center":{"x":5.0,"z":5.0},"radius":3.5,"style":{"z_index":0}}}""", op(ops, 1));
        assertJson("""
                {"op":"upsert_marker","marker":{"id":"r1","layer":"shapes","type":"rect",
                 "min":{"x":-1.0,"z":-2.0},"max":{"x":4.0,"z":6.0},
                 "style":{"z_index":0,"min_zoom":-1.0,"max_zoom":3.0}}}""", op(ops, 2));
        assertJson("""
                {"op":"upsert_marker","marker":{"id":"p1","layer":"shapes","type":"polyline",
                 "points":[{"x":0.0,"z":0.0},{"x":1.0,"z":1.0}],
                 "style":{"stroke_opacity":0.5,"z_index":0}}}""", op(ops, 3));
    }

    @Test
    void widgetWithComponentsUsesSnakeCaseTags() {
        MarkerHub hub = new MarkerHub();
        hub.api("Demo").widget("w").title("Hi").corner(Corner.TOP_RIGHT)
                .add(Component.keyValue("a", "b"))
                .add(Component.progress(0.5, "half", null))
                .add(Component.clock("world", 6000, true))
                .add(Component.weather("world", WeatherState.THUNDER))
                .add(Component.divider())
                .add(Component.list(java.util.List.of(RichText.of("one"), RichText.of("two"))))
                .add(Component.icon("sun", 16))
                .update();
        JsonArray ops = hub.drainOps();
        assertJson("""
                {"op":"upsert_widget","widget":{"id":"w","title":"Hi",
                 "anchor":{"type":"screen","corner":"top_right","offset":[0,0]},
                 "components":[
                   {"type":"key_value","key":"a","value":"b"},
                   {"type":"progress","value":0.5,"label":"half"},
                   {"type":"clock","world":"world","ticks":6000,"ticking":true},
                   {"type":"weather","world":"world","state":"thunder"},
                   {"type":"divider"},
                   {"type":"list","items":[[{"text":"one"}],[{"text":"two"}]]},
                   {"type":"icon","icon":"sun","size":16}],
                 "closable":true,"owner":"Demo"}}""", op(ops, 0));
    }

    @Test
    void worldAnchoredWidgetAndTextComponent() {
        MarkerHub hub = new MarkerHub();
        hub.api(null).widget("pin").anchorAt("world", Pos.of(1, 2)).closable(false)
                .add(Component.text(RichText.of("x").link("site", "https://example.org")))
                .update();
        JsonArray ops = hub.drainOps();
        assertJson("""
                {"op":"upsert_widget","widget":{"id":"pin",
                 "anchor":{"type":"world","world":"world","pos":{"x":1.0,"z":2.0}},
                 "components":[{"type":"text","text":[{"text":"x"},{"text":"site","link":"https://example.org"}]}],
                 "closable":false}}""", op(ops, 0));
    }

    @Test
    void clockWrapsTicksIntoDay() {
        assertJson("""
                {"type":"clock","world":"w","ticks":0,"ticking":false}""",
                Component.clock("w", 24000, false).toJson());
    }

    @Test
    void removeMarkerAndSetMarkersOps() {
        MarkerHub hub = new MarkerHub();
        MapLayer l = hub.api(null).layer("L").world("world").update();
        l.point("a", 0, 0).update();
        l.point("b", 1, 1).update();
        hub.drainOps();

        l.removeMarker("a");
        l.setMarkers(java.util.List.of(l.point("c", 2, 2)));
        JsonArray ops = hub.drainOps();
        assertJson("""
                {"op":"remove_marker","layer":"L","id":"a"}""", op(ops, 0));
        assertEquals("set_markers", op(ops, 1).get("op").getAsString());
        assertEquals("c", op(ops, 1).getAsJsonArray("markers").get(0).getAsJsonObject().get("id").getAsString());
    }

    @Test
    void removeOwnerDropsOwnedLayersAndWidgets() {
        MarkerHub hub = new MarkerHub();
        hub.api("Owned").layer("mine").world("world").update().point("p", 0, 0).update();
        hub.api(null).layer("shared").world("world").update();
        hub.drainOps();
        hub.removeOwner("Owned");
        JsonArray ops = hub.drainOps();
        assertJson("""
                {"op":"remove_owner","owner":"Owned"}""", op(ops, 0));
        JsonArray sync = hub.syncOps();
        assertEquals(2, sync.size());
        assertEquals("shared", sync.get(0).getAsJsonObject().getAsJsonObject("layer").get("id").getAsString());
    }

    @Test
    void syncOpsReplaysLayersMarkersAndWidgets() {
        MarkerHub hub = new MarkerHub();
        MapLayer l = hub.api(null).layer("L").world("world").update();
        l.point("a", 0, 0).update();
        hub.api(null).widget("w").add(Component.divider()).update();
        JsonArray sync = hub.syncOps();
        assertEquals(3, sync.size());
        assertEquals("upsert_layer", op(sync, 0).get("op").getAsString());
        assertEquals("set_markers", op(sync, 1).get("op").getAsString());
        assertEquals("upsert_widget", op(sync, 2).get("op").getAsString());
        assertEquals(1, op(sync, 1).getAsJsonArray("markers").size());
    }

    @Test
    void validationRejectsBadInput() {
        MarkerHub hub = new MarkerHub();
        MapLayer l = hub.api(null).layer("L").world("world").update();
        assertThrows(IllegalArgumentException.class, () -> l.polyline("p", Pos.of(0, 0)));
        assertThrows(IllegalArgumentException.class, () -> l.point("p", 0, 0).stroke("red"));
        assertThrows(IllegalArgumentException.class, () -> RichText.empty().link("a", "javascript:alert(1)"));
        assertThrows(IllegalArgumentException.class, () -> hub.api(null).layer("x").category("bad/id", "x"));
        assertThrows(IllegalArgumentException.class, () -> new Pos(Double.NaN, 0));
        assertThrows(IllegalArgumentException.class, () -> l.circle("c", Pos.of(0, 0), 0));
        assertThrows(IllegalArgumentException.class, () -> Component.progress(1.5, null, null));
        assertThrows(IllegalStateException.class, () -> new MapLayer(hub, "ghost").point("p", 0, 0).update());
        assertThrows(IllegalStateException.class,
                () -> l.polygon("q", Pos.of(0, 0), Pos.of(1, 0), Pos.of(1, 1)).icon("x"));
        assertThrows(IllegalArgumentException.class, () -> hub.api(null).layer("nowhere").update());
    }

    @Test
    void categoryPathRejectsEmptySegments() {
        MarkerHub hub = new MarkerHub();
        MapLayer l = hub.api(null).layer("L").world("world").update();
        assertThrows(IllegalArgumentException.class, () -> l.point("p", 0, 0).category("a//b"));
    }
}
