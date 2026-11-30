//! Tile encoding/decoding. Lossless WebP (default) and PNG. Writes are atomic
//! (write to `<path>.tmp`, then rename) so the web server never serves half-written tiles.

use crate::{Image, Result};
use std::path::Path;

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

pub fn encode(img: &Image, fmt: Format, out: &mut Vec<u8>) -> Result<()> { todo!() }
pub fn decode(bytes: &[u8], fmt: Format) -> Result<Image> { todo!() }
/// Encode and atomically write, creating parent dirs. A fully transparent image deletes the file instead.
pub fn write_tile(path: &Path, img: &Image, fmt: Format) -> Result<()> { todo!() }
/// Read a tile if it exists; Ok(None) if missing.
pub fn read_tile(path: &Path, fmt: Format) -> Result<Option<Image>> { todo!() }
