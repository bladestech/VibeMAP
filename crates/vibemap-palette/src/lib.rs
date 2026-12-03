//! Block and biome colour tables.
//!
//! Block names are interned to dense [`BlockId`]s so the render hot path is an array index.
//! Unknown names get a heuristic colour (by name patterns) and are interned on first sight;
//! interning takes a write lock only on a miss, and callers are expected to cache per-section
//! palette → BlockId maps, so misses are rare.
#![forbid(unsafe_code)]

use parking_lot::RwLock;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;
use thiserror::Error;

pub mod colorgen;
pub mod fallback;

#[derive(Debug, Error)]
pub enum PaletteError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("zip: {0}")]
    Zip(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, PaletteError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BiomeId(pub u16);

/// Well-known ids, guaranteed by every palette.
impl BlockId {
    pub const AIR: BlockId = BlockId(0);
    pub const WATER: BlockId = BlockId(1);
}
impl BiomeId {
    pub const PLAINS: BiomeId = BiomeId(0);
}

/// Shared id returned once all interning slots are used up. Never assigned to a real name.
const UNKNOWN_BLOCK: u16 = u16::MAX;
/// Number of interning slots for blocks (ids `0..UNKNOWN_BLOCK`).
const BLOCK_CAPACITY: usize = UNKNOWN_BLOCK as usize;
/// Number of interning slots for biomes. Biomes past this copy the plains colours without a
/// dedicated id, so `biome()` falls back to `BiomeId::PLAINS`.
const BIOME_CAPACITY: usize = 65536;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Tint {
    #[default]
    None,
    Grass,
    Foliage,
    Water,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockColor {
    pub rgba: [u8; 4],
    pub tint: Tint,
}

impl BlockColor {
    pub fn is_invisible(&self) -> bool { self.rgba[3] == 0 }
    pub fn is_opaque(&self) -> bool { self.rgba[3] == 255 }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BiomeColors {
    pub grass: [u8; 3],
    pub foliage: [u8; 3],
    pub water: [u8; 3],
}

/// On-disk palette format (ARCHITECTURE.md §4.3).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PaletteFile {
    pub version: u32,
    pub blocks: std::collections::BTreeMap<String, BlockEntry>,
    pub biomes: std::collections::BTreeMap<String, BiomeColors>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct BlockEntry {
    pub rgba: [u8; 4],
    #[serde(default)]
    pub tint: Tint,
}

const TRANSPARENT: BlockColor = BlockColor { rgba: [0, 0, 0, 0], tint: Tint::None };
/// Used when a biome name is unknown and no plains entry exists yet.
const DEFAULT_PLAINS: BiomeColors = BiomeColors { grass: [145, 189, 89], foliage: [119, 171, 47], water: [63, 118, 228] };
const DEFAULT_WATER: BlockColor = BlockColor { rgba: [63, 118, 228, 255], tint: Tint::Water };
const AIR_ALIASES: [&str; 3] = ["minecraft:air", "minecraft:cave_air", "minecraft:void_air"];

/// How a block takes part in 3D terrain heights. Trees and tall plants are left out of the
/// height so forests don't turn into one-block spikes; their colour still shows from above.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Vegetation {
    /// Counts as terrain.
    #[default]
    No,
    /// Leaves, wart caps, mushroom blocks, vines, bamboo, cane, cactus...: when a column's top
    /// block is one of these, the height drops through it to the ground.
    Canopy,
    /// Logs, wood, stems, hyphae, mangrove roots: skipped only below a canopy block, so log
    /// buildings keep their height while tree trunks don't.
    Trunk,
}

/// Classify a namespaced block name. Pure name heuristics; unknown modded blocks are terrain.
pub fn vegetation_of(name: &str) -> Vegetation {
    let n = name.rsplit(':').next().unwrap_or(name);
    let n = n.split('[').next().unwrap_or(n);
    const CANOPY: [&str; 18] = [
        "nether_wart_block", "warped_wart_block", "shroomlight", "mushroom_stem", "bamboo",
        "sugar_cane", "cactus", "vine", "cave_vines", "cave_vines_plant", "weeping_vines",
        "weeping_vines_plant", "twisting_vines", "twisting_vines_plant", "azalea",
        "flowering_azalea", "pale_hanging_moss", "cocoa",
    ];
    if n.ends_with("_leaves") || n.ends_with("_mushroom_block") || CANOPY.contains(&n) {
        return Vegetation::Canopy;
    }
    if (n.ends_with("_log") || n.ends_with("_wood") || n.ends_with("_stem") || n.ends_with("_hyphae") || n == "mangrove_roots")
        && !n.starts_with("stripped_")
    {
        return Vegetation::Trunk;
    }
    Vegetation::No
}

/// Name → id table for one kind of palette entry, plus the reverse list.
#[derive(Default)]
struct NameTable {
    ids: FxHashMap<Box<str>, u16>,
    names: Vec<Box<str>>,
}

/// Loaded, interned palette. `Sync`; share via `Arc`.
///
/// Performance contract:
/// - `color()` / `biome_colors()` must be lock-free (e.g. a fixed `Box<[OnceLock<BlockColor>]>`
///   of capacity 65536 written once per id at intern time).
/// - `block()` / `biome()` may take a lock on miss; hot callers (vibemap-world's ChunkDecoder)
///   keep a per-thread name → id cache in front of it.
pub struct Palette {
    blocks: RwLock<NameTable>,
    /// Colour and vegetation class per block id, packed into one slot so lookups hit one cache line.
    block_info: Box<[OnceLock<(BlockColor, Vegetation)>]>,
    biomes: RwLock<NameTable>,
    biome_colors: Box<[OnceLock<BiomeColors>]>,
}

/// Prefix a name with `minecraft:` when it has no namespace. Allocates only in that case.
fn normalize(name: &str) -> Cow<'_, str> {
    if name.contains(':') {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(format!("minecraft:{name}"))
    }
}

fn normalize_owned(name: String) -> String {
    if name.contains(':') { name } else { format!("minecraft:{name}") }
}

fn new_slots<T>(n: usize) -> Box<[OnceLock<T>]> {
    (0..n).map(|_| OnceLock::new()).collect()
}

impl Palette {
    fn empty() -> Self {
        let block_info = new_slots::<(BlockColor, Vegetation)>(BLOCK_CAPACITY + 1);
        // The shared "unknown" slot gets a neutral colour so renders never show a hole.
        let _ = block_info[UNKNOWN_BLOCK as usize]
            .set((BlockColor { rgba: [128, 128, 128, 255], tint: Tint::None }, Vegetation::No));
        Palette {
            blocks: RwLock::new(NameTable::default()),
            block_info,
            biomes: RwLock::new(NameTable::default()),
            biome_colors: new_slots::<BiomeColors>(BIOME_CAPACITY),
        }
    }

    /// Build from a palette file. Air variants (air, cave_air, void_air) map to BlockId::AIR,
    /// water to BlockId::WATER, plains to BiomeId::PLAINS, regardless of file content.
    pub fn from_file(file: PaletteFile) -> Self {
        let pal = Palette::empty();

        // Reserved block ids, in order: AIR = 0, WATER = 1.
        {
            let mut t = pal.blocks.write();
            let air = t.insert_new("minecraft:air".into());
            debug_assert_eq!(air, BlockId::AIR.0);
            for alias in &AIR_ALIASES[1..] {
                t.ids.insert((*alias).into(), air);
            }
            let _ = pal.block_info[air as usize]
                .set((BlockColor { rgba: [0, 0, 0, 0], tint: Tint::None }, Vegetation::No));

            let water_key = "minecraft:water";
            let water = t.insert_new(water_key.into());
            debug_assert_eq!(water, BlockId::WATER.0);
            let water_entry = file.blocks.get(water_key).or_else(|| file.blocks.get("water"));
            let water_color = match water_entry {
                Some(e) => BlockColor { rgba: e.rgba, tint: Tint::Water },
                None => DEFAULT_WATER,
            };
            let _ = pal.block_info[water as usize].set((water_color, Vegetation::No));
        }

        // Reserved biome id, PLAINS = 0.
        {
            let mut t = pal.biomes.write();
            let plains = t.insert_new("minecraft:plains".into());
            debug_assert_eq!(plains, BiomeId::PLAINS.0);
            let colors = file.biomes.get("minecraft:plains").copied().unwrap_or(DEFAULT_PLAINS);
            let _ = pal.biome_colors[plains as usize].set(colors);
        }

        {
            let mut t = pal.blocks.write();
            for (name, entry) in &file.blocks {
                let key = normalize(name);
                if t.ids.contains_key(key.as_ref()) || t.names.len() >= BLOCK_CAPACITY {
                    continue;
                }
                let veg = vegetation_of(&key);
                let id = t.insert_new(key.into_owned().into());
                let _ = pal.block_info[id as usize]
                    .set((BlockColor { rgba: entry.rgba, tint: entry.tint }, veg));
            }
        }
        {
            let mut t = pal.biomes.write();
            for (name, colors) in &file.biomes {
                let key = normalize(name);
                if t.ids.contains_key(key.as_ref()) || t.names.len() >= BIOME_CAPACITY {
                    continue;
                }
                let id = t.insert_new(key.into_owned().into());
                let _ = pal.biome_colors[id as usize].set(*colors);
            }
        }
        pal
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)?;
        let file: PaletteFile = serde_json::from_str(&text)?;
        Ok(Self::from_file(file))
    }

    /// The compiled-in fallback palette.
    pub fn builtin() -> Self { Self::from_file(fallback::builtin_palette_file()) }

    /// Merge: entries from `overlay` win. Names are normalized before merging, so `"stone"` in
    /// the overlay replaces `"minecraft:stone"` in the base.
    pub fn merged(base: PaletteFile, overlay: PaletteFile) -> Self {
        let mut blocks: BTreeMap<String, BlockEntry> = BTreeMap::new();
        for (k, v) in base.blocks {
            blocks.insert(normalize_owned(k), v);
        }
        for (k, v) in overlay.blocks {
            blocks.insert(normalize_owned(k), v);
        }
        let mut biomes: BTreeMap<String, BiomeColors> = BTreeMap::new();
        for (k, v) in base.biomes {
            biomes.insert(normalize_owned(k), v);
        }
        for (k, v) in overlay.biomes {
            biomes.insert(normalize_owned(k), v);
        }
        Self::from_file(PaletteFile { version: overlay.version.max(base.version), blocks, biomes })
    }

    /// Intern a namespaced block name ("minecraft:stone"). Names without namespace get "minecraft:".
    pub fn block(&self, name: &str) -> BlockId {
        let key = normalize(name);
        let hit = self.blocks.read().ids.get(key.as_ref()).copied();
        match hit {
            Some(id) => BlockId(id),
            None => self.intern_block_miss(&key),
        }
    }

    #[cold]
    fn intern_block_miss(&self, key: &str) -> BlockId {
        let mut t = self.blocks.write();
        if let Some(&id) = t.ids.get(key) {
            return BlockId(id);
        }
        if t.names.len() >= BLOCK_CAPACITY {
            return BlockId(UNKNOWN_BLOCK);
        }
        let entry = fallback::heuristic(key);
        let id = t.insert_new(key.into());
        let _ = self.block_info[id as usize]
            .set((BlockColor { rgba: entry.rgba, tint: entry.tint }, vegetation_of(key)));
        BlockId(id)
    }

    pub fn biome(&self, name: &str) -> BiomeId {
        let key = normalize(name);
        let hit = self.biomes.read().ids.get(key.as_ref()).copied();
        match hit {
            Some(id) => BiomeId(id),
            None => self.intern_biome_miss(&key),
        }
    }

    #[cold]
    fn intern_biome_miss(&self, key: &str) -> BiomeId {
        let mut t = self.biomes.write();
        if let Some(&id) = t.ids.get(key) {
            return BiomeId(id);
        }
        if t.names.len() >= BIOME_CAPACITY {
            return BiomeId::PLAINS;
        }
        // Unknown biomes copy the plains colours.
        let plains = self.biome_colors[0].get().copied().unwrap_or(DEFAULT_PLAINS);
        let colors = fallback::builtin_biome(key.rsplit(':').next().unwrap_or(key)).unwrap_or(plains);
        let id = t.insert_new(key.into());
        let _ = self.biome_colors[id as usize].set(colors);
        BiomeId(id)
    }

    /// Colour and vegetation class of a block in a single lock-free lookup.
    #[inline]
    pub fn color_and_veg(&self, id: BlockId) -> (BlockColor, Vegetation) {
        match self.block_info.get(id.0 as usize).and_then(OnceLock::get) {
            Some(&v) => v,
            None => (TRANSPARENT, Vegetation::No),
        }
    }

    #[inline]
    pub fn color(&self, id: BlockId) -> BlockColor {
        self.color_and_veg(id).0
    }

    /// Vegetation class of a block (lock-free, like [`color`](Self::color)).
    #[inline]
    pub fn vegetation(&self, id: BlockId) -> Vegetation {
        self.color_and_veg(id).1
    }

    #[inline]
    pub fn biome_colors(&self, id: BiomeId) -> BiomeColors {
        match self.biome_colors.get(id.0 as usize).and_then(OnceLock::get) {
            Some(c) => *c,
            None => self.biome_colors[0].get().copied().unwrap_or(DEFAULT_PLAINS),
        }
    }

    pub fn block_name(&self, id: BlockId) -> Option<String> {
        if id.0 == UNKNOWN_BLOCK {
            return Some("minecraft:unknown".to_string());
        }
        self.blocks.read().names.get(id.0 as usize).map(|s| s.to_string())
    }
}

impl NameTable {
    /// Append a new name. The caller must have checked that it is not present.
    fn insert_new(&mut self, name: Box<str>) -> u16 {
        let id = self.names.len() as u16;
        self.ids.insert(name.clone(), id);
        self.names.push(name);
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn vegetation_classes() {
        assert_eq!(vegetation_of("minecraft:oak_leaves"), Vegetation::Canopy);
        assert_eq!(vegetation_of("minecraft:red_mushroom_block"), Vegetation::Canopy);
        assert_eq!(vegetation_of("bamboo"), Vegetation::Canopy);
        assert_eq!(vegetation_of("minecraft:spruce_log"), Vegetation::Trunk);
        assert_eq!(vegetation_of("minecraft:crimson_stem"), Vegetation::Trunk);
        assert_eq!(vegetation_of("minecraft:stripped_oak_log"), Vegetation::No, "stripped logs are building material");
        assert_eq!(vegetation_of("minecraft:stone_bricks"), Vegetation::No);
        assert_eq!(vegetation_of("minecraft:grass_block"), Vegetation::No);
        let p = Palette::builtin();
        assert_eq!(p.vegetation(p.block("minecraft:birch_leaves")), Vegetation::Canopy);
        assert_eq!(p.vegetation(p.block("minecraft:some_modded_log")), Vegetation::Trunk, "interned on miss too");
        assert_eq!(p.vegetation(BlockId::AIR), Vegetation::No);
    }

    fn file_with(blocks: &[(&str, [u8; 4], Tint)], biomes: &[(&str, BiomeColors)]) -> PaletteFile {
        PaletteFile {
            version: 1,
            blocks: blocks
                .iter()
                .map(|&(n, rgba, tint)| (n.to_string(), BlockEntry { rgba, tint }))
                .collect(),
            biomes: biomes.iter().map(|&(n, c)| (n.to_string(), c)).collect(),
        }
    }

    #[test]
    fn reserved_ids_are_fixed() {
        let p = Palette::builtin();
        assert_eq!(p.block("minecraft:air"), BlockId::AIR);
        assert_eq!(p.block("air"), BlockId::AIR);
        assert_eq!(p.block("minecraft:cave_air"), BlockId::AIR);
        assert_eq!(p.block("minecraft:void_air"), BlockId::AIR);
        assert_eq!(p.block("minecraft:water"), BlockId::WATER);
        assert_eq!(p.biome("minecraft:plains"), BiomeId::PLAINS);
        assert_eq!(p.biome("plains"), BiomeId::PLAINS);
        assert!(p.color(BlockId::AIR).is_invisible());
        assert_eq!(p.color(BlockId::WATER).tint, Tint::Water);
        assert_eq!(p.block_name(BlockId::AIR).as_deref(), Some("minecraft:air"));
    }

    #[test]
    fn reserved_ids_ignore_file_air_and_force_water_tint() {
        let f = file_with(
            &[
                ("minecraft:air", [9, 9, 9, 255], Tint::Grass),
                ("minecraft:water", [10, 20, 30, 200], Tint::None),
            ],
            &[],
        );
        let p = Palette::from_file(f);
        assert!(p.color(BlockId::AIR).is_invisible());
        let w = p.color(BlockId::WATER);
        assert_eq!(w.rgba, [10, 20, 30, 200]);
        assert_eq!(w.tint, Tint::Water);
    }

    #[test]
    fn water_without_file_entry_uses_default_blue() {
        let p = Palette::from_file(PaletteFile::default());
        let w = p.color(BlockId::WATER);
        assert_eq!(w.tint, Tint::Water);
        assert_eq!(w.rgba, [63, 118, 228, 255]);
    }

    #[test]
    fn interning_is_stable_and_namespace_normalized() {
        let p = Palette::builtin();
        let a = p.block("minecraft:mystery_block_x");
        let b = p.block("mystery_block_x");
        let c = p.block("minecraft:mystery_block_x");
        assert_eq!(a, b);
        assert_eq!(a, c);
        assert_eq!(p.block_name(a).as_deref(), Some("minecraft:mystery_block_x"));
        assert_ne!(a, BlockId::AIR);
        assert_ne!(a, BlockId::WATER);
    }

    #[test]
    fn file_colours_are_used_and_unknown_names_use_heuristic() {
        let f = file_with(&[("minecraft:custom", [1, 2, 3, 4], Tint::Grass)], &[]);
        let p = Palette::from_file(f);
        let c = p.color(p.block("custom"));
        assert_eq!(c, BlockColor { rgba: [1, 2, 3, 4], tint: Tint::Grass });

        let leaves = p.color(p.block("minecraft:brand_new_leaves"));
        assert_eq!(leaves.tint, Tint::Foliage);
        let torch = p.color(p.block("minecraft:brand_new_torch"));
        assert!(torch.is_invisible());
    }

    #[test]
    fn merged_overlay_wins() {
        let base = file_with(
            &[("minecraft:stone", [1, 1, 1, 255], Tint::None), ("minecraft:dirt", [5, 5, 5, 255], Tint::None)],
            &[("minecraft:swamp", BiomeColors { grass: [1, 1, 1], foliage: [1, 1, 1], water: [1, 1, 1] })],
        );
        let overlay = file_with(
            &[("stone", [9, 9, 9, 255], Tint::Grass)],
            &[("minecraft:swamp", BiomeColors { grass: [7, 7, 7], foliage: [7, 7, 7], water: [7, 7, 7] })],
        );
        let p = Palette::merged(base, overlay);
        assert_eq!(p.color(p.block("minecraft:stone")), BlockColor { rgba: [9, 9, 9, 255], tint: Tint::Grass });
        assert_eq!(p.color(p.block("minecraft:dirt")).rgba, [5, 5, 5, 255]);
        assert_eq!(p.biome_colors(p.biome("minecraft:swamp")).grass, [7, 7, 7]);
    }

    #[test]
    fn unassigned_id_is_transparent() {
        let p = Palette::builtin();
        let c = p.color(BlockId(60000));
        assert_eq!(c.rgba, [0, 0, 0, 0]);
        assert!(c.is_invisible());
        assert_eq!(p.block_name(BlockId(60000)), None);
    }

    #[test]
    fn biomes_unknown_copy_plains_and_known_use_table() {
        let p = Palette::builtin();
        let plains = p.biome_colors(BiomeId::PLAINS);
        assert_eq!(plains.grass, [145, 189, 89]);
        let unknown = p.biome("minecraft:not_a_biome");
        assert_eq!(p.biome_colors(unknown), plains);
        let ocean = p.biome("minecraft:warm_ocean");
        assert_eq!(p.biome_colors(ocean).water, [67, 213, 238]);
        let swamp = p.biome_colors(p.biome("minecraft:swamp"));
        assert_eq!(swamp.grass, [106, 112, 57]);
    }

    #[test]
    fn concurrent_interning_is_consistent() {
        let p = Arc::new(Palette::builtin());
        let names: Vec<String> = (0..300).map(|i| format!("minecraft:concurrent_{i}")).collect();
        let handles: Vec<_> = (0..8)
            .map(|t| {
                let p = Arc::clone(&p);
                let names = names.clone();
                std::thread::spawn(move || {
                    // Each thread walks the names in a different rotation to create contention.
                    let mut out = vec![BlockId(0); names.len()];
                    for k in 0..names.len() {
                        let i = (k + t * 37) % names.len();
                        out[i] = p.block(&names[i]);
                    }
                    out
                })
            })
            .collect();
        let results: Vec<Vec<BlockId>> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        for i in 0..names.len() {
            let first = results[0][i];
            assert!(results.iter().all(|r| r[i] == first), "id mismatch for {}", names[i]);
            assert_eq!(p.block_name(first).as_deref(), Some(names[i].as_str()));
        }
        let mut ids: Vec<u16> = (0..names.len()).map(|i| results[0][i].0).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), names.len(), "ids must be unique per name");
    }

    #[test]
    fn exhausting_capacity_returns_shared_unknown() {
        let p = Palette::from_file(PaletteFile::default());
        let mut last = BlockId(0);
        for i in 0..(BLOCK_CAPACITY + 10) {
            last = p.block(&format!("minecraft:cap_{i}"));
        }
        assert_eq!(last, BlockId(UNKNOWN_BLOCK));
        assert_eq!(p.block("minecraft:one_more_cap"), BlockId(UNKNOWN_BLOCK));
        assert_eq!(p.color(BlockId(UNKNOWN_BLOCK)).rgba, [128, 128, 128, 255]);
        // Already-interned names keep their ids.
        assert_eq!(p.block("minecraft:cap_0"), BlockId(2));
    }

    #[test]
    fn load_reads_json_file() {
        let json = r#"{"version":1,"blocks":{"minecraft:stone":{"rgba":[7,7,7,255]},
            "minecraft:grass_block":{"rgba":[147,147,147,255],"tint":"grass"}},
            "biomes":{"minecraft:plains":{"grass":[1,2,3],"foliage":[4,5,6],"water":[7,8,9]}}}"#;
        let mut path = std::env::temp_dir();
        path.push(format!("vibemap-palette-test-{}.json", std::process::id()));
        std::fs::write(&path, json).unwrap();
        let p = Palette::load(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(p.color(p.block("minecraft:stone")).rgba, [7, 7, 7, 255]);
        assert_eq!(p.color(p.block("minecraft:grass_block")).tint, Tint::Grass);
        assert_eq!(p.biome_colors(BiomeId::PLAINS).water, [7, 8, 9]);
    }

    #[test]
    fn load_reports_malformed_json() {
        let mut path = std::env::temp_dir();
        path.push(format!("vibemap-palette-bad-{}.json", std::process::id()));
        std::fs::write(&path, "{not json").unwrap();
        let r = Palette::load(&path);
        let _ = std::fs::remove_file(&path);
        assert!(matches!(r, Err(PaletteError::Json(_))));
        assert!(Palette::load(Path::new("definitely/not/here.json")).is_err());
    }
}
