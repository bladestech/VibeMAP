# Security policy

## Reporting a vulnerability

Please report security problems privately through GitHub's
[private vulnerability reporting](https://github.com/bladestech/VibeMAP/security/advisories/new)
rather than a public issue. Include steps to reproduce and the version you tested. You should get
a first reply within a week.

## Supported versions

Only the latest release gets fixes while the project is at 0.x.

## Threat model in short

- **Public map viewers** are untrusted. They can read tiles, settings, markers, widgets and live
  player positions, nothing else. Paths are validated, request bodies are capped at 4 MiB and
  concurrent live streams are capped.
- **Editors** log in at `<map>/editor` with a one-time code from `/vibemap editor` (players with
  `vibemap.editor`, or the console). A code has 60 random bits, works once and expires after 5
  minutes (`web.editor-login-minutes`); it becomes a 24-hour session. Failed logins are limited to
  30 a minute server-wide. Editors can
  change only editor-owned layers, never plugin layers; for widgets they only choose which ones
  visitors see. Codes and sessions are stored only as SHA-256 hashes (`editor_sessions.json`). Console output, and so the server log, does show
  codes from `/vibemap editor` run there; they are useless once used or expired.
- **Server plugins** using the module API and the server's own world files are trusted.

## Deployment advice

- Serve the map over **HTTPS** through a reverse proxy if the editor is used. Sessions are bearer
  tokens; plain HTTP exposes them to anyone on the network path.
- Apart from failed editor logins, the daemon has no built-in rate limiting or slow-client
  timeouts. On a busy public server, put
  it behind nginx/Caddy, or use `web.mode: static` and serve the files from a web server or CDN.
- Hide players who shouldn't be tracked with the `vibemap.hidden` permission.
