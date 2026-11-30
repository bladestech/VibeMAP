//! Static mode: write JSON snapshots next to the tiles so any static web server can host the map.
//! Files: `settings.json`, `markers/<world>.json`, `widgets.json`, `players.json`.
//! All writes are atomic (tmp + rename).

use crate::AppState;

/// Write settings, markers and widgets.
pub fn write_all(state: &AppState) -> std::io::Result<()> { todo!() }
/// Write players.json only (called every second).
pub fn write_players(state: &AppState) -> std::io::Result<()> { todo!() }
