package dev.vibemap.api;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.util.List;
import java.util.regex.Pattern;

/** Shared validation and JSON helpers for the API builders. Package-private. */
final class Json {
    /** Maximum length of any id, matching the daemon's validation. */
    static final int MAX_ID = 128;
    private static final Pattern COLOR = Pattern.compile("^#([0-9a-fA-F]{6}|[0-9a-fA-F]{8})$");

    private Json() {
    }

    static String id(String id, String what) {
        if (id == null || id.isEmpty() || id.length() > MAX_ID) {
            throw new IllegalArgumentException(what + " id must be 1.." + MAX_ID + " characters: " + id);
        }
        return id;
    }

    static String color(String color) {
        if (color == null || !COLOR.matcher(color).matches()) {
            throw new IllegalArgumentException("colour must be #rrggbb or #rrggbbaa: " + color);
        }
        return color;
    }

    static JsonArray posArray(List<Pos> points) {
        JsonArray a = new JsonArray();
        for (Pos p : points) {
            a.add(p.toJson());
        }
        return a;
    }

    static JsonObject ops(String op) {
        JsonObject o = new JsonObject();
        o.addProperty("op", op);
        return o;
    }
}
