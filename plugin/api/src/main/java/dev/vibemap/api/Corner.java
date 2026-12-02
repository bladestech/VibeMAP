package dev.vibemap.api;

import java.util.Locale;

/** Screen corner used to anchor a {@link WidgetBuilder widget}. */
public enum Corner {
    /** Top-left, under the navbar and right of the sidebar. */
    TOP_LEFT,
    /** Top-right, under the navbar. */
    TOP_RIGHT,
    /** Bottom-left, above the coordinates bar. */
    BOTTOM_LEFT,
    /** Bottom-right, above the overview map. */
    BOTTOM_RIGHT;

    /** @return the snake_case name used on the wire */
    String json() {
        return name().toLowerCase(Locale.ROOT);
    }
}
