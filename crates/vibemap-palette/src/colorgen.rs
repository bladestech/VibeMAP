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

use crate::{PaletteFile, Result};
use std::path::Path;

pub fn generate_from_client_jar(jar: &Path) -> Result<PaletteFile> {
    todo!()
}
