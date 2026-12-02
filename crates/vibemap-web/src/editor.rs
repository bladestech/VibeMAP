//! Admin map editor (docs/EDITOR.md §2 and §3).
//!
//! - One-time login codes (`XXXX-XXXX-XXXX`, 60 random bits) are issued by the daemon
//!   (`editor_link` command) and are valid for 5 minutes by default (`web.editor-login-minutes`).
//!   Each works once. Failed logins are rate-limited server-wide, so codes cannot be guessed.
//! - A login exchanges the token for a bearer session that lasts 24 hours. Sessions are kept in
//!   memory and written to `<out>/editor_sessions.json`, so an admin stays logged in across a
//!   daemon restart. Only SHA-256 hashes of tokens and sessions are kept (in memory and on disk),
//!   so a leaked sessions file cannot be replayed.
//! - Secrets come from the OS CSPRNG (`getrandom`). They are compared in constant time and are
//!   never logged.

use crate::{Ctx, LiveEvent, static_export::write_atomic};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use vibemap_markers::MarkerOp;

/// Default lifetime of a one-time login code.
pub const TOKEN_TTL_SECS: u64 = 5 * 60;
/// Allowed range for a configured code lifetime.
pub const TOKEN_TTL_RANGE: std::ops::RangeInclusive<u64> = 60..=60 * 60;
/// Failed logins allowed per [`FAIL_WINDOW_SECS`], server-wide. Past that every login is refused
/// until the window ends: with 60-bit codes that live minutes, guessing is hopeless.
pub const MAX_FAILED_LOGINS: u32 = 30;
/// Length of the failed-login window.
pub const FAIL_WINDOW_SECS: u64 = 60;
/// Symbols in a login code (Crockford base32: no I, L, O or U).
pub const CODE_LEN: usize = 12;
const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Lifetime of a login session.
pub const SESSION_TTL_SECS: u64 = 24 * 60 * 60;
/// File name of the persisted sessions, inside the output directory.
pub const SESSIONS_FILE: &str = "editor_sessions.json";

/// Seconds since the Unix epoch.
pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// One token or session. Tokens use `used`; sessions never set it.
#[derive(Debug, Clone)]
struct Entry {
    /// SHA-256 of the secret; the secret itself is never stored.
    hash: [u8; 32],
    player: String,
    expires_at: u64,
    used: bool,
}

#[derive(Debug, Default)]
struct Inner {
    tokens: Vec<Entry>,
    sessions: Vec<Entry>,
    /// Start of the current failed-login window and the failures counted in it.
    fail_window: u64,
    failures: u32,
}

/// Why a login was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginError {
    /// Unknown, expired or already used code.
    Invalid,
    /// Too many failed logins recently; try again after the window.
    TooMany,
}

impl Inner {
    /// Drops expired and used tokens and expired sessions. Returns true if a session was dropped.
    fn prune(&mut self, now: u64) -> bool {
        let before = self.sessions.len();
        self.tokens.retain(|t| !t.used && t.expires_at > now);
        self.sessions.retain(|s| s.expires_at > now);
        self.sessions.len() != before
    }
}

/// A login session handed to the editor UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub player: String,
    pub expires_at: u64,
}

#[derive(Serialize, Deserialize)]
struct PersistedSession {
    /// Hex SHA-256 of the session id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hash: Option<String>,
    /// Pre-0.1 files stored the plaintext id; it is hashed on load and never written again.
    #[serde(default, skip_serializing)]
    id: Option<String>,
    player: String,
    expires_at: u64,
}

/// Editor token and session store. Lives in [`crate::AppState`].
pub struct EditorAuth {
    inner: Mutex<Inner>,
    /// Lifetime of new login codes, seconds.
    token_ttl: AtomicU64,
    /// Serialises writes of the sessions file so the newest snapshot always lands last.
    persist_lock: Mutex<()>,
    /// `None` = nothing is persisted (in-memory store).
    path: Option<PathBuf>,
}

impl Default for EditorAuth {
    fn default() -> Self {
        Self { inner: Mutex::new(Inner::default()), token_ttl: AtomicU64::new(TOKEN_TTL_SECS), persist_lock: Mutex::new(()), path: None }
    }
}

impl EditorAuth {
    /// Loads the persisted sessions from `out_dir`. A missing file means no sessions; an unreadable
    /// file is logged and treated as empty. Expired sessions are dropped.
    pub fn load(out_dir: &Path) -> Self {
        let path = out_dir.join(SESSIONS_FILE);
        let mut inner = Inner::default();
        match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Vec<PersistedSession>>(&bytes) {
                Ok(saved) => {
                    inner.sessions = saved
                        .into_iter()
                        .filter_map(|s| {
                            let hash = match (s.hash.as_deref(), s.id.as_deref()) {
                                (Some(h), _) => from_hex(h)?,
                                (None, Some(id)) => sha256(id),
                                (None, None) => return None,
                            };
                            Some(Entry { hash, player: s.player, expires_at: s.expires_at, used: false })
                        })
                        .collect();
                }
                Err(e) => {
                    tracing::warn!(path = %path.display(), error = %e, "editor sessions unreadable, all dropped");
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => tracing::warn!(path = %path.display(), error = %e, "editor sessions unreadable, all dropped"),
        }
        inner.prune(now_secs());
        Self { inner: Mutex::new(inner), token_ttl: AtomicU64::new(TOKEN_TTL_SECS), persist_lock: Mutex::new(()), path: Some(path) }
    }

    /// Sets the lifetime of codes issued from now on, clamped to [`TOKEN_TTL_RANGE`].
    pub fn set_token_ttl(&self, secs: u64) {
        let secs = secs.clamp(*TOKEN_TTL_RANGE.start(), *TOKEN_TTL_RANGE.end());
        self.token_ttl.store(secs, Ordering::Relaxed);
    }

    /// Lifetime of new login codes, seconds.
    #[inline]
    pub fn token_ttl(&self) -> u64 {
        self.token_ttl.load(Ordering::Relaxed)
    }

    /// Creates a one-time login code (`XXXX-XXXX-XXXX`) for `player`, valid for
    /// [`Self::token_ttl`] from `now`.
    pub fn issue_token(&self, player: &str, now: u64) -> String {
        let code = random_code();
        let pruned = {
            let mut inner = self.inner.lock();
            let pruned = inner.prune(now);
            inner.tokens.push(Entry {
                hash: sha256(&code),
                player: player.to_owned(),
                expires_at: now + self.token_ttl(),
                used: false,
            });
            pruned
        };
        if pruned {
            self.persist();
        }
        format!("{}-{}-{}", &code[..4], &code[4..8], &code[8..])
    }

    /// Exchanges a login code for a session. `None` when refused for any reason.
    pub fn login(&self, token: &str, now: u64) -> Option<Session> {
        self.try_login(token, now).ok()
    }

    /// Exchanges a login code for a session. Codes are matched case-insensitively, ignoring
    /// spaces and dashes, with O read as 0 and I or L as 1.
    pub fn try_login(&self, token: &str, now: u64) -> Result<Session, LoginError> {
        let session = {
            let mut inner = self.inner.lock();
            inner.prune(now);
            if now >= inner.fail_window + FAIL_WINDOW_SECS {
                inner.fail_window = now;
                inner.failures = 0;
            }
            if inner.failures >= MAX_FAILED_LOGINS {
                return Err(LoginError::TooMany);
            }
            let idx = normalize_code(token).and_then(|code| position_of(&inner.tokens, &code));
            let found = idx.map(|idx| {
                let entry = &mut inner.tokens[idx];
                let live = !entry.used && entry.expires_at > now;
                if live {
                    entry.used = true;
                }
                (entry.player.clone(), live)
            });
            let Some((player, true)) = found else {
                inner.failures += 1;
                return Err(LoginError::Invalid);
            };
            let id = random_token();
            let session = Entry {
                hash: sha256(&id),
                player: player.clone(),
                expires_at: now + SESSION_TTL_SECS,
                used: false,
            };
            let out = Session { id, player, expires_at: session.expires_at };
            inner.sessions.push(session);
            out
        };
        self.persist();
        Ok(session)
    }

    /// The live session for a bearer value, if any.
    pub fn session(&self, presented: &str, now: u64) -> Option<Session> {
        let inner = self.inner.lock();
        let idx = position_of(&inner.sessions, presented)?;
        let e = &inner.sessions[idx];
        (e.expires_at > now).then(|| Session { id: presented.to_owned(), player: e.player.clone(), expires_at: e.expires_at })
    }

    /// Ends a session. Returns whether one was removed.
    pub fn logout(&self, presented: &str) -> bool {
        let removed = {
            let mut inner = self.inner.lock();
            match position_of(&inner.sessions, presented) {
                Some(i) => {
                    inner.sessions.remove(i);
                    true
                }
                None => false,
            }
        };
        if removed {
            self.persist();
        }
        removed
    }

    /// Writes the live sessions to disk. Failures are logged; the in-memory store stays correct.
    fn persist(&self) {
        let Some(path) = &self.path else { return };
        let _guard = self.persist_lock.lock();
        let saved: Vec<PersistedSession> = self
            .inner
            .lock()
            .sessions
            .iter()
            .map(|s| PersistedSession { hash: Some(to_hex(&s.hash)), id: None, player: s.player.clone(), expires_at: s.expires_at })
            .collect();
        let result = serde_json::to_vec(&saved)
            .map_err(io::Error::other)
            .and_then(|bytes| {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                write_atomic(path, &bytes)
            });
        if let Err(e) = result {
            tracing::error!(path = %path.display(), error = %e, "saving editor sessions failed");
        }
    }
}

/// Index of the entry whose id equals `presented`. Every entry is compared, so the time taken does
/// not depend on where a match sits.
fn position_of(entries: &[Entry], presented: &str) -> Option<usize> {
    let want = sha256(presented);
    let mut found = None;
    for (i, e) in entries.iter().enumerate() {
        if ct_eq(&e.hash, &want) {
            found = Some(i);
        }
    }
    found
}

/// Equality without an early exit on the first differing byte. Lengths are not secret here.
pub(crate) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn sha256(s: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(s.as_bytes()).into()
}

fn to_hex(b: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(64);
    for &x in b {
        s.push(char::from(HEX[usize::from(x >> 4)]));
        s.push(char::from(HEX[usize::from(x & 15)]));
    }
    s
}

fn from_hex(s: &str) -> Option<[u8; 32]> {
    let s = s.as_bytes();
    if s.len() != 64 {
        return None;
    }
    let nib = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = (nib(s[2 * i])? << 4) | nib(s[2 * i + 1])?;
    }
    Some(out)
}

/// [`CODE_LEN`] random Crockford base32 symbols (60 bits), without dashes.
fn random_code() -> String {
    let mut bytes = [0u8; CODE_LEN];
    getrandom::fill(&mut bytes).expect("OS random source unavailable");
    // 256 is a multiple of 32, so masking keeps every symbol equally likely.
    bytes.iter().map(|b| char::from(CODE_ALPHABET[usize::from(b & 31)])).collect()
}

/// The canonical form of a typed code: uppercase, no spaces or dashes, O as 0, I and L as 1.
/// `None` unless exactly [`CODE_LEN`] valid symbols remain.
pub fn normalize_code(input: &str) -> Option<String> {
    let mut out = String::with_capacity(CODE_LEN);
    for c in input.chars() {
        let c = match c.to_ascii_uppercase() {
            ' ' | '-' | '\t' => continue,
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if !c.is_ascii() || !CODE_ALPHABET.contains(&(c as u8)) || out.len() == CODE_LEN {
            return None;
        }
        out.push(c);
    }
    (out.len() == CODE_LEN).then_some(out)
}

/// 32 random bytes as unpadded base64url (43 characters).
fn random_token() -> String {
    let mut bytes = [0u8; 32];
    // An OS without a random source cannot run the editor safely at all.
    getrandom::fill(&mut bytes).expect("OS random source unavailable");
    base64url(&bytes)
}

const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// RFC 4648 base64url without padding.
pub(crate) fn base64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
    for chunk in bytes.chunks(3) {
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let n = (u32::from(chunk[0]) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        // A chunk of k bytes yields k + 1 symbols.
        for i in 0..=chunk.len() {
            let idx = (n >> (18 - 6 * i)) & 0x3f;
            out.push(char::from(B64URL[idx as usize]));
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// HTTP handlers (routes are mounted in lib.rs)
// ---------------------------------------------------------------------------------------------

#[derive(Deserialize)]
pub(crate) struct LoginBody {
    token: String,
}

#[derive(Serialize)]
struct LoginReply {
    session: String,
    player: String,
    expires_at: u64,
}

#[derive(Serialize)]
struct MeReply {
    player: String,
    expires_at: u64,
}

#[derive(Deserialize)]
pub(crate) struct OpsBody {
    ops: Vec<MarkerOp>,
}

#[derive(Serialize)]
struct OpsReply {
    rev: u64,
    errors: Vec<OpError>,
}

#[derive(Serialize)]
struct OpError {
    index: usize,
    message: String,
}

fn error_reply(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

/// The bearer value of an `Authorization: Bearer <session>` header.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

fn session_of(ctx: &Ctx, headers: &HeaderMap) -> Option<Session> {
    ctx.app.editor.session(bearer(headers)?, now_secs())
}

fn not_logged_in() -> Response {
    error_reply(StatusCode::UNAUTHORIZED, "not logged in")
}

/// `POST api/editor/login {token}` → `{session, player, expires_at}`.
pub(crate) async fn login_handler(State(ctx): State<Ctx>, Json(body): Json<LoginBody>) -> Response {
    match ctx.app.editor.try_login(&body.token, now_secs()) {
        Ok(s) => {
            tracing::info!(player = %s.player, "editor login");
            Json(LoginReply { session: s.id, player: s.player, expires_at: s.expires_at }).into_response()
        }
        Err(LoginError::Invalid) => {
            tracing::warn!("editor login refused (unknown, expired or used code)");
            error_reply(StatusCode::UNAUTHORIZED, "invalid or expired login code")
        }
        Err(LoginError::TooMany) => {
            tracing::warn!("editor login refused (too many failed logins)");
            error_reply(StatusCode::TOO_MANY_REQUESTS, "too many failed logins, try again in a minute")
        }
    }
}

/// `GET api/editor/me` → `{player, expires_at}`.
pub(crate) async fn me_handler(State(ctx): State<Ctx>, headers: HeaderMap) -> Response {
    match session_of(&ctx, &headers) {
        Some(s) => Json(MeReply { player: s.player, expires_at: s.expires_at }).into_response(),
        None => not_logged_in(),
    }
}

/// `POST api/editor/logout` → 204. Always succeeds, so a stale session cannot be probed.
pub(crate) async fn logout_handler(State(ctx): State<Ctx>, headers: HeaderMap) -> StatusCode {
    if let Some(token) = bearer(&headers) {
        ctx.app.editor.logout(token);
    }
    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
pub(crate) struct VisibilityBody {
    id: String,
    visible: bool,
}

/// `GET api/editor/widgets` → `[{id, title, owner, visible}]`: every widget, shown or hidden.
pub(crate) async fn widgets_handler(State(ctx): State<Ctx>, headers: HeaderMap) -> Response {
    if session_of(&ctx, &headers).is_none() {
        return not_logged_in();
    }
    Json(ctx.app.markers.read().widget_infos()).into_response()
}

/// `POST api/editor/widgets {id, visible}` → `{id, visible}`. Shows or hides a widget on the
/// public map; the choice is saved with the markers.
pub(crate) async fn widget_visibility_handler(
    State(ctx): State<Ctx>,
    headers: HeaderMap,
    Json(body): Json<VisibilityBody>,
) -> Response {
    let Some(session) = session_of(&ctx, &headers) else { return not_logged_in() };
    let result = ctx.app.markers.write().set_widget_visible(&body.id, body.visible);
    match result {
        Ok(delta) => {
            if let Some(delta) = delta {
                ctx.app.publish(LiveEvent::Widgets(delta));
            }
            ctx.app.mark_markers_dirty();
            tracing::info!("editor {} {} widget {}", session.player, if body.visible { "showed" } else { "hid" }, body.id);
            Json(json!({ "id": body.id, "visible": body.visible })).into_response()
        }
        Err(e) => error_reply(StatusCode::NOT_FOUND, &e.to_string()),
    }
}

/// `POST api/editor/ops {ops}` → `{rev, errors: [{index, message}]}`.
pub(crate) async fn ops_handler(State(ctx): State<Ctx>, headers: HeaderMap, Json(body): Json<OpsBody>) -> Response {
    let Some(session) = session_of(&ctx, &headers) else { return not_logged_in() };
    let submitted = body.ops.len();
    let (deltas, errors, rev) = {
        let mut store = ctx.app.markers.write();
        let (deltas, errors) = store.apply_editor(body.ops);
        (deltas, errors, store.rev())
    };
    let changed = !deltas.is_empty();
    for delta in deltas {
        if delta.world.is_some() {
            ctx.app.publish(LiveEvent::Markers(delta));
        } else {
            ctx.app.publish(LiveEvent::Widgets(delta));
        }
    }
    if changed {
        ctx.app.mark_markers_dirty();
    }
    tracing::info!(
        "editor {} applied {} ops ({} rejected)",
        session.player,
        submitted - errors.len(),
        errors.len()
    );
    let errors = errors
        .into_iter()
        .map(|(index, e)| OpError { index, message: e.to_string() })
        .collect();
    Json(OpsReply { rev, errors }).into_response()
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn base64url_matches_rfc4648_vectors() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(b"foob"), "Zm9vYg");
        assert_eq!(base64url(b"fooba"), "Zm9vYmE");
        assert_eq!(base64url(b"foobar"), "Zm9vYmFy");
        // Bytes that are "+/" in standard base64 are "-_" in the URL alphabet.
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn random_tokens_are_long_unique_and_url_safe() {
        let a = random_token();
        let b = random_token();
        assert_eq!(a.len(), 43);
        assert_ne!(a, b);
        assert!(a.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'));
    }

    #[test]
    fn constant_time_equality() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
        assert!(!ct_eq(b"", b"a"));
        assert!(ct_eq(b"", b""));
    }

    #[test]
    fn tokens_are_single_use_and_expire() {
        let auth = EditorAuth::default();
        let now = 1_000;
        let t = auth.issue_token("Alex", now);
        assert!(auth.login("nope", now).is_none());
        assert!(auth.login(&t, now + TOKEN_TTL_SECS).is_none(), "token expired at its deadline");
        let t2 = auth.issue_token("Alex", now);
        let s = auth.login(&t2, now).expect("first use succeeds");
        assert_eq!(s.player, "Alex");
        assert_eq!(s.expires_at, now + SESSION_TTL_SECS);
        assert!(auth.login(&t2, now).is_none(), "second use fails");
    }

    #[test]
    fn codes_are_formatted_and_typed_forgivingly() {
        let auth = EditorAuth::default();
        let code = auth.issue_token("Alex", 0);
        assert_eq!(code.len(), CODE_LEN + 2);
        assert_eq!(code.as_bytes()[4], b'-');
        assert_eq!(code.as_bytes()[9], b'-');
        assert!(code.bytes().all(|c| c == b'-' || CODE_ALPHABET.contains(&c)));
        // Lowercase, spaces and no dashes all work.
        let typed = format!(" {} ", code.replace('-', " ").to_lowercase());
        assert_eq!(auth.login(&typed, 0).map(|s| s.player), Some("Alex".to_owned()));

        assert_eq!(normalize_code("oil0-abcd-efgh").as_deref(), Some("0110ABCDEFGH"));
        assert_eq!(normalize_code("ABCD-EFGH-JKM"), None, "too short");
        assert_eq!(normalize_code("ABCD-EFGH-JKMNP"), None, "too long");
        assert_eq!(normalize_code("ABCD-EFGH-JKMU"), None, "U is not a symbol");
        assert_eq!(normalize_code("ABCD-EFGH-JKMé"), None);
        assert_eq!(normalize_code(""), None);
    }

    #[test]
    fn code_lifetime_is_configurable_and_clamped() {
        let auth = EditorAuth::default();
        assert_eq!(auth.token_ttl(), 5 * 60);
        auth.set_token_ttl(120);
        let t = auth.issue_token("Alex", 0);
        assert!(auth.login(&t, 120).is_none(), "expired after 2 minutes");
        auth.set_token_ttl(1);
        assert_eq!(auth.token_ttl(), 60);
        auth.set_token_ttl(u64::MAX);
        assert_eq!(auth.token_ttl(), 3600);
    }

    #[test]
    fn failed_logins_are_rate_limited() {
        let auth = EditorAuth::default();
        let good = auth.issue_token("Alex", 0);
        for _ in 0..MAX_FAILED_LOGINS {
            assert_eq!(auth.try_login("0000-0000-0000", 10), Err(LoginError::Invalid));
        }
        // Over the limit even a valid code is refused, and is not used up.
        assert_eq!(auth.try_login(&good, 20), Err(LoginError::TooMany));
        assert_eq!(auth.try_login("garbage", 20), Err(LoginError::TooMany));
        // The next window accepts it again.
        assert!(auth.try_login(&good, FAIL_WINDOW_SECS).is_ok());
    }

    #[test]
    fn sessions_expire_and_logout_removes_them() {
        let auth = EditorAuth::default();
        let t = auth.issue_token("Bo", 0);
        let s = auth.login(&t, 0).unwrap();
        assert!(auth.session(&s.id, SESSION_TTL_SECS - 1).is_some());
        assert!(auth.session(&s.id, SESSION_TTL_SECS).is_none());
        assert!(auth.session("bogus", 0).is_none());

        let t = auth.issue_token("Bo", 0);
        let s = auth.login(&t, 0).unwrap();
        assert!(auth.logout(&s.id));
        assert!(auth.session(&s.id, 0).is_none());
        assert!(!auth.logout(&s.id));
    }

    #[test]
    fn sessions_are_persisted_as_hashes_and_legacy_files_migrate() {
        let dir = std::env::temp_dir().join(format!("vibemap-editor-{}", random_token()));
        std::fs::create_dir_all(&dir).unwrap();
        let now = now_secs();
        let auth = EditorAuth::load(&dir);
        let t = auth.issue_token("Cy", now);
        let s = auth.login(&t, now).unwrap();
        let file = std::fs::read_to_string(dir.join(SESSIONS_FILE)).unwrap();
        assert!(!file.contains(&s.id), "plaintext session id must not be written");
        assert!(file.contains(&to_hex(&sha256(&s.id))));
        // A restart still accepts the session.
        let again = EditorAuth::load(&dir);
        assert_eq!(again.session(&s.id, now).map(|x| x.player), Some("Cy".to_owned()));

        // Old plaintext format is hashed on load and rewritten without the id.
        let legacy = format!(r#"[{{"id":"legacy-secret","player":"Old","expires_at":{}}}]"#, now + 60);
        std::fs::write(dir.join(SESSIONS_FILE), legacy).unwrap();
        let migrated = EditorAuth::load(&dir);
        assert!(migrated.session("legacy-secret", now).is_some());
        assert!(migrated.logout("legacy-secret"));
        let file = std::fs::read_to_string(dir.join(SESSIONS_FILE)).unwrap();
        assert!(!file.contains("legacy-secret"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hex_roundtrip_and_rejects_garbage() {
        let h = sha256("x");
        assert_eq!(from_hex(&to_hex(&h)), Some(h));
        assert_eq!(from_hex("zz"), None);
        assert_eq!(from_hex(&"g".repeat(64)), None);
    }

    #[test]
    fn bearer_header_parsing() {
        let mut h = HeaderMap::new();
        assert_eq!(bearer(&h), None);
        h.insert(header::AUTHORIZATION, "Bearer abc".parse().unwrap());
        assert_eq!(bearer(&h), Some("abc"));
        h.insert(header::AUTHORIZATION, "bearer   xyz ".parse().unwrap());
        assert_eq!(bearer(&h), Some("xyz"));
        h.insert(header::AUTHORIZATION, "Basic abc".parse().unwrap());
        assert_eq!(bearer(&h), None);
        h.insert(header::AUTHORIZATION, "Bearer ".parse().unwrap());
        assert_eq!(bearer(&h), None);
    }
}
