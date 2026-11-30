package dev.vibemap;

import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.event.ClickEvent;
import net.kyori.adventure.text.event.HoverEvent;
import net.kyori.adventure.text.format.NamedTextColor;
import net.kyori.adventure.text.format.TextDecoration;

/** Chat message carrying a one-time editor login link. The link is the only secret in it. */
final class EditorLink {

    /** Clickable text. */
    static final String LABEL = "Click to open the VibeMAP editor";
    /** Shown on hover, so the player knows what the link does. */
    static final String WARNING = "Don't share this link — it logs you in as an editor. Expires in 10 minutes.";

    private EditorLink() {
    }

    /**
     * @param url the login URL, with the one-time token in its fragment
     * @return a message whose label opens {@code url} when clicked
     */
    static Component message(String url) {
        Component link = Component.text(LABEL)
                .color(NamedTextColor.AQUA)
                .decorate(TextDecoration.UNDERLINED)
                .clickEvent(ClickEvent.openUrl(url))
                .hoverEvent(HoverEvent.showText(Component.text(WARNING, NamedTextColor.RED)));
        return Component.text("[VibeMAP] ", NamedTextColor.GRAY).append(link);
    }
}
