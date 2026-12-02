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

The editor lives on its own page, `<map>/editor`. The public map has no editor and no Edit
button (the demo build keeps it on the map so visitors can try it). No passwords. The flow:
1. Admin runs `/vibemap editor` in game, or `/vibemap editor [name]` from the console, where
   `name` (default `Console`) is who edits are credited to (permission `vibemap.editor`). The
   plugin sends `{"t":"command","id":N,"cmd":"editor_link","args":{"player":"<name>","uuid":"<uuid>"}}`
   (`uuid` only for players).
2. The daemon creates a **one-time login code**: 12 Crockford base32 symbols (60 random bits),
   shown as `XXXX-XXXX-XXXX`, single use, valid `web.editor-login-minutes` (default 5, 1-60;
   sent as `hello.web.editor_login_minutes`). It replies with the JSON string
   `{"url":"<public_url>/editor#login=<code>","code":"<code>","minutes":5}` as the message.
   Players get a clickable link plus the code (click to copy); the console gets the code and the
   page to enter it on. `public_url` comes from `web.public-url` (sent in
   `hello.web.public_url`, optional; fallback to the `ready` URL).
3. On the editor page the UI takes `#login=<code>` from the URL hash (removing it from the address
   bar with `history.replaceState`), or shows a login dialog where the code can be typed: case,
   spaces and dashes don't matter, O reads as 0 and I or L as 1. It calls
   `POST api/editor/login {"token": "<code>"}` and receives
   `{"session": "<opaque>", "player": "<name>", "expires_at": <unix secs>}` (session lifetime 24 h,
   stored server-side in memory + persisted to `<out>/editor_sessions.json` so restarts don't
   log admins out). The UI keeps the session in `sessionStorage` and sends
   `Authorization: Bearer <session>` on editor calls.

Codes and sessions are random, compared in constant time, and never logged by the daemon (the
console output of `/vibemap editor` does land in the server log, which is why codes are single use
and short-lived). Failed logins are limited server-wide to 30 a minute; past that every login gets
429 until the minute is over.

## 3. HTTP API (`vibemap-web`)

All bodies JSON. Limit request bodies to 4 MiB. Editor endpoints require a valid session
(401 otherwise). Only available when the server runs (not in static hosting mode).

| Method | Path | Body → Response |
|---|---|---|
| POST | `api/editor/login` | `{token}` → `{session, player, expires_at}`; 401 on a bad, expired or used code; 429 after too many failed logins |
| GET  | `api/editor/me` | → `{player, expires_at}` |
| POST | `api/editor/logout` | → 204 |
| POST | `api/editor/ops` | `{ops: [MarkerOp…]}` → `{rev, errors: [{index, message}]}` |

`api/editor/ops` accepts the normal `MarkerOp` JSON (ARCHITECTURE §4.6) with these rules:
- `upsert_layer`: forces `owner = "editor"`, `editable = true`. Fails if a non-editor layer with
  that id exists.
- `upsert_marker` / `remove_marker` / `set_markers`: target layer must be an editor layer.
- `remove_layer`: editor layers only (cascades to children, which must also be editor layers;
  otherwise the op fails).
- widget ops and `remove_owner` are rejected: editors don't create or change widgets, they choose
  which ones are shown (below).
- Successful ops are applied to the shared `MarkerStore`, broadcast over SSE exactly like plugin
  ops (`markers` events), and saved to `markers.json` (debounced).
- Each op is attributed: the daemon logs `editor <player> applied N ops` at info level.

`GET api/settings` gains `"editor": true` when the editor API is available.

### Widget visibility

| Method | Path | Body → Response |
|---|---|---|
| GET  | `api/editor/widgets` | → `[{id, title, owner, visible}]`, every widget, shown or hidden |
| POST | `api/editor/widgets` | `{id, visible}` → `{id, visible}`; 404 for an unknown widget |

Built-in widgets (owner `VibeMAP`: the clock and weather) start hidden; widgets from other
plugins start shown. Hidden widgets stay in the store and keep updating but are left out of
`api/widgets`, `widgets` SSE events and the static export. Turning one on sends it to viewers at
once (a `widgets` event); turning it off removes it. Choices are saved in `markers.json` and kept
for widgets that come and go (a world unloading, a plugin reloading). The editor toolbar's
Widgets button lists them with a switch each.

## 4. Protocol additions (plugin ⇄ daemon)

- `CommandKind::EditorLink` (`"editor_link"`), args `{player, uuid?}` → the reply message is the
  JSON string `{"url", "code", "minutes"}` (§2).
- `hello.web.public_url: Option<String>`, `hello.web.editor_login_minutes: Option<u32>`.
- Daemon → plugin: `{"t":"log","level":"info","msg":"editor <player> applied N ops"}` is enough.

## 5. UI

The editor UI was first built by Qwen from [docs/ui-briefs/BRIEF2.md](ui-briefs/BRIEF2.md) (a
historical brief: its `#editor=` login is gone). Today it lives in `web/src/editor.ts` (state and
API calls) and `web/src/editui.ts` (toolbar, login, layer manager, Widgets panel, property sheet).
