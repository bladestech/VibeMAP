//! Compiled-in fallback palette for standalone use, plus the name heuristic used for unknown
//! blocks. Colours are hand-picked approximations, not derived from Mojang assets.
//!
//! Tinted blocks use a neutral grey base so that the biome tint multiplies into a natural colour.

use crate::{BiomeColors, BlockEntry, PaletteFile, Tint};
use std::collections::BTreeMap;
use std::sync::OnceLock;

const N: Tint = Tint::None;
const G: Tint = Tint::Grass;
const F: Tint = Tint::Foliage;
const W: Tint = Tint::Water;

/// Grey base used for grass-tinted textures (multiplied by the biome colour).
const GREY_GRASS: [u8; 3] = [147, 147, 147];

/// Opaque blocks: name (without namespace), rgb, tint.
static OPAQUE: &[(&str, [u8; 3], Tint)] = &[
    // Stone family
    ("stone", [125, 125, 125], N),
    ("granite", [149, 103, 85], N),
    ("polished_granite", [154, 106, 89], N),
    ("diorite", [188, 188, 188], N),
    ("polished_diorite", [192, 193, 194], N),
    ("andesite", [136, 136, 136], N),
    ("polished_andesite", [132, 134, 133], N),
    ("cobblestone", [127, 127, 127], N),
    ("mossy_cobblestone", [110, 118, 94], N),
    ("stone_bricks", [122, 121, 122], N),
    ("mossy_stone_bricks", [115, 121, 105], N),
    ("cracked_stone_bricks", [118, 117, 118], N),
    ("chiseled_stone_bricks", [119, 119, 119], N),
    ("smooth_stone", [158, 158, 158], N),
    ("bedrock", [86, 86, 86], N),
    ("deepslate", [80, 80, 82], N),
    ("cobbled_deepslate", [77, 77, 80], N),
    ("polished_deepslate", [72, 72, 73], N),
    ("deepslate_bricks", [70, 70, 71], N),
    ("deepslate_tiles", [56, 56, 58], N),
    ("chiseled_deepslate", [78, 78, 79], N),
    ("reinforced_deepslate", [70, 72, 74], N),
    ("tuff", [108, 109, 102], N),
    ("polished_tuff", [110, 110, 104], N),
    ("tuff_bricks", [108, 108, 101], N),
    ("chiseled_tuff", [112, 112, 105], N),
    ("calcite", [223, 224, 220], N),
    ("dripstone_block", [134, 107, 92], N),
    ("amethyst_block", [154, 92, 198], N),
    ("budding_amethyst", [133, 96, 176], N),
    // Soils, sediments
    ("dirt", [134, 96, 67], N),
    ("coarse_dirt", [119, 85, 59], N),
    ("rooted_dirt", [144, 103, 72], N),
    ("podzol", [91, 63, 24], N),
    ("mud", [60, 57, 61], N),
    ("packed_mud", [142, 103, 79], N),
    ("mud_bricks", [137, 103, 79], N),
    ("grass_block", GREY_GRASS, G),
    ("dirt_path", [148, 121, 65], N),
    ("farmland", [95, 62, 38], N),
    ("sand", [219, 211, 160], N),
    ("red_sand", [190, 102, 33], N),
    ("suspicious_sand", [213, 201, 157], N),
    ("gravel", [131, 127, 126], N),
    ("suspicious_gravel", [132, 128, 127], N),
    ("clay", [160, 166, 179], N),
    ("snow_block", [249, 254, 254], N),
    ("snow", [249, 254, 254], N),
    ("ice", [145, 183, 253], N),
    ("packed_ice", [141, 180, 250], N),
    ("blue_ice", [116, 167, 253], N),
    ("frosted_ice", [140, 180, 250], N),
    ("moss_block", [89, 109, 45], N),
    ("moss_carpet", [89, 109, 45], N),
    ("sculk", [12, 29, 36], N),
    ("sculk_catalyst", [15, 30, 35], N),
    ("sculk_shrieker", [14, 40, 40], N),
    ("sculk_sensor", [12, 60, 68], N),
    // Sandstone
    ("sandstone", [216, 203, 155], N),
    ("smooth_sandstone", [220, 208, 162], N),
    ("cut_sandstone", [218, 206, 158], N),
    ("chiseled_sandstone", [218, 206, 158], N),
    ("red_sandstone", [186, 101, 30], N),
    ("smooth_red_sandstone", [188, 105, 34], N),
    ("cut_red_sandstone", [186, 101, 30], N),
    ("chiseled_red_sandstone", [186, 101, 30], N),
    // Nether
    ("netherrack", [114, 3, 3], N),
    ("nether_bricks", [44, 21, 26], N),
    ("red_nether_bricks", [69, 7, 9], N),
    ("cracked_nether_bricks", [54, 23, 28], N),
    ("chiseled_nether_bricks", [48, 25, 30], N),
    ("soul_sand", [81, 62, 50], N),
    ("soul_soil", [75, 57, 46], N),
    ("basalt", [73, 72, 78], N),
    ("polished_basalt", [88, 87, 92], N),
    ("smooth_basalt", [72, 72, 78], N),
    ("blackstone", [42, 36, 41], N),
    ("polished_blackstone", [53, 48, 56], N),
    ("polished_blackstone_bricks", [48, 43, 49], N),
    ("gilded_blackstone", [56, 42, 36], N),
    ("chiseled_polished_blackstone", [50, 45, 50], N),
    ("crimson_nylium", [130, 31, 31], N),
    ("warped_nylium", [43, 114, 101], N),
    ("nether_wart_block", [114, 2, 2], N),
    ("warped_wart_block", [22, 119, 121], N),
    ("shroomlight", [240, 146, 70], N),
    ("glowstone", [171, 131, 84], N),
    ("magma_block", [142, 63, 31], N),
    ("crimson_stem", [92, 30, 53], N),
    ("stripped_crimson_stem", [137, 57, 89], N),
    ("crimson_hyphae", [103, 25, 25], N),
    ("stripped_crimson_hyphae", [111, 46, 62], N),
    ("warped_stem", [58, 58, 77], N),
    ("stripped_warped_stem", [64, 139, 128], N),
    ("warped_hyphae", [42, 85, 80], N),
    ("stripped_warped_hyphae", [52, 110, 104], N),
    ("crimson_planks", [101, 49, 72], N),
    ("warped_planks", [43, 114, 101], N),
    ("nether_gold_ore", [115, 77, 60], N),
    ("nether_quartz_ore", [117, 65, 62], N),
    // End
    ("end_stone", [219, 222, 158], N),
    ("end_stone_bricks", [218, 224, 162], N),
    ("purpur_block", [169, 125, 169], N),
    ("purpur_pillar", [171, 127, 171], N),
    ("obsidian", [20, 18, 30], N),
    ("crying_obsidian", [32, 10, 60], N),
    ("end_portal_frame", [64, 81, 74], N),
    ("chorus_plant", [93, 61, 93], N),
    ("chorus_flower", [151, 118, 151], N),
    // Ores
    ("coal_ore", [110, 110, 110], N),
    ("iron_ore", [136, 129, 122], N),
    ("copper_ore", [124, 125, 121], N),
    ("gold_ore", [143, 140, 125], N),
    ("redstone_ore", [140, 0, 0], N),
    ("lapis_ore", [96, 108, 140], N),
    ("diamond_ore", [121, 141, 140], N),
    ("emerald_ore", [108, 136, 112], N),
    ("deepslate_coal_ore", [70, 70, 73], N),
    ("deepslate_iron_ore", [100, 92, 88], N),
    ("deepslate_copper_ore", [88, 88, 86], N),
    ("deepslate_gold_ore", [88, 84, 74], N),
    ("deepslate_redstone_ore", [100, 0, 0], N),
    ("deepslate_lapis_ore", [70, 80, 100], N),
    ("deepslate_diamond_ore", [80, 98, 99], N),
    ("deepslate_emerald_ore", [70, 98, 80], N),
    ("ancient_debris", [95, 62, 52], N),
    // Metals and gem blocks
    ("copper_block", [192, 107, 79], N),
    ("exposed_copper", [161, 125, 103], N),
    ("weathered_copper", [108, 153, 110], N),
    ("oxidized_copper", [82, 162, 132], N),
    ("cut_copper", [191, 106, 80], N),
    ("exposed_cut_copper", [154, 121, 101], N),
    ("weathered_cut_copper", [109, 154, 112], N),
    ("oxidized_cut_copper", [79, 159, 130], N),
    ("raw_copper_block", [154, 105, 73], N),
    ("raw_iron_block", [166, 135, 107], N),
    ("raw_gold_block", [221, 169, 47], N),
    ("iron_block", [220, 220, 220], N),
    ("gold_block", [246, 208, 61], N),
    ("diamond_block", [98, 237, 228], N),
    ("emerald_block", [42, 203, 87], N),
    ("lapis_block", [31, 67, 140], N),
    ("redstone_block", [167, 27, 5], N),
    ("coal_block", [16, 16, 16], N),
    ("netherite_block", [66, 61, 63], N),
    ("quartz_block", [235, 229, 222], N),
    ("smooth_quartz", [235, 230, 224], N),
    ("quartz_bricks", [234, 230, 221], N),
    ("quartz_pillar", [231, 226, 218], N),
    ("chiseled_quartz_block", [232, 227, 218], N),
    ("bone_block", [209, 205, 173], N),
    ("hay_block", [166, 136, 38], N),
    ("honeycomb_block", [229, 148, 29], N),
    ("sponge", [195, 192, 74], N),
    ("wet_sponge", [171, 181, 70], N),
    ("prismarine", [99, 156, 151], N),
    ("prismarine_bricks", [99, 171, 158], N),
    ("dark_prismarine", [51, 91, 75], N),
    ("sea_lantern", [245, 243, 224], N),
    ("brain_coral_block", [207, 91, 159], N),
    ("bubble_coral_block", [161, 35, 175], N),
    ("fire_coral_block", [166, 33, 40], N),
    ("horn_coral_block", [143, 140, 50], N),
    ("tube_coral_block", [49, 87, 206], N),
    ("bricks", [150, 97, 83], N),
    ("mushroom_stem", [203, 196, 186], N),
    ("brown_mushroom_block", [149, 113, 84], N),
    ("red_mushroom_block", [200, 46, 45], N),
    ("melon", [118, 150, 38], N),
    ("pumpkin", [200, 118, 20], N),
    ("carved_pumpkin", [196, 118, 24], N),
    ("jack_o_lantern", [226, 155, 40], N),
    ("honey_block", [251, 185, 39], N),
    // Terracotta (16)
    ("terracotta", [152, 94, 67], N),
    ("white_terracotta", [209, 178, 161], N),
    ("orange_terracotta", [161, 83, 37], N),
    ("magenta_terracotta", [149, 88, 108], N),
    ("light_blue_terracotta", [113, 108, 137], N),
    ("yellow_terracotta", [186, 133, 36], N),
    ("lime_terracotta", [103, 117, 53], N),
    ("pink_terracotta", [161, 78, 78], N),
    ("gray_terracotta", [57, 42, 35], N),
    ("light_gray_terracotta", [135, 107, 98], N),
    ("cyan_terracotta", [87, 91, 91], N),
    ("purple_terracotta", [118, 70, 86], N),
    ("blue_terracotta", [74, 59, 91], N),
    ("brown_terracotta", [77, 51, 35], N),
    ("green_terracotta", [76, 83, 42], N),
    ("red_terracotta", [143, 61, 46], N),
    ("black_terracotta", [37, 22, 16], N),
    // Concrete (16)
    ("white_concrete", [207, 213, 214], N),
    ("orange_concrete", [224, 97, 1], N),
    ("magenta_concrete", [169, 48, 159], N),
    ("light_blue_concrete", [36, 137, 199], N),
    ("yellow_concrete", [240, 175, 21], N),
    ("lime_concrete", [94, 169, 24], N),
    ("pink_concrete", [214, 101, 143], N),
    ("gray_concrete", [54, 57, 61], N),
    ("light_gray_concrete", [125, 125, 114], N),
    ("cyan_concrete", [21, 119, 136], N),
    ("purple_concrete", [100, 32, 156], N),
    ("blue_concrete", [45, 47, 143], N),
    ("brown_concrete", [96, 60, 32], N),
    ("green_concrete", [73, 91, 36], N),
    ("red_concrete", [142, 33, 33], N),
    ("black_concrete", [8, 10, 15], N),
    // Wool (16)
    ("white_wool", [233, 236, 236], N),
    ("orange_wool", [240, 118, 19], N),
    ("magenta_wool", [189, 68, 179], N),
    ("light_blue_wool", [58, 175, 217], N),
    ("yellow_wool", [248, 198, 39], N),
    ("lime_wool", [112, 185, 25], N),
    ("pink_wool", [237, 141, 172], N),
    ("gray_wool", [62, 68, 71], N),
    ("light_gray_wool", [142, 142, 134], N),
    ("cyan_wool", [21, 137, 145], N),
    ("purple_wool", [121, 42, 172], N),
    ("blue_wool", [53, 57, 157], N),
    ("brown_wool", [114, 71, 40], N),
    ("green_wool", [84, 109, 27], N),
    ("red_wool", [161, 39, 34], N),
    ("black_wool", [20, 21, 25], N),
    // Plants, crops, misc
    ("short_grass", GREY_GRASS, G),
    ("tall_grass", GREY_GRASS, G),
    ("fern", GREY_GRASS, G),
    ("large_fern", GREY_GRASS, G),
    ("sugar_cane", GREY_GRASS, G),
    ("melon_stem", GREY_GRASS, G),
    ("pumpkin_stem", GREY_GRASS, G),
    ("attached_melon_stem", GREY_GRASS, G),
    ("attached_pumpkin_stem", GREY_GRASS, G),
    ("seagrass", GREY_GRASS, G),
    ("tall_seagrass", GREY_GRASS, G),
    ("lily_pad", GREY_GRASS, F),
    ("vine", GREY_GRASS, F),
    ("cherry_leaves", [246, 178, 239], N),
    ("azalea_leaves", [96, 122, 44], N),
    ("flowering_azalea_leaves", [127, 135, 71], N),
    ("pale_oak_leaves", [203, 203, 200], N),
    ("oak_leaves", GREY_GRASS, F),
    ("spruce_leaves", GREY_GRASS, F),
    ("birch_leaves", GREY_GRASS, F),
    ("jungle_leaves", GREY_GRASS, F),
    ("acacia_leaves", GREY_GRASS, F),
    ("dark_oak_leaves", GREY_GRASS, F),
    ("mangrove_leaves", GREY_GRASS, F),
    ("kelp", [70, 110, 50], N),
    ("kelp_plant", [70, 110, 50], N),
    ("cactus", [85, 127, 44], N),
    ("dead_bush", [102, 76, 40], N),
    ("bamboo", [86, 137, 42], N),
    ("bamboo_sapling", [86, 137, 42], N),
    ("sweet_berry_bush", [79, 96, 40], N),
    ("sea_pickle", [118, 130, 62], N),
    ("mangrove_roots", [88, 64, 47], N),
    ("muddy_mangrove_roots", [60, 57, 61], N),
    ("dandelion", [236, 208, 50], N),
    ("poppy", [182, 30, 28], N),
    ("blue_orchid", [46, 169, 190], N),
    ("allium", [170, 120, 205], N),
    ("azure_bluet", [219, 224, 207], N),
    ("red_tulip", [170, 40, 36], N),
    ("orange_tulip", [198, 108, 44], N),
    ("white_tulip", [220, 223, 215], N),
    ("pink_tulip", [226, 160, 176], N),
    ("oxeye_daisy", [230, 226, 210], N),
    ("cornflower", [60, 80, 170], N),
    ("lily_of_the_valley", [222, 224, 218], N),
    ("wither_rose", [40, 30, 30], N),
    ("sunflower", [237, 199, 34], N),
    ("lilac", [175, 133, 172], N),
    ("rose_bush", [160, 30, 40], N),
    ("peony", [225, 160, 190], N),
    ("torchflower", [230, 130, 40], N),
    ("pitcher_plant", [83, 120, 160], N),
    ("spore_blossom", [210, 120, 150], N),
    ("open_eyeblossom", [190, 113, 180], N),
    ("closed_eyeblossom", [175, 115, 160], N),
    ("brown_mushroom", [126, 96, 69], N),
    ("red_mushroom", [181, 46, 40], N),
    ("crimson_fungus", [150, 34, 34], N),
    ("warped_fungus", [38, 140, 130], N),
    ("crimson_roots", [140, 36, 40], N),
    ("warped_roots", [43, 120, 110], N),
    ("nether_sprouts", [40, 130, 100], N),
    ("wheat", [176, 145, 52], N),
    ("carrots", [84, 137, 45], N),
    ("potatoes", [84, 140, 46], N),
    ("beetroots", [96, 127, 46], N),
    ("cocoa", [115, 70, 40], N),
    ("cobweb", [229, 229, 229], N),
    ("lava", [207, 92, 8], N),
    ("redstone_wire", [140, 20, 12], N),
    ("chest", [162, 115, 52], N),
    ("crafting_table", [121, 85, 52], N),
    ("furnace", [110, 110, 110], N),
    ("bookshelf", [120, 96, 62], N),
    ("tnt", [160, 50, 40], N),
    ("iron_bars", [136, 136, 136], N),
    ("chain", [80, 80, 80], N),
    ("anvil", [70, 70, 70], N),
    ("hopper", [60, 60, 62], N),
    ("cauldron", [60, 60, 60], N),
    ("mycelium", [111, 99, 105], N),
    ("nether_portal", [84, 34, 170], N),
    ("end_gateway", [20, 18, 30], N),
    ("spawner", [36, 40, 52], N),
    ("command_block", [170, 120, 90], N),
    ("jukebox", [131, 90, 64], N),
    ("note_block", [100, 70, 45], N),
];

/// Non-opaque or special-alpha blocks: name, rgba, tint.
static SPECIAL: &[(&str, [u8; 4], Tint)] = &[
    ("air", [0, 0, 0, 0], N),
    ("cave_air", [0, 0, 0, 0], N),
    ("void_air", [0, 0, 0, 0], N),
    ("light", [0, 0, 0, 0], N),
    ("barrier", [0, 0, 0, 0], N),
    ("structure_void", [0, 0, 0, 0], N),
    ("torch", [0, 0, 0, 0], N),
    ("wall_torch", [0, 0, 0, 0], N),
    ("soul_torch", [0, 0, 0, 0], N),
    ("soul_wall_torch", [0, 0, 0, 0], N),
    ("redstone_torch", [0, 0, 0, 0], N),
    ("redstone_wall_torch", [0, 0, 0, 0], N),
    ("lever", [0, 0, 0, 0], N),
    ("tripwire", [0, 0, 0, 0], N),
    ("tripwire_hook", [0, 0, 0, 0], N),
    ("rail", [0, 0, 0, 0], N),
    ("powered_rail", [0, 0, 0, 0], N),
    ("detector_rail", [0, 0, 0, 0], N),
    ("activator_rail", [0, 0, 0, 0], N),
    ("stone_button", [0, 0, 0, 0], N),
    ("polished_blackstone_button", [0, 0, 0, 0], N),
    ("water", [63, 118, 228, 255], W),
    ("flowing_water", [63, 118, 228, 255], W),
    ("bubble_column", [63, 118, 228, 200], W),
    ("ice_cauldron_water", [63, 118, 228, 255], W),
    ("glass", [175, 213, 219, 60], N),
    ("glass_pane", [175, 213, 219, 60], N),
    ("tinted_glass", [48, 40, 57, 120], N),
    ("slime_block", [111, 192, 91, 200], N),
    ("white_stained_glass", [233, 236, 236, 60], N),
    ("orange_stained_glass", [240, 118, 19, 60], N),
    ("magenta_stained_glass", [189, 68, 179, 60], N),
    ("light_blue_stained_glass", [58, 175, 217, 60], N),
    ("yellow_stained_glass", [248, 198, 39, 60], N),
    ("lime_stained_glass", [112, 185, 25, 60], N),
    ("pink_stained_glass", [237, 141, 172, 60], N),
    ("gray_stained_glass", [62, 68, 71, 60], N),
    ("light_gray_stained_glass", [142, 142, 134, 60], N),
    ("cyan_stained_glass", [21, 137, 145, 60], N),
    ("purple_stained_glass", [121, 42, 172, 60], N),
    ("blue_stained_glass", [53, 57, 157, 60], N),
    ("brown_stained_glass", [114, 71, 40, 60], N),
    ("green_stained_glass", [84, 109, 27, 60], N),
    ("red_stained_glass", [161, 39, 34, 60], N),
    ("black_stained_glass", [20, 21, 25, 60], N),
];

type Rgb = [u8; 3];

/// Wood types with (planks, log side, stripped log) RGB. Expanded into the builtin table.
static WOODS: &[(&str, Rgb, Rgb, Rgb)] = &[
    ("oak", [162, 131, 79], [104, 84, 50], [177, 144, 86]),
    ("spruce", [114, 84, 48], [68, 50, 30], [115, 89, 52]),
    ("birch", [192, 175, 121], [216, 215, 205], [192, 167, 107]),
    ("jungle", [160, 115, 80], [85, 67, 25], [171, 132, 85]),
    ("acacia", [168, 90, 50], [103, 96, 86], [174, 92, 59]),
    ("dark_oak", [66, 43, 20], [60, 46, 26], [66, 44, 22]),
    ("mangrove", [117, 54, 48], [84, 69, 53], [120, 54, 48]),
    ("cherry", [226, 178, 172], [54, 33, 44], [232, 170, 172]),
    ("pale_oak", [194, 185, 172], [216, 213, 207], [201, 184, 162]),
];

/// Wood types whose leaves are tinted (the rest have their own static entries).
static TREE_LEAVES: &[&str] = &["oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove"];

/// Dye colours used by name-based heuristics. Longer names first so `light_blue` wins over `blue`.
static DYES: &[(&str, [u8; 3])] = &[
    ("light_blue", [58, 175, 217]),
    ("light_gray", [142, 142, 134]),
    ("white", [233, 236, 236]),
    ("orange", [240, 118, 19]),
    ("magenta", [189, 68, 179]),
    ("yellow", [248, 198, 39]),
    ("lime", [112, 185, 25]),
    ("pink", [237, 141, 172]),
    ("gray", [62, 68, 71]),
    ("cyan", [21, 137, 145]),
    ("purple", [121, 42, 172]),
    ("blue", [53, 57, 157]),
    ("brown", [114, 71, 40]),
    ("green", [84, 109, 27]),
    ("red", [161, 39, 34]),
    ("black", [20, 21, 25]),
];

/// Biomes: name, grass, foliage, water.
static BIOMES: &[(&str, Rgb, Rgb, Rgb)] = &[
    ("plains", [145, 189, 89], [119, 171, 47], [63, 118, 228]),
    ("sunflower_plains", [145, 189, 89], [119, 171, 47], [63, 118, 228]),
    ("forest", [121, 192, 90], [89, 174, 48], [63, 118, 228]),
    ("flower_forest", [121, 192, 90], [89, 174, 48], [63, 118, 228]),
    ("birch_forest", [136, 187, 103], [107, 165, 80], [63, 118, 228]),
    ("old_growth_birch_forest", [136, 187, 103], [107, 165, 80], [63, 118, 228]),
    ("dark_forest", [80, 122, 50], [96, 117, 50], [63, 118, 228]),
    ("pale_garden", [119, 126, 110], [135, 141, 121], [122, 125, 118]),
    ("taiga", [134, 183, 131], [104, 164, 100], [63, 118, 228]),
    ("old_growth_pine_taiga", [134, 183, 131], [104, 164, 100], [63, 118, 228]),
    ("old_growth_spruce_taiga", [134, 183, 131], [104, 164, 100], [63, 118, 228]),
    ("snowy_taiga", [128, 180, 151], [96, 145, 120], [61, 87, 214]),
    ("snowy_plains", [128, 180, 151], [96, 145, 120], [61, 87, 214]),
    ("ice_spikes", [128, 180, 151], [96, 145, 120], [61, 87, 214]),
    ("snowy_slopes", [128, 180, 151], [96, 145, 120], [61, 87, 214]),
    ("grove", [128, 180, 151], [96, 145, 120], [61, 87, 214]),
    ("meadow", [131, 188, 93], [99, 152, 65], [14, 78, 207]),
    ("cherry_grove", [182, 219, 97], [99, 152, 65], [94, 183, 239]),
    ("windswept_hills", [138, 189, 131], [110, 170, 100], [63, 118, 228]),
    ("windswept_forest", [121, 192, 90], [89, 174, 48], [63, 118, 228]),
    ("windswept_gravelly_hills", [138, 189, 131], [110, 170, 100], [63, 118, 228]),
    ("windswept_savanna", [191, 183, 85], [174, 164, 42], [63, 118, 228]),
    ("stony_peaks", [134, 183, 131], [104, 164, 100], [63, 118, 228]),
    ("jagged_peaks", [128, 180, 151], [96, 145, 120], [61, 87, 214]),
    ("frozen_peaks", [128, 180, 151], [96, 145, 120], [61, 87, 214]),
    ("savanna", [191, 183, 85], [174, 164, 42], [63, 118, 228]),
    ("savanna_plateau", [191, 183, 85], [174, 164, 42], [63, 118, 228]),
    ("desert", [191, 183, 85], [174, 164, 42], [63, 118, 228]),
    ("badlands", [144, 129, 77], [158, 129, 77], [63, 118, 228]),
    ("eroded_badlands", [144, 129, 77], [158, 129, 77], [63, 118, 228]),
    ("wooded_badlands", [144, 129, 77], [158, 129, 77], [63, 118, 228]),
    ("jungle", [89, 201, 60], [48, 187, 11], [63, 118, 228]),
    ("sparse_jungle", [100, 205, 70], [48, 187, 11], [63, 118, 228]),
    ("bamboo_jungle", [89, 201, 60], [48, 187, 11], [63, 118, 228]),
    ("swamp", [106, 112, 57], [106, 112, 57], [97, 123, 100]),
    ("mangrove_swamp", [106, 112, 57], [106, 112, 57], [58, 122, 106]),
    ("beach", [145, 189, 89], [119, 171, 47], [63, 118, 228]),
    ("snowy_beach", [128, 180, 151], [96, 145, 120], [61, 87, 214]),
    ("stony_shore", [138, 189, 131], [110, 170, 100], [63, 118, 228]),
    ("river", [145, 189, 89], [119, 171, 47], [63, 118, 228]),
    ("frozen_river", [128, 180, 151], [96, 145, 120], [57, 56, 201]),
    ("ocean", [145, 189, 89], [119, 171, 47], [63, 118, 228]),
    ("deep_ocean", [145, 189, 89], [119, 171, 47], [63, 118, 228]),
    ("warm_ocean", [145, 189, 89], [119, 171, 47], [67, 213, 238]),
    ("lukewarm_ocean", [145, 189, 89], [119, 171, 47], [69, 173, 242]),
    ("deep_lukewarm_ocean", [145, 189, 89], [119, 171, 47], [69, 173, 242]),
    ("cold_ocean", [145, 189, 89], [119, 171, 47], [61, 87, 214]),
    ("deep_cold_ocean", [145, 189, 89], [119, 171, 47], [61, 87, 214]),
    ("frozen_ocean", [128, 180, 151], [96, 145, 120], [57, 56, 201]),
    ("deep_frozen_ocean", [128, 180, 151], [96, 145, 120], [57, 56, 201]),
    ("mushroom_fields", [85, 201, 60], [100, 130, 60], [63, 118, 228]),
    ("dripstone_caves", [145, 189, 89], [119, 171, 47], [63, 118, 228]),
    ("lush_caves", [145, 189, 89], [119, 171, 47], [63, 118, 228]),
    ("deep_dark", [121, 192, 90], [89, 174, 48], [63, 118, 228]),
    ("the_void", [145, 189, 89], [119, 171, 47], [63, 118, 228]),
    // Nether
    ("nether_wastes", [191, 183, 85], [174, 164, 42], [63, 118, 228]),
    ("crimson_forest", [191, 183, 85], [174, 164, 42], [63, 118, 228]),
    ("warped_forest", [191, 183, 85], [174, 164, 42], [63, 118, 228]),
    ("soul_sand_valley", [191, 183, 85], [174, 164, 42], [63, 118, 228]),
    ("basalt_deltas", [191, 183, 85], [174, 164, 42], [63, 118, 228]),
    // End
    ("the_end", [145, 189, 89], [119, 171, 47], [63, 118, 228]),
    ("end_highlands", [145, 189, 89], [119, 171, 47], [63, 118, 228]),
    ("end_midlands", [145, 189, 89], [119, 171, 47], [63, 118, 228]),
    ("end_barrens", [145, 189, 89], [119, 171, 47], [63, 118, 228]),
    ("small_end_islands", [145, 189, 89], [119, 171, 47], [63, 118, 228]),
];

/// Lazily built `name (no namespace) -> entry` table shared by the builtin file and heuristics.
fn builtin_blocks() -> &'static BTreeMap<String, BlockEntry> {
    static TABLE: OnceLock<BTreeMap<String, BlockEntry>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut m = BTreeMap::new();
        for &(name, rgb, tint) in OPAQUE {
            m.insert(name.to_string(), BlockEntry { rgba: [rgb[0], rgb[1], rgb[2], 255], tint });
        }
        for &(name, rgba, tint) in SPECIAL {
            m.insert(name.to_string(), BlockEntry { rgba, tint });
        }
        for &(w, planks, log, stripped) in WOODS {
            let opaque = |c: [u8; 3]| BlockEntry { rgba: [c[0], c[1], c[2], 255], tint: N };
            let invisible = BlockEntry { rgba: [0, 0, 0, 0], tint: N };
            m.insert(format!("{w}_planks"), opaque(planks));
            m.insert(format!("{w}_log"), opaque(log));
            m.insert(format!("{w}_wood"), opaque(log));
            m.insert(format!("stripped_{w}_log"), opaque(stripped));
            m.insert(format!("stripped_{w}_wood"), opaque(stripped));
            for suffix in ["stairs", "slab", "fence", "fence_gate", "door", "trapdoor", "pressure_plate"] {
                m.insert(format!("{w}_{suffix}"), opaque(planks));
            }
            for suffix in ["button", "sign", "hanging_sign", "wall_sign", "wall_hanging_sign"] {
                m.insert(format!("{w}_{suffix}"), invisible);
            }
            if TREE_LEAVES.contains(&w) {
                m.insert(format!("{w}_leaves"), BlockEntry { rgba: [GREY_GRASS[0], GREY_GRASS[1], GREY_GRASS[2], 255], tint: F });
            }
        }
        // Bamboo has its own naming scheme.
        m.insert("bamboo_planks".into(), BlockEntry { rgba: [193, 168, 89, 255], tint: N });
        m.insert("bamboo_block".into(), BlockEntry { rgba: [145, 140, 50, 255], tint: N });
        m.insert("stripped_bamboo_block".into(), BlockEntry { rgba: [200, 169, 88, 255], tint: N });
        m.insert("bamboo_mosaic".into(), BlockEntry { rgba: [190, 169, 80, 255], tint: N });
        m
    })
}

/// Builtin palette file: every hand-written block (plus expanded wood families), and all vanilla
/// biomes. Names are namespaced (`minecraft:`).
pub fn builtin_palette_file() -> PaletteFile {
    let blocks = builtin_blocks()
        .iter()
        .map(|(name, entry)| (format!("minecraft:{name}"), *entry))
        .collect();
    let biomes = BIOMES
        .iter()
        .map(|&(name, grass, foliage, water)| {
            (format!("minecraft:{name}"), BiomeColors { grass, foliage, water })
        })
        .collect();
    PaletteFile { version: 1, blocks, biomes }
}

/// Builtin biome colours for a name without namespace, or `None` if unknown.
pub(crate) fn builtin_biome(name: &str) -> Option<BiomeColors> {
    BIOMES
        .iter()
        .find(|b| b.0 == name)
        .map(|&(_, grass, foliage, water)| BiomeColors { grass, foliage, water })
}

/// Heuristic colour for an unknown block name (namespaced). Never fails.
/// e.g. `*_log`/`*_wood` bark brown, `*_leaves` grey with Foliage tint, `*_planks` tan,
/// `*glass*` translucent, `*_carpet`/`*_wool`/`*_concrete` by dye colour in the name,
/// `*_ore` stone grey, `*button`/`*torch`/`*sign`/`*rail` invisible (alpha 0).
pub fn heuristic(name: &str) -> BlockEntry {
    let short = name.rsplit(':').next().unwrap_or(name);
    heuristic_short(short, 0)
}

fn heuristic_short(n: &str, depth: u8) -> BlockEntry {
    if let Some(e) = builtin_blocks().get(n) {
        return *e;
    }
    if is_invisible(n) {
        return BlockEntry { rgba: [0, 0, 0, 0], tint: N };
    }
    if depth == 0 && let Some(rest) = n.strip_prefix("waxed_").or_else(|| n.strip_prefix("potted_")) {
        return heuristic_short(rest, depth + 1);
    }
    if let Some(base) = strip_variant(n) {
        for cand in base_candidates(base) {
            if let Some(e) = builtin_blocks().get(cand.as_str()) {
                return *e;
            }
        }
    }
    keyword_rules(n)
}

/// Name-pattern rules for blocks that are not in the builtin table and have no known base.
fn keyword_rules(n: &str) -> BlockEntry {
    let opaque = |r: u8, g: u8, b: u8| BlockEntry { rgba: [r, g, b, 255], tint: N };
    let dye = dye_rgb(n);
    if n.ends_with("water") || n.contains("flowing_water") {
        return BlockEntry { rgba: [63, 118, 228, 255], tint: W };
    }
    if n.contains("lava") {
        return opaque(207, 92, 8);
    }
    if n.contains("glass") {
        let c = dye.unwrap_or([175, 213, 219]);
        return BlockEntry { rgba: [c[0], c[1], c[2], 60], tint: N };
    }
    if n.contains("leaves") {
        if n.contains("cherry") || n.contains("azalea") || n.contains("pale_oak") {
            return opaque(120, 130, 80);
        }
        return BlockEntry { rgba: [GREY_GRASS[0], GREY_GRASS[1], GREY_GRASS[2], 255], tint: F };
    }
    if n.contains("hyphae") {
        return opaque(100, 30, 40);
    }
    if n.contains("planks") {
        return opaque(162, 131, 79);
    }
    if n.contains("log") || n.contains("wood") || n.contains("stem") {
        return opaque(104, 84, 50);
    }
    let dyed_kind = ["wool", "carpet", "concrete", "terracotta", "glazed", "candle", "_bed", "banner", "shulker_box"]
        .iter()
        .any(|k| n.contains(k));
    if dyed_kind {
        if let Some(c) = dye {
            return opaque(c[0], c[1], c[2]);
        }
        return opaque(128, 128, 128);
    }
    if n.contains("ore") {
        return if n.contains("deepslate") { opaque(90, 90, 94) } else { opaque(135, 135, 135) };
    }
    if n.contains("brick") {
        return opaque(150, 97, 83);
    }
    if n.contains("deepslate") {
        return opaque(80, 80, 82);
    }
    if n.contains("stone") || n.contains("cobble") || n.contains("andesite") || n.contains("diorite")
        || n.contains("granite") || n.contains("tuff") || n.contains("basalt")
    {
        return opaque(125, 125, 125);
    }
    if n.contains("dirt") || n.contains("mud") {
        return opaque(120, 85, 58);
    }
    if n.contains("sand") {
        return opaque(219, 211, 160);
    }
    if n.contains("snow") {
        return opaque(249, 254, 254);
    }
    if n.contains("ice") {
        return opaque(145, 183, 253);
    }
    if n.contains("grass") || n.contains("fern") {
        return BlockEntry { rgba: [GREY_GRASS[0], GREY_GRASS[1], GREY_GRASS[2], 255], tint: G };
    }
    if n.contains("flower") || n.contains("tulip") || n.contains("orchid") {
        return opaque(200, 170, 60);
    }
    if n.contains("sapling") {
        return opaque(96, 150, 60);
    }
    opaque(128, 128, 128)
}

/// Whether a (namespace-less) name is an invisible block (alpha 0) by its name pattern.
pub(crate) fn is_invisible(n: &str) -> bool {
    n == "air"
        || n.ends_with("_air")
        || n == "light"
        || n == "barrier"
        || n == "structure_void"
        || n.ends_with("torch")
        || n.contains("button")
        || n.ends_with("lever")
        || n.ends_with("rail")
        || n.contains("tripwire")
        || n.ends_with("sign")
}

/// Suffixes that derive a block from its base material, longest first.
const VARIANT_SUFFIXES: &[&str] = &[
    "_fence_gate",
    "_pressure_plate",
    "_hanging_sign",
    "_wall_hanging_sign",
    "_stairs",
    "_slab",
    "_wall",
    "_fence",
    "_trapdoor",
    "_door",
    "_button",
    "_sign",
];

fn strip_variant(n: &str) -> Option<&str> {
    VARIANT_SUFFIXES.iter().find_map(|s| n.strip_suffix(s))
}

/// Possible table names for the base material of a variant block.
fn base_candidates(base: &str) -> [String; 6] {
    [
        base.to_string(),
        format!("{base}_planks"),
        format!("{base}s"),
        format!("{base}_bricks"),
        format!("{base}_block"),
        format!("{base}_log"),
    ]
}

/// RGB of the first dye colour named in `n`, if any.
fn dye_rgb(n: &str) -> Option<[u8; 3]> {
    DYES.iter()
        .find(|(dye, _)| n.contains(dye))
        .map(|&(_, rgb)| rgb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_has_enough_blocks_and_biomes() {
        let f = builtin_palette_file();
        assert!(f.blocks.len() >= 250, "only {} blocks", f.blocks.len());
        assert_eq!(f.biomes.len(), BIOMES.len());
        assert!(f.biomes.len() >= 60);
        assert_eq!(f.version, 1);
    }

    #[test]
    fn invisible_and_tint_rules() {
        assert_eq!(heuristic("minecraft:torch").rgba[3], 0);
        assert_eq!(heuristic("minecraft:wall_torch").rgba[3], 0);
        assert_eq!(heuristic("minecraft:oak_button").rgba[3], 0);
        assert_eq!(heuristic("minecraft:spruce_wall_sign").rgba[3], 0);
        assert_eq!(heuristic("minecraft:cave_air").rgba[3], 0);
        assert_eq!(heuristic("minecraft:stone").rgba[3], 255);
        assert_eq!(heuristic("minecraft:mystery_leaves").tint, Tint::Foliage);
        assert_eq!(heuristic("minecraft:cherry_leaves").tint, Tint::None);
        assert_eq!(heuristic("minecraft:azalea_leaves").tint, Tint::None);
        assert_eq!(heuristic("minecraft:short_grass").tint, Tint::Grass);
    }

    #[test]
    fn variants_derive_from_base() {
        // jungle_stairs has no table entry; it should resolve through jungle_planks.
        assert_eq!(heuristic("minecraft:jungle_stairs").rgba, heuristic("minecraft:jungle_planks").rgba);
        // stone_brick_stairs -> stone_bricks.
        assert_eq!(heuristic("minecraft:stone_brick_stairs").rgba, heuristic("minecraft:stone_bricks").rgba);
    }

    #[test]
    fn dye_names_map_to_dye_colours() {
        let white = heuristic("minecraft:white_wool");
        assert_eq!(white.rgba[..3], [233, 236, 236]);
        let light = heuristic("minecraft:light_blue_concrete_powder");
        assert_eq!(light.rgba[..3], [58, 175, 217]);
        let gray = heuristic("minecraft:gray_carpet_zzz");
        assert_eq!(gray.rgba[..3], [62, 68, 71]);
    }

    #[test]
    fn heuristic_is_total_and_sane() {
        let names = [
            "", ":", "minecraft:", "minecraft:???", "x", "minecraft:oak_log", "minecraft:mangrove_roots",
            "minecraft:bamboo_block", "minecraft:waxed_cut_copper_stairs", "minecraft:potted_fern",
            "minecraft:glass_pane", "minecraft:tinted_glass", "minecraft:iron_bars", "minecraft:lava",
            "minecraft:flowing_water", "minecraft:deepslate_coal_ore", "minecraft:redstone_wire",
            "minecraft:crimson_hyphae", "minecraft:weird_fence_gate", "minecraft:brick_wall",
            "minecraft:sea_pickle", "minecraft:pitcher_crop", "minecraft:red_sandstone_slab",
        ];
        for n in names {
            let _ = heuristic(n);
        }
        assert_eq!(heuristic("minecraft:unknown_thing").rgba, [128, 128, 128, 255]);
        assert_eq!(heuristic("minecraft:water").tint, Tint::Water);
    }
}
