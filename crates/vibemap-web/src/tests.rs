//! Tests use the real router over a loopback socket and a minimal hand-written HTTP/1.1 client.

use super::*;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

// ---------------------------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------------------------

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("vibemap-web-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn settings() -> Settings {
    Settings {
        version: "test".into(),
        tile_size: 512,
        max_lod: 6,
        format: "webp".into(),
        worlds: vec![
            WorldInfo {
                name: "world".into(),
                dimension: "minecraft:overworld".into(),
                spawn: [0, 64, 0],
                tile_bounds: Some([-1, -1, 0, 0]),
                min_y: -64,
            },
            WorldInfo {
                name: "nether.x-y_1".into(),
                dimension: "minecraft:the_nether".into(),
                spawn: [-5, 70, 9],
                tile_bounds: None,
                min_y: 0,
            },
        ],
        ui: serde_json::json!({ "title": "Test" }),
        editor: true,
        heights: true,
    }
}

fn player(name: &str) -> Player {
    Player {
        uuid: "00000000-0000-0000-0000-000000000001".into(),
        name: name.into(),
        world: "world".into(),
        x: -1.5,
        y: 64.0,
        z: 3.25,
        yaw: 90.0,
        health: 20.0,
        armor: 0.0,
    }
}

/// Builds state rooted at `dir`, with a tile fixture and a secret file just above `tiles/`.
fn state_with_tiles(dir: &TempDir) -> Arc<AppState> {
    let tiles = dir.0.join("tiles").join("world").join("0");
    std::fs::create_dir_all(&tiles).unwrap();
    std::fs::write(tiles.join("0_0.webp"), b"RIFF-fake-webp-bytes").unwrap();
    std::fs::write(tiles.join("-1_-2.png"), b"\x89PNG-fake").unwrap();
    std::fs::write(dir.0.join("secret.webp"), b"TOP SECRET").unwrap();
    AppState::new(dir.0.clone(), settings(), MarkerStore::new())
}

// ---------------------------------------------------------------------------------------------
// Minimal HTTP/1.1 client
// ---------------------------------------------------------------------------------------------

struct Conn {
    reader: BufReader<TcpStream>,
    status: u16,
    headers: Vec<(String, String)>,
    chunked: bool,
    content_length: Option<usize>,
}

impl Conn {
    async fn open(addr: SocketAddr, path: &str, extra: &[(&str, &str)]) -> Conn {
        Conn::request(addr, "GET", path, extra, &[]).await
    }

    /// Sends one request (with a body when `body` is non-empty or the method is POST) and reads
    /// the status line and headers. The body is read separately.
    async fn request(addr: SocketAddr, method: &str, path: &str, extra: &[(&str, &str)], body: &[u8]) -> Conn {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let mut req = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
        for (k, v) in extra {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        if method == "POST" || !body.is_empty() {
            req.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        req.push_str("\r\n");
        stream.write_all(req.as_bytes()).await.unwrap();
        // The server may answer and close before reading a large body; that is not a client error.
        let _ = stream.write_all(body).await;

        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        let status: u16 = line.split_whitespace().nth(1).expect("status code").parse().unwrap();

        let mut headers = Vec::new();
        loop {
            line.clear();
            reader.read_line(&mut line).await.unwrap();
            let t = line.trim_end();
            if t.is_empty() {
                break;
            }
            if let Some((k, v)) = t.split_once(':') {
                headers.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
            }
        }
        let chunked = headers.iter().any(|(k, v)| k == "transfer-encoding" && v.contains("chunked"));
        let content_length = headers
            .iter()
            .find(|(k, _)| k == "content-length")
            .and_then(|(_, v)| v.parse().ok());
        Conn { reader, status, headers, chunked, content_length }
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    /// Next piece of body. Decodes chunked framing; returns None at end of body.
    async fn next_piece(&mut self) -> Option<Vec<u8>> {
        if self.chunked {
            let mut line = String::new();
            if self.reader.read_line(&mut line).await.ok()? == 0 {
                return None;
            }
            let size = usize::from_str_radix(line.trim().split(';').next()?, 16).ok()?;
            if size == 0 {
                return None;
            }
            let mut buf = vec![0u8; size];
            self.reader.read_exact(&mut buf).await.ok()?;
            let mut crlf = [0u8; 2];
            self.reader.read_exact(&mut crlf).await.ok()?;
            Some(buf)
        } else {
            let mut buf = vec![0u8; 4096];
            let n = self.reader.read(&mut buf).await.ok()?;
            if n == 0 {
                return None;
            }
            buf.truncate(n);
            Some(buf)
        }
    }

    async fn body(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        if let (false, Some(n)) = (self.chunked, self.content_length) {
            out.resize(n, 0);
            self.reader.read_exact(&mut out).await.unwrap();
            return out;
        }
        while let Some(piece) = self.next_piece().await {
            out.extend_from_slice(&piece);
        }
        out
    }
}

struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Resp {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

async fn get(addr: SocketAddr, path: &str, extra: &[(&str, &str)]) -> Resp {
    send(addr, "GET", path, extra, &[]).await
}

async fn send(addr: SocketAddr, method: &str, path: &str, extra: &[(&str, &str)], body: &[u8]) -> Resp {
    let mut c = Conn::request(addr, method, path, extra, body).await;
    let body = c.body().await;
    Resp { status: c.status, headers: c.headers, body }
}

/// POST a JSON value (with the matching Content-Type).
async fn post_json(addr: SocketAddr, path: &str, extra: &[(&str, &str)], value: &serde_json::Value) -> Resp {
    let mut headers = vec![("Content-Type", "application/json")];
    headers.extend_from_slice(extra);
    send(addr, "POST", path, &headers, &serde_json::to_vec(value).unwrap()).await
}

/// Starts `app` on an ephemeral loopback port.
async fn spawn(app: Router) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    addr
}

/// Reads SSE pieces until `needle` appears; returns everything read so far.
async fn read_sse_until(c: &mut Conn, needle: &str) -> String {
    let fut = async {
        let mut acc = String::new();
        loop {
            let piece = c.next_piece().await.expect("stream ended before expected event");
            acc.push_str(&String::from_utf8_lossy(&piece));
            if acc.contains(needle) {
                return acc;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), fut)
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {needle:?}"))
}

// ---------------------------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------------------------

#[test]
fn world_names() {
    assert!(valid_world("world"));
    assert!(valid_world("nether.x-y_1"));
    assert!(!valid_world(""));
    assert!(!valid_world("."));
    assert!(!valid_world(".."));
    assert!(!valid_world("a..b"));
    assert!(!valid_world("a/b"));
    assert!(!valid_world("a\\b"));
    assert!(!valid_world("a b"));
    assert!(!valid_world("%2e"));
}

#[test]
fn lod_bounds() {
    assert_eq!(parse_lod("0"), Some(0));
    assert_eq!(parse_lod("6"), Some(6));
    assert_eq!(parse_lod("32"), Some(32));
    assert_eq!(parse_lod("33"), None);
    assert_eq!(parse_lod("-1"), None);
    assert_eq!(parse_lod("+1"), None);
    assert_eq!(parse_lod(""), None);
    assert_eq!(parse_lod("1x"), None);
    assert_eq!(parse_lod("99999999999999999999"), None);
}

#[test]
fn tile_file_names() {
    assert!(valid_tile_file("0_0.webp"));
    assert!(valid_tile_file("-1_-2.png"));
    assert!(valid_tile_file("123_-45.webp"));
    assert!(!valid_tile_file("0_0.jpg"));
    assert!(!valid_tile_file("0_0"));
    assert!(!valid_tile_file("_0.webp"));
    assert!(!valid_tile_file("0_.webp"));
    assert!(!valid_tile_file("0-0.webp"));
    assert!(!valid_tile_file("0_0_0.webp"));
    assert!(!valid_tile_file("0_0.webp.png"));
    assert!(!valid_tile_file("--1_0.webp"));
    assert!(!valid_tile_file("../0_0.webp"));
    assert!(!valid_tile_file(""));
}

#[test]
fn etag_header_matching() {
    let mut h = HeaderMap::new();
    assert!(!etag_matches(&h, "\"1-a\""));
    h.insert(header::IF_NONE_MATCH, HeaderValue::from_static("\"0-1\", \"1-a\""));
    assert!(etag_matches(&h, "\"1-a\""));
    assert!(!etag_matches(&h, "\"1-b\""));
    h.insert(header::IF_NONE_MATCH, HeaderValue::from_static("W/\"1-a\""));
    assert!(etag_matches(&h, "\"1-a\""));
    h.insert(header::IF_NONE_MATCH, HeaderValue::from_static("*"));
    assert!(etag_matches(&h, "\"anything\""));
}

#[test]
fn publish_without_receivers_does_not_panic() {
    let dir = TempDir::new("noreceivers");
    let state = state_with_tiles(&dir);
    state.publish(LiveEvent::Players(vec![player("nobody")]));
}

// ---------------------------------------------------------------------------------------------
// HTTP: JSON endpoints
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn settings_json() {
    let dir = TempDir::new("settings");
    let state = state_with_tiles(&dir);
    let addr = spawn(router(state)).await;

    let resp = get(addr, "/api/settings", &[]).await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("content-type"), Some("application/json"));
    let parsed: Settings = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(parsed.tile_size, 512);
    assert_eq!(parsed.max_lod, 6);
    assert_eq!(parsed.worlds.len(), 2);
    assert_eq!(parsed.worlds[0].tile_bounds, Some([-1, -1, 0, 0]));
    assert_eq!(parsed.ui["title"], "Test");
    assert!(parsed.editor);
    let raw: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(raw["editor"], true);
}

#[tokio::test]
async fn players_endpoint_and_update() {
    let dir = TempDir::new("players");
    let state = state_with_tiles(&dir);
    state.players.write().push(player("Alex"));
    let addr = spawn(router(state)).await;

    let resp = get(addr, "/api/players", &[]).await;
    assert_eq!(resp.status, 200);
    let players: Vec<Player> = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(players.len(), 1);
    assert_eq!(players[0].name, "Alex");
    assert_eq!(players[0].z, 3.25);
}

#[tokio::test]
async fn markers_endpoint() {
    let dir = TempDir::new("markers");
    let addr = spawn(router(state_with_tiles(&dir))).await;
    let resp = get(addr, "/api/markers/world", &[]).await;
    assert_eq!(resp.status, 200);
    let snap: vibemap_markers::WorldMarkers = serde_json::from_slice(&resp.body).unwrap();
    assert!(snap.layers.is_empty());
}

#[tokio::test]
async fn widgets_endpoint() {
    let dir = TempDir::new("widgets");
    let addr = spawn(router(state_with_tiles(&dir))).await;
    let resp = get(addr, "/api/widgets", &[]).await;
    assert_eq!(resp.status, 200);
    let widgets: Vec<vibemap_markers::Widget> = serde_json::from_slice(&resp.body).unwrap();
    assert!(widgets.is_empty());
}

// ---------------------------------------------------------------------------------------------
// HTTP: tiles
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn tile_200_304_404() {
    let dir = TempDir::new("tile-ok");
    let addr = spawn(router(state_with_tiles(&dir))).await;

    let resp = get(addr, "/tiles/world/0/0_0.webp", &[]).await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body, b"RIFF-fake-webp-bytes");
    assert_eq!(resp.header("content-type"), Some("image/webp"));
    assert_eq!(resp.header("cache-control"), Some("public, max-age=60"));
    let etag = resp.header("etag").expect("etag").to_owned();
    let expected_len = b"RIFF-fake-webp-bytes".len();
    assert!(etag.starts_with(&format!("\"{expected_len}-")) && etag.ends_with('"'), "etag was {etag}");

    // Matching If-None-Match: 304 with no body.
    let resp = get(addr, "/tiles/world/0/0_0.webp", &[("If-None-Match", etag.as_str())]).await;
    assert_eq!(resp.status, 304);
    assert!(resp.body.is_empty());
    assert_eq!(resp.header("etag"), Some(etag.as_str()));

    // Stale validator: full response again.
    let resp = get(addr, "/tiles/world/0/0_0.webp", &[("If-None-Match", "\"0-0\"")]).await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body, b"RIFF-fake-webp-bytes");

    // Missing tile: 404 with empty body.
    let resp = get(addr, "/tiles/world/0/1_1.webp", &[]).await;
    assert_eq!(resp.status, 404);
    assert!(resp.body.is_empty());
}

#[tokio::test]
async fn branding_serves_images_safely() {
    let dir = TempDir::new("branding");
    let state = state_with_tiles(&dir);
    let b = dir.0.join("branding");
    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(b.join("logo.png"), b"PNG-logo").unwrap();
    std::fs::write(b.join("Mark_2.SVG"), b"<svg/>").unwrap();
    std::fs::write(b.join("notes.txt"), b"secret").unwrap();
    std::fs::write(dir.0.join("markers.json"), b"{}").unwrap();
    let addr = spawn(router(state)).await;

    let resp = get(addr, "/branding/logo.png", &[]).await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body, b"PNG-logo");
    assert_eq!(resp.header("content-type"), Some("image/png"));
    let csp = resp.header("content-security-policy").expect("csp");
    assert!(csp.contains("sandbox") && csp.contains("default-src 'none'"), "csp was {csp}");

    let resp = get(addr, "/branding/Mark_2.SVG", &[]).await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("content-type"), Some("image/svg+xml"));

    // Not images, traversal, hidden files and missing files are all plain 404s.
    for path in ["/branding/notes.txt", "/branding/..%2Fmarkers.json", "/branding/.hidden.png",
                 "/branding/missing.png", "/branding/"] {
        assert_eq!(get(addr, path, &[]).await.status, 404, "{path}");
    }
}

#[tokio::test]
async fn tile_negative_coords_png_and_lod_dir() {
    let dir = TempDir::new("tile-png");
    let addr = spawn(router(state_with_tiles(&dir))).await;
    let resp = get(addr, "/tiles/world/0/-1_-2.png", &[]).await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("content-type"), Some("image/png"));
    assert_eq!(resp.body, b"\x89PNG-fake");
}

#[tokio::test]
async fn tile_is_not_gzipped() {
    let dir = TempDir::new("tile-gzip");
    let addr = spawn(router(state_with_tiles(&dir))).await;
    let resp = get(addr, "/tiles/world/0/0_0.webp", &[("Accept-Encoding", "gzip")]).await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("content-encoding"), None);
    assert_eq!(resp.body, b"RIFF-fake-webp-bytes");
}

#[tokio::test]
async fn json_is_gzipped_when_accepted() {
    let dir = TempDir::new("json-gzip");
    let addr = spawn(router(state_with_tiles(&dir))).await;
    let resp = get(addr, "/api/settings", &[("Accept-Encoding", "gzip")]).await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("content-encoding"), Some("gzip"));
}

#[tokio::test]
async fn tile_rejects_bad_requests() {
    let dir = TempDir::new("tile-reject");
    let addr = spawn(router(state_with_tiles(&dir))).await;
    let bad = [
        // Traversal, literal and percent-encoded. `secret.webp` sits above `tiles/`.
        "/tiles/world/0/../../../secret.webp",
        "/tiles/world/0/..%2F..%2F..%2Fsecret.webp",
        "/tiles/world/0/..%2f..%2f..%2fsecret.webp",
        "/tiles/world/0/..%5C..%5C..%5Csecret.webp",
        "/tiles/world/%2e%2e/0_0.webp",
        "/tiles/%2e%2e/0/0_0.webp",
        "/tiles/..%2F..%2Fsecret/0/0_0.webp",
        "/tiles/world/0%2F..%2F..%2Fsecret.webp/0_0.webp",
        // Unknown or malformed world.
        "/tiles/unknown/0/0_0.webp",
        "/tiles/wor%20ld/0/0_0.webp",
        // Bad lod.
        "/tiles/world/33/0_0.webp",
        "/tiles/world/-1/0_0.webp",
        "/tiles/world/+1/0_0.webp",
        "/tiles/world/%2e%2e/0_0.webp",
        // Bad file names.
        "/tiles/world/0/0_0.jpg",
        "/tiles/world/0/abc.webp",
        "/tiles/world/0/0_0_0.webp",
        "/tiles/world/0/0_0.webp.png",
        "/tiles/world/0/.webp",
        // Wrong depth.
        "/tiles/world/0/0_0.webp/extra",
        "/tiles/world/0_0.webp",
    ];
    for path in bad {
        let resp = get(addr, path, &[]).await;
        assert_eq!(resp.status, 404, "{path} should be rejected");
        assert!(resp.body.is_empty(), "{path} returned a body");
    }
}

// ---------------------------------------------------------------------------------------------
// HTTP: embedded UI
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn spa_fallback_and_404s() {
    let dir = TempDir::new("spa");
    let addr = spawn(router(state_with_tiles(&dir))).await;

    let root = get(addr, "/", &[]).await;
    assert_eq!(root.status, 200);
    assert!(root.header("content-type").unwrap_or("").starts_with("text/html"));
    assert_eq!(root.header("cache-control"), Some("no-cache"));

    let deep = get(addr, "/some/client/route", &[]).await;
    assert_eq!(deep.status, 200);
    assert_eq!(deep.body, root.body);

    // The editor page is the same app; a trailing slash redirects to it.
    let editor = get(addr, "/editor", &[]).await;
    assert_eq!(editor.status, 200);
    assert_eq!(editor.body, root.body);
    let slash = get(addr, "/editor/", &[]).await;
    assert_eq!(slash.status, 303);
    assert_eq!(slash.header("location"), Some("../editor"));

    assert_eq!(get(addr, "/missing.js", &[]).await.status, 404);
    assert_eq!(get(addr, "/assets/nope-abc123.js", &[]).await.status, 404);
    assert_eq!(get(addr, "/api/nope", &[]).await.status, 404);
    assert_eq!(get(addr, "/tiles/nope", &[]).await.status, 404);
    assert_eq!(get(addr, "/..%2F..%2Fsecret", &[]).await.status, 404);
}

#[tokio::test]
async fn cors_header_only_when_enabled() {
    let dir = TempDir::new("cors");
    let state = state_with_tiles(&dir);
    let stop = Arc::new(watch::channel(false).0);

    let open = spawn(app(state.clone(), stop.clone(), true)).await;
    let resp = get(open, "/api/settings", &[]).await;
    assert_eq!(resp.header("access-control-allow-origin"), Some("*"));

    let closed = spawn(router(state)).await;
    let resp = get(closed, "/api/settings", &[]).await;
    assert_eq!(resp.header("access-control-allow-origin"), None);
}

// ---------------------------------------------------------------------------------------------
// HTTP: SSE
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn sse_sends_players_then_published_events() {
    let dir = TempDir::new("sse");
    let state = state_with_tiles(&dir);
    state.players.write().push(player("Initial"));
    let addr = spawn(router(state.clone())).await;

    let mut c = Conn::open(addr, "/api/live", &[]).await;
    assert_eq!(c.status, 200);
    assert_eq!(c.header("content-type"), Some("text/event-stream"));

    let first = read_sse_until(&mut c, "event: players").await;
    assert!(first.contains("\"name\":\"Initial\""), "initial snapshot was {first}");

    state.publish(LiveEvent::Players(vec![player("Steve")]));
    let next = read_sse_until(&mut c, "\"name\":\"Steve\"").await;
    assert!(next.contains("event: players"), "event name missing in {next}");
    assert!(!next.contains("\"Players\""), "outer tag leaked into payload: {next}");

    state.publish(LiveEvent::Tiles { world: "world".into(), tiles: vec![(0, 1, -2)], version: 7 });
    let tiles = read_sse_until(&mut c, "\"version\":7").await;
    assert!(tiles.contains("event: tiles"), "tiles event missing in {tiles}");
    assert!(tiles.contains(r#"data: {"world":"world","tiles":[[0,1,-2]],"version":7}"#), "{tiles}");
}

#[tokio::test(flavor = "current_thread")]
async fn sse_lagged_receiver_gets_resync() {
    let dir = TempDir::new("sse-lag");
    let state = state_with_tiles(&dir);
    let addr = spawn(router(state.clone())).await;

    let mut c = Conn::open(addr, "/api/live", &[]).await;
    read_sse_until(&mut c, "event: players").await;

    // Single-threaded runtime: nothing drains the subscriber while we publish, so it lags.
    for _ in 0..1100 {
        state.publish(LiveEvent::Players(Vec::new()));
    }
    let seen = read_sse_until(&mut c, "event: resync").await;
    assert!(seen.contains("data: {}"), "resync data was {seen}");
}

// ---------------------------------------------------------------------------------------------
// Static export
// ---------------------------------------------------------------------------------------------

#[test]
fn static_write_players_is_atomic_and_overwrites() {
    let dir = TempDir::new("export-players");
    let state = state_with_tiles(&dir);

    state.players.write().push(player("First"));
    static_export::write_players(&state).unwrap();
    state.players.write().clear();
    state.players.write().push(player("Second"));
    static_export::write_players(&state).unwrap();

    let text = std::fs::read_to_string(dir.0.join("players.json")).unwrap();
    let players: Vec<Player> = serde_json::from_str(&text).unwrap();
    assert_eq!(players.len(), 1);
    assert_eq!(players[0].name, "Second");
    assert!(!dir.0.join("players.json.tmp").exists(), "tmp file left behind");
}

#[test]
fn static_write_all_rejects_unsafe_world_names_before_writing() {
    let dir = TempDir::new("export-bad");
    let mut s = settings();
    s.worlds[0].name = "../escape".into();
    let state = AppState::new(dir.0.clone(), s, MarkerStore::new());

    let err = static_export::write_all(&state).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    assert!(!dir.0.join("settings.json").exists());
    assert!(!dir.0.join("escape.json").exists());
}

#[test]
fn static_write_all_writes_every_file() {
    let dir = TempDir::new("export-all");
    let state = state_with_tiles(&dir);
    static_export::write_all(&state).unwrap();

    let settings_back: Settings =
        serde_json::from_str(&std::fs::read_to_string(dir.0.join("settings.json")).unwrap()).unwrap();
    assert_eq!(settings_back.worlds.len(), 2);
    assert!(dir.0.join("markers").join("world.json").is_file());
    assert!(dir.0.join("markers").join("nether.x-y_1.json").is_file());
    assert!(dir.0.join("widgets.json").is_file());
    assert!(dir.0.join("players.json").is_file());
    // The editor API does not exist on a static host, so the exported settings never claim it.
    assert!(!settings_back.editor);
}

// ---------------------------------------------------------------------------------------------
// Editor: login, sessions, ops (docs/EDITOR.md §2-3)
// ---------------------------------------------------------------------------------------------

fn bearer(session: &str) -> String {
    format!("Bearer {session}")
}

/// Logs in through the HTTP API and returns the session id.
async fn login_http(addr: SocketAddr, token: &str) -> String {
    let r = post_json(addr, "/api/editor/login", &[], &serde_json::json!({ "token": token })).await;
    assert_eq!(r.status, 200, "login failed: {}", String::from_utf8_lossy(&r.body));
    let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
    v["session"].as_str().expect("session").to_owned()
}

/// A plugin layer "plug" in world "world" with one marker, for read-only checks.
fn plugin_layer_state(dir: &TempDir) -> Arc<AppState> {
    let state = state_with_tiles(dir);
    let layer = vibemap_markers::Layer {
        id: "plug".into(),
        label: "Plugin".into(),
        world: "world".into(),
        priority: 0,
        default_visible: true,
        categories: Vec::new(),
        owner: Some("plug".into()),
        parent: None,
        editable: false,
    };
    let marker = vibemap_markers::Marker {
        id: "pm".into(),
        layer: "plug".into(),
        category: None,
        shape: vibemap_markers::Shape::Point { pos: vibemap_markers::Pos { x: 1.0, z: 2.0 }, icon: None },
        label: None,
        tooltip: None,
        popup: None,
        style: Default::default(),
    };
    let (_, errors) = state.markers.write().apply(vec![
        vibemap_markers::MarkerOp::UpsertLayer { layer },
        vibemap_markers::MarkerOp::UpsertMarker { marker },
    ]);
    assert!(errors.is_empty());
    state
}

#[tokio::test]
async fn editor_login_me_and_logout() {
    let dir = TempDir::new("ed-login");
    let state = state_with_tiles(&dir);
    let token = state.editor.issue_token("Alex", editor::now_secs());
    let addr = spawn(router(state.clone())).await;

    let r = post_json(addr, "/api/editor/login", &[], &serde_json::json!({ "token": token })).await;
    assert_eq!(r.status, 200);
    let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(v["player"], "Alex");
    let expires = v["expires_at"].as_u64().unwrap();
    assert!(expires >= editor::now_secs() + editor::SESSION_TTL_SECS - 5);
    let session = v["session"].as_str().unwrap().to_owned();
    assert_eq!(session.len(), 43);

    let me = get(addr, "/api/editor/me", &[("Authorization", &bearer(&session))]).await;
    assert_eq!(me.status, 200);
    let v: serde_json::Value = serde_json::from_slice(&me.body).unwrap();
    assert_eq!(v["player"], "Alex");
    assert_eq!(v["expires_at"], expires);

    // The scheme must be Bearer.
    let wrong = get(addr, "/api/editor/me", &[("Authorization", &format!("Token {session}"))]).await;
    assert_eq!(wrong.status, 401);

    let out = send(addr, "POST", "/api/editor/logout", &[("Authorization", &bearer(&session))], &[]).await;
    assert_eq!(out.status, 204);
    assert!(out.body.is_empty());
    let me = get(addr, "/api/editor/me", &[("Authorization", &bearer(&session))]).await;
    assert_eq!(me.status, 401);
}

#[tokio::test]
async fn editor_login_rejects_unknown_reused_and_expired_tokens() {
    let dir = TempDir::new("ed-badlogin");
    let state = state_with_tiles(&dir);
    let addr = spawn(router(state.clone())).await;

    let bad = post_json(addr, "/api/editor/login", &[], &serde_json::json!({ "token": "nope" })).await;
    assert_eq!(bad.status, 401);

    let token = state.editor.issue_token("Alex", editor::now_secs());
    assert_eq!(post_json(addr, "/api/editor/login", &[], &serde_json::json!({ "token": token })).await.status, 200);
    let reused = post_json(addr, "/api/editor/login", &[], &serde_json::json!({ "token": token })).await;
    assert_eq!(reused.status, 401, "a token works once");

    // Issued at the epoch, so long expired.
    let old = state.editor.issue_token("Bo", 0);
    let expired = post_json(addr, "/api/editor/login", &[], &serde_json::json!({ "token": old })).await;
    assert_eq!(expired.status, 401);

    // A body without a token is a client error, not a login.
    let missing = post_json(addr, "/api/editor/login", &[], &serde_json::json!({})).await;
    assert!((400..500).contains(&missing.status));
}

#[tokio::test]
async fn editor_ops_require_a_session() {
    let dir = TempDir::new("ed-auth");
    let state = state_with_tiles(&dir);
    let addr = spawn(router(state.clone())).await;
    let body = serde_json::json!({ "ops": [] });

    let none = post_json(addr, "/api/editor/ops", &[], &body).await;
    assert_eq!(none.status, 401);
    let fake = post_json(addr, "/api/editor/ops", &[("Authorization", "Bearer forged")], &body).await;
    assert_eq!(fake.status, 401);

    // An expired session is refused too.
    let token = state.editor.issue_token("Alex", 0);
    let session = state.editor.login(&token, 0).expect("login at epoch");
    let stale = post_json(addr, "/api/editor/ops", &[("Authorization", &bearer(&session.id))], &body).await;
    assert_eq!(stale.status, 401);

    let token = state.editor.issue_token("Alex", editor::now_secs());
    let session = login_http(addr, &token).await;
    let ok = post_json(addr, "/api/editor/ops", &[("Authorization", &bearer(&session))], &body).await;
    assert_eq!(ok.status, 200);
    let v: serde_json::Value = serde_json::from_slice(&ok.body).unwrap();
    assert_eq!(v["errors"], serde_json::json!([]));
}

#[tokio::test]
async fn editor_ops_apply_report_errors_and_protect_plugin_layers() {
    let dir = TempDir::new("ed-ops");
    let state = plugin_layer_state(&dir);
    let addr = spawn(router(state.clone())).await;
    let token = state.editor.issue_token("Alex", editor::now_secs());
    let session = login_http(addr, &token).await;

    let ops = serde_json::json!({ "ops": [
        { "op": "upsert_layer", "layer": { "id": "mine", "label": "Mine", "world": "world" } },
        { "op": "upsert_marker", "marker": { "id": "m1", "layer": "mine", "type": "point",
            "pos": {"x": 4.0, "z": 5.0}, "label": "Home" } },
        { "op": "upsert_marker", "marker": { "id": "bad", "layer": "plug", "type": "point",
            "pos": {"x": 0.0, "z": 0.0} } },
        { "op": "upsert_widget", "widget": { "id": "w", "title": null,
            "anchor": {"type": "screen", "corner": "top_left"}, "components": [] } }
    ]});
    let r = post_json(addr, "/api/editor/ops", &[("Authorization", &bearer(&session))], &ops).await;
    assert_eq!(r.status, 200);
    let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(v["rev"], 2);
    let errors = v["errors"].as_array().unwrap();
    assert_eq!(errors.iter().map(|e| e["index"].as_u64().unwrap()).collect::<Vec<_>>(), [2, 3]);
    assert!(errors[0]["message"].as_str().unwrap().contains("read-only"));

    // The new layer is editor-owned and editable; the plugin layer kept its marker.
    let snap = get(addr, "/api/markers/world", &[]).await;
    let snap: vibemap_markers::WorldMarkers = serde_json::from_slice(&snap.body).unwrap();
    let mine = snap.layers.iter().find(|l| l.id == "mine").expect("editor layer");
    assert_eq!(mine.owner.as_deref(), Some("editor"));
    assert!(mine.editable);
    assert_eq!(snap.markers.iter().filter(|m| m.layer == "plug").count(), 1);
    assert_eq!(snap.markers.iter().filter(|m| m.layer == "mine").count(), 1);
    assert!(state.take_markers_dirty(), "editor changes must be saved");
    assert!(!state.take_markers_dirty(), "take clears the flag");
}

#[tokio::test]
async fn editor_deltas_reach_live_feed() {
    let dir = TempDir::new("ed-sse");
    let state = state_with_tiles(&dir);
    let addr = spawn(router(state.clone())).await;
    let token = state.editor.issue_token("Alex", editor::now_secs());
    let session = login_http(addr, &token).await;

    let mut live = Conn::open(addr, "/api/live", &[]).await;
    read_sse_until(&mut live, "event: players").await;

    let ops = serde_json::json!({ "ops": [
        { "op": "upsert_layer", "layer": { "id": "sse_layer", "label": "Live", "world": "world" } }
    ]});
    let r = post_json(addr, "/api/editor/ops", &[("Authorization", &bearer(&session))], &ops).await;
    assert_eq!(r.status, 200);
    let seen = read_sse_until(&mut live, "event: markers").await;
    assert!(seen.contains("sse_layer"), "markers event missing the layer: {seen}");
    assert!(seen.contains("\"owner\":\"editor\""), "editor ownership not broadcast: {seen}");
}

#[tokio::test]
async fn editor_shows_and_hides_widgets() {
    let dir = TempDir::new("ed-widgets");
    let state = state_with_tiles(&dir);
    {
        let mut clock: vibemap_markers::Widget = serde_json::from_value(serde_json::json!({
            "id": "vibemap-clock-world", "title": "Time", "owner": "VibeMAP",
            "anchor": { "type": "screen", "corner": "top_right", "offset": [0, 0] }, "components": []
        }))
        .unwrap();
        let _ = state.markers.write().apply(vec![vibemap_markers::MarkerOp::UpsertWidget { widget: clock.clone() }]);
        clock.id = "shop".into();
        clock.owner = Some("Shop".into());
        let _ = state.markers.write().apply(vec![vibemap_markers::MarkerOp::UpsertWidget { widget: clock }]);
    }
    let addr = spawn(router(state.clone())).await;
    let public = |r: Resp| serde_json::from_slice::<serde_json::Value>(&r.body).unwrap();

    // Viewers see only the addon's widget; the built-in one starts hidden.
    let w = public(get(addr, "/api/widgets", &[]).await);
    assert_eq!(w.as_array().unwrap().len(), 1);
    assert_eq!(w[0]["id"], "shop");

    // The editor list needs a session and shows both.
    assert_eq!(get(addr, "/api/editor/widgets", &[]).await.status, 401);
    let body = serde_json::json!({ "id": "vibemap-clock-world", "visible": true });
    assert_eq!(post_json(addr, "/api/editor/widgets", &[], &body).await.status, 401);
    let token = state.editor.issue_token("Alex", editor::now_secs());
    let session = login_http(addr, &token).await;
    let auth = [("Authorization", bearer(&session))];
    let auth: Vec<(&str, &str)> = auth.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let list = public(get(addr, "/api/editor/widgets", &auth).await);
    assert_eq!(list.as_array().unwrap().len(), 2);

    // Showing the clock puts it on the public map; unknown ids are 404.
    let mut live = Conn::open(addr, "/api/live", &[]).await;
    read_sse_until(&mut live, "event: players").await;
    let r = post_json(addr, "/api/editor/widgets", &auth, &body).await;
    assert_eq!(r.status, 200);
    let seen = read_sse_until(&mut live, "event: widgets").await;
    assert!(seen.contains("vibemap-clock-world"), "{seen}");
    assert_eq!(public(get(addr, "/api/widgets", &[]).await).as_array().unwrap().len(), 2);
    let missing = serde_json::json!({ "id": "nope", "visible": true });
    assert_eq!(post_json(addr, "/api/editor/widgets", &auth, &missing).await.status, 404);
}

/// Calls the router in-process. A socket is not used here: when the server refuses a too-large body
/// it closes the connection with unread bytes, which Windows reports as a reset before the client
/// can read the 413.
#[tokio::test]
async fn editor_body_limit_is_4_mib() {
    use tower::ServiceExt;
    let dir = TempDir::new("ed-limit");
    let state = state_with_tiles(&dir);
    let token = state.editor.issue_token("Alex", editor::now_secs());
    let session = state.editor.login(&token, editor::now_secs()).expect("login").id;
    let post = |pad: usize| {
        let body = format!("{{\"ops\":[],\"pad\":\"{}\"}}", "x".repeat(pad));
        axum::http::Request::builder()
            .method("POST")
            .uri("/api/editor/ops")
            .header("content-type", "application/json")
            .header("authorization", bearer(&session))
            .body(axum::body::Body::from(body))
            .unwrap()
    };
    let app = router(state);
    let under = app.clone().oneshot(post(3 * 1024 * 1024)).await.unwrap();
    assert_eq!(under.status(), 200, "3 MiB body should be accepted");
    let over = app.oneshot(post(5 * 1024 * 1024)).await.unwrap();
    assert_eq!(over.status(), 413, "5 MiB body should be refused");
}

#[tokio::test]
async fn editor_sessions_survive_a_restart() {
    let dir = TempDir::new("ed-reload");
    let session_id = {
        let state = state_with_tiles(&dir);
        let token = state.editor.issue_token("Alex", editor::now_secs());
        state.editor.login(&token, editor::now_secs()).expect("login").id
    };
    assert!(dir.0.join("editor_sessions.json").is_file());
    assert!(!dir.0.join("editor_sessions.json.tmp").exists());

    // A fresh state on the same output directory, like a daemon restart.
    let state = AppState::new(dir.0.clone(), settings(), MarkerStore::new());
    let addr = spawn(router(state)).await;
    let me = get(addr, "/api/editor/me", &[("Authorization", &bearer(&session_id))]).await;
    assert_eq!(me.status, 200);
    let v: serde_json::Value = serde_json::from_slice(&me.body).unwrap();
    assert_eq!(v["player"], "Alex");
}

#[tokio::test]
async fn editor_expired_sessions_are_dropped_on_load() {
    let dir = TempDir::new("ed-prune");
    std::fs::create_dir_all(&dir.0).unwrap();
    let now = editor::now_secs();
    let doc = serde_json::json!([
        { "id": "old-session", "player": "Old", "expires_at": 1 },
        { "id": "live-session", "player": "Live", "expires_at": now + 3600 }
    ]);
    std::fs::write(dir.0.join("editor_sessions.json"), doc.to_string()).unwrap();

    let state = AppState::new(dir.0.clone(), settings(), MarkerStore::new());
    assert!(state.editor.session("old-session", now).is_none());
    assert_eq!(state.editor.session("live-session", now).unwrap().player, "Live");

    // Logging out removes the session from the file as well.
    assert!(state.editor.logout("live-session"));
    let text = std::fs::read_to_string(dir.0.join("editor_sessions.json")).unwrap();
    assert!(!text.contains("live-session"));
}

#[tokio::test]
async fn editor_unreadable_sessions_file_starts_empty() {
    let dir = TempDir::new("ed-corrupt");
    std::fs::create_dir_all(&dir.0).unwrap();
    std::fs::write(dir.0.join("editor_sessions.json"), "{not json").unwrap();
    let state = AppState::new(dir.0.clone(), settings(), MarkerStore::new());
    assert!(state.editor.session("anything", 0).is_none());
}
