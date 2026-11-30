package dev.vibemap.api;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.util.List;

/**
 * A declarative widget building block. The UI owns the look and animation, so there is no HTML or
 * scripting here. Build instances with the static factories and pass them to
 * {@link WidgetBuilder#add(Component)}.
 */
public final class Component {

    private final JsonObject json;

    private Component(JsonObject json) {
        this.json = json;
    }

    private static Component of(String type) {
        JsonObject o = new JsonObject();
        o.addProperty("type", type);
        return new Component(o);
    }

    /**
     * Rich text block.
     *
     * @param text the text
     * @return the component
     */
    public static Component text(RichText text) {
        Component c = of("text");
        c.json.add("text", text.toJson());
        return c;
    }

    /**
     * Plain text block.
     *
     * @param text the text
     * @return the component
     */
    public static Component text(String text) {
        return text(RichText.of(text));
    }

    /**
     * Key/value row.
     *
     * @param key   label
     * @param value value
     * @return the component
     */
    public static Component keyValue(String key, String value) {
        Component c = of("key_value");
        c.json.addProperty("key", key);
        c.json.addProperty("value", value);
        return c;
    }

    /**
     * Progress bar.
     *
     * @param value fraction in 0..1
     * @param label optional label, or null
     * @param color optional {@code #rrggbb} colour, or null
     * @return the component
     */
    public static Component progress(double value, String label, String color) {
        if (!(value >= 0.0 && value <= 1.0)) {
            throw new IllegalArgumentException("progress must be within 0..1: " + value);
        }
        Component c = of("progress");
        c.json.addProperty("value", (float) value);
        if (label != null) {
            c.json.addProperty("label", label);
        }
        if (color != null) {
            c.json.addProperty("color", Json.color(color));
        }
        return c;
    }

    /**
     * Icon, sized in pixels.
     *
     * @param icon icon name
     * @param size size in pixels; 0 or less uses the UI default
     * @return the component
     */
    public static Component icon(String icon, int size) {
        Component c = of("icon");
        c.json.addProperty("icon", icon);
        if (size > 0) {
            c.json.addProperty("size", size);
        }
        return c;
    }

    /**
     * Minecraft clock for a world.
     *
     * @param world   world name
     * @param ticks   day time in ticks (wrapped into 0..23999)
     * @param ticking whether the UI should advance the clock between updates
     * @return the component
     */
    public static Component clock(String world, int ticks, boolean ticking) {
        Component c = of("clock");
        c.json.addProperty("world", world);
        c.json.addProperty("ticks", Math.floorMod(ticks, 24000));
        c.json.addProperty("ticking", ticking);
        return c;
    }

    /**
     * Weather indicator for a world.
     *
     * @param world world name
     * @param state weather state
     * @return the component
     */
    public static Component weather(String world, WeatherState state) {
        Component c = of("weather");
        c.json.addProperty("world", world);
        c.json.addProperty("state", state.json());
        return c;
    }

    /**
     * Bulleted list.
     *
     * @param items the items
     * @return the component
     */
    public static Component list(List<RichText> items) {
        JsonArray a = new JsonArray();
        for (RichText t : items) {
            a.add(t.toJson());
        }
        Component c = of("list");
        c.json.add("items", a);
        return c;
    }

    /** @return a horizontal divider */
    public static Component divider() {
        return of("divider");
    }

    /** @return a deep copy of the JSON for this component */
    JsonObject toJson() {
        return json.deepCopy();
    }
}
