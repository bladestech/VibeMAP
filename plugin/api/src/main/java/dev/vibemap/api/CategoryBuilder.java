package dev.vibemap.api;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.util.ArrayList;
import java.util.List;
import java.util.function.Consumer;

/**
 * Builds one node of a layer's category tree. Markers reference categories by a slash-separated
 * path such as {@code towns/capitals}. Not thread-safe; use it inside the layer builder call.
 */
public final class CategoryBuilder {

    private final String id;
    private final String label;
    private String icon;
    private boolean defaultVisible = true;
    private final List<CategoryBuilder> children = new ArrayList<>();

    CategoryBuilder(String id, String label) {
        this.id = Json.id(id, "category");
        if (id.contains("/")) {
            throw new IllegalArgumentException("category ids must not contain '/': " + id);
        }
        this.label = label == null ? id : label;
    }

    /**
     * @param icon icon name shown next to the category
     * @return this
     */
    public CategoryBuilder icon(String icon) {
        this.icon = icon;
        return this;
    }

    /**
     * @param visible whether markers in this category are visible by default
     * @return this
     */
    public CategoryBuilder defaultVisible(boolean visible) {
        this.defaultVisible = visible;
        return this;
    }

    /**
     * Adds a child category and returns this builder (the parent) so siblings can be chained.
     *
     * @param id    child id, without slashes
     * @param label display label
     * @return this
     */
    public CategoryBuilder child(String id, String label) {
        children.add(new CategoryBuilder(id, label));
        return this;
    }

    /**
     * Adds a child category configured by a callback.
     *
     * @param id     child id, without slashes
     * @param label  display label
     * @param config configures the child, for example to add grandchildren
     * @return this
     */
    public CategoryBuilder child(String id, String label, Consumer<CategoryBuilder> config) {
        CategoryBuilder c = new CategoryBuilder(id, label);
        config.accept(c);
        children.add(c);
        return this;
    }

    JsonObject toJson() {
        JsonObject o = new JsonObject();
        o.addProperty("id", id);
        o.addProperty("label", label);
        if (icon != null) {
            o.addProperty("icon", icon);
        }
        o.addProperty("default_visible", defaultVisible);
        JsonArray kids = new JsonArray();
        for (CategoryBuilder c : children) {
            kids.add(c.toJson());
        }
        o.add("children", kids);
        return o;
    }
}
