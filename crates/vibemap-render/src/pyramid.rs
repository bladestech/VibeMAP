//! Zoom pyramid. lod k tile (tx, tz) is built from the four lod k-1 tiles
//! (2tx..=2tx+1, 2tz..=2tz+1), each downscaled 2× into one quadrant.
//! Downscale is a 2×2 box filter that averages only non-transparent pixels
//! (a pixel is transparent only if all four sources are).

use crate::encode::Format;
use crate::{Image, Result};
use std::path::Path;

/// Downscale `src` (512×512) by 2 into quadrant (qx, qz ∈ {0,1}) of `dst` (512×512).
pub fn downscale_into(src: &Image, dst: &mut Image, qx: u32, qz: u32) { todo!() }

/// Parent tile coords of (tx, tz): floor division by 2.
pub fn parent(tx: i32, tz: i32) -> (i32, i32) { (tx.div_euclid(2), tz.div_euclid(2)) }

/// Rebuild lod 1..=max_lod tiles that are ancestors of the given lod-0 tiles. Each ancestor is
/// rebuilt once even if several children changed. Reads children from disk.
pub fn rebuild_ancestors(out: &Path, world: &str, changed: &[(i32, i32)], max_lod: u32, fmt: Format) -> Result<()> {
    todo!()
}
