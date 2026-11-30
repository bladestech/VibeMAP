//! Compiled-in fallback palette for standalone use, plus the name heuristic used for unknown
//! blocks. Colours are hand-picked approximations, not derived from Mojang assets.

use crate::{BlockEntry, PaletteFile};

/// ~200+ common vanilla blocks and all vanilla overworld/nether/end biomes.
pub fn builtin_palette_file() -> PaletteFile {
    todo!()
}

/// Heuristic colour for an unknown block name (namespaced). Never fails.
/// e.g. `*_log`/`*_wood` bark brown, `*_leaves` grey with Foliage tint, `*_planks` tan,
/// `*glass*` translucent, `*_carpet`/`*_wool`/`*_concrete` by dye colour in the name,
/// `*_ore` stone grey, `*button`/`*torch`/`*sign`/`*rail` invisible (alpha 0).
pub fn heuristic(name: &str) -> BlockEntry {
    todo!()
}
