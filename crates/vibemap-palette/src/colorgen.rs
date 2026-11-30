//! Generate a palette from the user's own Minecraft client jar (never shipped in the repo).
//!
//! For each `assets/minecraft/textures/block/<name>.png`, compute the alpha-weighted average
//! colour and map it to block ids by name: prefer `<block>_top`, then `<block>`, then strip
//! variant suffixes (`_stairs`, `_slab`, `_wall`, `_fence`, `_fence_gate`, `_pressure_plate`,
//! `_button`, ...) and fall back to the base material (handling `bricks`/`brick`, `planks`,
//! `_wood`→`_log`). Grayscale tinted textures (grass_block_top, *leaves, vine, water_still,
//! lily_pad, ...) are tagged with the matching [`crate::Tint`] and keep their luminance.
//! Biome tints come from `data/minecraft/worldgen/biome/*.json` (explicit colours in `effects`)
//! and the grass/foliage colormaps (`textures/colormap/*.png`, sampled by temperature/downfall).
//!
//! Block names come from the texture stems plus the blockstate file names, so variants such as
//! `oak_stairs` (which have no texture of their own) still get a colour from their base material.
//! Names that cannot be resolved are left out and handled by the runtime heuristic.

use crate::{BiomeColors, BlockEntry, PaletteError, PaletteFile, Result, Tint};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufReader, Cursor, Read, Seek};
use std::path::Path;
use zip::ZipArchive;

const BLOCK_TEXTURE_PREFIX: &str = "assets/minecraft/textures/block/";
const BLOCKSTATE_PREFIX: &str = "assets/minecraft/blockstates/";
const BIOME_PREFIX: &str = "data/minecraft/worldgen/biome/";
const GRASS_COLORMAP: &str = "assets/minecraft/textures/colormap/grass.png";
const FOLIAGE_COLORMAP: &str = "assets/minecraft/textures/colormap/foliage.png";

/// Vanilla defaults used when a biome has neither explicit colours nor colormaps.
const DEFAULT_GRASS: [u8; 3] = [145, 189, 89];
const DEFAULT_FOLIAGE: [u8; 3] = [119, 171, 47];
const DEFAULT_WATER: [u8; 3] = [63, 118, 228];

/// Texture-name aliases for blocks whose texture is named differently.
const TEXTURE_ALIASES: &[(&str, &str)] = &[("water", "water_still"), ("lava", "lava_still")];

/// Texture stem suffixes that are faces of a block rather than a block of their own.
const FACE_SUFFIXES: &[&str] = &["_side", "_bottom", "_front", "_back", "_end", "_inner", "_outer", "_side_overlay"];

pub fn generate_from_client_jar(jar: &Path) -> Result<PaletteFile> {
    let file = std::fs::File::open(jar)?;
    let mut zip = ZipArchive::new(BufReader::new(file)).map_err(zip_err)?;
    generate_from_archive(&mut zip)
}

fn zip_err(e: zip::result::ZipError) -> PaletteError {
    PaletteError::Zip(e.to_string())
}

/// Generate from any zip archive that has the client-jar layout.
pub(crate) fn generate_from_archive<R: Read + Seek>(zip: &mut ZipArchive<R>) -> Result<PaletteFile> {
    let names: Vec<String> = zip
        .file_names()
        .filter_map(|n| n.ok().map(|c| c.into_owned()))
        .collect();

    // 1. Average every block texture (first frame only for animated ones).
    let mut textures: BTreeMap<String, Avg> = BTreeMap::new();
    let mut block_names: BTreeSet<String> = BTreeSet::new();
    for name in &names {
        let Some(stem) = direct_child(name, BLOCK_TEXTURE_PREFIX).and_then(|s| s.strip_suffix(".png")) else {
            continue;
        };
        let Some(bytes) = read_entry(zip, name) else { continue };
        let Some(avg) = average_texture(&bytes) else { continue };
        textures.insert(stem.to_string(), avg);
        if FACE_SUFFIXES.iter().any(|s| stem.ends_with(s)) || stem.starts_with("destroy_stage") {
            continue;
        }
        let block = stem.strip_suffix("_top").unwrap_or(stem);
        block_names.insert(block.to_string());
    }

    // 2. Blockstates enumerate variants that have no texture of their own.
    for name in &names {
        if let Some(stem) = direct_child(name, BLOCKSTATE_PREFIX).and_then(|s| s.strip_suffix(".json")) {
            block_names.insert(stem.to_string());
        }
    }

    // Fluids have no blockstate of their own; add them when their texture exists.
    for &(block, tex) in TEXTURE_ALIASES {
        if textures.contains_key(tex) {
            block_names.insert(block.to_string());
        }
    }

    // 3. Resolve each block name to a texture and build the entries.
    let mut blocks = BTreeMap::new();
    for block in &block_names {
        let entry = if crate::fallback::is_invisible(block) {
            BlockEntry { rgba: [0, 0, 0, 0], tint: Tint::None }
        } else if let Some(tex) = resolve_texture(block, &textures) {
            let avg = textures[&tex];
            BlockEntry { rgba: [avg.rgb[0], avg.rgb[1], avg.rgb[2], avg.alpha], tint: tint_for_texture(&tex) }
        } else {
            continue;
        };
        blocks.insert(format!("minecraft:{block}"), entry);
    }

    // 4. Biomes.
    let grass_map = read_colormap(zip, GRASS_COLORMAP);
    let foliage_map = read_colormap(zip, FOLIAGE_COLORMAP);
    let mut biomes = BTreeMap::new();
    for name in &names {
        let Some(stem) = direct_child(name, BIOME_PREFIX).and_then(|s| s.strip_suffix(".json")) else {
            continue;
        };
        let Some(bytes) = read_entry(zip, name) else { continue };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else { continue };
        biomes.insert(format!("minecraft:{stem}"), biome_colors(&value, grass_map.as_ref(), foliage_map.as_ref()));
    }

    Ok(PaletteFile { version: 1, blocks, biomes })
}

/// Average colour of a texture: `rgb` is weighted by alpha over the visible pixels, `alpha` is the
/// mean alpha over the whole frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Avg {
    rgb: [u8; 3],
    alpha: u8,
}

/// Returns `Some(stem-less child name)` if `name` is a direct child of `prefix`.
fn direct_child<'a>(name: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = name.strip_prefix(prefix)?;
    if rest.is_empty() || rest.contains('/') { None } else { Some(rest) }
}

fn read_entry<R: Read + Seek>(zip: &mut ZipArchive<R>, name: &str) -> Option<Vec<u8>> {
    let mut f = zip.by_name(name).ok()?;
    let mut out = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut out).ok()?;
    Some(out)
}

/// Decoded 8-bit image: row-major, `channels` bytes per pixel.
struct Image {
    width: usize,
    height: usize,
    channels: usize,
    line_size: usize,
    data: Vec<u8>,
}

fn decode_png(bytes: &[u8]) -> Option<Image> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut data = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut data).ok()?;
    if info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return None,
    };
    data.truncate(info.buffer_size());
    Some(Image {
        width: info.width as usize,
        height: info.height as usize,
        channels,
        line_size: info.line_size,
        data,
    })
}

/// Pixel as (r, g, b, a). Greyscale pixels are replicated, missing alpha is opaque.
#[inline]
fn pixel(img: &Image, x: usize, y: usize) -> [u8; 4] {
    let o = y * img.line_size + x * img.channels;
    let p = &img.data[o..o + img.channels];
    match img.channels {
        1 => [p[0], p[0], p[0], 255],
        2 => [p[0], p[0], p[0], p[1]],
        3 => [p[0], p[1], p[2], 255],
        _ => [p[0], p[1], p[2], p[3]],
    }
}

fn average_texture(bytes: &[u8]) -> Option<Avg> {
    let img = decode_png(bytes)?;
    if img.width == 0 || img.height == 0 {
        return None;
    }
    // Animated textures are a vertical strip of square frames; keep the first one.
    let frame_h = if img.height > img.width { img.width } else { img.height };
    let n = (img.width * frame_h) as u64;
    let (mut sr, mut sg, mut sb, mut sa) = (0u64, 0u64, 0u64, 0u64);
    for y in 0..frame_h {
        for x in 0..img.width {
            let [r, g, b, a] = pixel(&img, x, y);
            if a == 0 {
                continue;
            }
            let a = a as u64;
            sr += r as u64 * a;
            sg += g as u64 * a;
            sb += b as u64 * a;
            sa += a;
        }
    }
    if sa == 0 {
        return Some(Avg { rgb: [0, 0, 0], alpha: 0 });
    }
    let div = |s: u64| ((s * 2 + sa) / (2 * sa)).min(255) as u8;
    let alpha = ((sa * 2 + n) / (2 * n)).min(255) as u8;
    Some(Avg { rgb: [div(sr), div(sg), div(sb)], alpha })
}

/// Tint kind for a texture, from its name.
fn tint_for_texture(tex: &str) -> Tint {
    if tex == "grass_block_top"
        || tex == "short_grass"
        || tex.starts_with("tall_grass")
        || tex.starts_with("fern")
        || tex.starts_with("large_fern")
        || tex == "sugar_cane"
        || (tex.contains("stem") && (tex.contains("melon") || tex.contains("pumpkin")))
    {
        return Tint::Grass;
    }
    if tex == "vine" || tex == "lily_pad" {
        return Tint::Foliage;
    }
    if tex.ends_with("_leaves") && !(tex.contains("cherry") || tex.contains("azalea") || tex.contains("pale_oak")) {
        return Tint::Foliage;
    }
    if tex == "water_still" || tex == "water_flow" {
        return Tint::Water;
    }
    Tint::None
}

/// Texture to use for a block name, or `None` if nothing matches.
fn resolve_texture(block: &str, textures: &BTreeMap<String, Avg>) -> Option<String> {
    let mut cands: Vec<String> = Vec::with_capacity(8);
    if let Some(&(_, tex)) = TEXTURE_ALIASES.iter().find(|(b, _)| *b == block) {
        cands.push(tex.to_string());
    }
    cands.push(format!("{block}_top"));
    cands.push(block.to_string());
    if let Some(rest) = block.strip_prefix("waxed_") {
        cands.push(rest.to_string());
    }
    for suffix in VARIANT_SUFFIXES {
        if let Some(base) = block.strip_suffix(suffix) {
            cands.push(format!("{base}_top"));
            cands.push(base.to_string());
            cands.push(format!("{base}_planks"));
            cands.push(format!("{base}s"));
            cands.push(format!("{base}_bricks"));
            cands.push(format!("{base}_block"));
            cands.push(format!("{base}_log"));
            break;
        }
    }
    if let Some(wood) = block.strip_suffix("_wood") {
        cands.push(format!("{wood}_log"));
    }
    cands.into_iter().find(|c| textures.contains_key(c))
}

const VARIANT_SUFFIXES: &[&str] = &[
    "_fence_gate",
    "_pressure_plate",
    "_hanging_sign",
    "_wall_hanging_sign",
    "_stairs",
    "_slab",
    "_wall",
    "_fence",
    "_trapdoor",
    "_door",
    "_button",
    "_sign",
];

/// Decode a colormap PNG to (width, height, rgb bytes).
struct Colormap {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
}

fn read_colormap<R: Read + Seek>(zip: &mut ZipArchive<R>, name: &str) -> Option<Colormap> {
    let bytes = read_entry(zip, name)?;
    let img = decode_png(&bytes)?;
    let mut rgb = Vec::with_capacity(img.width * img.height * 3);
    for y in 0..img.height {
        for x in 0..img.width {
            let [r, g, b, _] = pixel(&img, x, y);
            rgb.extend_from_slice(&[r, g, b]);
        }
    }
    Some(Colormap { width: img.width, height: img.height, rgb })
}

/// Sample a colormap the way vanilla does for a biome climate.
fn sample_colormap(map: &Colormap, temperature: f64, downfall: f64) -> [u8; 3] {
    let t = temperature.clamp(0.0, 1.0);
    let d = downfall.clamp(0.0, 1.0) * t;
    let x = (((1.0 - t) * 255.0) as usize).min(map.width.saturating_sub(1));
    let y = (((1.0 - d) * 255.0) as usize).min(map.height.saturating_sub(1));
    let o = (y * map.width + x) * 3;
    match map.rgb.get(o..o + 3) {
        Some(p) => [p[0], p[1], p[2]],
        None => DEFAULT_GRASS,
    }
}

fn int_colour(v: &serde_json::Value) -> Option<[u8; 3]> {
    let n = v.as_i64()?;
    let n = n as u32 & 0x00FF_FFFF;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// Find an integer colour in an object: exact key first, then any key ending with `suffix`
/// (but not a `dry_` variant, which is a different colour in newer versions).
fn find_colour(obj: &serde_json::Map<String, serde_json::Value>, suffix: &str) -> Option<[u8; 3]> {
    if let Some(c) = obj.get(suffix).and_then(int_colour) {
        return Some(c);
    }
    obj.iter()
        .filter(|(k, _)| k.ends_with(suffix) && !k.starts_with("dry_"))
        .find_map(|(_, v)| int_colour(v))
}

fn biome_colors(value: &serde_json::Value, grass_map: Option<&Colormap>, foliage_map: Option<&Colormap>) -> BiomeColors {
    let effects = value.get("effects").and_then(|e| e.as_object());
    let explicit = |suffix: &str| effects.and_then(|e| find_colour(e, suffix));

    let climate = value.get("climate_settings").unwrap_or(value);
    let temperature = climate.get("temperature").and_then(|v| v.as_f64()).unwrap_or(0.5);
    let downfall = climate.get("downfall").and_then(|v| v.as_f64()).unwrap_or(0.5);

    let grass = explicit("grass_color")
        .or_else(|| grass_map.map(|m| sample_colormap(m, temperature, downfall)))
        .unwrap_or(DEFAULT_GRASS);
    let foliage = explicit("foliage_color")
        .or_else(|| foliage_map.map(|m| sample_colormap(m, temperature, downfall)))
        .unwrap_or(DEFAULT_FOLIAGE);
    let water = explicit("water_color").unwrap_or(DEFAULT_WATER);
    BiomeColors { grass, foliage, water }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn png_bytes(w: u32, h: u32, color: png::ColorType, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(color);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(data).unwrap();
        }
        out
    }

    /// A solid RGBA texture of `w`×`h` pixels.
    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        let data: Vec<u8> = (0..w * h).flat_map(|_| rgba).collect();
        png_bytes(w, h, png::ColorType::Rgba, &data)
    }

    fn make_zip(files: Vec<(String, Vec<u8>)>) -> ZipArchive<Cursor<Vec<u8>>> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in &files {
            w.start_file(name.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(data).unwrap();
        }
        let buf = w.finish().unwrap().into_inner();
        ZipArchive::new(Cursor::new(buf)).unwrap()
    }

    fn tex(name: &str) -> String {
        format!("{BLOCK_TEXTURE_PREFIX}{name}.png")
    }

    fn colormap(rgb: [u8; 3]) -> Vec<u8> {
        let data: Vec<u8> = (0..256 * 256).flat_map(|_| rgb).collect();
        png_bytes(256, 256, png::ColorType::Rgb, &data)
    }

    #[test]
    fn averages_solid_and_alpha_weighted() {
        let avg = average_texture(&solid(2, 2, [100, 50, 20, 255])).unwrap();
        assert_eq!(avg, Avg { rgb: [100, 50, 20], alpha: 255 });

        // Half the pixels transparent: colour comes from the visible half, alpha is the mean.
        let data = [200, 200, 200, 255, 0, 0, 0, 0];
        let avg = average_texture(&png_bytes(2, 1, png::ColorType::Rgba, &data)).unwrap();
        assert_eq!(avg.rgb, [200, 200, 200]);
        assert_eq!(avg.alpha, 128);

        let avg = average_texture(&solid(2, 2, [9, 9, 9, 0])).unwrap();
        assert_eq!(avg, Avg { rgb: [0, 0, 0], alpha: 0 });
    }

    #[test]
    fn greyscale_and_rgb_are_decoded() {
        let grey = png_bytes(2, 2, png::ColorType::Grayscale, &[10, 20, 30, 40]);
        let avg = average_texture(&grey).unwrap();
        assert_eq!(avg.rgb, [25, 25, 25]);
        let rgb = png_bytes(1, 1, png::ColorType::Rgb, &[1, 2, 3]);
        assert_eq!(average_texture(&rgb).unwrap(), Avg { rgb: [1, 2, 3], alpha: 255 });
    }

    #[test]
    fn animated_texture_uses_first_frame_only() {
        // 2 wide, 4 high: top square red, bottom square blue.
        let mut data = Vec::new();
        for _ in 0..2 {
            data.extend_from_slice(&[255, 0, 0, 255, 255, 0, 0, 255]);
        }
        for _ in 0..2 {
            data.extend_from_slice(&[0, 0, 255, 255, 0, 0, 255, 255]);
        }
        let avg = average_texture(&png_bytes(2, 4, png::ColorType::Rgba, &data)).unwrap();
        assert_eq!(avg.rgb, [255, 0, 0]);
        assert_eq!(avg.alpha, 255);
    }

    #[test]
    fn generates_names_tints_and_variants() {
        let mut files = vec![
            (tex("stone"), solid(2, 2, [100, 100, 100, 255])),
            (tex("grass_block_top"), solid(2, 2, [147, 147, 147, 255])),
            (tex("grass_block_side"), solid(2, 2, [1, 2, 3, 255])),
            (tex("oak_leaves"), solid(2, 2, [140, 140, 140, 255])),
            (tex("cherry_leaves"), solid(2, 2, [246, 178, 239, 255])),
            (tex("water_still"), solid(2, 2, [200, 200, 200, 255])),
            (tex("oak_planks"), solid(2, 2, [162, 131, 79, 255])),
            (tex("stone_button"), solid(2, 2, [5, 5, 5, 255])),
            (tex("oak_log_top"), solid(2, 2, [10, 20, 30, 255])),
            (tex("oak_log"), solid(2, 2, [40, 50, 60, 255])),
            (tex("bad"), b"not a png".to_vec()),
            (format!("{BLOCKSTATE_PREFIX}oak_stairs.json"), b"{}".to_vec()),
            (format!("{BLOCKSTATE_PREFIX}mystery_thing.json"), b"{}".to_vec()),
            (format!("{BIOME_PREFIX}swamp.json"), br#"{"effects":{"water_color":6388580,"grass_color":7000000}}"#.to_vec()),
            (format!("{BIOME_PREFIX}broken.json"), b"{".to_vec()),
            (GRASS_COLORMAP.to_string(), colormap([10, 20, 30])),
            (FOLIAGE_COLORMAP.to_string(), colormap([40, 50, 60])),
            (format!("{BIOME_PREFIX}plains.json"), br#"{"temperature":0.8,"downfall":0.4,"effects":{"dry_foliage_color":123,"sky_color":1}}"#.to_vec()),
        ];
        files.push((format!("{BLOCK_TEXTURE_PREFIX}sub/nested.png"), solid(1, 1, [1, 1, 1, 255])));
        let mut zip = make_zip(files);
        let file = generate_from_archive(&mut zip).unwrap();
        assert_eq!(file.version, 1);

        let b = |n: &str| file.blocks.get(&format!("minecraft:{n}")).copied();
        assert_eq!(b("stone").unwrap().rgba, [100, 100, 100, 255]);
        assert_eq!(b("stone").unwrap().tint, Tint::None);

        let grass = b("grass_block").unwrap();
        assert_eq!(grass.rgba, [147, 147, 147, 255]);
        assert_eq!(grass.tint, Tint::Grass);

        assert_eq!(b("oak_leaves").unwrap().tint, Tint::Foliage);
        assert_eq!(b("cherry_leaves").unwrap().tint, Tint::None);
        assert_eq!(b("cherry_leaves").unwrap().rgba, [246, 178, 239, 255]);
        assert_eq!(b("water").unwrap().tint, Tint::Water);

        // Stairs have no texture of their own; they take the planks colour.
        assert_eq!(b("oak_stairs").unwrap().rgba, [162, 131, 79, 255]);
        // Button names are invisible by rule.
        assert_eq!(b("stone_button").unwrap().rgba[3], 0);
        // Logs prefer the _top texture.
        assert_eq!(b("oak_log").unwrap().rgba, [10, 20, 30, 255]);
        // Unresolvable names are left out; face textures are not block names.
        assert!(b("mystery_thing").is_none());
        assert!(b("grass_block_side").is_none());
        assert!(b("nested").is_none());
        // The broken texture is skipped, not fatal.
        assert!(b("bad").is_none());

        // Biomes: explicit colours win, colormaps fill in, malformed JSON is skipped.
        let swamp = file.biomes["minecraft:swamp"];
        assert_eq!(swamp.water, [0x61, 0x7B, 0x64]);
        assert_eq!(swamp.grass, [0x6A, 0xCF, 0xC0]);
        let plains = file.biomes["minecraft:plains"];
        assert_eq!(plains.grass, [10, 20, 30]);
        assert_eq!(plains.foliage, [40, 50, 60]);
        assert_eq!(plains.water, DEFAULT_WATER);
        assert!(!file.biomes.contains_key("minecraft:broken"));
    }

    #[test]
    fn dry_foliage_does_not_override_foliage() {
        let v: serde_json::Value = serde_json::from_str(r#"{"effects":{"dry_foliage_color":1,"foliage_color":255}}"#).unwrap();
        let c = biome_colors(&v, None, None);
        assert_eq!(c.foliage, [0, 0, 255]);
        let v: serde_json::Value = serde_json::from_str(r#"{"effects":{"new_foliage_color":65280}}"#).unwrap();
        assert_eq!(biome_colors(&v, None, None).foliage, [0, 255, 0]);
    }

    #[test]
    fn colormap_sampling_matches_vanilla_indexing() {
        let mut rgb = vec![0u8; 256 * 256 * 3];
        // x = (1 - 1) * 255 = 0, y = (1 - 0) * 255 = 255 for t = 1, d = 0.
        let o = (255 * 256) * 3;
        rgb[o..o + 3].copy_from_slice(&[7, 8, 9]);
        let map = Colormap { width: 256, height: 256, rgb };
        assert_eq!(sample_colormap(&map, 1.0, 0.0), [7, 8, 9]);
        // Out-of-range climate clamps instead of panicking.
        let _ = sample_colormap(&map, -5.0, 9.0);
        let _ = sample_colormap(&map, f64::NAN, f64::INFINITY);
    }

    #[test]
    fn jar_missing_or_not_zip_is_an_error() {
        assert!(generate_from_client_jar(Path::new("no/such/client.jar")).is_err());
        let mut path = std::env::temp_dir();
        path.push(format!("vibemap-colorgen-notzip-{}.jar", std::process::id()));
        std::fs::write(&path, b"plain text, not a zip").unwrap();
        let r = generate_from_client_jar(&path);
        let _ = std::fs::remove_file(&path);
        assert!(matches!(r, Err(PaletteError::Zip(_))));
    }

    #[test]
    fn direct_child_rules() {
        assert_eq!(direct_child("a/b/c.png", "a/b/"), Some("c.png"));
        assert_eq!(direct_child("a/b/c/d.png", "a/b/"), None);
        assert_eq!(direct_child("a/b/", "a/b/"), None);
        assert_eq!(direct_child("x/y.png", "a/b/"), None);
    }
}
