package dev.vibemap.api;

import com.google.gson.JsonObject;
import java.util.Map;

/**
 * Builds one marker. Create it with a {@link MapLayer} shape method, set optional fields, then call
 * {@link #update()}. Not thread-safe; build a marker on one thread.
 */
public final class MarkerBuilder {

    /** Shape kinds; each restricts which setters are valid. */
    enum Kind { POINT, POLYGON, POLYLINE, CIRCLE, RECT }

    private final MarkerHub hub;
    private final String layerId;
    private final String id;
    private final Kind kind;
    private final JsonObject shape;
    private String category;
    private String label;
    private String tooltip;
    private RichText popup;
    private String stroke;
    private String fill;
    private Float strokeWidth;
    private Float strokeOpacity;
    private Float fillOpacity;
    private Float minZoom;
    private Float maxZoom;
    private int zIndex;

    MarkerBuilder(MarkerHub hub, String layerId, String id, Kind kind, JsonObject shape) {
        this.hub = hub;
        this.layerId = layerId;
        this.id = id;
        this.kind = kind;
        this.shape = shape;
    }

    /** @return the id of the layer this marker belongs to */
    String layerId() {
        return layerId;
    }

    /** @return this marker's id */
    public String id() {
        return id;
    }

    /**
     * @param path category path inside the layer, for example {@code towns/capitals}
     * @return this
     */
    public MarkerBuilder category(String path) {
        if (path != null) {
            for (String seg : path.split("/", -1)) {
                if (seg.isEmpty()) {
                    throw new IllegalArgumentException("empty category segment in '" + path + "'");
                }
            }
        }
        this.category = path;
        return this;
    }

    /**
     * @param label short label shown next to the marker
     * @return this
     */
    public MarkerBuilder label(String label) {
        this.label = label;
        return this;
    }

    /**
     * @param tooltip plain text shown on hover
     * @return this
     */
    public MarkerBuilder tooltip(String tooltip) {
        this.tooltip = tooltip;
        return this;
    }

    /**
     * @param popup rich text shown on click
     * @return this
     */
    public MarkerBuilder popup(RichText popup) {
        this.popup = popup;
        return this;
    }

    /**
     * Sets the icon of a point marker.
     *
     * @param icon icon name
     * @return this
     * @throws IllegalStateException if this is not a point
     */
    public MarkerBuilder icon(String icon) {
        requireKind(Kind.POINT, "icon");
        shape.addProperty("icon", icon);
        return this;
    }

    /**
     * Adds a hole to a polygon.
     *
     * @param ring at least three points
     * @return this
     * @throws IllegalStateException if this is not a polygon
     */
    public MarkerBuilder hole(Pos... ring) {
        requireKind(Kind.POLYGON, "hole");
        if (ring.length < 3) {
            throw new IllegalArgumentException("a hole needs at least 3 points");
        }
        shape.getAsJsonArray("holes").add(Json.posArray(java.util.Arrays.asList(ring)));
        return this;
    }

    /**
     * @param color outline colour, {@code #rrggbb} or {@code #rrggbbaa}
     * @return this
     */
    public MarkerBuilder stroke(String color) {
        this.stroke = Json.color(color);
        return this;
    }

    /**
     * @param width outline width in pixels
     * @return this
     */
    public MarkerBuilder strokeWidth(float width) {
        this.strokeWidth = width;
        return this;
    }

    /**
     * @param opacity outline opacity, 0..1
     * @return this
     */
    public MarkerBuilder strokeOpacity(float opacity) {
        this.strokeOpacity = opacity;
        return this;
    }

    /**
     * @param color fill colour, {@code #rrggbb} or {@code #rrggbbaa}
     * @return this
     */
    public MarkerBuilder fill(String color) {
        this.fill = Json.color(color);
        return this;
    }

    /**
     * @param opacity fill opacity, 0..1
     * @return this
     */
    public MarkerBuilder fillOpacity(float opacity) {
        this.fillOpacity = opacity;
        return this;
    }

    /**
     * @param z stacking order; higher draws on top
     * @return this
     */
    public MarkerBuilder zIndex(int z) {
        this.zIndex = z;
        return this;
    }

    /**
     * Zoom is log2(screen pixels per block): 0 = 1 pixel per block, positive = zoomed in,
     * negative = zoomed out. Use this to hide small markers when the map is zoomed far out.
     *
     * @param zoom the marker is hidden when the map zoom is below this scale
     * @return this
     */
    public MarkerBuilder minZoom(float zoom) {
        this.minZoom = zoom;
        return this;
    }

    /**
     * Zoom is log2(screen pixels per block), as for {@link #minZoom(float)}.
     *
     * @param zoom the marker is hidden when the map zoom is above this scale
     * @return this
     */
    public MarkerBuilder maxZoom(float zoom) {
        this.maxZoom = zoom;
        return this;
    }

    /**
     * Sends this marker to the hub, creating it or replacing the marker with the same id.
     *
     * @throws IllegalStateException if the layer does not exist
     */
    public void update() {
        hub.upsertMarker(layerId, id, toJson());
    }

    /** @return the wire JSON for this marker (Rust {@code Marker}) */
    JsonObject toJson() {
        JsonObject m = new JsonObject();
        m.addProperty("id", id);
        m.addProperty("layer", layerId);
        if (category != null) {
            m.addProperty("category", category);
        }
        for (Map.Entry<String, com.google.gson.JsonElement> e : shape.entrySet()) {
            m.add(e.getKey(), e.getValue().deepCopy());
        }
        if (label != null) {
            m.addProperty("label", label);
        }
        if (tooltip != null) {
            m.addProperty("tooltip", tooltip);
        }
        if (popup != null) {
            m.add("popup", popup.toJson());
        }
        m.add("style", styleJson());
        return m;
    }

    private JsonObject styleJson() {
        JsonObject s = new JsonObject();
        if (stroke != null) {
            s.addProperty("stroke", stroke);
        }
        if (strokeWidth != null) {
            s.addProperty("stroke_width", strokeWidth);
        }
        if (strokeOpacity != null) {
            s.addProperty("stroke_opacity", strokeOpacity);
        }
        if (fill != null) {
            s.addProperty("fill", fill);
        }
        if (fillOpacity != null) {
            s.addProperty("fill_opacity", fillOpacity);
        }
        s.addProperty("z_index", zIndex);
        if (minZoom != null) {
            s.addProperty("min_zoom", minZoom);
        }
        if (maxZoom != null) {
            s.addProperty("max_zoom", maxZoom);
        }
        return s;
    }

    private void requireKind(Kind expected, String what) {
        if (kind != expected) {
            throw new IllegalStateException(what + " is only valid for " + expected.name().toLowerCase() + " markers");
        }
    }

}
