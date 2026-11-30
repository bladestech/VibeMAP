//! Tile encoding/decoding. Lossless WebP (default) and PNG. Writes are atomic
//! (write to `<path>.tmp`, then rename) so the web server never serves half-written tiles.

use crate::{Image, RenderError, Result};
use std::cell::RefCell;
use std::fs;
use std::io::{self, Cursor, ErrorKind};
use std::path::{Path, PathBuf};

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
        Format::WebpLossless => image_webp::WebPEncoder::new(&mut *out)
            .encode(&img.rgba, img.width, img.height, image_webp::ColorType::Rgba8)
            .map_err(|e| RenderError::Encode(e.to_string())),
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
    if !img.rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 0) {
        return match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        };
    }
    ENC_BUF.with(|cell| {
        let mut buf = cell.borrow_mut();
        encode(img, fmt, &mut buf)?;
        write_atomic(path, &buf)
    })
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    let mut tmp_os = path.as_os_str().to_owned();
    tmp_os.push(".tmp");
    let tmp = PathBuf::from(tmp_os);
    fs::write(&tmp, bytes)?;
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
}
