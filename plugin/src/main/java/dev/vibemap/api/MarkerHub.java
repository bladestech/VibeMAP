package dev.vibemap.api;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.util.ArrayDeque;
import java.util.Deque;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Thread-safe local mirror of every layer, marker and widget, plus the queue of pending
 * {@code MarkerOp} JSON objects. The plugin drains the queue once per tick into a single
 * {@code markers} protocol message, and replays {@link #syncOps()} whenever the daemon (re)starts.
 *
 * <p>All methods may be called from any thread. Mutations apply to the mirror immediately, so a
 * daemon that is down never loses state.
 */
public final class MarkerHub {

    private static final class LayerEntry {
        JsonObject json;
        String owner;
        final LinkedHashMap<String, JsonObject> markers = new LinkedHashMap<>();
    }

    private static final class WidgetEntry {
        final JsonObject json;
        final String owner;

        WidgetEntry(JsonObject json, String owner) {
            this.json = json;
            this.owner = owner;
        }
    }

    private final Object lock = new Object();
    private final LinkedHashMap<String, LayerEntry> layers = new LinkedHashMap<>();
    private final LinkedHashMap<String, WidgetEntry> widgets = new LinkedHashMap<>();
    private final LinkedHashMap<String, WidgetEntry> effects = new LinkedHashMap<>();
    private final Deque<JsonObject> pending = new ArrayDeque<>();

    /** Creates an empty hub. */
    public MarkerHub() {
    }

    /**
     * Returns an API view whose objects are owned by {@code owner}. A {@code null} owner means
     * unowned: the objects survive plugin unloads.
     *
     * @param owner owner name, or null
     * @return the API view
     */
    public VibeMapAPI api(String owner) {
        return new ApiImpl(this, owner);
    }

    void upsertLayer(String id, JsonObject layerJson, String owner) {
        synchronized (lock) {
            LayerEntry e = layers.computeIfAbsent(id, k -> new LayerEntry());
            e.json = layerJson;
            e.owner = owner;
            JsonObject op = Json.ops("upsert_layer");
            op.add("layer", layerJson);
            pending.add(op);
        }
    }

    void removeLayer(String id) {
        synchronized (lock) {
            if (layers.remove(id) == null) {
                return;
            }
            JsonObject op = Json.ops("remove_layer");
            op.addProperty("id", id);
            pending.add(op);
        }
    }

    void upsertMarker(String layerId, String markerId, JsonObject marker) {
        synchronized (lock) {
            requireLayer(layerId).markers.put(markerId, marker);
            JsonObject op = Json.ops("upsert_marker");
            op.add("marker", marker);
            pending.add(op);
        }
    }

    void removeMarker(String layerId, String markerId) {
        synchronized (lock) {
            LayerEntry e = layers.get(layerId);
            if (e == null) {
                return;
            }
            e.markers.remove(markerId);
            JsonObject op = Json.ops("remove_marker");
            op.addProperty("layer", layerId);
            op.addProperty("id", markerId);
            pending.add(op);
        }
    }

    void setMarkers(String layerId, List<JsonObject> markers) {
        synchronized (lock) {
            LayerEntry e = requireLayer(layerId);
            e.markers.clear();
            JsonArray arr = new JsonArray();
            for (JsonObject m : markers) {
                e.markers.put(m.get("id").getAsString(), m);
                arr.add(m);
            }
            JsonObject op = Json.ops("set_markers");
            op.addProperty("layer", layerId);
            op.add("markers", arr);
            pending.add(op);
        }
    }

    void upsertWidget(String id, JsonObject widget, String owner) {
        synchronized (lock) {
            widgets.put(id, new WidgetEntry(widget, owner));
            JsonObject op = Json.ops("upsert_widget");
            op.add("widget", widget);
            pending.add(op);
        }
    }

    void upsertEffect(String id, JsonObject effect, String owner) {
        synchronized (lock) {
            effects.put(id, new WidgetEntry(effect, owner));
            // A plugin may push a field every tick: drop a still-pending upsert of the same effect
            // so only the newest is sent (fields can be tens of kilobytes).
            pending.removeIf(op -> "upsert_effect".equals(op.get("op").getAsString())
                && id.equals(op.getAsJsonObject("effect").get("id").getAsString()));
            JsonObject op = Json.ops("upsert_effect");
            op.add("effect", effect);
            pending.add(op);
        }
    }

    /**
     * Removes a particle effect from the mirror and queues {@code remove_effect}.
     *
     * @param id effect id
     */
    public void removeEffect(String id) {
        synchronized (lock) {
            if (effects.remove(id) == null) {
                return;
            }
            JsonObject op = Json.ops("remove_effect");
            op.addProperty("id", id);
            pending.add(op);
        }
    }

    /**
     * Removes a widget from the mirror and queues {@code remove_widget}.
     *
     * @param id widget id
     */
    public void removeWidget(String id) {
        synchronized (lock) {
            if (widgets.remove(id) == null) {
                return;
            }
            JsonObject op = Json.ops("remove_widget");
            op.addProperty("id", id);
            pending.add(op);
        }
    }

    /**
     * Removes everything owned by {@code owner} from the mirror and queues a {@code remove_owner}
     * op for the daemon.
     *
     * @param owner the owning plugin name
     */
    public void removeOwner(String owner) {
        synchronized (lock) {
            Iterator<Map.Entry<String, LayerEntry>> li = layers.entrySet().iterator();
            while (li.hasNext()) {
                if (owner.equals(li.next().getValue().owner)) {
                    li.remove();
                }
            }
            widgets.values().removeIf(w -> owner.equals(w.owner));
            effects.values().removeIf(e -> owner.equals(e.owner));
            JsonObject op = Json.ops("remove_owner");
            op.addProperty("owner", owner);
            pending.add(op);
        }
    }

    /**
     * Drains pending ops in the order they were made.
     *
     * @return the ops as a JSON array, or null when nothing is pending
     */
    public JsonArray drainOps() {
        synchronized (lock) {
            if (pending.isEmpty()) {
                return null;
            }
            JsonArray arr = new JsonArray();
            for (JsonObject op : pending) {
                arr.add(op);
            }
            pending.clear();
            return arr;
        }
    }

    /**
     * Builds the ops that recreate the whole mirror on a fresh daemon: every layer with its markers,
     * then every widget, then every effect. Pending ops are not included.
     *
     * @return the ops as a JSON array (possibly empty)
     */
    public JsonArray syncOps() {
        synchronized (lock) {
            JsonArray arr = new JsonArray();
            for (Map.Entry<String, LayerEntry> en : layers.entrySet()) {
                LayerEntry e = en.getValue();
                JsonObject up = Json.ops("upsert_layer");
                up.add("layer", e.json);
                arr.add(up);
                JsonObject set = Json.ops("set_markers");
                set.addProperty("layer", en.getKey());
                JsonArray ms = new JsonArray();
                for (JsonObject m : e.markers.values()) {
                    ms.add(m);
                }
                set.add("markers", ms);
                arr.add(set);
            }
            for (WidgetEntry w : widgets.values()) {
                JsonObject up = Json.ops("upsert_widget");
                up.add("widget", w.json);
                arr.add(up);
            }
            for (WidgetEntry e : effects.values()) {
                JsonObject up = Json.ops("upsert_effect");
                up.add("effect", e.json);
                arr.add(up);
            }
            return arr;
        }
    }

    /**
     * @return counts of layers, markers and widgets in the mirror, for status output
     */
    public int[] counts() {
        synchronized (lock) {
            int markers = 0;
            for (LayerEntry e : layers.values()) {
                markers += e.markers.size();
            }
            return new int[] {layers.size(), markers, widgets.size()};
        }
    }

    private LayerEntry requireLayer(String layerId) {
        LayerEntry e = layers.get(layerId);
        if (e == null) {
            throw new IllegalStateException("layer '" + layerId + "' does not exist; call update() on it first");
        }
        return e;
    }
}
