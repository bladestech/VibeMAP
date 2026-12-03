//! Tile encoding/decoding. Lossless WebP (default) and PNG. Writes are atomic
//! (write to `<path>.tmp`, then rename) so the web server never serves half-written tiles.

use crate::{HeightImage, Image, RenderError, Result};
use std::cell::RefCell;
use std::fs;
use std::io::{self, Cursor, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    WebpLossless,
    Png,
}

impl Format {
    pub fn ext(&self) -> &'static str {
        match self {
            Format::WebpLossless => "webp",
            Format::Png => "png",
        }
    }
}

/// Upper bound on decoded pixel count, so malformed headers cannot trigger huge allocations.
const MAX_PIXELS: u64 = 1 << 26;

thread_local! {
    /// Reused encode output buffer, one per thread.
    static ENC_BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Encode `img` into `out` (cleared first). The buffer's capacity is reused across calls.
pub fn encode(img: &Image, fmt: Format, out: &mut Vec<u8>) -> Result<()> {
    let expected = (img.width as usize) * (img.height as usize) * 4;
    if img.rgba.len() != expected {
        return Err(RenderError::Encode(format!(
            "rgba length {} does not match {}x{}",
            img.rgba.len(),
            img.width,
            img.height
        )));
    }
    out.clear();
    match fmt {
        Format::WebpLossless => match webp_preset() {
            None => encode_image_webp(img, out),
            Some(preset) => match encode_libwebp(img, preset, out) {
                Ok(()) => Ok(()),
                Err(_) => {
                    out.clear();
                    encode_image_webp(img, out)
                }
            },
        },
        Format::Png => {
            let mut enc = png::Encoder::new(&mut *out, img.width, img.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::Fast);
            enc.set_filter(png::Filter::Sub);
            let mut writer = enc.write_header().map_err(|e| RenderError::Encode(e.to_string()))?;
            writer.write_image_data(&img.rgba).map_err(|e| RenderError::Encode(e.to_string()))?;
            writer.finish().map_err(|e| RenderError::Encode(e.to_string()))
        }
    }
}

/// Lossless WebP encoder selection. The default (`VIBEMAP_WEBP` unset, or `image` / `default`) is the
/// pure-Rust `image-webp` encoder, because no libwebp configuration met the CPU budget of at most 2x its
/// encode time (see the measurements below). The libwebp presets trade CPU for size and are opt-in.
///
/// Measured on 169 real lod-0 tiles (512x512 RGBA, opaque terrain), single thread, release build,
/// `cargo run --release --example encode_bench -p vibemap-render -- <dir>`. Reference: image-webp
/// lossless, 2.4 ms/tile, 238.6 KB/tile. All presets are pixel-exact lossless round trips. Timings are
/// noisy (about +-30% between runs on the same machine); sizes are deterministic.
///
/// | `VIBEMAP_WEBP` | libwebp config     | ms/tile | KB/tile | size vs image-webp | CPU vs image-webp |
/// |----------------|--------------------|---------|---------|--------------------|-------------------|
/// | `image` (default) | image-webp      | 2.4     | 238.6   | 1.000x             | 1x                |
/// | `fast`         | method 0, q 0      | 12.3    | 146.8   | 0.615x             | 5x                |
/// | `balanced`     | method 2, q 25     | 25.2    | 79.8    | 0.334x             | 10x               |
/// | `small`        | method 2, q 75     | 55.7    | 70.1    | 0.294x             | 23x               |
/// | `max`          | method 2, q 100    | 86.8    | 69.5    | 0.291x             | 36x               |
///
/// Near-lossless (60/80) is lossy and is not offered. `exact` is always on so that RGB under alpha-0
/// pixels is preserved and the round trip is pixel-exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebpPreset {
    Fast,
    Balanced,
    Small,
    Max,
}

impl WebpPreset {
    /// libwebp `method` (0 = fastest, 6 = slowest/smallest).
    fn method(self) -> i32 {
        match self {
            WebpPreset::Fast => 0,
            WebpPreset::Balanced | WebpPreset::Small | WebpPreset::Max => 2,
        }
    }

    /// libwebp `quality` (effort in lossless mode, 0..=100).
    fn quality(self) -> f32 {
        match self {
            WebpPreset::Fast => 0.0,
            WebpPreset::Balanced => 25.0,
            WebpPreset::Small => 75.0,
            WebpPreset::Max => 100.0,
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "fast" => Some(WebpPreset::Fast),
            "balanced" => Some(WebpPreset::Balanced),
            "small" => Some(WebpPreset::Small),
            "max" => Some(WebpPreset::Max),
            _ => None,
        }
    }
}

/// The lossless WebP encoder in effect for this process, read once from `VIBEMAP_WEBP`.
/// `None` means the pure-Rust `image-webp` encoder.
pub fn webp_preset() -> Option<WebpPreset> {
    static PRESET: OnceLock<Option<WebpPreset>> = OnceLock::new();
    *PRESET.get_or_init(|| std::env::var("VIBEMAP_WEBP").ok().and_then(|v| WebpPreset::parse(&v)))
}

/// Lossless WebP via libwebp. Errors are returned so the caller can fall back to `image-webp`.
fn encode_libwebp(img: &Image, preset: WebpPreset, out: &mut Vec<u8>) -> Result<()> {
    let mut cfg = webp::WebPConfig::new()
        .map_err(|()| RenderError::Encode("libwebp config init failed".into()))?;
    cfg.lossless = 1;
    cfg.method = preset.method();
    cfg.quality = preset.quality();
    // exact = 1 keeps RGB under alpha-0 pixels. Without it libwebp rewrites them (for compression),
    // so the output would not be a pixel-exact round trip.
    cfg.exact = 1;
    let mem = webp::Encoder::from_rgba(&img.rgba, img.width, img.height)
        .encode_advanced(&cfg)
        .map_err(|e| RenderError::Encode(format!("libwebp: {e:?}")))?;
    out.extend_from_slice(&mem);
    Ok(())
}

/// Lossless WebP via the pure-Rust `image-webp` encoder (fallback).
fn encode_image_webp(img: &Image, out: &mut Vec<u8>) -> Result<()> {
    image_webp::WebPEncoder::new(&mut *out)
        .encode(&img.rgba, img.width, img.height, image_webp::ColorType::Rgba8)
        .map_err(|e| RenderError::Encode(e.to_string()))
}

/// Decode a tile. The result is always RGBA8; any size is accepted (the caller checks).
pub fn decode(bytes: &[u8], fmt: Format) -> Result<Image> {
    match fmt {
        Format::WebpLossless => decode_webp(bytes),
        Format::Png => decode_png(bytes),
    }
}

fn check_dims(width: u32, height: u32) -> Result<()> {
    if width == 0 || height == 0 || (width as u64) * (height as u64) > MAX_PIXELS {
        return Err(RenderError::Decode(format!("unsupported dimensions {width}x{height}")));
    }
    Ok(())
}

fn decode_webp(bytes: &[u8]) -> Result<Image> {
    let mut dec = image_webp::WebPDecoder::new(Cursor::new(bytes))
        .map_err(|e| RenderError::Decode(e.to_string()))?;
    let (width, height) = dec.dimensions();
    check_dims(width, height)?;
    let has_alpha = dec.has_alpha();
    let size = dec
        .output_buffer_size()
        .ok_or_else(|| RenderError::Decode("output size overflow".into()))?;
    let mut buf = vec![0u8; size];
    dec.read_image(&mut buf).map_err(|e| RenderError::Decode(e.to_string()))?;
    if has_alpha {
        return Ok(Image { width, height, rgba: buf });
    }
    // Opaque WebP decodes to RGB; expand to RGBA with alpha = 255.
    let mut rgba = vec![255u8; (width as usize) * (height as usize) * 4];
    let (rgb_px, _) = buf.as_chunks::<3>();
    let (rgba_px, _) = rgba.as_chunks_mut::<4>();
    for (dst, src) in rgba_px.iter_mut().zip(rgb_px) {
        dst[..3].copy_from_slice(src);
    }
    Ok(Image { width, height, rgba })
}

fn decode_png(bytes: &[u8]) -> Result<Image> {
    let mut dec = png::Decoder::new(Cursor::new(bytes));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().map_err(|e| RenderError::Decode(e.to_string()))?;
    let (width, height) = reader.info().size();
    check_dims(width, height)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| RenderError::Decode("output size overflow".into()))?;
    let mut buf = vec![0u8; size];
    let info = reader.next_frame(&mut buf).map_err(|e| RenderError::Decode(e.to_string()))?;
    let src = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => src.to_vec(),
        png::ColorType::Rgb => {
            let mut v = vec![255u8; src.len() / 3 * 4];
            let (px, _) = v.as_chunks_mut::<4>();
            for (dst, s) in px.iter_mut().zip(src.as_chunks::<3>().0) {
                dst[..3].copy_from_slice(s);
            }
            v
        }
        png::ColorType::Grayscale => {
            let mut v = vec![255u8; src.len() * 4];
            let (px, _) = v.as_chunks_mut::<4>();
            for (dst, &g) in px.iter_mut().zip(src) {
                dst[..3].fill(g);
            }
            v
        }
        png::ColorType::GrayscaleAlpha => {
            let mut v = vec![0u8; src.len() / 2 * 4];
            let (px, _) = v.as_chunks_mut::<4>();
            for (dst, s) in px.iter_mut().zip(src.as_chunks::<2>().0) {
                dst[..3].fill(s[0]);
                dst[3] = s[1];
            }
            v
        }
        png::ColorType::Indexed => {
            return Err(RenderError::Decode("indexed PNG not expanded".into()));
        }
    };
    Ok(Image { width: info.width, height: info.height, rgba })
}

/// Encode and atomically write, creating parent dirs. A fully transparent image deletes the file instead.
pub fn write_tile(path: &Path, img: &Image, fmt: Format) -> Result<()> {
    write_tile_counted(path, img, fmt).map(|_| ())
}

/// Like [`write_tile`], returning the number of bytes written (0 if the image was empty and deleted).
pub fn write_tile_counted(path: &Path, img: &Image, fmt: Format) -> Result<u64> {
    if !img.rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 0) {
        return match fs::remove_file(path) {
            Ok(()) => Ok(0),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(0),
            Err(e) => Err(e.into()),
        };
    }
    ENC_BUF.with(|cell| {
        let mut buf = cell.borrow_mut();
        timed(&ENCODE_NS, || encode(img, fmt, &mut buf))?;
        let len = buf.len() as u64;
        write_atomic(path, &buf)?;
        Ok(len)
    })
}

/// PNG row filter for height tiles. Measured on the real bench world: Paeth gave the smallest files
/// (55.4 KB per tile vs 57.3 KB for Up and 57.8 KB for Sub) at the same encode time.
const HEIGHT_FILTER: png::Filter = png::Filter::Paeth;

thread_local! {
    /// Big-endian sample bytes for height encode, one per thread.
    static HEIGHT_SAMPLES: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// Reused output buffer for height tiles, one per thread.
    static HEIGHT_ENC_BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Encode a height image as a 16-bit greyscale PNG into `out` (cleared first). Samples are written
/// big-endian, as PNG requires.
pub fn encode_height(img: &HeightImage, out: &mut Vec<u8>) -> Result<()> {
    if img.data.len() != (img.width as usize) * (img.height as usize) {
        return Err(RenderError::Encode(format!(
            "height length {} does not match {}x{}",
            img.data.len(),
            img.width,
            img.height
        )));
    }
    out.clear();
    HEIGHT_SAMPLES.with(|cell| -> Result<()> {
        let mut samples = cell.borrow_mut();
        let needed = img.data.len() * 2;
        if samples.len() != needed {
            samples.resize(needed, 0);
        }
        for (dst, v) in samples.as_chunks_mut::<2>().0.iter_mut().zip(&img.data) {
            *dst = v.to_be_bytes();
        }
        let mut enc = png::Encoder::new(&mut *out, img.width, img.height);
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(png::BitDepth::Sixteen);
        enc.set_compression(png::Compression::Fast);
        enc.set_filter(HEIGHT_FILTER);
        let mut writer = enc.write_header().map_err(|e| RenderError::Encode(e.to_string()))?;
        writer.write_image_data(&samples).map_err(|e| RenderError::Encode(e.to_string()))?;
        writer.finish().map_err(|e| RenderError::Encode(e.to_string()))
    })
}

/// Decode a 16-bit greyscale PNG produced by [`encode_height`]. Other PNG kinds are errors.
pub fn decode_height(bytes: &[u8]) -> Result<HeightImage> {
    let mut dec = png::Decoder::new(Cursor::new(bytes));
    dec.set_transformations(png::Transformations::IDENTITY);
    let mut reader = dec.read_info().map_err(|e| RenderError::Decode(e.to_string()))?;
    let (width, height, color, depth) = {
        let info = reader.info();
        let (w, h) = info.size();
        (w, h, info.color_type, info.bit_depth)
    };
    check_dims(width, height)?;
    if color != png::ColorType::Grayscale || depth != png::BitDepth::Sixteen {
        return Err(RenderError::Decode(format!("expected 16-bit greyscale, got {color:?} {depth:?}")));
    }
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| RenderError::Decode("output size overflow".into()))?;
    let mut buf = vec![0u8; size];
    let info = reader.next_frame(&mut buf).map_err(|e| RenderError::Decode(e.to_string()))?;
    let src = &buf[..info.buffer_size()];
    let data: Vec<u16> = src.as_chunks::<2>().0.iter().map(|b| u16::from_be_bytes(*b)).collect();
    if data.len() != (width as usize) * (height as usize) {
        return Err(RenderError::Decode("height sample count mismatch".into()));
    }
    Ok(HeightImage { width, height, data })
}

/// Encode and atomically write a height tile. An all-zero image (no visible column) deletes the
/// file instead, like [`write_tile`].
pub fn write_height_tile(path: &Path, img: &HeightImage) -> Result<()> {
    write_height_tile_counted(path, img).map(|_| ())
}

/// Like [`write_height_tile`], returning the number of bytes written (0 if empty and deleted).
pub fn write_height_tile_counted(path: &Path, img: &HeightImage) -> Result<u64> {
    if img.data.iter().all(|&v| v == 0) {
        remove_tile(path)?;
        return Ok(0);
    }
    HEIGHT_ENC_BUF.with(|cell| -> Result<u64> {
        let mut buf = cell.borrow_mut();
        timed(&ENCODE_NS, || encode_height(img, &mut buf))?;
        let len = buf.len() as u64;
        write_atomic(path, &buf)?;
        Ok(len)
    })
}

/// Read a height tile if it exists; Ok(None) if missing.
pub fn read_height_tile(path: &Path) -> Result<Option<HeightImage>> {
    match fs::read(path) {
        Ok(bytes) => decode_height(&bytes).map(Some),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Delete a tile file if it exists. A missing file is not an error.
pub fn remove_tile(path: &Path) -> Result<()> {
    remove_if_exists(path).map_err(Into::into)
}

/// Cumulative time (nanoseconds, summed over all threads) spent encoding tiles and writing them
/// to disk since the last [`take_io_stats`]. Cheap relaxed atomics: one update per tile.
static ENCODE_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static WRITE_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static FILES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Per-stage I/O statistics: (encode ns, write ns, files written), reset on read.
pub fn take_io_stats() -> (u64, u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    (ENCODE_NS.swap(0, Relaxed), WRITE_NS.swap(0, Relaxed), FILES.swap(0, Relaxed))
}

fn timed<T>(counter: &std::sync::atomic::AtomicU64, f: impl FnOnce() -> T) -> T {
    let t = std::time::Instant::now();
    let r = f();
    counter.fetch_add(t.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
    r
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    FILES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    timed(&WRITE_NS, || write_atomic_inner(path, bytes))
}

fn write_atomic_inner(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut tmp_os = path.as_os_str().to_owned();
    tmp_os.push(".tmp");
    let tmp = PathBuf::from(tmp_os);
    // Avoid a `create_dir_all` stat syscall on every write; only create parent dirs on NotFound.
    if let Err(e) = fs::write(&tmp, bytes) {
        if e.kind() == ErrorKind::NotFound {
            if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                fs::create_dir_all(dir)?;
            }
            fs::write(&tmp, bytes)?;
        } else {
            return Err(e.into());
        }
    }
    if let Err(first) = fs::rename(&tmp, path) {
        // On Windows a rename onto an existing file can fail; remove the target and retry once.
        remove_if_exists(path)?;
        if let Err(_second) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(first.into());
        }
    }
    Ok(())
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Read a tile if it exists; Ok(None) if missing.
pub fn read_tile(path: &Path, fmt: Format) -> Result<Option<Image>> {
    match fs::read(path) {
        Ok(bytes) => decode(&bytes, fmt).map(Some),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Unique scratch directory under the system temp dir, removed on drop.
    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let p = std::env::temp_dir()
                .join(format!("vibemap-render-{tag}-{}-{nanos}", std::process::id()));
            fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Deterministic pattern with partial alpha; transparent pixels have zero RGB so
    /// lossless round-trips compare exactly.
    fn pattern(w: u32, h: u32) -> Image {
        let mut img = Image::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let a = match (x * 7 + y * 13) % 5 {
                    0 => 0,
                    1 => 255,
                    _ => ((x * 31 + y * 17) % 256) as u8,
                };
                if a == 0 {
                    continue;
                }
                img.rgba[i] = (x * 3 % 256) as u8;
                img.rgba[i + 1] = (y * 5 % 256) as u8;
                img.rgba[i + 2] = ((x ^ y) % 256) as u8;
                img.rgba[i + 3] = a;
            }
        }
        img
    }

    #[test]
    fn roundtrip_both_formats() {
        let img = pattern(67, 45);
        for fmt in [Format::WebpLossless, Format::Png] {
            let mut buf = Vec::new();
            encode(&img, fmt, &mut buf).unwrap();
            assert!(!buf.is_empty());
            let back = decode(&buf, fmt).unwrap();
            assert_eq!((back.width, back.height), (67, 45), "{fmt:?}");
            assert_eq!(back.rgba, img.rgba, "{fmt:?}");
        }
    }

    fn opaque_pattern(w: u32, h: u32) -> Image {
        let mut img = pattern(w, h);
        for px in img.rgba.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        img
    }

    #[test]
    fn libwebp_lossless_is_exact_for_opaque_and_transparent() {
        for img in [opaque_pattern(97, 61), pattern(97, 61), Image::new(3, 5)] {
            for preset in [WebpPreset::Fast, WebpPreset::Balanced, WebpPreset::Small, WebpPreset::Max] {
                let mut buf = Vec::new();
                encode_libwebp(&img, preset, &mut buf).unwrap();
                let back = decode(&buf, Format::WebpLossless).unwrap();
                assert_eq!((back.width, back.height), (img.width, img.height), "{preset:?}");
                assert_eq!(back.rgba, img.rgba, "{preset:?}");
            }
        }
    }

    #[test]
    fn libwebp_and_image_webp_outputs_both_decode() {
        let img = pattern(40, 24);
        let mut lib = Vec::new();
        encode_libwebp(&img, WebpPreset::Balanced, &mut lib).unwrap();
        let mut fallback = Vec::new();
        encode_image_webp(&img, &mut fallback).unwrap();
        assert_ne!(lib, fallback);
        for bytes in [&lib, &fallback] {
            assert_eq!(decode(bytes, Format::WebpLossless).unwrap().rgba, img.rgba);
        }
    }

    #[test]
    fn libwebp_rejects_truncated_input_on_decode() {
        let mut buf = Vec::new();
        encode_libwebp(&pattern(64, 64), WebpPreset::Fast, &mut buf).unwrap();
        buf.truncate(buf.len() / 2);
        assert!(decode(&buf, Format::WebpLossless).is_err());
    }

    #[test]
    fn preset_parsing_is_case_insensitive_and_defaults_safely() {
        assert_eq!(WebpPreset::parse(" Fast "), Some(WebpPreset::Fast));
        assert_eq!(WebpPreset::parse("SMALL"), Some(WebpPreset::Small));
        assert_eq!(WebpPreset::parse("max"), Some(WebpPreset::Max));
        assert_eq!(WebpPreset::parse("balanced"), Some(WebpPreset::Balanced));
        assert_eq!(WebpPreset::parse("bogus"), None);
        assert_eq!(WebpPreset::parse(""), None);
    }

    #[test]
    fn encode_reuses_buffer_and_clears_it() {
        let img = pattern(16, 16);
        let mut buf = vec![1u8, 2, 3];
        encode(&img, Format::Png, &mut buf).unwrap();
        let first = buf.clone();
        encode(&img, Format::Png, &mut buf).unwrap();
        assert_eq!(buf, first);
    }

    #[test]
    fn encode_rejects_bad_length() {
        let img = Image { width: 4, height: 4, rgba: vec![0; 10] };
        let mut buf = Vec::new();
        assert!(encode(&img, Format::Png, &mut buf).is_err());
    }

    #[test]
    fn decodes_opaque_rgb_webp_as_rgba() {
        // Encode a 3-channel image directly; the decoder must expand it to RGBA with alpha 255.
        let rgb: Vec<u8> = (0..(5 * 3 * 3)).map(|i| (i * 7 % 256) as u8).collect();
        let mut buf = Vec::new();
        image_webp::WebPEncoder::new(&mut buf)
            .encode(&rgb, 5, 3, image_webp::ColorType::Rgb8)
            .unwrap();
        let img = decode(&buf, Format::WebpLossless).unwrap();
        assert_eq!((img.width, img.height), (5, 3));
        for (px, src) in img.rgba.as_chunks::<4>().0.iter().zip(rgb.as_chunks::<3>().0) {
            assert_eq!(&px[..3], src);
            assert_eq!(px[3], 255);
        }
    }

    #[test]
    fn decode_garbage_is_error_not_panic() {
        for fmt in [Format::WebpLossless, Format::Png] {
            assert!(decode(&[], fmt).is_err());
            assert!(decode(b"not an image at all", fmt).is_err());
            let mut buf = Vec::new();
            encode(&pattern(32, 32), fmt, &mut buf).unwrap();
            buf.truncate(buf.len() / 2);
            assert!(decode(&buf, fmt).is_err(), "{fmt:?} truncated");
        }
    }

    #[test]
    fn write_read_tile_roundtrip_creates_parents() {
        let tmp = TempDir::new("rw");
        let path = tmp.0.join("a").join("b").join("0_0.webp");
        let img = pattern(32, 32);
        write_tile(&path, &img, Format::WebpLossless).unwrap();
        assert!(path.exists());
        assert!(!PathBuf::from(format!("{}.tmp", path.display())).exists());
        let back = read_tile(&path, Format::WebpLossless).unwrap().unwrap();
        assert_eq!(back.rgba, img.rgba);

        // Overwrite an existing tile with different content.
        let mut img2 = pattern(32, 32);
        img2.rgba[3] = 1;
        write_tile(&path, &img2, Format::WebpLossless).unwrap();
        let back2 = read_tile(&path, Format::WebpLossless).unwrap().unwrap();
        assert_eq!(back2.rgba, img2.rgba);
    }

    #[test]
    fn all_transparent_write_deletes_file() {
        let tmp = TempDir::new("transp");
        let path = tmp.0.join("t.png");
        write_tile(&path, &pattern(8, 8), Format::Png).unwrap();
        assert!(path.exists());
        let clear = Image::new(8, 8);
        write_tile(&path, &clear, Format::Png).unwrap();
        assert!(!path.exists());
        // Deleting a missing transparent tile is fine too.
        write_tile(&path, &clear, Format::Png).unwrap();
    }

    #[test]
    fn read_missing_tile_is_none() {
        let tmp = TempDir::new("missing");
        let path = tmp.0.join("nope.webp");
        assert!(read_tile(&path, Format::WebpLossless).unwrap().is_none());
    }

    #[test]
    fn read_corrupt_tile_is_error() {
        let tmp = TempDir::new("corrupt");
        let path = tmp.0.join("bad.png");
        fs::write(&path, b"garbage").unwrap();
        assert!(read_tile(&path, Format::Png).is_err());
    }

    /// Height image with a smooth ramp, zeros (no data), and the extreme values 1 and 65535.
    fn height_pattern(w: u32, h: u32) -> HeightImage {
        let mut img = HeightImage::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                img.data[i] = match (x * 3 + y * 5) % 11 {
                    0 => 0,
                    1 => 1,
                    2 => u16::MAX,
                    _ => (128 + (x / 2) + (y / 3)) as u16,
                };
            }
        }
        img
    }

    #[test]
    fn height_roundtrip_keeps_zero_and_extremes() {
        for (w, h) in [(67, 45), (512, 512), (1, 1)] {
            let img = height_pattern(w, h);
            let mut buf = Vec::new();
            encode_height(&img, &mut buf).unwrap();
            let back = decode_height(&buf).unwrap();
            assert_eq!(back, img, "{w}x{h}");
        }
        // Constant zero and constant max are both representable.
        for v in [0u16, u16::MAX] {
            let img = HeightImage { width: 9, height: 4, data: vec![v; 36] };
            let mut buf = Vec::new();
            encode_height(&img, &mut buf).unwrap();
            assert_eq!(decode_height(&buf).unwrap(), img);
        }
    }

    #[test]
    fn height_png_is_16_bit_greyscale() {
        let mut buf = Vec::new();
        encode_height(&height_pattern(16, 8), &mut buf).unwrap();
        // PNG signature (8) + IHDR length and type (8): width, height, bit depth, colour type.
        assert_eq!(&buf[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(buf[24], 16, "bit depth");
        assert_eq!(buf[25], 0, "colour type grayscale");
    }

    #[test]
    fn height_decode_rejects_other_png_kinds_and_garbage() {
        let mut rgba = Vec::new();
        encode(&pattern(8, 8), Format::Png, &mut rgba).unwrap();
        assert!(decode_height(&rgba).is_err());
        assert!(decode_height(&[]).is_err());
        assert!(decode_height(b"not a png").is_err());
        let mut buf = Vec::new();
        encode_height(&height_pattern(64, 64), &mut buf).unwrap();
        buf.truncate(buf.len() / 2);
        assert!(decode_height(&buf).is_err());
    }

    #[test]
    fn height_encode_rejects_bad_length() {
        let img = HeightImage { width: 4, height: 4, data: vec![0; 3] };
        assert!(encode_height(&img, &mut Vec::new()).is_err());
    }

    #[test]
    fn height_tile_write_read_and_delete_when_empty() {
        let tmp = TempDir::new("height");
        let path = tmp.0.join("a").join("0_0.h.png");
        let img = height_pattern(32, 32);
        write_height_tile(&path, &img).unwrap();
        assert!(path.exists());
        assert!(!PathBuf::from(format!("{}.tmp", path.display())).exists());
        assert_eq!(read_height_tile(&path).unwrap().unwrap(), img);

        // Overwrite with different content.
        let mut img2 = height_pattern(32, 32);
        img2.data[5] = 4242;
        write_height_tile(&path, &img2).unwrap();
        assert_eq!(read_height_tile(&path).unwrap().unwrap(), img2);

        // All zero: the file goes away, and deleting again is fine.
        write_height_tile(&path, &HeightImage::new(32, 32)).unwrap();
        assert!(!path.exists());
        write_height_tile(&path, &HeightImage::new(32, 32)).unwrap();
        assert!(read_height_tile(&path).unwrap().is_none());
    }

    #[test]
    fn read_height_tile_corrupt_is_error() {
        let tmp = TempDir::new("height-bad");
        let path = tmp.0.join("bad.h.png");
        fs::write(&path, b"garbage").unwrap();
        assert!(read_height_tile(&path).is_err());
    }
}
