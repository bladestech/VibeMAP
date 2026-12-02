//! Region directory resolution (ARCHITECTURE.md §3).

use anyhow::{Result, bail};
use std::path::{Path, PathBuf};

/// Split `"ns:key"` into namespace and key. A bare name is taken as `minecraft:<name>`.
pub fn split_dimension(dimension: &str) -> (&str, &str) {
    match dimension.split_once(':') {
        Some((ns, key)) => (ns, key),
        None => ("minecraft", dimension),
    }
}

/// Highest Y rendered for a dimension, for dimensions whose roof would otherwise hide
/// everything: the Nether's bedrock roof tops out at 127. None = render from the surface.
pub fn dimension_ceiling(dimension: &str) -> Option<i32> {
    match split_dimension(dimension) {
        ("minecraft", "the_nether") => Some(127),
        _ => None,
    }
}

/// Probe order: `dimensions/<ns>/<key>/region`, then the legacy per-world folders.
pub fn candidate_region_dirs(world: &Path, dimension: &str) -> Vec<PathBuf> {
    let (ns, key) = split_dimension(dimension);
    let mut out = vec![world.join("dimensions").join(ns).join(key).join("region")];
    if ns == "minecraft" {
        let legacy: &[&str] = match key {
            "overworld" => &["region"],
            "the_nether" => &["DIM-1", "region"],
            "the_end" => &["DIM1", "region"],
            _ => &[],
        };
        if !legacy.is_empty() {
            let mut p = world.to_path_buf();
            for part in legacy {
                p.push(part);
            }
            out.push(p);
        }
    }
    out
}

/// True if `dir` directly contains at least one `r.<x>.<z>.mca` file.
pub fn has_region_files(dir: &Path) -> bool {
    vibemap_anvil::list_regions(dir).map(|v| !v.is_empty()).unwrap_or(false)
}

/// Resolve the region directory to render from a world directory or a region directory.
pub fn resolve_render_dir(input: &Path, dimension: &str) -> Result<PathBuf> {
    if input.is_dir() && has_region_files(input) {
        return Ok(input.to_path_buf());
    }
    let candidates = candidate_region_dirs(input, dimension);
    for c in &candidates {
        if c.is_dir() {
            return Ok(c.clone());
        }
    }
    let probed: Vec<String> = candidates.iter().map(|p| p.display().to_string()).collect();
    bail!("no region directory for {dimension} under {} (probed: {})", input.display(), probed.join(", "))
}

/// Default world name: the directory name, or the parent's name when given a `region` directory.
pub fn default_world_name(input: &Path) -> String {
    let name = input.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let picked = if name == "region" {
        input.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or(name)
    } else {
        name
    };
    if valid_world_name(picked) { picked.to_owned() } else { "world".to_owned() }
}

/// World names become directory names and URL segments: `[A-Za-z0-9_.-]+`, not `.` or `..`.
pub fn valid_world_name(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && !s.contains("..")
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;

    #[test]
    fn nether_has_a_ceiling() {
        assert_eq!(dimension_ceiling("minecraft:the_nether"), Some(127));
        assert_eq!(dimension_ceiling("the_nether"), Some(127));
        assert_eq!(dimension_ceiling("minecraft:overworld"), None);
        assert_eq!(dimension_ceiling("minecraft:the_end"), None);
        assert_eq!(dimension_ceiling("mod:the_nether"), None);
    }

    #[test]
    fn split_dimension_defaults_namespace() {
        assert_eq!(split_dimension("minecraft:the_end"), ("minecraft", "the_end"));
        assert_eq!(split_dimension("overworld"), ("minecraft", "overworld"));
        assert_eq!(split_dimension("mod:x:y"), ("mod", "x:y"));
    }

    #[test]
    fn candidates_for_overworld_and_legacy() {
        let w = Path::new("w");
        let c = candidate_region_dirs(w, "minecraft:overworld");
        assert_eq!(c[0], w.join("dimensions").join("minecraft").join("overworld").join("region"));
        assert_eq!(c[1], w.join("region"));
        let nether = candidate_region_dirs(w, "minecraft:the_nether");
        assert_eq!(nether[1], w.join("DIM-1").join("region"));
        let end = candidate_region_dirs(w, "minecraft:the_end");
        assert_eq!(end[1], w.join("DIM1").join("region"));
        assert_eq!(candidate_region_dirs(w, "mod:space").len(), 1);
    }

    #[test]
    fn resolves_modern_layout_first() {
        let t = TempDir::new("wp-modern");
        let modern = t.path().join("dimensions/minecraft/overworld/region");
        fs::create_dir_all(&modern).unwrap();
        fs::create_dir_all(t.path().join("region")).unwrap();
        assert_eq!(resolve_render_dir(t.path(), "minecraft:overworld").unwrap(), modern);
    }

    #[test]
    fn resolves_legacy_nether_folder() {
        let t = TempDir::new("wp-legacy");
        let nether = t.path().join("DIM-1").join("region");
        fs::create_dir_all(&nether).unwrap();
        assert_eq!(resolve_render_dir(t.path(), "minecraft:the_nether").unwrap(), nether);
    }

    #[test]
    fn accepts_region_directory_directly() {
        let t = TempDir::new("wp-direct");
        fs::write(t.path().join("r.0.0.mca"), b"").unwrap();
        assert_eq!(resolve_render_dir(t.path(), "minecraft:overworld").unwrap(), t.path());
    }

    #[test]
    fn missing_region_dir_is_an_error() {
        let t = TempDir::new("wp-missing");
        let err = resolve_render_dir(t.path(), "minecraft:overworld").unwrap_err().to_string();
        assert!(err.contains("probed"), "{err}");
    }

    #[test]
    fn default_name_uses_parent_for_region_dir() {
        assert_eq!(default_world_name(Path::new("/srv/survival")), "survival");
        assert_eq!(default_world_name(Path::new("/srv/survival/region")), "survival");
        assert_eq!(default_world_name(Path::new("/srv/bad name!")), "world");
    }

    #[test]
    fn world_name_validation() {
        assert!(valid_world_name("world_nether-1.2"));
        assert!(!valid_world_name(""));
        assert!(!valid_world_name(".."));
        assert!(!valid_world_name("a/b"));
        assert!(!valid_world_name("a..b"));
    }
}
