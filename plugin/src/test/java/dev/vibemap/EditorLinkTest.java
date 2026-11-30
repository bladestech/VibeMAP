package dev.vibemap;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.TextComponent;
import net.kyori.adventure.text.event.ClickEvent;
import net.kyori.adventure.text.event.HoverEvent;
import org.junit.jupiter.api.Test;

class EditorLinkTest {

    @Test
    void linkOpensTheUrlAndWarnsBeforeTheClick() {
        String url = "https://map.example.net/#editor=abc_-123";
        Component link = EditorLink.message(url).children().get(0);

        assertEquals(EditorLink.LABEL, ((TextComponent) link).content());
        assertEquals(ClickEvent.Action.OPEN_URL, link.clickEvent().action());
        assertEquals(url, link.clickEvent().value());

        assertEquals(HoverEvent.Action.SHOW_TEXT, link.hoverEvent().action());
        String hover = ((TextComponent) (Component) link.hoverEvent().value()).content();
        assertTrue(hover.startsWith("Don't share this link"), hover);
        assertTrue(hover.endsWith("Expires in 10 minutes."), hover);
    }
}
