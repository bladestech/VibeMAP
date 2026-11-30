package dev.vibemap.api;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.util.ArrayList;
import java.util.List;
import java.util.function.Consumer;
import org.bukkit.World;

/**
 * Builds a layer's properties: label, world, priority, visibility and category tree. Not
 * thread-safe; create and update a builder on one thread.
 */
public final class LayerBuilder {

    private final MarkerHub hub;
    private final String owner;
    private final String id;
    private String label;
    private String world;
    private int priority;
    private boolean defaultVisible = true;
    private String parent;
    private boolean editable;
    private final List<CategoryBuilder> categories = new ArrayList<>();

    LayerBuilder(MarkerHub hub, String owner, String id) {
        this.hub = hub;
        this.owner = owner;
        this.id = id;
        this.label = id;
    }

    /**
     * @param label display label shown in the layer panel
     * @return this
     */
    public LayerBuilder label(String label) {
        this.label = label;
        return this;
    }

    /**
     * @param world the Bukkit world the layer belongs to
     * @return this
     */
    public LayerBuilder world(World world) {
        return world(world.getName());
    }

    /**
     * @param worldName the name of the world the layer belongs to
     * @return this
     */
    public LayerBuilder world(String worldName) {
        this.world = worldName;
        return this;
    }

    /**
     * @param priority higher priority layers draw on top
     * @return this
     */
    public LayerBuilder priority(int priority) {
        this.priority = priority;
        return this;
    }

    /**
     * @param visible whether the layer is visible when the map loads
     * @return this
     */
    public LayerBuilder defaultVisible(boolean visible) {
        this.defaultVisible = visible;
        return this;
    }

    /**
     * Nests the layer under another layer of the same world. The layer then inherits its parent's
     * removal: removing the parent removes this layer and its markers too.
     *
     * @param layerId id of the parent layer, or null for a top-level layer
     * @return this
     */
    public LayerBuilder parent(String layerId) {
        this.parent = layerId == null || layerId.isEmpty() ? null : layerId;
        return this;
    }

    /**
     * Marks the layer as editable in the web editor. Only layers the editor created are editable there,
     * so this is informational for plugin layers.
     *
     * @param editable whether the web editor may change this layer
     * @return this
     */
    public LayerBuilder editable(boolean editable) {
        this.editable = editable;
        return this;
    }

    /**
     * Adds a top-level category.
     *
     * @param id    category id, without slashes
     * @param label display label
     * @return this
     */
    public LayerBuilder category(String id, String label) {
        categories.add(new CategoryBuilder(id, label));
        return this;
    }

    /**
     * Adds a top-level category configured by a callback.
     *
     * @param id     category id, without slashes
     * @param label  display label
     * @param config configures the category, for example to add children
     * @return this
     */
    public LayerBuilder category(String id, String label, Consumer<CategoryBuilder> config) {
        CategoryBuilder c = new CategoryBuilder(id, label);
        config.accept(c);
        categories.add(c);
        return this;
    }

    /**
     * Sends the layer to the hub, creating it or replacing its properties.
     *
     * @return a handle for adding markers to the layer
     * @throws IllegalArgumentException if no world was set
     */
    public MapLayer update() {
        if (world == null || world.isEmpty()) {
            throw new IllegalArgumentException("layer '" + id + "' needs a world");
        }
        JsonObject o = new JsonObject();
        o.addProperty("id", id);
        o.addProperty("label", label == null ? id : label);
        o.addProperty("world", world);
        o.addProperty("priority", priority);
        o.addProperty("default_visible", defaultVisible);
        if (parent != null) {
            o.addProperty("parent", parent);
        }
        if (editable) {
            o.addProperty("editable", true);
        }
        JsonArray cats = new JsonArray();
        for (CategoryBuilder c : categories) {
            cats.add(c.toJson());
        }
        o.add("categories", cats);
        if (owner != null) {
            o.addProperty("owner", owner);
        }
        hub.upsertLayer(id, o, owner);
        return new MapLayer(hub, id);
    }
}
