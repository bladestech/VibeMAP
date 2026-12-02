//! Static mode: write JSON snapshots next to the tiles so any static web server can host the map.
//! Files: `settings.json`, `markers/<world>.json`, `widgets.json`, `players.json`.
//! All writes are atomic (tmp + rename).

use crate::AppState;
use std::io;
use std::path::Path;
use std::time::Duration;

/// Write settings, markers and widgets.
pub fn write_all(state: &AppState) -> io::Result<()> {
    let mut settings = state.settings.read().clone();
    // Validate every world name before touching the disk: they become file names.
    if let Some(bad) = settings.worlds.iter().find(|w| !crate::valid_world(&w.name)) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("invalid world name {:?}", bad.name)));
    }
    // The editor API needs the daemon; a static host has no such endpoints.
    settings.editor = false;
    let out = &state.out_dir;
    std::fs::create_dir_all(out)?;
    write_json_atomic(&out.join("settings.json"), &settings)?;

    std::fs::create_dir_all(out.join("markers"))?;
    for world in &settings.worlds {
        let snapshot = state.markers.read().world_snapshot(&world.name);
        write_json_atomic(&out.join("markers").join(format!("{}.json", world.name)), &snapshot)?;
    }

    let widgets = state.markers.read().public_widgets();
    write_json_atomic(&out.join("widgets.json"), &widgets)?;
    write_players(state)
}

/// Write players.json only (called every second).
pub fn write_players(state: &AppState) -> io::Result<()> {
    std::fs::create_dir_all(&state.out_dir)?;
    let players = state.players.read().clone();
    write_json_atomic(&state.out_dir.join("players.json"), &players)
}

fn write_json_atomic<T: serde::Serialize + ?Sized>(path: &Path, value: &T) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    write_atomic(path, &bytes)
}

/// Write to `<path>.tmp` then rename over `path`. Windows refuses to rename over a file that is
/// momentarily open (e.g. by a static host), so on failure remove the target and retry a few times.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp_name = path.as_os_str().to_owned();
    tmp_name.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp_name);

    std::fs::write(&tmp, bytes)?;
    let mut result = std::fs::rename(&tmp, path);
    for _ in 0..3 {
        if result.is_ok() {
            break;
        }
        let _ = std::fs::remove_file(path);
        std::thread::sleep(Duration::from_millis(20));
        result = std::fs::rename(&tmp, path);
    }
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}
