package dev.vibemap.api;

import java.util.Locale;

/** Weather shown by a {@link Component#weather(String, WeatherState) weather component}. */
public enum WeatherState {
    /** Clear sky. */
    CLEAR,
    /** Rain (snow in cold biomes). */
    RAIN,
    /** Thunderstorm. */
    THUNDER;

    /** @return the snake_case name used on the wire */
    String json() {
        return name().toLowerCase(Locale.ROOT);
    }
}
