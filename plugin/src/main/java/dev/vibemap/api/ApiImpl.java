package dev.vibemap.api;

import java.util.Objects;
import org.bukkit.plugin.Plugin;

/** Package-private implementation of {@link VibeMapAPI}. */
final class ApiImpl implements VibeMapAPI {

    private final MarkerHub hub;
    private final String owner;

    ApiImpl(MarkerHub hub, String owner) {
        this.hub = hub;
        this.owner = owner;
    }

    @Override
    public VibeMapAPI forPlugin(Plugin plugin) {
        Objects.requireNonNull(plugin, "plugin");
        return new ApiImpl(hub, plugin.getName());
    }

    @Override
    public LayerBuilder layer(String id) {
        return new LayerBuilder(hub, owner, Json.id(id, "layer"));
    }

    @Override
    public WidgetBuilder widget(String id) {
        return new WidgetBuilder(hub, owner, Json.id(id, "widget"));
    }
}
