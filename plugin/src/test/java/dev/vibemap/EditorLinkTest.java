package dev.vibemap;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.List;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.TextComponent;
import net.kyori.adventure.text.event.ClickEvent;
import net.kyori.adventure.text.event.HoverEvent;
import org.junit.jupiter.api.Test;

class EditorLinkTest {

    private static final String REPLY =
            "{\"url\":\"https://map.example.net/editor#login=AB12-CD34-EF56\",\"code\":\"AB12-CD34-EF56\",\"minutes\":5}";

    @Test
    void parsesTheDaemonReply() {
        EditorLink l = EditorLink.parse(REPLY);
        assertEquals("https://map.example.net/editor#login=AB12-CD34-EF56", l.url());
        assertEquals("AB12-CD34-EF56", l.code());
        assertEquals(5, l.minutes());
        assertEquals("https://map.example.net/editor", l.page());
        assertNull(EditorLink.parse("https://map.example.net/#editor=old"));
        assertNull(EditorLink.parse("{\"url\":\"x\"}"));
        assertNull(EditorLink.parse("[1]"));
        assertNull(EditorLink.parse(""));
    }

    @Test
    void linkOpensTheUrlAndWarnsBeforeTheClick() {
        EditorLink l = EditorLink.parse(REPLY);
        Component link = l.message().children().get(0);

        assertEquals(EditorLink.LABEL, ((TextComponent) link).content());
        assertEquals(ClickEvent.Action.OPEN_URL, link.clickEvent().action());
        assertEquals(l.url(), link.clickEvent().value());

        assertEquals(HoverEvent.Action.SHOW_TEXT, link.hoverEvent().action());
        String hover = ((TextComponent) (Component) link.hoverEvent().value()).content();
        assertTrue(hover.startsWith("Don't share this link"), hover);
        assertTrue(hover.endsWith("expires in 5 minutes."), hover);
    }

    @Test
    void consoleGetsTheCodeAndThePage() {
        List<String> lines = EditorLink.parse(REPLY).consoleLines("Console");
        assertTrue(lines.get(0).contains("AB12-CD34-EF56"), lines.get(0));
        assertTrue(lines.get(0).contains("Console"), lines.get(0));
        assertTrue(lines.get(1).contains("https://map.example.net/editor "), lines.get(1));
    }
}
