package dev.vibemap.api;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.util.Locale;

/**
 * Safe rich text: a list of spans. The UI never interprets HTML. Links must be http(s).
 * Not thread-safe: build it on one thread, then hand it to a builder.
 */
public final class RichText {

    private final JsonArray spans = new JsonArray();

    private RichText() {
    }

    /** @return an empty rich text */
    public static RichText empty() {
        return new RichText();
    }

    /**
     * @param text plain text
     * @return rich text with one plain span
     */
    public static RichText of(String text) {
        return new RichText().text(text);
    }

    /**
     * Appends a plain span.
     *
     * @param text the text
     * @return this
     */
    public RichText text(String text) {
        return span(text, false, false, null, null, false);
    }

    /**
     * Appends a bold span.
     *
     * @param text the text
     * @return this
     */
    public RichText bold(String text) {
        return span(text, true, false, null, null, false);
    }

    /**
     * Appends an italic span.
     *
     * @param text the text
     * @return this
     */
    public RichText italic(String text) {
        return span(text, false, true, null, null, false);
    }

    /**
     * Appends a coloured span.
     *
     * @param text  the text
     * @param color {@code #rrggbb} or {@code #rrggbbaa}
     * @return this
     */
    public RichText colored(String text, String color) {
        return span(text, false, false, Json.color(color), null, false);
    }

    /**
     * Appends a link span.
     *
     * @param text the visible text
     * @param url  an http or https URL
     * @return this
     */
    public RichText link(String text, String url) {
        return span(text, false, false, null, url, false);
    }

    /**
     * Ends the current line.
     *
     * @return this
     */
    public RichText newline() {
        return span("", false, false, null, null, true);
    }

    /**
     * Appends a span with every attribute given explicitly.
     *
     * @param text    the text
     * @param bold    whether bold
     * @param italic  whether italic
     * @param color   optional colour, or null
     * @param link    optional http(s) link, or null
     * @param newline whether a line break follows
     * @return this
     */
    public RichText span(String text, boolean bold, boolean italic, String color, String link, boolean newline) {
        if (text == null) {
            throw new IllegalArgumentException("span text must not be null");
        }
        JsonObject o = new JsonObject();
        o.addProperty("text", text);
        if (bold) {
            o.addProperty("bold", true);
        }
        if (italic) {
            o.addProperty("italic", true);
        }
        if (color != null) {
            o.addProperty("color", Json.color(color));
        }
        if (link != null) {
            String l = link.toLowerCase(Locale.ROOT);
            if (!(l.startsWith("https://") || l.startsWith("http://"))) {
                throw new IllegalArgumentException("links must be http(s): " + link);
            }
            o.addProperty("link", link);
        }
        if (newline) {
            o.addProperty("newline", true);
        }
        spans.add(o);
        return this;
    }

    /** @return a deep copy of the spans as a JSON array */
    JsonArray toJson() {
        return spans.deepCopy();
    }
}
