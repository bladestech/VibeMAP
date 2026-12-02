package dev.vibemap.api;

import org.bukkit.Bukkit;
import org.bukkit.plugin.Plugin;

/**
 * Public module API of VibeMAP. Obtain it from the Bukkit services manager:
 *
 * <pre>{@code
 * VibeMapAPI api = VibeMapAPI.get().forPlugin(this);
 * MapLayer towns = api.layer("towns").label("Towns").world("world").update();
 * towns.point("spawn", x, z).label("Spawn").tooltip("Hub").update();
 * }</pre>
 *
 * <p>Every call is thread-safe. Mutations are coalesced into one {@code markers} protocol message per
 * server tick. Objects created through {@link #forPlugin(Plugin)} are removed automatically when that
 * plugin disables. The public API is the wire format: builders serialise to the same JSON as the
 * Rust {@code vibemap-markers} crate.
 */
public interface VibeMapAPI {

    /**
     * Returns the registered API.
     *
     * @return the API
     * @throws IllegalStateException if VibeMAP is not loaded
     */
    static VibeMapAPI get() {
        VibeMapAPI api = Bukkit.getServicesManager().load(VibeMapAPI.class);
        if (api == null) {
            throw new IllegalStateException("VibeMAP is not loaded");
        }
        return api;
    }

    /**
     * Returns a view whose layers and widgets are owned by {@code plugin}.
     *
     * @param plugin the owning plugin
     * @return the owned view
     */
    VibeMapAPI forPlugin(Plugin plugin);

    /**
     * Starts building a layer. Calling {@link LayerBuilder#update()} creates or replaces the layer's
     * properties and keeps its markers.
     *
     * @param id layer id, at most 128 characters
     * @return a layer builder
     */
    LayerBuilder layer(String id);

    /**
     * Starts building a widget window. Calling {@link WidgetBuilder#update()} creates or replaces it.
     *
     * @param id widget id, at most 128 characters
     * @return a widget builder
     */
    WidgetBuilder widget(String id);

    /**
     * Starts building a vector-field particle effect (wind, currents): particles stream through a
     * grid of velocities. Calling {@link FieldBuilder#update()} creates or replaces it.
     *
     * @param id effect id, at most 128 characters, unique across all effects
     * @param world world name
     * @return a field builder
     */
    FieldBuilder field(String id, String world);

    /**
     * Starts building a particle emitter (smoke, sparks). Calling {@link EmitterBuilder#update()}
     * creates or replaces it.
     *
     * @param id effect id, at most 128 characters, unique across all effects
     * @param world world name
     * @return an emitter builder
     */
    EmitterBuilder emitter(String id, String world);

    /**
     * Starts building a path effect: particles travelling along a line. Calling
     * {@link PathBuilder#update()} creates or replaces it.
     *
     * @param id effect id, at most 128 characters, unique across all effects
     * @param world world name
     * @return a path builder
     */
    PathBuilder path(String id, String world);

    /**
     * Removes a particle effect (any kind). Unknown ids are ignored.
     *
     * @param id effect id
     */
    void removeEffect(String id);
}
