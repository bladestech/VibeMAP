//! Zoom pyramid. lod k tile (tx, tz) is built from the four lod k-1 tiles
//! (2tx..=2tx+1, 2tz..=2tz+1), each downscaled 2× into one quadrant.
//! Downscale is a 2×2 box filter that averages only non-transparent pixels
//! (a pixel is transparent only if all four sources are).

use crate::encode::{read_tile, write_tile, Format};
use crate::{tile_path, Image, Result, TILE_SIZE};
use std::collections::BTreeSet;
use std::path::Path;

/// Average the non-transparent pixels among `p` (alpha = mean alpha of those pixels).
/// Returns fully transparent if none of them are visible.
#[inline]
fn average_visible(p: [[u8; 4]; 4]) -> [u8; 4] {
    let mut sum = [0u32; 4];
    let mut n = 0u32;
    for q in p {
        if q[3] != 0 {
            n += 1;
            sum[0] += q[0] as u32;
            sum[1] += q[1] as u32;
            sum[2] += q[2] as u32;
            sum[3] += q[3] as u32;
        }
    }
    if n == 0 {
        return [0; 4];
    }
    // Mean of values in 0..=255 is always in 0..=255, so the casts are lossless.
    [
        ((sum[0] + n / 2) / n) as u8,
        ((sum[1] + n / 2) / n) as u8,
        ((sum[2] + n / 2) / n) as u8,
        ((sum[3] + n / 2) / n) as u8,
    ]
}

#[inline]
fn px(s: &[u8], i: usize) -> [u8; 4] {
    [s[i], s[i + 1], s[i + 2], s[i + 3]]
}

/// Downscale `src` (512×512) by 2 into quadrant (qx, qz ∈ {0,1}) of `dst` (512×512).
///
/// Works for any even-sized `src`: the quadrant is `src.width/2 × src.height/2`, placed at
/// `(qx * w/2, qz * h/2)` in `dst`. Does nothing if the sizes do not fit or are malformed.
pub fn downscale_into(src: &Image, dst: &mut Image, qx: u32, qz: u32) {
    let (sw, sh) = (src.width as usize, src.height as usize);
    if sw == 0 || sh == 0 || sw % 2 != 0 || sh % 2 != 0 || src.rgba.len() != sw * sh * 4 {
        return;
    }
    let (qw, qh) = (sw / 2, sh / 2);
    let (dw, dh) = (dst.width as usize, dst.height as usize);
    let (ox, oz) = (qx as usize * qw, qz as usize * qh);
    if ox + qw > dw || oz + qh > dh || dst.rgba.len() != dw * dh * 4 {
        return;
    }
    let src_stride = sw * 4;
    for dy in 0..qh {
        let top = &src.rgba[(2 * dy) * src_stride..(2 * dy + 1) * src_stride];
        let bot = &src.rgba[(2 * dy + 1) * src_stride..(2 * dy + 2) * src_stride];
        let row_start = ((oz + dy) * dw + ox) * 4;
        let out_row = &mut dst.rgba[row_start..row_start + qw * 4];
        let (top_px, _) = top.as_chunks::<8>();
        let (bot_px, _) = bot.as_chunks::<8>();
        let (out_px, _) = out_row.as_chunks_mut::<4>();
        for ((t, b), o) in top_px.iter().zip(bot_px).zip(out_px.iter_mut()) {
            let avg = average_visible([px(t, 0), px(t, 4), px(b, 0), px(b, 4)]);
            o.copy_from_slice(&avg);
        }
    }
}

/// Parent tile coords of (tx, tz): floor division by 2.
pub fn parent(tx: i32, tz: i32) -> (i32, i32) {
    (tx.div_euclid(2), tz.div_euclid(2))
}

/// Rebuild lod 1..=max_lod tiles that are ancestors of the given lod-0 tiles. Each ancestor is
/// rebuilt once even if several children changed. Reads children from disk.
///
/// Missing children count as transparent. A child that exists but is not 512×512 is treated
/// as missing (it is corrupt or stale and will be re-rendered by the lod-0 pass).
pub fn rebuild_ancestors(out: &Path, world: &str, changed: &[(i32, i32)], max_lod: u32, fmt: Format) -> Result<()> {
    let mut current: BTreeSet<(i32, i32)> = changed.iter().copied().collect();
    let mut dst = Image::tile();
    let size = TILE_SIZE;
    for lod in 1..=max_lod {
        if current.is_empty() {
            break;
        }
        let parents: BTreeSet<(i32, i32)> = current.iter().map(|&(tx, tz)| parent(tx, tz)).collect();
        for &(px_, pz) in &parents {
            dst.rgba.fill(0);
            for dz in 0..2u32 {
                for dx in 0..2u32 {
                    let cx = px_ * 2 + dx as i32;
                    let cz = pz * 2 + dz as i32;
                    let child_path = tile_path(out, world, lod - 1, cx, cz, fmt.ext());
                    if let Some(child) = read_tile(&child_path, fmt)?.filter(|c| c.width == size && c.height == size) {
                        downscale_into(&child, &mut dst, dx, dz);
                    }
                }
            }
            write_tile(&tile_path(out, world, lod, px_, pz, fmt.ext()), &dst, fmt)?;
        }
        current = parents;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(std::path::PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let p = std::env::temp_dir()
                .join(format!("vibemap-pyr-{tag}-{}-{nanos}", std::process::id()));
            fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn get(img: &Image, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * img.width + x) * 4) as usize;
        [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2], img.rgba[i + 3]]
    }

    fn set(img: &mut Image, x: u32, y: u32, p: [u8; 4]) {
        let i = ((y * img.width + x) * 4) as usize;
        img.rgba[i..i + 4].copy_from_slice(&p);
    }

    fn uniform(size: u32, p: [u8; 4]) -> Image {
        let mut img = Image::new(size, size);
        for c in img.rgba.as_chunks_mut::<4>().0 {
            *c = p;
        }
        img
    }

    #[test]
    fn average_rules() {
        // All opaque: plain mean with rounding.
        assert_eq!(
            average_visible([[10, 0, 0, 255], [20, 0, 0, 255], [30, 0, 0, 255], [40, 0, 0, 255]]),
            [25, 0, 0, 255]
        );
        // One transparent pixel is ignored entirely (its RGB and alpha do not count).
        assert_eq!(
            average_visible([[200, 100, 50, 255], [0, 0, 0, 0], [200, 100, 50, 255], [200, 100, 50, 255]]),
            [200, 100, 50, 255]
        );
        // Mixed alpha: alpha is the mean over the visible pixels only.
        assert_eq!(
            average_visible([[0, 0, 0, 100], [0, 0, 0, 200], [0, 0, 0, 0], [0, 0, 0, 0]]),
            [0, 0, 0, 150]
        );
        // All transparent: fully transparent, regardless of RGB.
        assert_eq!(average_visible([[9, 9, 9, 0]; 4]), [0; 4]);
    }

    #[test]
    fn downscale_4x4_pattern_into_quadrants() {
        // 4x4 source, quadrant size 2x2.
        let mut src = Image::new(4, 4);
        // Block (0,0): all opaque, colours 0,10,20,30 -> mean 15.
        set(&mut src, 0, 0, [0, 0, 0, 255]);
        set(&mut src, 1, 0, [10, 0, 0, 255]);
        set(&mut src, 0, 1, [20, 0, 0, 255]);
        set(&mut src, 1, 1, [30, 0, 0, 255]);
        // Block (1,0): one transparent pixel among opaque reds -> ignored.
        set(&mut src, 2, 0, [100, 0, 0, 255]);
        set(&mut src, 3, 0, [0, 0, 0, 0]);
        set(&mut src, 2, 1, [100, 0, 0, 255]);
        set(&mut src, 3, 1, [100, 0, 0, 255]);
        // Block (0,1): entirely transparent.
        set(&mut src, 0, 2, [77, 77, 77, 0]);
        // Block (1,1): two visible greys with alpha 100 and 200.
        set(&mut src, 2, 2, [50, 50, 50, 100]);
        set(&mut src, 3, 3, [150, 150, 150, 200]);

        // Quadrant (0,0): each 2x2 source block becomes one destination pixel.
        let mut dst = Image::new(4, 4);
        downscale_into(&src, &mut dst, 0, 0);
        assert_eq!(get(&dst, 0, 0), [15, 0, 0, 255]);
        assert_eq!(get(&dst, 1, 0), [100, 0, 0, 255]);
        assert_eq!(get(&dst, 0, 1), [0; 4]);
        // Visible pixels (50,100) and (150,200): mean rgb 100, mean alpha 150.
        assert_eq!(get(&dst, 1, 1), [100, 100, 100, 150]);
        // Nothing written outside quadrant (0,0).
        assert_eq!(get(&dst, 2, 2), [0; 4]);

        // Quadrant (1,1): same 2x2 result, offset by (2,2).
        let mut dst = Image::new(4, 4);
        downscale_into(&src, &mut dst, 1, 1);
        assert_eq!(get(&dst, 2, 2), [15, 0, 0, 255]);
        assert_eq!(get(&dst, 3, 2), [100, 0, 0, 255]);
        assert_eq!(get(&dst, 2, 3), [0; 4]);
        assert_eq!(get(&dst, 3, 3), [100, 100, 100, 150]);
        assert_eq!(get(&dst, 0, 0), [0; 4]);
    }

    #[test]
    fn downscale_512_fills_exact_quadrant() {
        let src = uniform(512, [90, 40, 10, 255]);
        let mut dst = Image::tile();
        downscale_into(&src, &mut dst, 1, 0);
        assert_eq!(get(&dst, 256, 0), [90, 40, 10, 255]);
        assert_eq!(get(&dst, 511, 255), [90, 40, 10, 255]);
        assert_eq!(get(&dst, 255, 0), [0; 4]);
        assert_eq!(get(&dst, 256, 256), [0; 4]);
    }

    #[test]
    fn downscale_ignores_malformed_input() {
        let odd = Image::new(3, 4);
        let mut dst = Image::tile();
        downscale_into(&odd, &mut dst, 0, 0);
        assert!(dst.rgba.iter().all(|&b| b == 0));

        // Quadrant outside destination: no-op rather than panic.
        let src = uniform(512, [1, 2, 3, 255]);
        let mut small = Image::new(256, 256);
        downscale_into(&src, &mut small, 1, 0);
        assert!(small.rgba.iter().all(|&b| b == 0));
    }

    #[test]
    fn parent_handles_negatives() {
        assert_eq!(parent(-1, 0), (-1, 0));
        assert_eq!(parent(-2, 0), (-1, 0));
        assert_eq!(parent(1, 0), (0, 0));
        assert_eq!(parent(-3, -4), (-2, -2));
        assert_eq!(parent(0, 0), (0, 0));
    }

    #[test]
    fn rebuild_ancestors_with_negative_coords() {
        let tmp = TempDir::new("rebuild");
        let out = tmp.0.as_path();
        let fmt = Format::Png;
        let red = [255, 0, 0, 255];
        let green = [0, 255, 0, 255];
        let blue = [0, 0, 255, 255];
        // lod 0: (-2,0) red, (-1,0) green, (1,0) blue.
        write_tile(&tile_path(out, "w", 0, -2, 0, "png"), &uniform(512, red), fmt).unwrap();
        write_tile(&tile_path(out, "w", 0, -1, 0, "png"), &uniform(512, green), fmt).unwrap();
        write_tile(&tile_path(out, "w", 0, 1, 0, "png"), &uniform(512, blue), fmt).unwrap();

        // Changed set includes a duplicate parent (-2,0) and (-1,0) both map to lod1 (-1,0).
        rebuild_ancestors(out, "w", &[(-2, 0), (-1, 0), (1, 0)], 2, fmt).unwrap();

        // lod 1 (-1,0): children (-2,0) at quadrant (0,0), (-1,0) at quadrant (1,0).
        let l1a = read_tile(&tile_path(out, "w", 1, -1, 0, "png"), fmt).unwrap().unwrap();
        assert_eq!(get(&l1a, 10, 10), red);
        assert_eq!(get(&l1a, 400, 10), green);
        assert_eq!(get(&l1a, 10, 400), [0; 4]);
        assert_eq!(get(&l1a, 400, 400), [0; 4]);

        // lod 1 (0,0): child (1,0) at quadrant (1,0) only.
        let l1b = read_tile(&tile_path(out, "w", 1, 0, 0, "png"), fmt).unwrap().unwrap();
        assert_eq!(get(&l1b, 400, 10), blue);
        assert_eq!(get(&l1b, 10, 10), [0; 4]);

        // No lod 1 tiles for unrelated coordinates.
        assert!(read_tile(&tile_path(out, "w", 1, -2, 0, "png"), fmt).unwrap().is_none());
        assert!(read_tile(&tile_path(out, "w", 1, 0, 1, "png"), fmt).unwrap().is_none());

        // lod 2: parents of lod1 (-1,0) and (0,0) are (-1,0) and (0,0).
        // lod2 (-1,0) takes lod1 (-1,0) at quadrant (1,0): red lives in its top-left quarter,
        // green in its top-right quarter.
        let l2a = read_tile(&tile_path(out, "w", 2, -1, 0, "png"), fmt).unwrap().unwrap();
        assert_eq!(get(&l2a, 260, 10), red);
        assert_eq!(get(&l2a, 450, 10), green);
        assert_eq!(get(&l2a, 10, 10), [0; 4]);

        let l2b = read_tile(&tile_path(out, "w", 2, 0, 0, "png"), fmt).unwrap().unwrap();
        assert_eq!(get(&l2b, 200, 10), blue);
        assert_eq!(get(&l2b, 10, 10), [0; 4]);

        // Source tiles were not touched.
        let l0 = read_tile(&tile_path(out, "w", 0, -2, 0, "png"), fmt).unwrap().unwrap();
        assert_eq!(get(&l0, 0, 0), red);
    }

    #[test]
    fn rebuild_removes_ancestor_when_children_become_transparent() {
        let tmp = TempDir::new("clear");
        let out = tmp.0.as_path();
        let fmt = Format::WebpLossless;
        let p = tile_path(out, "w", 1, 0, 0, "webp");
        write_tile(&tile_path(out, "w", 0, 0, 0, "webp"), &uniform(512, [9, 9, 9, 255]), fmt).unwrap();
        rebuild_ancestors(out, "w", &[(0, 0)], 1, fmt).unwrap();
        assert!(p.exists());

        write_tile(&tile_path(out, "w", 0, 0, 0, "webp"), &Image::tile(), fmt).unwrap();
        rebuild_ancestors(out, "w", &[(0, 0)], 1, fmt).unwrap();
        assert!(!p.exists());
    }

    #[test]
    fn rebuild_with_no_changes_is_noop() {
        let tmp = TempDir::new("noop");
        rebuild_ancestors(tmp.0.as_path(), "w", &[], 6, Format::Png).unwrap();
        assert!(!tmp.0.join("tiles").exists());
    }
}
