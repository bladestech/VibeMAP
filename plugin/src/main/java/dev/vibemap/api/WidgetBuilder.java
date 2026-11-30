package dev.vibemap.api;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;

/**
 * Builds a widget: a small window on the map with a title and declarative {@link Component}s.
 * Not thread-safe; build a widget on one thread.
 */
public final class WidgetBuilder {

    private final MarkerHub hub;
    private final String owner;
    private final String id;
    private String title;
    private JsonObject anchor;
    private boolean closable = true;
    private final JsonArray components = new JsonArray();

    WidgetBuilder(MarkerHub hub, String owner, String id) {
        this.hub = hub;
        this.owner = owner;
        this.id = id;
        this.anchor = screenAnchor(Corner.TOP_LEFT, 0, 0);
    }

    private static JsonObject screenAnchor(Corner corner, int dx, int dy) {
        JsonObject a = new JsonObject();
        a.addProperty("type", "screen");
        a.addProperty("corner", corner.json());
        JsonArray off = new JsonArray();
        off.add(dx);
        off.add(dy);
        a.add("offset", off);
        return a;
    }

    /**
     * @param title window title; null hides it
     * @return this
     */
    public WidgetBuilder title(String title) {
        this.title = title;
        return this;
    }

    /**
     * Anchors the widget to a screen corner with no offset.
     *
     * @param corner the corner
     * @return this
     */
    public WidgetBuilder corner(Corner corner) {
        return corner(corner, 0, 0);
    }

    /**
     * Anchors the widget to a screen corner with a pixel offset. The UI stacks widgets sharing a corner.
     *
     * @param corner the corner
     * @param dx     horizontal offset in pixels
     * @param dy     vertical offset in pixels
     * @return this
     */
    public WidgetBuilder corner(Corner corner, int dx, int dy) {
        this.anchor = screenAnchor(corner, dx, dy);
        return this;
    }

    /**
     * Pins the widget to a world position so it moves with the map.
     *
     * @param world world name
     * @param pos   block position
     * @return this
     */
    public WidgetBuilder anchorAt(String world, Pos pos) {
        JsonObject a = new JsonObject();
        a.addProperty("type", "world");
        a.addProperty("world", world);
        a.add("pos", pos.toJson());
        this.anchor = a;
        return this;
    }

    /**
     * @param closable whether the user may collapse or close the widget
     * @return this
     */
    public WidgetBuilder closable(boolean closable) {
        this.closable = closable;
        return this;
    }

    /**
     * Appends a component.
     *
     * @param component the component
     * @return this
     */
    public WidgetBuilder add(Component component) {
        components.add(component.toJson());
        return this;
    }

    /**
     * Sends the widget to the hub, creating it or replacing the widget with the same id.
     */
    public void update() {
        JsonObject w = new JsonObject();
        w.addProperty("id", id);
        if (title != null) {
            w.addProperty("title", title);
        }
        w.add("anchor", anchor.deepCopy());
        w.add("components", components.deepCopy());
        w.addProperty("closable", closable);
        if (owner != null) {
            w.addProperty("owner", owner);
        }
        hub.upsertWidget(id, w, owner);
    }
}
