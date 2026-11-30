package dev.vibemap.api;

import com.google.gson.JsonObject;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.List;

/**
 * Handle to a layer created by {@link LayerBuilder#update()}. Adds, replaces and removes markers.
 * Safe to use from any thread.
 */
public final class MapLayer {

    private final MarkerHub hub;
    private final String id;

    MapLayer(MarkerHub hub, String id) {
        this.hub = hub;
        this.id = id;
    }

    /** @return the layer id */
    public String id() {
        return id;
    }

    /**
     * Starts a point marker.
     *
     * @param markerId marker id, unique within the layer
     * @param x        block x
     * @param z        block z
     * @return a marker builder; call {@link MarkerBuilder#update()} to send it
     */
    public MarkerBuilder point(String markerId, double x, double z) {
        JsonObject shape = new JsonObject();
        shape.addProperty("type", "point");
        shape.add("pos", Pos.of(x, z).toJson());
        return new MarkerBuilder(hub, id, Json.id(markerId, "marker"), MarkerBuilder.Kind.POINT, shape);
    }

    /**
     * Starts a filled polygon. Add holes with {@link MarkerBuilder#hole(Pos...)}.
     *
     * @param markerId marker id
     * @param points   at least three ring points
     * @return a marker builder
     */
    public MarkerBuilder polygon(String markerId, Pos... points) {
        return polygon(markerId, Arrays.asList(points));
    }

    /**
     * Starts a filled polygon.
     *
     * @param markerId marker id
     * @param points   at least three ring points
     * @return a marker builder
     */
    public MarkerBuilder polygon(String markerId, List<Pos> points) {
        if (points.size() < 3) {
            throw new IllegalArgumentException("a polygon needs at least 3 points");
        }
        JsonObject shape = new JsonObject();
        shape.addProperty("type", "polygon");
        shape.add("points", Json.posArray(points));
        shape.add("holes", new com.google.gson.JsonArray());
        return new MarkerBuilder(hub, id, Json.id(markerId, "marker"), MarkerBuilder.Kind.POLYGON, shape);
    }

    /**
     * Starts a polyline.
     *
     * @param markerId marker id
     * @param points   at least two points
     * @return a marker builder
     */
    public MarkerBuilder polyline(String markerId, Pos... points) {
        if (points.length < 2) {
            throw new IllegalArgumentException("a polyline needs at least 2 points");
        }
        JsonObject shape = new JsonObject();
        shape.addProperty("type", "polyline");
        shape.add("points", Json.posArray(Arrays.asList(points)));
        return new MarkerBuilder(hub, id, Json.id(markerId, "marker"), MarkerBuilder.Kind.POLYLINE, shape);
    }

    /**
     * Starts a circle.
     *
     * @param markerId marker id
     * @param center   centre point
     * @param radius   radius in blocks, greater than zero
     * @return a marker builder
     */
    public MarkerBuilder circle(String markerId, Pos center, double radius) {
        if (!(radius > 0) || !Double.isFinite(radius)) {
            throw new IllegalArgumentException("circle radius must be a positive finite number");
        }
        JsonObject shape = new JsonObject();
        shape.addProperty("type", "circle");
        shape.add("center", center.toJson());
        shape.addProperty("radius", radius);
        return new MarkerBuilder(hub, id, Json.id(markerId, "marker"), MarkerBuilder.Kind.CIRCLE, shape);
    }

    /**
     * Starts an axis-aligned rectangle.
     *
     * @param markerId marker id
     * @param min      minimum corner
     * @param max      maximum corner
     * @return a marker builder
     */
    public MarkerBuilder rect(String markerId, Pos min, Pos max) {
        JsonObject shape = new JsonObject();
        shape.addProperty("type", "rect");
        shape.add("min", min.toJson());
        shape.add("max", max.toJson());
        return new MarkerBuilder(hub, id, Json.id(markerId, "marker"), MarkerBuilder.Kind.RECT, shape);
    }

    /**
     * Replaces every marker of this layer in one operation. Each builder must belong to this layer
     * and does not need {@link MarkerBuilder#update()}.
     *
     * @param markers the complete new marker set
     */
    public void setMarkers(Collection<MarkerBuilder> markers) {
        List<JsonObject> json = new ArrayList<>(markers.size());
        for (MarkerBuilder m : markers) {
            if (!m.layerId().equals(id)) {
                throw new IllegalArgumentException("marker " + m.id() + " belongs to layer " + m.layerId());
            }
            json.add(m.toJson());
        }
        hub.setMarkers(id, json);
    }

    /**
     * Removes one marker.
     *
     * @param markerId marker id
     */
    public void removeMarker(String markerId) {
        hub.removeMarker(id, markerId);
    }

    /** Removes this layer and all its markers. */
    public void remove() {
        hub.removeLayer(id);
    }
}
