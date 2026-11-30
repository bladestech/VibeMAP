//! Tile encoder benchmark.
//!
//! Usage: `cargo run --release --example encode_bench -p vibemap-render -- <dir-of-png-tiles>`
//!
//! Loads every PNG in the directory, then for each encoder configuration measures single-threaded
//! encode time and total output size, and verifies that the output decodes back to identical pixels
//! (lossy configurations are reported as such together with the mismatch count).

use std::path::PathBuf;
use std::time::Instant;

use vibemap_render::encode::{self, Format};
use vibemap_render::Image;
use webp::WebPConfig;

type EncodeFn = Box<dyn Fn(&Image) -> Result<Vec<u8>, String>>;

struct Candidate {
    name: String,
    /// Format used to decode the output during verification.
    fmt: Format,
    /// Whether the configuration is expected to be lossless.
    lossless: bool,
    encode: EncodeFn,
}

fn libwebp_config(method: i32, quality: f32, exact: bool, near_lossless: i32) -> WebPConfig {
    let mut cfg = WebPConfig::new().expect("libwebp config init");
    cfg.lossless = 1;
    cfg.method = method;
    cfg.quality = quality;
    cfg.exact = i32::from(exact);
    cfg.near_lossless = near_lossless;
    cfg
}

fn libwebp_candidate(name: String, cfg: WebPConfig, lossless: bool) -> Candidate {
    Candidate {
        name,
        fmt: Format::WebpLossless,
        lossless,
        encode: Box::new(move |img: &Image| {
            webp::Encoder::from_rgba(&img.rgba, img.width, img.height)
                .encode_advanced(&cfg)
                .map(|mem| mem.to_vec())
                .map_err(|e| format!("{e:?}"))
        }),
    }
}

fn image_webp_candidate() -> Candidate {
    Candidate {
        name: "image_webp lossless (current)".into(),
        fmt: Format::WebpLossless,
        lossless: true,
        encode: Box::new(|img: &Image| {
            let mut out = Vec::new();
            image_webp::WebPEncoder::new(&mut out)
                .encode(&img.rgba, img.width, img.height, image_webp::ColorType::Rgba8)
                .map_err(|e| e.to_string())?;
            Ok(out)
        }),
    }
}

fn png_candidate() -> Candidate {
    Candidate {
        name: "png (current settings)".into(),
        fmt: Format::Png,
        lossless: true,
        encode: Box::new(|img: &Image| {
            let mut out = Vec::new();
            let mut enc = png::Encoder::new(&mut out, img.width, img.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::Fast);
            enc.set_filter(png::Filter::Sub);
            let mut writer = enc.write_header().map_err(|e| e.to_string())?;
            writer.write_image_data(&img.rgba).map_err(|e| e.to_string())?;
            writer.finish().map_err(|e| e.to_string())?;
            Ok(out)
        }),
    }
}

fn candidates() -> Vec<Candidate> {
    let mut list = vec![image_webp_candidate()];
    for method in 0..=6 {
        for quality in [0.0f32, 25.0, 50.0, 75.0, 100.0] {
            list.push(libwebp_candidate(
                format!("libwebp m{method} q{quality:.0}"),
                libwebp_config(method, quality, false, 100),
                true,
            ));
        }
    }
    list.push(libwebp_candidate(
        "libwebp m4 q75 exact".into(),
        libwebp_config(4, 75.0, true, 100),
        true,
    ));
    list.push(libwebp_candidate(
        "libwebp m6 q100 exact".into(),
        libwebp_config(6, 100.0, true, 100),
        true,
    ));
    for near in [60, 80] {
        list.push(libwebp_candidate(
            format!("libwebp near{near} m4 q75"),
            libwebp_config(4, 75.0, false, near),
            false,
        ));
    }
    list.push(png_candidate());
    list
}

/// Returns (number of differing pixels, max per-channel difference). (0, 0) means exact.
fn compare(orig: &Image, back: &Image) -> (usize, u8) {
    if orig.width != back.width || orig.height != back.height {
        return (orig.rgba.len() / 4, 255);
    }
    let mut bad = 0usize;
    let mut max = 0u8;
    for (a, b) in orig.rgba.as_chunks::<4>().0.iter().zip(back.rgba.as_chunks::<4>().0.iter()) {
        if a != b {
            bad += 1;
            for (x, y) in a.iter().zip(b) {
                max = max.max(x.abs_diff(*y));
            }
        }
    }
    (bad, max)
}

fn main() {
    let dir = std::env::args().nth(1).expect("usage: encode_bench <dir-of-png-tiles>");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("read tile directory")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no PNG tiles in {dir}");

    let mut tiles = Vec::with_capacity(paths.len());
    for p in &paths {
        let bytes = std::fs::read(p).expect("read tile");
        let img = encode::decode(&bytes, Format::Png)
            .unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        tiles.push(img);
    }
    let n = tiles.len();
    println!("loaded {n} tiles from {dir}");
    println!();
    println!("{:<30} {:>10} {:>10} {:>8}  round-trip", "config", "ms/tile", "KB/tile", "vs_webp");

    // Optional second argument: comma-separated substrings; only matching configs run (the
    // image_webp baseline always runs first so the ratio column stays meaningful).
    let filter: Vec<String> = std::env::args()
        .nth(2)
        .map(|s| s.split(',').map(str::to_string).collect())
        .unwrap_or_default();

    let mut baseline_kb: Option<f64> = None;
    for (idx, cand) in candidates().into_iter().enumerate() {
        if idx > 0 && !filter.is_empty() && !filter.iter().any(|f| cand.name.contains(f.as_str())) {
            continue;
        }
        let mut outs: Vec<Vec<u8>> = Vec::with_capacity(n);
        let start = Instant::now();
        for img in &tiles {
            outs.push((cand.encode)(img).unwrap_or_else(|e| panic!("{}: {e}", cand.name)));
        }
        let elapsed = start.elapsed();

        let total: usize = outs.iter().map(Vec::len).sum();
        let kb = total as f64 / n as f64 / 1024.0;
        let ms = elapsed.as_secs_f64() * 1000.0 / n as f64;
        let base = *baseline_kb.get_or_insert(kb);

        let mut bad_tiles = 0usize;
        let mut bad_px = 0usize;
        let mut max_diff = 0u8;
        for (img, bytes) in tiles.iter().zip(&outs) {
            match encode::decode(bytes, cand.fmt) {
                Ok(back) => {
                    let (px, d) = compare(img, &back);
                    if px > 0 {
                        bad_tiles += 1;
                        bad_px += px;
                        max_diff = max_diff.max(d);
                    }
                }
                Err(_) => bad_tiles += 1,
            }
        }
        let rt = if bad_tiles == 0 {
            "exact".to_string()
        } else if cand.lossless {
            format!("FAIL {bad_tiles} tiles")
        } else {
            format!("lossy: {bad_px} px differ, max {max_diff}")
        };
        println!(
            "{:<30} {:>10.1} {:>10.1} {:>7.3}x  {}",
            cand.name,
            ms,
            kb,
            kb / base,
            rt
        );
    }
}
