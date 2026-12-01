//! `vibemap serve`: serve an existing output directory. Settings are rebuilt from `settings.json`
//! (if present) and the tile directories; markers come from `markers.json`.

use crate::cli::ServeArgs;
use crate::engine::lod0_bounds;
use anyhow::{Context, Result};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use vibemap_markers::MarkerStore;
use vibemap_web::{AppState, Settings, WebConfig, WorldInfo, serve};

const DEFAULT_MAX_LOD: u32 = 6;
const TILE_SIZE: u32 = 512;

pub async fn run(args: ServeArgs) -> Result<()> {
    let bind = args.bind.parse().with_context(|| format!("bad --bind {}", args.bind))?;
    let settings = build_settings(&args.out);
    let markers = MarkerStore::load(&args.out.join("markers.json")).context("loading markers.json")?;
    let app = AppState::new(args.out.clone(), settings, markers);
    tracing::info!(out = %args.out.display(), "serving at http://{bind}/");
    serve(app, WebConfig { bind, cors_any: false }, async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await
}

/// Worlds are the union of `settings.json` entries and tile directories. Tile bounds are always
/// rescanned from disk.
fn build_settings(out: &Path) -> Settings {
    let base: Option<Settings> = match fs::read(out.join("settings.json")) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(s) => Some(s),
            Err(e) => {
                tracing::warn!(error = %e, "settings.json unreadable, rebuilding from tiles");
                None
            }
        },
        Err(_) => None,
    };

    let mut names: BTreeSet<String> = base.iter().flat_map(|s| s.worlds.iter().map(|w| w.name.clone())).collect();
    if let Ok(entries) = fs::read_dir(out.join("tiles")) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir())
                && let Some(name) = entry.file_name().to_str()
            {
                names.insert(name.to_owned());
            }
        }
    }

    let worlds = names
        .into_iter()
        .map(|name| {
            let prior = base.as_ref().and_then(|s| s.worlds.iter().find(|w| w.name == name));
            WorldInfo {
                dimension: prior.map_or_else(|| "minecraft:overworld".to_owned(), |w| w.dimension.clone()),
                spawn: prior.map_or([0, 0, 0], |w| w.spawn),
                tile_bounds: lod0_bounds(out, &name),
                min_y: prior.map_or(-64, |w| w.min_y),
                name,
            }
        })
        .collect();

    let format = match &base {
        Some(s) => s.format.clone(),
        None => newest_tile_format(out).unwrap_or("webp").to_owned(),
    };
    Settings {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        tile_size: TILE_SIZE,
        max_lod: base.as_ref().map_or(DEFAULT_MAX_LOD, |s| s.max_lod),
        format,
        worlds,
        heights: base.as_ref().map_or_else(|| has_height_tiles(out), |s| s.heights),
        ui: base.map_or(serde_json::Value::Null, |s| s.ui),
        // No daemon here to issue editor login tokens.
        editor: false,
    }
}

/// True if any lod-0 height tile exists under `out/tiles/*/0/`.
fn has_height_tiles(out: &Path) -> bool {
    let Ok(worlds) = std::fs::read_dir(out.join("tiles")) else { return false };
    worlds.flatten().any(|w| {
        std::fs::read_dir(w.path().join("0"))
            .map(|it| it.flatten().any(|f| f.file_name().to_string_lossy().ends_with(".h.png")))
            .unwrap_or(false)
    })
}

/// Format ("webp" or "png") of the most recently written lod-0 colour tile, so a folder
/// holding leftovers of both formats serves what the last render produced. Height tiles
/// (`.h.png`) are not colour tiles and are ignored: counting them made every folder with
/// 3D heights look like a PNG render.
fn newest_tile_format(out: &Path) -> Option<&'static str> {
    let worlds = fs::read_dir(out.join("tiles")).ok()?;
    let mut best: Option<(std::time::SystemTime, &'static str)> = None;
    for w in worlds.flatten() {
        let Ok(tiles) = fs::read_dir(w.path().join("0")) else { continue };
        for t in tiles.flatten() {
            let name = t.file_name();
            let Some(name) = name.to_str() else { continue };
            let fmt = if name.ends_with(".webp") {
                "webp"
            } else if name.ends_with(".png") && !name.ends_with(".h.png") {
                "png"
            } else {
                continue;
            };
            let mtime = t.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            if best.is_none_or(|(b, _)| mtime > b) {
                best = Some((mtime, fmt));
            }
        }
    }
    best.map(|(_, f)| f)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("vibemap-serve-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("tiles/world/0")).unwrap();
        d
    }

    #[test]
    fn height_tiles_do_not_make_a_webp_render_look_like_png() {
        let d = tmp("heights");
        fs::write(d.join("tiles/world/0/0_0.webp"), b"x").unwrap();
        fs::write(d.join("tiles/world/0/0_0.h.png"), b"x").unwrap();
        assert_eq!(newest_tile_format(&d), Some("webp"));
        assert_eq!(build_settings(&d).format, "webp");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn mixed_formats_follow_the_newest_colour_tile() {
        let d = tmp("mixed");
        fs::write(d.join("tiles/world/0/0_0.png"), b"old").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::write(d.join("tiles/world/0/1_0.webp"), b"new").unwrap();
        assert_eq!(newest_tile_format(&d), Some("webp"));
        let _ = fs::remove_dir_all(&d);
        let e = tmp("empty");
        assert_eq!(newest_tile_format(&e), None);
        let _ = fs::remove_dir_all(&e);
    }
}
