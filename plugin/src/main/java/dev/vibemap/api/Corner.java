package dev.vibemap.api;

import java.util.Locale;

/** Screen corner used to anchor a {@link WidgetBuilder widget}. */
public enum Corner {
    TOP_LEFT, TOP_RIGHT, BOTTOM_LEFT, BOTTOM_RIGHT;

    /** @return the snake_case name used on the wire */
    String json() {
        return name().toLowerCase(Locale.ROOT);
    }
}
