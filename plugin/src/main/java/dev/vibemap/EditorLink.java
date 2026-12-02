package dev.vibemap;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.util.List;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.event.ClickEvent;
import net.kyori.adventure.text.event.HoverEvent;
import net.kyori.adventure.text.format.NamedTextColor;
import net.kyori.adventure.text.format.TextDecoration;

/**
 * A one-time editor login from the daemon: the login link and the same code to type on the
 * editor page. Both are secrets until the code is used or expires.
 *
 * @param url     the editor page URL with the code in its fragment
 * @param code    the code, {@code XXXX-XXXX-XXXX}
 * @param minutes how long it stays valid
 */
record EditorLink(String url, String code, long minutes) {

    /** Clickable text. */
    static final String LABEL = "Click to open the VibeMAP editor";

    /**
     * Reads the daemon's {@code editor_link} reply ({@code {"url", "code", "minutes"}}).
     *
     * @param reply the reply message
     * @return the login, or null if the reply is not one
     */
    static EditorLink parse(String reply) {
        try {
            JsonElement e = JsonParser.parseString(reply);
            if (!e.isJsonObject()) {
                return null;
            }
            JsonObject o = e.getAsJsonObject();
            if (!o.has("url") || !o.has("code")) {
                return null;
            }
            long minutes = o.has("minutes") ? o.get("minutes").getAsLong() : 5;
            return new EditorLink(o.get("url").getAsString(), o.get("code").getAsString(), minutes);
        } catch (RuntimeException ex) {
            return null;
        }
    }

    /** The hover warning on the link. */
    String warning() {
        return "Don't share this link: it logs you in as an editor. It works once and expires in "
                + minutes + (minutes == 1 ? " minute." : " minutes.");
    }

    /** @return the chat message for a player: a clickable link, then the code to type instead */
    Component message() {
        Component link = Component.text(LABEL)
                .color(NamedTextColor.AQUA)
                .decorate(TextDecoration.UNDERLINED)
                .clickEvent(ClickEvent.openUrl(url))
                .hoverEvent(HoverEvent.showText(Component.text(warning(), NamedTextColor.RED)));
        Component codeLine = Component.text("\n[VibeMAP] ", NamedTextColor.GRAY)
                .append(Component.text("or enter code ", NamedTextColor.GRAY))
                .append(Component.text(code, NamedTextColor.WHITE)
                        .decorate(TextDecoration.BOLD)
                        .clickEvent(ClickEvent.copyToClipboard(code))
                        .hoverEvent(HoverEvent.showText(Component.text("Click to copy", NamedTextColor.GRAY))))
                .append(Component.text(" at " + page() + " (expires in " + minutes + " min)", NamedTextColor.GRAY));
        return Component.text("[VibeMAP] ", NamedTextColor.GRAY).append(link).append(codeLine);
    }

    /**
     * Console output: the console cannot click, so it gets the code and the page to enter it on,
     * plus the direct link. Console output also lands in the server log, which is why codes are
     * single-use and short-lived.
     *
     * @param player the name edits are credited to
     * @return the lines to print
     */
    List<String> consoleLines(String player) {
        return List.of(
                "Editor login for " + player + ": code " + code + " (single use, expires in " + minutes + " min)",
                "Enter it at " + page() + " or open " + url);
    }

    /** The editor page without the code. */
    String page() {
        int hash = url.indexOf('#');
        return hash < 0 ? url : url.substring(0, hash);
    }
}
