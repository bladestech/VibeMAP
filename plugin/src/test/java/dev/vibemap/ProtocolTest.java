package dev.vibemap;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CompletableFuture;
import java.util.logging.Logger;
import org.junit.jupiter.api.Test;

/** Plugin to daemon message shapes and daemon to plugin dispatch. */
class ProtocolTest {

    private static JsonObject parse(String s) {
        return JsonParser.parseString(s).getAsJsonObject();
    }

    @Test
    void dirtyAndSavedAreTagged() {
        JsonArray chunks = new JsonArray();
        JsonArray c = new JsonArray();
        c.add(-3);
        c.add(7);
        chunks.add(c);
        assertEquals(parse("{\"t\":\"dirty\",\"world\":\"world\",\"chunks\":[[-3,7]]}"),
                Protocol.dirty("world", chunks));
        assertEquals(parse("{\"t\":\"saved\",\"world\":\"world\"}"), Protocol.saved("world"));
        assertEquals(parse("{\"t\":\"shutdown\"}"), Protocol.shutdown());
    }

    @Test
    void playersAndWorldInfo() {
        JsonArray arr = new JsonArray();
        arr.add(Protocol.player("u-1", "Alex", "world", 1.5, 64.0, -2.25, 90f, 20f, 10f));
        assertEquals(parse("{\"t\":\"players\",\"players\":[{\"uuid\":\"u-1\",\"name\":\"Alex\",\"world\":\"world\","
                        + "\"x\":1.5,\"y\":64.0,\"z\":-2.25,\"yaw\":90.0,\"health\":20.0,\"armor\":10.0}]}"),
                Protocol.players(arr));
        assertEquals(parse("{\"t\":\"world_info\",\"world\":\"world\",\"time\":6000,\"weather\":\"rain\"}"),
                Protocol.worldInfo("world", 6000, "rain"));
    }

    @Test
    void commandCarriesIdKindAndArgs() {
        JsonObject args = new JsonObject();
        args.addProperty("world", "world");
        args.addProperty("radius", 256);
        assertEquals(parse("{\"t\":\"command\",\"id\":42,\"cmd\":\"render_radius\","
                        + "\"args\":{\"world\":\"world\",\"radius\":256}}"),
                Protocol.command(42L, "render_radius", args));
    }

    @Test
    void helloHasProtocolAndWorlds() {
        List<JsonObject> worlds = new ArrayList<>();
        worlds.add(Protocol.helloWorld("world", "minecraft:overworld", "/srv/world/region", -64, 384,
                new int[] {0, 70, 0}));
        JsonObject ui = new JsonObject();
        ui.addProperty("title", "VibeMAP");
        JsonObject h = Protocol.hello("0.1.0", "/out", "0.0.0.0", 8100, "server", "/pal.json", worlds, ui, 0);
        assertEquals("hello", Protocol.typeOf(h));
        assertEquals(1, h.get("protocol").getAsInt());
        assertEquals(8100, h.getAsJsonObject("web").get("port").getAsInt());
        assertEquals("/pal.json", h.get("palette_path").getAsString());
        JsonObject w = h.getAsJsonArray("worlds").get(0).getAsJsonObject();
        assertEquals(384, w.get("height").getAsInt());
        assertEquals(3, w.getAsJsonArray("spawn").size());
        assertEquals("title", h.getAsJsonObject("ui").keySet().iterator().next());
    }

    @Test
    void helloCarriesOptionalPublicUrl() {
        JsonObject ui = new JsonObject();
        JsonObject with = Protocol.hello("0.1.0", "/out", "0.0.0.0", 8100, "both", null, new ArrayList<>(), ui, 0,
                "https://map.example.net/");
        assertEquals("https://map.example.net/", with.getAsJsonObject("web").get("public_url").getAsString());
        // Null and empty mean "not configured": the key is left out so the daemon falls back.
        JsonObject none = Protocol.hello("0.1.0", "/out", "0.0.0.0", 8100, "both", null, new ArrayList<>(), ui, 0, null);
        assertFalse(none.getAsJsonObject("web").has("public_url"));
        JsonObject empty = Protocol.hello("0.1.0", "/out", "0.0.0.0", 8100, "both", null, new ArrayList<>(), ui, 0, "");
        assertFalse(empty.getAsJsonObject("web").has("public_url"));
    }

    @Test
    void editorLinkCommandCarriesPlayer() {
        JsonObject args = new JsonObject();
        args.addProperty("player", "Alex");
        args.addProperty("uuid", "8c1f0000-0000-4000-8000-000000000001");
        assertEquals(parse("{\"t\":\"command\",\"id\":5,\"cmd\":\"editor_link\","
                        + "\"args\":{\"player\":\"Alex\",\"uuid\":\"8c1f0000-0000-4000-8000-000000000001\"}}"),
                Protocol.command(5L, "editor_link", args));
    }

    @Test
    void markersMessageWrapsOps() {
        JsonArray ops = new JsonArray();
        ops.add(parse("{\"op\":\"remove_owner\",\"owner\":\"X\"}"));
        assertEquals(parse("{\"t\":\"markers\",\"ops\":[{\"op\":\"remove_owner\",\"owner\":\"X\"}]}"),
                Protocol.markers(ops));
    }

    /** Collects what the daemon reader dispatches. */
    private static final class Recorder implements DaemonProcess.Listener {
        String ready;
        String progress;
        String reply;

        @Override
        public void onReady(String version, String url) {
            ready = version + " " + url;
        }

        @Override
        public void onProgress(String world, long done, long total, double rate, long job) {
            progress = world + " " + done + "/" + total + " " + rate + (job >= 0 ? " job" + job : "");
        }

        String renderDone;

        @Override
        public void onRenderDone(long job, String world, long regions, long rendered, long chunks, double secs,
                                 boolean cancelled, String error) {
            renderDone = job + " " + world + " " + regions + "/" + rendered + " " + chunks + " " + secs + " "
                    + cancelled + " " + error;
        }

        @Override
        public void onReply(long id, boolean ok, String message) {
            reply = id + " " + ok + " " + message;
        }
    }

    @Test
    void daemonLinesDispatchToListener() {
        Recorder r = new Recorder();
        DaemonProcess d = new DaemonProcess(Logger.getLogger("test"), null, () -> null, () -> null,
                JsonArray::new, CompletableFuture.completedFuture(null), r);
        d.handleLine("{\"t\":\"ready\",\"protocol\":1,\"version\":\"0.1.0\",\"url\":\"http://h:8100\"}");
        d.handleLine("{\"t\":\"progress\",\"world\":\"world\",\"done\":5,\"total\":10,\"rate\":2.5}");
        d.handleLine("{\"t\":\"reply\",\"id\":7,\"ok\":false,\"message\":\"busy\"}");
        d.handleLine("{\"t\":\"log\",\"level\":\"warn\",\"msg\":\"hello\"}");
        d.handleLine("not json at all");
        d.handleLine("   ");
        d.handleLine("{\"t\":\"unknown\"}");
        assertEquals("0.1.0 http://h:8100", r.ready);
        assertEquals("world 5/10 2.5", r.progress);
        d.handleLine("{\"t\":\"progress\",\"world\":\"world\",\"done\":6,\"total\":10,\"rate\":3.0,\"job\":4}");
        assertEquals("world 6/10 3.0 job4", r.progress);
        d.handleLine("{\"t\":\"render_done\",\"job\":4,\"world\":\"world\",\"regions\":10,\"rendered\":8,"
                + "\"chunks\":900,\"secs\":2.5,\"cancelled\":false}");
        assertEquals("4 world 10/8 900 2.5 false null", r.renderDone);
        d.handleLine("{\"t\":\"render_done\",\"job\":5,\"world\":\"world\",\"regions\":0,\"rendered\":0,"
                + "\"chunks\":0,\"secs\":0,\"cancelled\":false,\"error\":\"disk full\"}");
        assertEquals("5 world 0/0 0 0.0 false disk full", r.renderDone);
        assertEquals("7 false busy", r.reply);
        assertEquals("http://h:8100", d.url());
        assertFalse(d.isConnected());
    }
}
