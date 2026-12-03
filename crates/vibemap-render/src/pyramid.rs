//! Zoom pyramid. lod k tile (tx, tz) is built from the four lod k-1 tiles
//! (2tx..=2tx+1, 2tz..=2tz+1), each downscaled 2× into one quadrant.
//! Downscale is a 2×2 box filter that averages only non-transparent pixels
//! (a pixel is transparent only if all four sources are).

use crate::encode::{read_height_tile, read_tile, write_height_tile, write_tile, Format};
use crate::{height_tile_path, tile_path, HeightImage, Image, Result, TILE_SIZE};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

thread_local! {
    /// Reused 512×512 parent buffers for `rebuild_parent*_from_slots` so parent builds avoid
    /// allocating and zero-filling 1.5 MiB on every tile.
    static PARENT_IMG: RefCell<Image> = RefCell::new(Image::tile());
    static PARENT_HIMG: RefCell<HeightImage> = RefCell::new(HeightImage::tile());
}

/// Fill `dst` (512×512) with up to four 256×256 quarters, zeroing only missing quadrants.
fn compose_into(quarters: [Option<&Image>; 4], dst: &mut Image) {
    let (q, dst_w) = (QUARTER_SIZE as usize, TILE_SIZE as usize);
    let row_bytes = q * 4;
    for (i, quarter) in quarters.into_iter().enumerate() {
        let (ox, oz) = ((i % 2) * q, (i / 2) * q);
        match quarter {
            Some(src) if src.width == QUARTER_SIZE && src.height == QUARTER_SIZE && src.rgba.len() == q * q * 4 => {
                for y in 0..q {
                    let s = &src.rgba[y * row_bytes..(y + 1) * row_bytes];
                    let d = ((oz + y) * dst_w + ox) * 4;
                    dst.rgba[d..d + row_bytes].copy_from_slice(s);
                }
            }
            _ => {
                for y in 0..q {
                    let d = ((oz + y) * dst_w + ox) * 4;
                    dst.rgba[d..d + row_bytes].fill(0);
                }
            }
        }
    }
}

/// Fill `dst` (512×512) with up to four 256×256 height quarters, zeroing only missing quadrants.
fn compose_heights_into(quarters: [Option<&HeightImage>; 4], dst: &mut HeightImage) {
    let (q, dst_w) = (QUARTER_SIZE as usize, TILE_SIZE as usize);
    for (i, quarter) in quarters.into_iter().enumerate() {
        let (ox, oz) = ((i % 2) * q, (i / 2) * q);
        match quarter {
            Some(src) if src.width == QUARTER_SIZE && src.height == QUARTER_SIZE && src.data.len() == q * q => {
                for y in 0..q {
                    let d = (oz + y) * dst_w + ox;
                    dst.data[d..d + q].copy_from_slice(&src.data[y * q..(y + 1) * q]);
                }
            }
            _ => {
                for y in 0..q {
                    let d = (oz + y) * dst_w + ox;
                    dst.data[d..d + q].fill(0);
                }
            }
        }
    }
}

/// Average the non-transparent pixels among `p` (alpha = mean alpha of those pixels).
/// Returns fully transparent if none of them are visible.
#[inline]
fn average_visible(p: [[u8; 4]; 4]) -> [u8; 4] {
    // Fast path: all four pixels are visible (the overwhelming common case on terrain).
    if p[0][3] != 0 && p[1][3] != 0 && p[2][3] != 0 && p[3][3] != 0 {
        return [
            ((u32::from(p[0][0]) + u32::from(p[1][0]) + u32::from(p[2][0]) + u32::from(p[3][0]) + 2) >> 2) as u8,
            ((u32::from(p[0][1]) + u32::from(p[1][1]) + u32::from(p[2][1]) + u32::from(p[3][1]) + 2) >> 2) as u8,
            ((u32::from(p[0][2]) + u32::from(p[1][2]) + u32::from(p[2][2]) + u32::from(p[3][2]) + 2) >> 2) as u8,
            ((u32::from(p[0][3]) + u32::from(p[1][3]) + u32::from(p[2][3]) + u32::from(p[3][3]) + 2) >> 2) as u8,
        ];
    }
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

/// Size of a quarter (one child's contribution to its parent): half a tile.
const QUARTER_SIZE: u32 = TILE_SIZE / 2;

/// The 256×256 quarter a tile contributes to its parent: `src` box-filtered by 2 (same rules as
/// [`downscale_into`]). Malformed input (odd or wrong-sized) yields a zeroed `width/2 × height/2`
/// image rather than a panic.
pub fn downscale_half(src: &Image) -> Image {
    let mut dst = Image::new(src.width / 2, src.height / 2);
    downscale_into(src, &mut dst, 0, 0);
    dst
}

/// Build a 512×512 parent tile from up to four 256×256 quarters, in order NW, NE, SW, SE, i.e.
/// index `i` goes to `((i % 2) * 256, (i / 2) * 256)`. Missing quarters (and quarters of the
/// wrong size) stay transparent.
pub fn compose(quarters: [Option<&Image>; 4]) -> Image {
    let mut dst = Image::tile();
    let (q, dst_w) = (QUARTER_SIZE as usize, TILE_SIZE as usize);
    let row_bytes = q * 4;
    for (i, quarter) in quarters.into_iter().enumerate() {
        let Some(src) = quarter else { continue };
        if src.width != QUARTER_SIZE || src.height != QUARTER_SIZE || src.rgba.len() != q * q * 4 {
            continue;
        }
        let (ox, oz) = ((i % 2) * q, (i / 2) * q);
        for y in 0..q {
            let s = &src.rgba[y * row_bytes..(y + 1) * row_bytes];
            let d = ((oz + y) * dst_w + ox) * 4;
            dst.rgba[d..d + row_bytes].copy_from_slice(s);
        }
    }
    dst
}

/// True if any pixel of `img` has non-zero alpha.
pub fn has_visible(img: &Image) -> bool {
    img.rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 0)
}

/// Mean of the non-zero samples of a 2×2 block. 0 only when all four are 0, so "no data" stays
/// "no data" and a single visible sample is never diluted by its empty neighbours.
#[inline]
fn mean_nonzero(p: [u16; 4]) -> u16 {
    if p[0] != 0 && p[1] != 0 && p[2] != 0 && p[3] != 0 {
        return ((u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]) + u32::from(p[3]) + 2) >> 2) as u16;
    }
    let mut sum = 0u32;
    let mut n = 0u32;
    for v in p {
        if v != 0 {
            sum += u32::from(v);
            n += 1;
        }
    }
    if n == 0 {
        return 0;
    }
    // The mean of values in 1..=65535 is in that range; the cap only guards the cast.
    ((sum + n / 2) / n).min(u32::from(u16::MAX)) as u16
}

/// True if any sample of `h` is non-zero.
pub fn has_height(h: &HeightImage) -> bool {
    h.data.iter().any(|&v| v != 0)
}

/// The 256×256 height quarter a height tile contributes to its parent: 2×2 [`mean_nonzero`] over
/// `src`. Malformed input (odd or wrong-sized) yields a zeroed `width/2 × height/2` image.
pub fn downscale_half_height(src: &HeightImage) -> HeightImage {
    let (sw, sh) = (src.width as usize, src.height as usize);
    let mut dst = HeightImage::new(src.width / 2, src.height / 2);
    if sw == 0 || sh == 0 || sw % 2 != 0 || sh % 2 != 0 || src.data.len() != sw * sh {
        return dst;
    }
    let qw = sw / 2;
    for dy in 0..sh / 2 {
        let top = &src.data[2 * dy * sw..(2 * dy + 1) * sw];
        let bot = &src.data[(2 * dy + 1) * sw..(2 * dy + 2) * sw];
        let out = &mut dst.data[dy * qw..(dy + 1) * qw];
        for (dx, o) in out.iter_mut().enumerate() {
            *o = mean_nonzero([top[2 * dx], top[2 * dx + 1], bot[2 * dx], bot[2 * dx + 1]]);
        }
    }
    dst
}

/// Build a 512×512 height tile from up to four 256×256 quarters, NW, NE, SW, SE, as
/// [`compose`] does for colour. Missing or wrong-sized quarters stay 0 (no data).
pub fn compose_heights(quarters: [Option<&HeightImage>; 4]) -> HeightImage {
    let mut dst = HeightImage::tile();
    let (q, dst_w) = (QUARTER_SIZE as usize, TILE_SIZE as usize);
    for (i, quarter) in quarters.into_iter().enumerate() {
        let Some(src) = quarter else { continue };
        if src.width != QUARTER_SIZE || src.height != QUARTER_SIZE || src.data.len() != q * q {
            continue;
        }
        let (ox, oz) = ((i % 2) * q, (i / 2) * q);
        for y in 0..q {
            let d = (oz + y) * dst_w + ox;
            dst.data[d..d + q].copy_from_slice(&src.data[y * q..(y + 1) * q]);
        }
    }
    dst
}

/// Build and write one lod `lod` tile at `(px, pz)` from its four lod `lod-1` children.
///
/// A child found in `quarters` (its 256×256 quarter, already in memory) is used directly. Any
/// other child is read from disk and downscaled; a missing child counts as transparent, and a
/// child that is not 512×512 is treated as missing (corrupt or stale, re-rendered by lod 0).
///
/// Returns the parent's own quarter when `keep_quarter` is set and the parent has visible pixels,
/// so the caller can build the next level without re-reading this tile. `write_tile` deletes
/// fully transparent tiles, so `None` is also the correct disk state for them.
pub fn rebuild_parent(
    out: &Path,
    world: &str,
    lod: u32,
    (px, pz): (i32, i32),
    quarters: &HashMap<(i32, i32), Image>,
    fmt: Format,
    keep_quarter: bool,
) -> Result<Option<Image>> {
    let mut coords = [(0i32, 0i32); 4];
    let mut loaded: [Option<Image>; 4] = [None, None, None, None];
    for i in 0..4 {
        let c = (px * 2 + (i % 2) as i32, pz * 2 + (i / 2) as i32);
        coords[i] = c;
        if !quarters.contains_key(&c) {
            let path = tile_path(out, world, lod - 1, c.0, c.1, fmt.ext());
            loaded[i] = read_tile(&path, fmt)?
                .filter(|t| t.width == TILE_SIZE && t.height == TILE_SIZE)
                .map(|t| downscale_half(&t));
        }
    }
    let refs: [Option<&Image>; 4] = std::array::from_fn(|i| quarters.get(&coords[i]).or(loaded[i].as_ref()));
    let parent_img = compose(refs);
    write_tile(&tile_path(out, world, lod, px, pz, fmt.ext()), &parent_img, fmt)?;
    if keep_quarter {
        let q = downscale_half(&parent_img);
        if has_visible(&q) {
            return Ok(Some(q));
        }
    }
    Ok(None)
}

/// Height counterpart of [`rebuild_parent`]: builds and writes one lod `lod` height tile at
/// `(px, pz)` from its four children. Children in `quarters` are used directly; any other child is
/// read from its height tile on disk, and a missing one counts as all zero (no data).
///
/// Returns the parent's height quarter when `keep_quarter` is set and it has data.
pub fn rebuild_parent_height(
    out: &Path,
    world: &str,
    lod: u32,
    (px, pz): (i32, i32),
    quarters: &HashMap<(i32, i32), HeightImage>,
    keep_quarter: bool,
) -> Result<Option<HeightImage>> {
    let mut coords = [(0i32, 0i32); 4];
    let mut loaded: [Option<HeightImage>; 4] = [None, None, None, None];
    for i in 0..4 {
        let c = (px * 2 + (i % 2) as i32, pz * 2 + (i / 2) as i32);
        coords[i] = c;
        if !quarters.contains_key(&c) {
            let path = height_tile_path(out, world, lod - 1, c.0, c.1);
            loaded[i] = read_height_tile(&path)?
                .filter(|t| t.width == TILE_SIZE && t.height == TILE_SIZE)
                .map(|t| downscale_half_height(&t));
        }
    }
    let refs: [Option<&HeightImage>; 4] = std::array::from_fn(|i| quarters.get(&coords[i]).or(loaded[i].as_ref()));
    let parent_img = compose_heights(refs);
    write_height_tile(&height_tile_path(out, world, lod, px, pz), &parent_img)?;
    if keep_quarter {
        let q = downscale_half_height(&parent_img);
        if has_height(&q) {
            return Ok(Some(q));
        }
    }
    Ok(None)
}

/// Like [`rebuild_parent`], taking the four child quarters directly (NW, NE, SW, SE) plus a
/// 4-bit `known_mask` indicating which children were produced in this pass. A known child whose
/// slot is `None` is empty/transparent and does not touch disk; an unknown child (bit 0) is read
/// from disk as in [`rebuild_parent`].
#[allow(clippy::too_many_arguments)]
pub fn rebuild_parent_from_slots(
    out: &Path,
    world: &str,
    lod: u32,
    (px, pz): (i32, i32),
    slots: [Option<&Image>; 4],
    known_mask: u8,
    fmt: Format,
    keep_quarter: bool,
) -> Result<Option<Image>> {
    let mut loaded: [Option<Image>; 4] = [None, None, None, None];
    for (i, slot) in loaded.iter_mut().enumerate() {
        if (known_mask & (1 << i)) == 0 {
            let cx = px * 2 + (i % 2) as i32;
            let cz = pz * 2 + (i / 2) as i32;
            let path = tile_path(out, world, lod - 1, cx, cz, fmt.ext());
            *slot = read_tile(&path, fmt)?
                .filter(|t| t.width == TILE_SIZE && t.height == TILE_SIZE)
                .map(|t| downscale_half(&t));
        }
    }
    let refs: [Option<&Image>; 4] = std::array::from_fn(|i| {
        if (known_mask & (1 << i)) != 0 { slots[i] } else { loaded[i].as_ref() }
    });
    PARENT_IMG.with(|cell| {
        let mut parent_img = cell.borrow_mut();
        compose_into(refs, &mut parent_img);
        write_tile(&tile_path(out, world, lod, px, pz, fmt.ext()), &parent_img, fmt)?;
        if keep_quarter {
            let q = downscale_half(&parent_img);
            if has_visible(&q) {
                return Ok(Some(q));
            }
        }
        Ok(None)
    })
}

/// Height counterpart of [`rebuild_parent_from_slots`].
pub fn rebuild_parent_height_from_slots(
    out: &Path,
    world: &str,
    lod: u32,
    (px, pz): (i32, i32),
    slots: [Option<&HeightImage>; 4],
    known_mask: u8,
    keep_quarter: bool,
) -> Result<Option<HeightImage>> {
    let mut loaded: [Option<HeightImage>; 4] = [None, None, None, None];
    for (i, slot) in loaded.iter_mut().enumerate() {
        if (known_mask & (1 << i)) == 0 {
            let cx = px * 2 + (i % 2) as i32;
            let cz = pz * 2 + (i / 2) as i32;
            let path = height_tile_path(out, world, lod - 1, cx, cz);
            *slot = read_height_tile(&path)?
                .filter(|t| t.width == TILE_SIZE && t.height == TILE_SIZE)
                .map(|t| downscale_half_height(&t));
        }
    }
    let refs: [Option<&HeightImage>; 4] = std::array::from_fn(|i| {
        if (known_mask & (1 << i)) != 0 { slots[i] } else { loaded[i].as_ref() }
    });
    PARENT_HIMG.with(|cell| {
        let mut parent_img = cell.borrow_mut();
        compose_heights_into(refs, &mut parent_img);
        write_height_tile(&height_tile_path(out, world, lod, px, pz), &parent_img)?;
        if keep_quarter {
            let q = downscale_half_height(&parent_img);
            if has_height(&q) {
                return Ok(Some(q));
            }
        }
        Ok(None)
    })
}

/// Rebuild lod 1..=max_lod tiles that are ancestors of the given lod-0 tiles, colour and height
/// alike. Each ancestor is rebuilt once even if several children changed. Reads children from
/// disk, sequentially.
///
/// The engine uses the in-memory, level-parallel variant; this is the disk-only reference
/// implementation with the same output.
pub fn rebuild_ancestors(out: &Path, world: &str, changed: &[(i32, i32)], max_lod: u32, fmt: Format) -> Result<()> {
    let none = HashMap::new();
    let none_heights: HashMap<(i32, i32), HeightImage> = HashMap::new();
    let mut current: BTreeSet<(i32, i32)> = changed.iter().copied().collect();
    for lod in 1..=max_lod {
        if current.is_empty() {
            break;
        }
        let parents: BTreeSet<(i32, i32)> = current.iter().map(|&(tx, tz)| parent(tx, tz)).collect();
        for &p in &parents {
            rebuild_parent(out, world, lod, p, &none, fmt, false)?;
            rebuild_parent_height(out, world, lod, p, &none_heights, false)?;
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
    fn downscale_half_matches_quadrant_zero() {
        let mut src = Image::tile();
        for (i, p) in src.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *p = [(i % 251) as u8, (i % 97) as u8, 7, if i % 5 == 0 { 0 } else { 255 }];
        }
        let q = downscale_half(&src);
        assert_eq!((q.width, q.height), (256, 256));
        let mut expect = Image::tile();
        downscale_into(&src, &mut expect, 0, 0);
        for y in 0..256u32 {
            for x in 0..256u32 {
                assert_eq!(get(&q, x, y), get(&expect, x, y));
            }
        }
    }

    #[test]
    fn downscale_half_malformed_input_is_zeroed() {
        let q = downscale_half(&Image::new(3, 4));
        assert!(q.rgba.iter().all(|&b| b == 0));
        let empty = downscale_half(&Image::new(0, 0));
        assert!(empty.rgba.is_empty());
    }

    fn uniform_h(size: u32, v: u16) -> HeightImage {
        HeightImage { width: size, height: size, data: vec![v; (size * size) as usize] }
    }

    #[test]
    fn height_mean_ignores_zeros_and_is_zero_only_if_all_zero() {
        assert_eq!(mean_nonzero([0, 0, 0, 0]), 0);
        // A single visible sample is not diluted by its empty neighbours.
        assert_eq!(mean_nonzero([100, 0, 0, 0]), 100);
        assert_eq!(mean_nonzero([100, 200, 0, 0]), 150);
        // Rounds to nearest; a non-zero mean never becomes zero.
        assert_eq!(mean_nonzero([1, 0, 0, 0]), 1);
        assert_eq!(mean_nonzero([1, 2, 0, 0]), 2);
        assert_eq!(mean_nonzero([3, 4, 0, 0]), 4);
        assert_eq!(mean_nonzero([u16::MAX; 4]), u16::MAX);
        assert_eq!(mean_nonzero([1, 2, 3, 4]), 3);
    }

    #[test]
    fn downscale_height_quarter_and_malformed() {
        let mut src = HeightImage::new(4, 4);
        // Block (0,0): 10, 20, 30, 0 -> mean of the three non-zero samples = 20.
        src.data[0] = 10;
        src.data[1] = 20;
        src.data[4] = 30;
        // Block (1,0): all zero -> 0.
        // Block (0,1): one sample 7 -> 7.
        src.data[2 * 4] = 7;
        // Block (1,1): all 65535 -> 65535.
        for (x, y) in [(2, 2), (3, 2), (2, 3), (3, 3)] {
            src.data[y * 4 + x] = u16::MAX;
        }
        let q = downscale_half_height(&src);
        assert_eq!((q.width, q.height), (2, 2));
        assert_eq!(q.data, vec![20, 0, 7, u16::MAX]);

        let bad = downscale_half_height(&HeightImage { width: 3, height: 4, data: vec![9; 12] });
        assert_eq!((bad.width, bad.height), (1, 2));
        assert!(bad.data.iter().all(|&v| v == 0));
        assert!(downscale_half_height(&HeightImage::new(0, 0)).data.is_empty());
    }

    #[test]
    fn compose_heights_places_quarters_and_zero_fills_missing() {
        let nw = uniform_h(256, 11);
        let se = uniform_h(256, 44);
        let bad = uniform_h(512, 9);
        let p = compose_heights([Some(&nw), None, None, Some(&se)]);
        assert_eq!((p.width, p.height), (512, 512));
        let at = |x: usize, y: usize| p.data[y * 512 + x];
        assert_eq!(at(0, 0), 11);
        assert_eq!(at(255, 255), 11);
        assert_eq!(at(256, 0), 0);
        assert_eq!(at(0, 256), 0);
        assert_eq!(at(511, 511), 44);
        // Wrong-sized quarters are skipped.
        assert!(compose_heights([Some(&bad), None, None, None]).data.iter().all(|&v| v == 0));
        assert!(!has_height(&compose_heights([None; 4])));
    }

    #[test]
    fn rebuild_parent_height_keeps_quarter_only_with_data() {
        let tmp = TempDir::new("hparent");
        let out = tmp.0.as_path();
        // Children (0,0) = 100 and (1,1) = 300; (1,0) and (0,1) absent.
        crate::encode::write_height_tile(&height_tile_path(out, "w", 0, 0, 0), &uniform_h(512, 100)).unwrap();
        crate::encode::write_height_tile(&height_tile_path(out, "w", 0, 1, 1), &uniform_h(512, 300)).unwrap();
        let none = HashMap::new();
        let q = rebuild_parent_height(out, "w", 1, (0, 0), &none, true).unwrap().expect("has data");
        assert_eq!((q.width, q.height), (256, 256));
        assert_eq!(q.data[0], 100);
        assert_eq!(q.data[255 * 256 + 255], 300);
        assert_eq!(q.data[127 * 256 + 127], 100, "NW quadrant");
        let parent = crate::encode::read_height_tile(&height_tile_path(out, "w", 1, 0, 0)).unwrap().unwrap();
        assert_eq!(parent.data[0], 100);
        assert_eq!(parent.data[511 * 512 + 511], 300);
        assert_eq!(parent.data[10 * 512 + 300], 0, "NE quadrant (x 300, y 10) has no child");
        // An all-empty parent writes nothing and keeps no quarter.
        assert!(rebuild_parent_height(out, "w", 1, (5, 5), &none, true).unwrap().is_none());
        assert!(!height_tile_path(out, "w", 1, 5, 5).exists());
    }

    /// The disk reference rebuild builds heights as well as colour, with missing children as zeros.
    #[test]
    fn rebuild_ancestors_builds_heights_with_missing_children() {
        let tmp = TempDir::new("hancestors");
        let out = tmp.0.as_path();
        let fmt = Format::Png;
        write_tile(&tile_path(out, "w", 0, 0, 0, "png"), &uniform(512, [9, 9, 9, 255]), fmt).unwrap();
        write_tile(&tile_path(out, "w", 0, 1, 0, "png"), &uniform(512, [9, 9, 9, 255]), fmt).unwrap();
        write_tile(&tile_path(out, "w", 0, 0, 1, "png"), &uniform(512, [9, 9, 9, 255]), fmt).unwrap();
        crate::encode::write_height_tile(&height_tile_path(out, "w", 0, 0, 0), &uniform_h(512, 100)).unwrap();
        crate::encode::write_height_tile(&height_tile_path(out, "w", 0, 1, 0), &HeightImage::new(512, 512)).unwrap();
        crate::encode::write_height_tile(&height_tile_path(out, "w", 0, 0, 1), &uniform_h(512, 200)).unwrap();
        rebuild_ancestors(out, "w", &[(0, 0), (1, 0), (0, 1)], 1, fmt).unwrap();

        let h = crate::encode::read_height_tile(&height_tile_path(out, "w", 1, 0, 0)).unwrap().unwrap();
        let at = |x: usize, y: usize| h.data[y * 512 + x];
        assert_eq!(at(0, 0), 100);
        assert_eq!(at(300, 0), 0);
        assert_eq!(at(0, 300), 200);
        assert_eq!(at(300, 300), 0, "SE child absent");
    }

    #[test]
    fn compose_places_quarters_nw_ne_sw_se() {
        let nw = uniform(256, [1, 0, 0, 255]);
        let ne = uniform(256, [2, 0, 0, 255]);
        let se = uniform(256, [4, 0, 0, 255]);
        let p = compose([Some(&nw), Some(&ne), None, Some(&se)]);
        assert_eq!((p.width, p.height), (512, 512));
        assert_eq!(get(&p, 0, 0), [1, 0, 0, 255]);
        assert_eq!(get(&p, 255, 255), [1, 0, 0, 255]);
        assert_eq!(get(&p, 256, 0), [2, 0, 0, 255]);
        assert_eq!(get(&p, 511, 255), [2, 0, 0, 255]);
        assert_eq!(get(&p, 0, 256), [0; 4]);
        assert_eq!(get(&p, 300, 300), [4, 0, 0, 255]);
        assert_eq!(get(&p, 511, 511), [4, 0, 0, 255]);
    }

    #[test]
    fn compose_skips_wrong_sized_quarters() {
        let bad = uniform(512, [9, 9, 9, 255]);
        let p = compose([Some(&bad), None, None, None]);
        assert!(p.rgba.iter().all(|&b| b == 0));
    }

    #[test]
    fn compose_of_downscaled_children_equals_downscale_into_quadrants() {
        // The quarter-based construction must match the classic per-quadrant downscale.
        let mut children = Vec::new();
        for i in 0..4u32 {
            let mut img = Image::tile();
            for (j, p) in img.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let v = (j as u32).wrapping_mul(31).wrapping_add(i * 77);
                *p = [v as u8, (v >> 8) as u8, i as u8, if j % 3 == 0 { 0 } else { 200 }];
            }
            children.push(img);
        }
        let quarters: Vec<Image> = children.iter().map(downscale_half).collect();
        let composed = compose([Some(&quarters[0]), Some(&quarters[1]), Some(&quarters[2]), Some(&quarters[3])]);
        let mut expect = Image::tile();
        for (i, c) in children.iter().enumerate() {
            downscale_into(c, &mut expect, (i % 2) as u32, (i / 2) as u32);
        }
        assert_eq!(composed.rgba, expect.rgba);
    }

    #[test]
    fn has_visible_detects_alpha() {
        assert!(!has_visible(&Image::tile()));
        let mut img = Image::tile();
        img.rgba[4 * 300 + 3] = 1;
        assert!(has_visible(&img));
    }

    #[test]
    fn rebuild_parent_uses_in_memory_quarters() {
        let tmp = TempDir::new("parent-mem");
        let out = tmp.0.as_path();
        let fmt = Format::Png;
        let red = uniform(512, [255, 0, 0, 255]);
        // Child (-1,0) is only in memory; child (-2,0) is on disk.
        write_tile(&tile_path(out, "w", 0, -2, 0, "png"), &uniform(512, [0, 0, 255, 255]), fmt).unwrap();
        let mut quarters = HashMap::new();
        quarters.insert((-1, 0), downscale_half(&red));
        let q = rebuild_parent(out, "w", 1, (-1, 0), &quarters, fmt, true).unwrap().unwrap();
        // Child (-2,0) is quadrant 0 (NW), child (-1,0) is quadrant 1 (NE).
        assert_eq!(get(&q, 0, 0), [0, 0, 255, 255]);
        assert_eq!(get(&q, 400, 0), [255, 0, 0, 255]);
        let on_disk = read_tile(&tile_path(out, "w", 1, -1, 0, "png"), fmt).unwrap().unwrap();
        assert_eq!(get(&on_disk, 400, 10), [255, 0, 0, 255]);
        assert_eq!(get(&on_disk, 10, 10), [0, 0, 255, 255]);
    }

    #[test]
    fn rebuild_with_no_changes_is_noop() {
        let tmp = TempDir::new("noop");
        rebuild_ancestors(tmp.0.as_path(), "w", &[], 6, Format::Png).unwrap();
        assert!(!tmp.0.join("tiles").exists());
    }
}
