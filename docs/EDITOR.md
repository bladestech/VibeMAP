# Admin map editor: contract

Admins draw nested layers (e.g. **Countries → Counties**), areas, lines and custom markers directly
in the web UI. Edits are saved on the server, broadcast live to all viewers, and persist across restarts.

## 1. Data model changes (`vibemap-markers`)

- `Layer` gains:
  - `parent: Option<Id>` (default `None`). Nested layers: a layer may have a parent layer in the
    **same world**. Cycles are rejected. Removing a layer removes its descendants (and their markers).
    `RemoveOwner` likewise cascades.
  - `editable: bool` (default `false`). Layers created through the editor are `editable = true`
    and `owner = "editor"`. The editor can only modify layers/markers where `owner == "editor"`.
    Plugin-owned layers are read-only in the editor (but editor layers may be children of them).
- Visibility semantics (UI): a layer is shown only if it **and all its ancestors** are toggled on.
- `Marker.style` is unchanged. Editor markers additionally may set `label` and a `popup`.

## 2. Authentication

No passwords. The flow:
1. Admin runs `/vibemap editor` in game (permission `vibemap.editor`). The plugin sends
   `{"t":"command","id":N,"cmd":"editor_link","args":{"player":"<name>","uuid":"<uuid>"}}`.
2. The daemon creates a **one-time login token** (32 random bytes, base64url, valid 10 minutes,
   single use) and replies `{"t":"reply","id":N,"ok":true,"message":"<public_url>#editor=<token>"}`.
   The plugin shows it to the player as a clickable chat link. `public_url` comes from the
   plugin config `web.public-url` (sent in `hello.web.public_url`, optional; fallback to the
   `ready` URL).
3. The UI reads `#editor=<token>` from the URL hash (and immediately removes it from the address bar
   with `history.replaceState`), then calls `POST api/editor/login {"token": "..."}` and receives
   `{"session": "<opaque>", "player": "<name>", "expires_at": <unix secs>}` (session lifetime 24 h,
   stored server-side in memory + persisted to `<out>/editor_sessions.json` so restarts don't
   log admins out). The UI keeps the session in `sessionStorage` and sends
   `Authorization: Bearer <session>` on editor calls.

Tokens are random, compared in constant time, and never logged.

## 3. HTTP API (`vibemap-web`)

All bodies JSON. Limit request bodies to 4 MiB. Editor endpoints require a valid session
(401 otherwise). Only available when the server runs (not in static hosting mode).

| Method | Path | Body → Response |
|---|---|---|
| POST | `api/editor/login` | `{token}` → `{session, player, expires_at}`; 401 on bad/expired/used token |
| GET  | `api/editor/me` | → `{player, expires_at}` |
| POST | `api/editor/logout` | → 204 |
| POST | `api/editor/ops` | `{ops: [MarkerOp…]}` → `{rev, errors: [{index, message}]}` |

`api/editor/ops` accepts the normal `MarkerOp` JSON (ARCHITECTURE §4.6) with these rules:
- `upsert_layer`: forces `owner = "editor"`, `editable = true`. Fails if a non-editor layer with
  that id exists.
- `upsert_marker` / `remove_marker` / `set_markers`: target layer must be an editor layer.
- `remove_layer`: editor layers only (cascades to children, which must also be editor layers;
  otherwise the op fails).
- widgets and `remove_owner` are rejected.
- Successful ops are applied to the shared `MarkerStore`, broadcast over SSE exactly like plugin
  ops (`markers` events), and saved to `markers.json` (debounced).
- Each op is attributed: the daemon logs `editor <player> applied N ops` at info level.

`GET api/settings` gains `"editor": true` when the editor API is available.

## 4. Protocol additions (plugin ⇄ daemon)

- `CommandKind::EditorLink` (`"editor_link"`), args `{player, uuid}` → reply message is the URL.
- `hello.web.public_url: Option<String>`.
- Daemon → plugin: `{"t":"log","level":"info","msg":"editor <player> applied N ops"}` is enough.

## 5. UI (built by Qwen)

See `web/BRIEF2.md`.
