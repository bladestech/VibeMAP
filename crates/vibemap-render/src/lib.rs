//! Top-down rendering: column walk, biome tinting, height shading, tile pyramid, encoding.
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use thiserror::Error;
use vibemap_anvil::{Decompressor, Region};
use vibemap_palette::{BlockColor, BlockId, Palette, Tint, Vegetation};
use vibemap_world::{Chunk, ChunkDecoder};

pub mod encode;
pub mod pyramid;

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("anvil: {0}")]
    Anvil(#[from] vibemap_anvil::AnvilError),
    #[error("encode: {0}")]
    Encode(String),
    #[error("decode: {0}")]
    Decode(String),
}

pub type Result<T> = std::result::Result<T, RenderError>;

pub const TILE_SIZE: u32 = 512;

/// RGBA8 image, row-major, `width * height * 4` bytes. Fully transparent = never rendered.
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, rgba: vec![0; (width * height * 4) as usize] }
    }
    pub fn tile() -> Self { Self::new(TILE_SIZE, TILE_SIZE) }
}

/// Height tile: one `u16` per pixel, row-major. Value = `height - min_y + 1` where `height` is the
/// absolute Y of the column's top surface (exclusive). 0 = no data (the colour pixel is transparent).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeightImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u16>,
}

impl HeightImage {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, data: vec![0; (width * height) as usize] }
    }
    pub fn tile() -> Self { Self::new(TILE_SIZE, TILE_SIZE) }
}

/// `<out>/tiles/<world>/<lod>/<tx>_<tz>.h.png`: the height tile matching [`tile_path`].
pub fn height_tile_path(out: &Path, world: &str, lod: u32, tx: i32, tz: i32) -> PathBuf {
    tile_path(out, world, lod, tx, tz, "h.png")
}

#[derive(Debug, Clone)]
pub struct RenderOptions {
    /// Enable north-neighbour height shading.
    pub shading: bool,
    /// Max water depth considered for darkening (blocks).
    pub max_water_depth: u8,
    /// Max translucent layers blended before giving up.
    pub max_translucent: u8,
    pub biome_tint: bool,
    /// Radius in columns of the box blur applied to grass/foliage/water biome colours, so tints
    /// fade across biome borders instead of stepping. 0 = off (exact per-block tints). Capped at
    /// 16 (one chunk). Only applies when `biome_tint` is on.
    pub biome_blend: u8,
    /// Produce height tiles alongside colour tiles (see [`HeightImage`]). When false, no height
    /// work is done at all, even if a height image is passed to the renderer.
    pub heights: bool,
    /// Render as if nothing existed at or above this Y: columns start at the first open space
    /// below it. Used for dimensions with a roof (the Nether, ceiling 127) so the map shows the
    /// floor instead of bedrock. None = render from the real surface.
    pub ceiling: Option<i32>,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            shading: true,
            max_water_depth: 24,
            max_translucent: 8,
            biome_tint: true,
            biome_blend: 4,
            heights: true,
            ceiling: None,
        }
    }
}

/// Exclusive top of the column walk (the walk starts at `top - 1`). With a ceiling, a column
/// whose surface is above it starts at the first open (invisible) block below the ceiling, so a
/// roof is skipped; a column solid all the way down shows its top block under the ceiling.
#[inline]
fn column_top(chunk: &Chunk, palette: &Palette, opts: &RenderOptions, x: u32, z: u32) -> i32 {
    let min_y = chunk.min_y();
    let top = chunk.surface_y(x, z).clamp(min_y, chunk.max_y());
    let Some(ceiling) = opts.ceiling else { return top };
    if top <= ceiling {
        return top;
    }
    let cap = ceiling.max(min_y);
    let mut y = cap - 1;
    while y >= min_y {
        if palette.color(chunk.block(x, y, z)).is_invisible() {
            return y + 1;
        }
        y -= 1;
    }
    cap
}

/// Per-column result of the walk, kept so shading can compare heights.
#[derive(Clone, Copy, Default)]
pub struct Column {
    pub rgba: [u8; 4],
    /// Height used for shading (top of the first non-invisible block).
    pub height: i32,
    /// Height for 3D terrain tiles: like `height`, but dropping through tree canopies and
    /// trunks to the ground (see [`ground_height`]). Equals `height` when heights are off.
    pub ground: i32,
    /// True when the column's result is water (shaded with a fixed factor).
    water: bool,
}

/// `a * b / 255` with rounding, for 0..=255 operands.
#[inline]
fn mul255(a: u32, b: u32) -> u32 {
    (a * b + 127) / 255
}

/// Scales one channel by `f / 255` with rounding.
#[inline]
fn scale(v: u8, f: u32) -> u8 {
    ((u32::from(v) * f + 127) / 255) as u8
}

#[inline]
fn is_water(id: BlockId, c: &BlockColor) -> bool {
    id == BlockId::WATER || c.tint == Tint::Water
}

/// Walk all 256 columns of a chunk, producing colours and heights (no shading yet).
pub fn walk_chunk(chunk: &Chunk, palette: &Palette, opts: &RenderOptions, out: &mut [Column; 256]) {
    for z in 0..16u32 {
        for x in 0..16u32 {
            out[(x + z * 16) as usize] = walk_column(chunk, palette, opts, x, z);
        }
    }
}

/// Walks one column from the surface down. See ARCHITECTURE.md §4.5 for the rules.
fn walk_column(chunk: &Chunk, palette: &Palette, opts: &RenderOptions, x: u32, z: u32) -> Column {
    let min_y = chunk.min_y();
    let top = column_top(chunk, palette, opts, x, z);
    let mut y = top - 1;
    let mut height: Option<i32> = None;
    let mut ground = min_y;
    // Premultiplied front-to-back accumulator of translucent layers, 0..=255 scale.
    let mut acc = [0u32; 3];
    let mut acc_a = 0u32;
    let mut layers = 0u8;
    while y >= min_y {
        let id = chunk.block(x, y, z);
        let (c, veg) = palette.color_and_veg(id);
        if c.is_invisible() {
            y -= 1;
            continue;
        }
        let h = match height {
            Some(h) => h,
            None => {
                let h = y + 1;
                height = Some(h);
                ground = if opts.heights { ground_height(chunk, palette, x, z, veg, y, h) } else { h };
                h
            }
        };
        if is_water(id, &c) {
            let rgb = water_rgb(chunk, palette, opts, x, y, z, &c);
            return opaque_column(acc, acc_a, rgb, h, ground, true);
        }
        let rgb = tinted_rgb(chunk, palette, opts, x, y, z, &c);
        if c.is_opaque() {
            return opaque_column(acc, acc_a, rgb, h, ground, false);
        }
        // Translucent: accumulate; layers beyond the cap are passed through unblended.
        if layers < opts.max_translucent {
            let w = mul255(u32::from(c.rgba[3]), 255 - acc_a);
            for (a, b) in acc.iter_mut().zip(rgb) {
                *a += mul255(b, w);
            }
            acc_a += w;
            layers += 1;
        }
        y -= 1;
    }
    match height {
        // Only translucent layers: output them with their accumulated alpha.
        Some(h) if acc_a > 0 => {
            let rgb: [u8; 3] = std::array::from_fn(|i| ((acc[i] * 255 + acc_a / 2) / acc_a).min(255) as u8);
            Column { rgba: [rgb[0], rgb[1], rgb[2], acc_a.min(255) as u8], height: h, ground, water: false }
        }
        Some(h) => Column { rgba: [0; 4], height: h, ground, water: false },
        None => Column { rgba: [0; 4], height: min_y, ground: min_y, water: false },
    }
}

/// 3D terrain height of a column whose first visible block is at `first_y` (top `h`): when that
/// block is a tree canopy (leaves, wart caps, mushroom blocks, vines, bamboo...), drop through
/// canopy and trunk blocks to the first terrain block, so forests aren't one-block spikes. Log
/// buildings keep their height because trunks are only skipped below a canopy.
#[inline]
fn ground_height(chunk: &Chunk, palette: &Palette, x: u32, z: u32, first_veg: Vegetation, first_y: i32, h: i32) -> i32 {
    if first_veg != Vegetation::Canopy {
        return h;
    }
    let stop = (first_y - 96).max(chunk.min_y());
    let mut y = first_y - 1;
    while y >= stop {
        let id = chunk.block(x, y, z);
        let (c, veg) = palette.color_and_veg(id);
        if !c.is_invisible() && veg == Vegetation::No {
            return y + 1;
        }
        y -= 1;
    }
    h
}

/// Height of the first non-invisible block in column `(x, z)` (identical to `walk_column`'s
/// `height`, without computing colours, water depth, tints or ground height).
#[inline]
fn column_height(chunk: &Chunk, palette: &Palette, opts: &RenderOptions, x: u32, z: u32) -> i32 {
    let min_y = chunk.min_y();
    let top = column_top(chunk, palette, opts, x, z);
    let mut y = top - 1;
    while y >= min_y {
        if !palette.color(chunk.block(x, y, z)).is_invisible() {
            return y + 1;
        }
        y -= 1;
    }
    min_y
}

/// Bottom row (z = 15) heights of a chunk directly, without walking the other 240 columns.
#[inline]
fn chunk_bottom_heights(chunk: &Chunk, palette: &Palette, opts: &RenderOptions) -> [i32; 16] {
    std::array::from_fn(|x| column_height(chunk, palette, opts, x as u32, 15))
}

/// Completes a column with an opaque base colour, compositing the translucent layers above it.
#[inline]
fn opaque_column(acc: [u32; 3], acc_a: u32, base: [u32; 3], height: i32, ground: i32, water: bool) -> Column {
    if acc_a == 0 {
        return Column { rgba: [base[0] as u8, base[1] as u8, base[2] as u8, 255], height, ground, water };
    }
    let rgb: [u8; 3] = std::array::from_fn(|i| (acc[i] + mul255(base[i], 255 - acc_a)).min(255) as u8);
    Column { rgba: [rgb[0], rgb[1], rgb[2], 255], height, ground, water }
}

/// Block colour as RGB with grass/foliage biome tint applied when enabled.
#[inline]
fn tinted_rgb(chunk: &Chunk, palette: &Palette, opts: &RenderOptions, x: u32, y: i32, z: u32, c: &BlockColor) -> [u32; 3] {
    let base = [u32::from(c.rgba[0]), u32::from(c.rgba[1]), u32::from(c.rgba[2])];
    if !opts.biome_tint || !matches!(c.tint, Tint::Grass | Tint::Foliage) {
        return base;
    }
    let colors = palette.biome_colors(chunk.biome(x, y, z));
    let tint = if c.tint == Tint::Grass { colors.grass } else { colors.foliage };
    std::array::from_fn(|i| mul255(base[i], u32::from(tint[i])))
}

/// Colour of a water column whose top water block is at `top`: the floor colour blended towards
/// the biome water colour by depth. Without a floor, the water colour alone.
fn water_rgb(chunk: &Chunk, palette: &Palette, opts: &RenderOptions, x: u32, top: i32, z: u32, c: &BlockColor) -> [u32; 3] {
    let water: [u32; 3] = if opts.biome_tint {
        let w = palette.biome_colors(chunk.biome(x, top + 1, z)).water;
        std::array::from_fn(|i| u32::from(w[i]))
    } else {
        std::array::from_fn(|i| u32::from(c.rgba[i]))
    };
    let min_y = chunk.min_y();
    let mut y = top;
    let mut depth = 0u32;
    while y >= min_y {
        let id = chunk.block(x, y, z);
        if !is_water(id, &palette.color(id)) {
            break;
        }
        depth += 1;
        y -= 1;
    }
    let depth = depth.min(u32::from(opts.max_water_depth));
    // Floor: the first block below the water that is neither invisible nor water.
    let mut floor: Option<[u32; 3]> = None;
    while y >= min_y {
        let id = chunk.block(x, y, z);
        let fc = palette.color(id);
        if fc.is_invisible() || is_water(id, &fc) {
            y -= 1;
            continue;
        }
        floor = Some(tinted_rgb(chunk, palette, opts, x, y, z, &fc));
        break;
    }
    let Some(floor) = floor else { return water };
    // Water weight in per mille: 0.55 + depth * 0.03, clamped to 0.92.
    let a = (550 + depth * 30).min(920);
    std::array::from_fn(|i| (floor[i] * (1000 - a) + water[i] * a + 500) / 1000)
}

// ---- biome blending ----
//
// With blending on, a column's colour is kept symbolically: `Lin` is a channel-wise linear form
// in four colours (constant, grass, foliage, water). The walk is linear in the tint colours (tint
// multiplies a block colour, water mixes towards the water colour, compositing uses constant
// weights), so the column's colour is exactly `k + g*G + f*F + w*W` for the tints G, F, W that
// apply to it. The tints are then replaced by a box blur over the region's biome grid, and the
// colour is evaluated per column. Float rounding differs from the integer walk by about 1 unit.

/// Region width in columns (32 chunks of 16).
const BLEND_N: usize = 512;
/// Largest effective blur radius: one chunk, so the 3x3 chunk neighbourhood always covers it.
const BLEND_MAX_RADIUS: usize = 16;

/// Biome sample of one column: grass RGB, foliage RGB, water RGB, then 1 when the sample is valid.
type Sample = [u8; 10];

#[derive(Clone, Copy, Default)]
struct Lin {
    k: [f32; 3],
    g: [f32; 3],
    f: [f32; 3],
    w: [f32; 3],
}

impl Lin {
    #[inline]
    fn scaled(self, s: f32) -> Self {
        Self { k: self.k.map(|v| v * s), g: self.g.map(|v| v * s), f: self.f.map(|v| v * s), w: self.w.map(|v| v * s) }
    }

    #[inline]
    fn add(self, o: Self) -> Self {
        let sum = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|i| a[i] + b[i]);
        Self { k: sum(self.k, o.k), g: sum(self.g, o.g), f: sum(self.f, o.f), w: sum(self.w, o.w) }
    }

    /// Evaluates with tints `t = [grass RGB, foliage RGB, water RGB]`.
    #[inline]
    fn eval(&self, t: &[f32; 9]) -> [f32; 3] {
        std::array::from_fn(|i| self.k[i] + self.g[i] * t[i] + self.f[i] * t[3 + i] + self.w[i] * t[6 + i])
    }
}

/// Symbolic counterpart of `Column` for the blended path.
#[derive(Clone, Copy, Default)]
struct LinColumn {
    lin: Lin,
    height: i32,
    ground: i32,
    alpha: u8,
    water: bool,
}

/// Per-region record of one column, filled chunk by chunk before the blur.
#[derive(Clone, Copy, Default)]
struct BlendCol {
    lin: Lin,
    height: i32,
    ground: i32,
    alpha: u8,
    water: bool,
    present: bool,
}

/// Like `tinted_rgb`, but symbolic: the tint is a coefficient instead of a colour.
#[inline]
fn tinted_lin(opts: &RenderOptions, c: &BlockColor) -> Lin {
    let base: [f32; 3] = std::array::from_fn(|i| f32::from(c.rgba[i]));
    match (opts.biome_tint, c.tint) {
        (true, Tint::Grass) => Lin { g: base.map(|v| v / 255.0), ..Lin::default() },
        (true, Tint::Foliage) => Lin { f: base.map(|v| v / 255.0), ..Lin::default() },
        _ => Lin { k: base, ..Lin::default() },
    }
}

/// Symbolic `water_rgb`: the water colour is the column's blended water tint.
fn water_lin(chunk: &Chunk, palette: &Palette, opts: &RenderOptions, x: u32, top: i32, z: u32, c: &BlockColor) -> Lin {
    let water = if opts.biome_tint {
        Lin { w: [1.0; 3], ..Lin::default() }
    } else {
        Lin { k: std::array::from_fn(|i| f32::from(c.rgba[i])), ..Lin::default() }
    };
    let min_y = chunk.min_y();
    let mut y = top;
    let mut depth = 0u32;
    while y >= min_y {
        let id = chunk.block(x, y, z);
        if !is_water(id, &palette.color(id)) {
            break;
        }
        depth += 1;
        y -= 1;
    }
    let depth = depth.min(u32::from(opts.max_water_depth));
    let mut floor: Option<Lin> = None;
    while y >= min_y {
        let id = chunk.block(x, y, z);
        let fc = palette.color(id);
        if fc.is_invisible() || is_water(id, &fc) {
            y -= 1;
            continue;
        }
        floor = Some(tinted_lin(opts, &fc));
        break;
    }
    let Some(floor) = floor else { return water };
    let a = (550 + depth * 30).min(920) as f32 / 1000.0;
    floor.scaled(1.0 - a).add(water.scaled(a))
}

/// Symbolic `walk_column`, same rules, with tints left as coefficients.
fn walk_column_lin(chunk: &Chunk, palette: &Palette, opts: &RenderOptions, x: u32, z: u32) -> LinColumn {
    let top = column_top(chunk, palette, opts, x, z);
    walk_column_lin_from_top(chunk, palette, opts, x, z, top)
}

/// Symbolic `walk_column` starting from a precomputed `top = column_top(...)`.
fn walk_column_lin_from_top(chunk: &Chunk, palette: &Palette, opts: &RenderOptions, x: u32, z: u32, top: i32) -> LinColumn {
    let min_y = chunk.min_y();
    let mut y = top - 1;
    let mut height: Option<i32> = None;
    let mut ground = min_y;
    let mut acc = Lin::default();
    let mut acc_a = 0u32;
    let mut layers = 0u8;
    while y >= min_y {
        let id = chunk.block(x, y, z);
        let (c, veg) = palette.color_and_veg(id);
        if c.is_invisible() {
            y -= 1;
            continue;
        }
        let h = match height {
            Some(h) => h,
            None => {
                let h = y + 1;
                height = Some(h);
                ground = if opts.heights { ground_height(chunk, palette, x, z, veg, y, h) } else { h };
                h
            }
        };
        if is_water(id, &c) {
            let base = water_lin(chunk, palette, opts, x, y, z, &c);
            return finish_lin(acc, acc_a, base, h, ground, true);
        }
        let base = tinted_lin(opts, &c);
        if c.is_opaque() {
            return finish_lin(acc, acc_a, base, h, ground, false);
        }
        if layers < opts.max_translucent {
            let w = mul255(u32::from(c.rgba[3]), 255 - acc_a);
            acc = acc.add(base.scaled(w as f32 / 255.0));
            acc_a += w;
            layers += 1;
        }
        y -= 1;
    }
    match height {
        Some(h) if acc_a > 0 => LinColumn {
            lin: acc.scaled(255.0 / acc_a as f32),
            height: h,
            ground,
            alpha: acc_a.min(255) as u8,
            water: false,
        },
        Some(h) => LinColumn { lin: Lin::default(), height: h, ground, alpha: 0, water: false },
        None => LinColumn { lin: Lin::default(), height: min_y, ground: min_y, alpha: 0, water: false },
    }
}

#[inline]
fn finish_lin(acc: Lin, acc_a: u32, base: Lin, height: i32, ground: i32, water: bool) -> LinColumn {
    if acc_a == 0 {
        return LinColumn { lin: base, height, ground, alpha: 255, water };
    }
    let rest = (255 - acc_a) as f32 / 255.0;
    LinColumn { lin: acc.add(base.scaled(rest)), height, ground, alpha: 255, water }
}

/// Biome sample of the column's surface (the biome of the block just below the surface).
fn sample_biome(chunk: &Chunk, palette: &Palette, opts: &RenderOptions, x: u32, z: u32) -> Sample {
    let top = column_top(chunk, palette, opts, x, z);
    let y = (top - 1).max(chunk.min_y());
    let c = palette.biome_colors(chunk.biome(x, y, z));
    [c.grass[0], c.grass[1], c.grass[2], c.foliage[0], c.foliage[1], c.foliage[2], c.water[0], c.water[1], c.water[2], 1]
}

/// Box blur of the biome samples of an `n`x`n` grid with radius `r` (`r` <= 16), normalised by
/// the number of valid samples in each window, so the region edge and absent chunks are excluded
/// rather than clamped. Calls `f(index, [grass RGB, foliage RGB, water RGB])` for every cell in
/// row-major order. Running sums: O(1) per cell, no per-cell allocation.
fn blur_each(
    samples: &[Sample],
    n: usize,
    r: usize,
    hbuf: &mut [[u16; 10]],
    colsum: &mut [[u32; 10]],
    mut f: impl FnMut(usize, &[f32; 9]),
) {
    // Horizontal pass: window sums along each row. Sums fit u16 (33 samples of at most 255).
    for z in 0..n {
        let row = &samples[z * n..(z + 1) * n];
        let mut s = [0u32; 10];
        for sm in &row[..(r + 1).min(n)] {
            add_sample(&mut s, sm, 1);
        }
        for x in 0..n {
            hbuf[z * n + x] = std::array::from_fn(|k| s[k] as u16);
            if x + 1 + r < n {
                add_sample(&mut s, &row[x + 1 + r], 1);
            }
            if x >= r {
                add_sample(&mut s, &row[x - r], -1);
            }
        }
    }
    // Vertical pass: running window over rows, evaluated row by row.
    colsum.fill([0; 10]);
    for row in hbuf.chunks_exact(n).take(r.min(n - 1) + 1) {
        for (c, h) in colsum.iter_mut().zip(row) {
            for k in 0..10 {
                c[k] += u32::from(h[k]);
            }
        }
    }
    for z in 0..n {
        for (x, s) in colsum.iter().enumerate() {
            let mut t = [0f32; 9];
            if s[9] > 0 {
                let inv = 1.0 / s[9] as f32;
                for k in 0..9 {
                    t[k] = s[k] as f32 * inv;
                }
            }
            f(z * n + x, &t);
        }
        if z + 1 + r < n {
            for (c, h) in colsum.iter_mut().zip(&hbuf[(z + 1 + r) * n..(z + 2 + r) * n]) {
                for k in 0..10 {
                    c[k] += u32::from(h[k]);
                }
            }
        }
        if z >= r {
            for (c, h) in colsum.iter_mut().zip(&hbuf[(z - r) * n..(z - r + 1) * n]) {
                for k in 0..10 {
                    c[k] -= u32::from(h[k]);
                }
            }
        }
    }
}

/// Adds (`sign` = +1) or removes (`sign` = -1) one sample to the window sums. Colours count only
/// when the sample is valid, so invalid samples contribute nothing to either sums or count.
#[inline]
fn add_sample(s: &mut [u32; 10], sm: &Sample, sign: i32) {
    let v = u32::from(sm[9]);
    for k in 0..9 {
        let d = u32::from(sm[k]) * v;
        if sign > 0 {
            s[k] += d;
        } else {
            s[k] -= d;
        }
    }
    if sign > 0 {
        s[9] += v;
    } else {
        s[9] -= v;
    }
}

/// Blurs the tints and evaluates every present column into `out` (`Column` with blended colour).
fn evaluate_blend(
    cols: &[BlendCol],
    samples: &[Sample],
    r: usize,
    hbuf: &mut [[u16; 10]],
    colsum: &mut [[u32; 10]],
    out: &mut [Column],
) {
    blur_each(samples, BLEND_N, r, hbuf, colsum, |idx, t| {
        let c = &cols[idx];
        if !c.present {
            out[idx] = Column::default();
            return;
        }
        let rgb = c.lin.eval(t).map(|v| (v + 0.5).clamp(0.0, 255.0) as u8);
        out[idx] = Column { rgba: [rgb[0], rgb[1], rgb[2], c.alpha], height: c.height, ground: c.ground, water: c.water };
    });
}

/// Apply north-neighbour shading to a chunk's columns and write them into `tile` at the
/// chunk's position within its region (`lx, lz` in 0..32). `north` is the row of heights of the
/// 16 columns directly north (z = -1), or None to compare the top row with itself.
pub fn shade_and_blit(
    cols: &[Column; 256],
    north: Option<&[i32; 16]>,
    opts: &RenderOptions,
    lx: u32,
    lz: u32,
    tile: &mut Image,
) {
    let Some((start, stride)) = chunk_rows(tile, lx, lz) else { return };
    for z in 0..16usize {
        let row = start + z * stride;
        let out = &mut tile.rgba[row..row + 64];
        for x in 0..16usize {
            let c = cols[x + z * 16];
            let px = &mut out[x * 4..x * 4 + 4];
            if c.rgba[3] == 0 {
                px.fill(0);
                continue;
            }
            let factor = if !opts.shading {
                255
            } else if c.water {
                220
            } else {
                let hn = if z == 0 { north.map(|n| n[x]) } else { Some(cols[x + (z - 1) * 16].height) };
                match hn {
                    None => 220,
                    Some(hn) if c.height > hn => 255,
                    Some(hn) if c.height == hn => 220,
                    Some(_) => 180,
                }
            };
            px[0] = scale(c.rgba[0], factor);
            px[1] = scale(c.rgba[1], factor);
            px[2] = scale(c.rgba[2], factor);
            px[3] = c.rgba[3];
        }
    }
}

/// Byte offset of the chunk's first pixel and the byte stride between its rows, or None when
/// the chunk does not fit in the tile.
#[inline]
fn chunk_rows(tile: &Image, lx: u32, lz: u32) -> Option<(usize, usize)> {
    let w = tile.width as usize;
    let h = tile.height as usize;
    let x0 = lx as usize * 16;
    let z0 = lz as usize * 16;
    if lx >= 32 || lz >= 32 || x0 + 16 > w || z0 + 16 > h || tile.rgba.len() < w * h * 4 {
        return None;
    }
    Some(((z0 * w + x0) * 4, w * 4))
}

fn clear_chunk(tile: &mut Image, lx: u32, lz: u32) {
    let Some((start, stride)) = chunk_rows(tile, lx, lz) else { return };
    for z in 0..16usize {
        let row = start + z * stride;
        tile.rgba[row..row + 64].fill(0);
    }
}

/// Height value of one column: `height - min_y + 1`, 0 for transparent columns. Visible columns
/// are never 0, even for a surface at or below `min_y`.
#[inline]
fn height_value(c: &Column, min_y: i32) -> u16 {
    if c.rgba[3] == 0 {
        return 0;
    }
    (c.ground - min_y + 1).clamp(1, i32::from(u16::MAX)) as u16
}

/// Offset of chunk (lx, lz)'s first height sample, and the stride between its rows.
#[inline]
fn height_rows(h: &HeightImage, lx: u32, lz: u32) -> Option<(usize, usize)> {
    let w = h.width as usize;
    let hh = h.height as usize;
    let x0 = lx as usize * 16;
    let z0 = lz as usize * 16;
    if lx >= 32 || lz >= 32 || x0 + 16 > w || z0 + 16 > hh || h.data.len() != w * hh {
        return None;
    }
    Some((z0 * w + x0, w))
}

/// Writes the height values of a walked chunk into `h` at the chunk's position.
fn blit_heights(cols: &[Column; 256], min_y: i32, lx: u32, lz: u32, h: &mut HeightImage) {
    let Some((start, stride)) = height_rows(h, lx, lz) else { return };
    for z in 0..16usize {
        let row = start + z * stride;
        for (x, out) in h.data[row..row + 16].iter_mut().enumerate() {
            *out = height_value(&cols[x + z * 16], min_y);
        }
    }
}

fn clear_height_chunk(h: &mut HeightImage, lx: u32, lz: u32) {
    let Some((start, stride)) = height_rows(h, lx, lz) else { return };
    for z in 0..16usize {
        let row = start + z * stride;
        h.data[row..row + 16].fill(0);
    }
}

/// Bottom row (z = 15) heights of a walked chunk.
#[inline]
fn bottom_row(cols: &[Column; 256]) -> [i32; 16] {
    std::array::from_fn(|x| cols[x + 15 * 16].height)
}

/// Opens `r.<rx>.<rz>.mca` if it exists. A missing file is `Ok(None)`.
fn open_region(region_dir: &Path, rx: i32, rz: i32) -> Result<Option<Region>> {
    let path = region_dir.join(format!("r.{rx}.{rz}.mca"));
    if !path.is_file() {
        return Ok(None);
    }
    Ok(Some(Region::open(&path)?))
}

/// Decoded chunk-row strip of a region, produced by [`RegionRenderer::render_strip`] and
/// finalised into a tile slice by [`RegionRenderer::finish_strip`]. Enables parallel rendering
/// within a single region (e.g. during the tail of a full pass or on small worlds).
pub struct StripData {
    lz_start: usize,
    lz_end: usize,
    blend_cols: Vec<BlendCol>,
    cells: Vec<[Sample; BLEND_N / 4]>,
    plain_cols: Vec<Column>,
    plain_present: Vec<bool>,
    /// Number of chunks decoded in this strip.
    pub rendered: usize,
    /// `min_y` of decoded chunks in this strip (`None` if no chunk decoded).
    pub min_y: Option<i32>,
}

impl StripData {
    /// Bottom pixel row (`z = 511` for the final strip) heights of this strip, for caching
    /// the north border of the region directly to the south.
    pub fn south_border(&self) -> [Option<i32>; BLEND_N] {
        let mut out = [None; BLEND_N];
        let chunk_rows = self.lz_end - self.lz_start;
        if chunk_rows == 0 {
            return out;
        }
        let last_row = chunk_rows * 16 - 1;
        let base = last_row * BLEND_N;
        if !self.blend_cols.is_empty() {
            for (x, dst) in out.iter_mut().enumerate() {
                let c = &self.blend_cols[base + x];
                if c.present {
                    *dst = Some(c.height);
                }
            }
        } else if !self.plain_cols.is_empty() {
            for lx in 0..32usize {
                if self.plain_present[(chunk_rows - 1) * 32 + lx] {
                    for x in 0..16usize {
                        out[lx * 16 + x] = Some(self.plain_cols[base + lx * 16 + x].height);
                    }
                }
            }
        }
        out
    }
}

/// Renders one region at a time. One per worker thread; not shared.
///
/// Holds the palette used for both decoding and colour lookup (palette ids are per instance),
/// plus reusable decoder, decompressor, NBT buffer, chunk, column and row-buffers.
pub struct RegionRenderer {
    palette: Arc<Palette>,
    opts: RenderOptions,
    decoder: ChunkDecoder,
    decompressor: Decompressor,
    nbt: Vec<u8>,
    /// Reused whole-file buffer for buffered region reads.
    region_buf: Vec<u8>,
    chunk: Chunk,
    cols: [Column; 256],
    /// Bottom-row heights of each local column's most recent rendered chunk. During a full
    /// render this is the chunk row above (lz - 1) while row lz is being processed.
    bottom: [[i32; 16]; 32],
    bottom_valid: [bool; 32],
    /// `min_y` of the most recently decoded chunk (the same for every chunk of a world).
    min_y: i32,
    errors: usize,
    /// Bottom pixel row (`z = 511`) heights of the most recent full region render, so the engine
    /// can hand it directly to the region to the south without re-reading this region's last row.
    last_south_border: [Option<i32>; BLEND_N],
    // Streaming full-blend buffers: 2 chunk rows (~1.0 MB) + 16 cell-rows of horizontal blur
    // (~160 KB) instead of 30+ MB of full-region buffers, keeping all worker threads in L3 cache.
    row_cols: [Vec<BlendCol>; 2],
    row_h: Vec<[u16; 10]>,
    row_cells: Box<[[Sample; BLEND_N / 4]; 4]>,
    row_colsum: Vec<[u32; 10]>,
    // Partial-blend buffers (allocated lazily on partial renders only).
    blend_cols: Vec<BlendCol>,
    blend_samples: Vec<Sample>,
    blend_h: Vec<[u16; 10]>,
    blend_colsum: Vec<[u32; 10]>,
    blend_out: Vec<Column>,
}

impl RegionRenderer {
    pub fn new(palette: Arc<Palette>, opts: RenderOptions) -> Self {
        Self {
            decoder: ChunkDecoder::new(Arc::clone(&palette)),
            palette,
            opts,
            decompressor: Decompressor::new(),
            nbt: Vec::new(),
            region_buf: Vec::new(),
            chunk: Chunk::default(),
            cols: [Column::default(); 256],
            bottom: [[0; 16]; 32],
            bottom_valid: [false; 32],
            min_y: 0,
            errors: 0,
            last_south_border: [None; BLEND_N],
            row_cols: [Vec::new(), Vec::new()],
            row_h: Vec::new(),
            row_cells: Box::new([[[0; 10]; BLEND_N / 4]; 4]),
            row_colsum: Vec::new(),
            blend_cols: Vec::new(),
            blend_samples: Vec::new(),
            blend_h: Vec::new(),
            blend_colsum: Vec::new(),
            blend_out: Vec::new(),
        }
    }

    /// Changes the ceiling (see [`RenderOptions::ceiling`]) for the regions rendered next.
    #[inline]
    pub fn set_ceiling(&mut self, ceiling: Option<i32>) {
        self.opts.ceiling = ceiling;
    }

    /// Effective blur radius: 0 when blending is off (or biome tints are), else `biome_blend` capped.
    fn blend_radius(&self) -> usize {
        if self.opts.biome_tint {
            usize::from(self.opts.biome_blend).min(BLEND_MAX_RADIUS)
        } else {
            0
        }
    }

    fn ensure_blend_buffers(&mut self) {
        let n = BLEND_N * BLEND_N;
        if self.blend_cols.len() != n {
            self.blend_cols = vec![BlendCol::default(); n];
            self.blend_samples = vec![[0; 10]; n];
            self.blend_h = vec![[0; 10]; n];
            self.blend_out = vec![Column::default(); n];
            self.blend_colsum = vec![[0; 10]; BLEND_N];
        }
    }

    /// Records one decoded chunk (already in `self.chunk`) into the region buffers.
    fn fill_blend_chunk(&mut self, lx: u32, lz: u32) {
        for z in 0..16u32 {
            for x in 0..16u32 {
                let i = ((lz * 16 + z) as usize) * BLEND_N + (lx * 16 + x) as usize;
                let lc = walk_column_lin(&self.chunk, &self.palette, &self.opts, x, z);
                self.blend_cols[i] = BlendCol { lin: lc.lin, height: lc.height, ground: lc.ground, alpha: lc.alpha, water: lc.water, present: true };
            }
        }
        // Biomes are stored per 4x4 block column, so one lookup serves each 4x4 group.
        for gz in 0..4u32 {
            for gx in 0..4u32 {
                let sample = sample_biome(&self.chunk, &self.palette, &self.opts, gx * 4, gz * 4);
                for z in gz * 4..gz * 4 + 4 {
                    for x in gx * 4..gx * 4 + 4 {
                        let i = ((lz * 16 + z) as usize) * BLEND_N + (lx * 16 + x) as usize;
                        self.blend_samples[i] = sample;
                    }
                }
            }
        }
    }

    fn blend_present(&self, lx: u32, lz: u32) -> bool {
        self.blend_cols[(lz * 16) as usize * BLEND_N + (lx * 16) as usize].present
    }

    /// Bottom row heights of the chunk above (lz - 1) in the same region, if present.
    fn row_above(&self, lx: u32, lz: u32) -> Option<[i32; 16]> {
        let base = (lz * 16 - 1) as usize * BLEND_N + (lx * 16) as usize;
        if !self.blend_cols[base].present {
            return None;
        }
        Some(std::array::from_fn(|x| self.blend_cols[base + x].height))
    }

    /// Gathers the blended colours of chunk (lx, lz) into the per-chunk column layout.
    fn gather_blend(&self, lx: u32, lz: u32) -> [Column; 256] {
        std::array::from_fn(|i| {
            let (x, z) = (i % 16, i / 16);
            self.blend_out[((lz as usize) * 16 + z) * BLEND_N + (lx as usize) * 16 + x]
        })
    }

    /// Bottom row heights of the north region's chunk (lx, 31), or None when absent or corrupt.
    fn load_bottom(&mut self, north: &Region, lx: u32) -> Option<[i32; 16]> {
        if !self.load(north, lx, 31) {
            return None;
        }
        Some(chunk_bottom_heights(&self.chunk, &self.palette, &self.opts))
    }

    fn ensure_streaming_blend_buffers(&mut self) {
        const ROW_COLS: usize = 16 * BLEND_N;
        if self.row_cols[0].len() != ROW_COLS {
            self.row_cols[0] = vec![BlendCol::default(); ROW_COLS];
            self.row_cols[1] = vec![BlendCol::default(); ROW_COLS];
            self.row_h = vec![[0; 10]; 16 * BLEND_N];
            self.row_colsum = vec![[0; 10]; BLEND_N];
        }
    }

    /// Decode one chunk row `lz` (32 chunks) into `self.row_cols[lz & 1]` and compute the 4
    /// horizontal-blur cell-rows into `self.row_h[((lz * 4 + gz) & 15) * BLEND_N ..]`.
    /// Returns the number of chunks successfully loaded.
    fn load_blend_chunk_row(&mut self, region: &Region, lz: usize, radius: usize) -> usize {
        let slot = lz & 1;
        let mut loaded = 0usize;
        for lx in 0..32usize {
            if self.load(region, lx as u32, lz as u32) {
                loaded += 1;
                let cols = &mut self.row_cols[slot];
                let min_y = self.chunk.min_y();
                for z in 0..16usize {
                    let row_base = z * BLEND_N + lx * 16;
                    for x in 0..16usize {
                        let top = column_top(&self.chunk, &self.palette, &self.opts, x as u32, z as u32);
                        let lc = walk_column_lin_from_top(&self.chunk, &self.palette, &self.opts, x as u32, z as u32, top);
                        cols[row_base + x] = BlendCol {
                            lin: lc.lin,
                            height: lc.height,
                            ground: lc.ground,
                            alpha: lc.alpha,
                            water: lc.water,
                            present: true,
                        };
                        if (x & 3) == 0 && (z & 3) == 0 {
                            let y = (top - 1).max(min_y);
                            let c = self.palette.biome_colors(self.chunk.biome(x as u32, y, z as u32));
                            self.row_cells[z >> 2][lx * 4 + (x >> 2)] = [
                                c.grass[0], c.grass[1], c.grass[2],
                                c.foliage[0], c.foliage[1], c.foliage[2],
                                c.water[0], c.water[1], c.water[2],
                                1,
                            ];
                        }
                    }
                }
            } else {
                let cols = &mut self.row_cols[slot];
                for z in 0..16usize {
                    let row_base = z * BLEND_N + lx * 16;
                    for c in &mut cols[row_base..row_base + 16] {
                        c.present = false;
                    }
                }
                for gz in 0..4usize {
                    self.row_cells[gz][lx * 4..lx * 4 + 4].fill([0; 10]);
                }
            }
        }
        // Horizontal box blur once per 4-pixel cell row (4× less work than per pixel row).
        for gz in 0..4usize {
            let cell_row = &self.row_cells[gz];
            let ring = (lz * 4 + gz) & 15;
            let hrow = &mut self.row_h[ring * BLEND_N..(ring + 1) * BLEND_N];
            let mut s = [0u32; 10];
            for x in 0..(radius + 1).min(BLEND_N) {
                add_sample(&mut s, &cell_row[x >> 2], 1);
            }
            for (x, dst) in hrow.iter_mut().enumerate() {
                *dst = std::array::from_fn(|k| s[k] as u16);
                if x + 1 + radius < BLEND_N {
                    add_sample(&mut s, &cell_row[(x + 1 + radius) >> 2], 1);
                }
                if x >= radius {
                    add_sample(&mut s, &cell_row[(x - radius) >> 2], -1);
                }
            }
        }
        loaded
    }

    /// Full render with blended tints, streamed two chunk rows at a time so working buffers stay
    /// inside L2/L3 cache across all worker threads. Output is bit-identical to the full-region
    /// blur: each pixel sees the exact same `(2r+1)×(2r+1)` window (`r <= 16`).
    #[allow(clippy::too_many_arguments)]
    fn render_full_blend(
        &mut self,
        region_dir: &Path,
        rx: i32,
        rz: i32,
        region: &Region,
        cached_north: Option<&[Option<i32>; BLEND_N]>,
        tile: &mut Image,
        radius: usize,
        mut heights: Option<&mut HeightImage>,
    ) -> Result<usize> {
        self.ensure_streaming_blend_buffers();
        let mut prev_height: [Option<i32>; BLEND_N] = if let Some(cn) = cached_north {
            *cn
        } else {
            self.load_north_border(region_dir, rx, rz)
        };

        let tile_ok =
            tile.width == TILE_SIZE && tile.height == TILE_SIZE && tile.rgba.len() >= BLEND_N * BLEND_N * 4;
        let h_ok = heights
            .as_deref()
            .is_some_and(|h| h.width == TILE_SIZE && h.height == TILE_SIZE && h.data.len() == BLEND_N * BLEND_N);

        let mut rendered = self.load_blend_chunk_row(region, 0, radius);
        let shading = self.opts.shading;

        for lz in 0..32usize {
            if lz + 1 < 32 {
                rendered += self.load_blend_chunk_row(region, lz + 1, radius);
            }
            if lz == 0 {
                self.row_colsum.fill([0; 10]);
                for z0 in 0..=radius.min(BLEND_N - 1) {
                    let ring = (z0 >> 2) & 15;
                    let hrow = &self.row_h[ring * BLEND_N..(ring + 1) * BLEND_N];
                    for (c, h) in self.row_colsum.iter_mut().zip(hrow) {
                        for k in 0..10 {
                            c[k] += u32::from(h[k]);
                        }
                    }
                }
            }

            let slot = lz & 1;
            let min_y = self.min_y;
            for dz in 0..16usize {
                let z = lz * 16 + dz;
                let col_row = &self.row_cols[slot][dz * BLEND_N..(dz + 1) * BLEND_N];
                let mut tile_row = if tile_ok {
                    Some(&mut tile.rgba[z * BLEND_N * 4..(z + 1) * BLEND_N * 4])
                } else {
                    None
                };
                let mut h_row = if h_ok {
                    heights.as_deref_mut().map(|h| &mut h.data[z * BLEND_N..(z + 1) * BLEND_N])
                } else {
                    None
                };

                for x in 0..BLEND_N {
                    let c = &col_row[x];
                    if !c.present {
                        prev_height[x] = None;
                        continue;
                    }
                    let hn = prev_height[x];
                    prev_height[x] = Some(c.height);
                    if c.alpha == 0 {
                        continue;
                    }
                    let s = &self.row_colsum[x];
                    let mut t = [0f32; 9];
                    if s[9] > 0 {
                        let inv = 1.0 / s[9] as f32;
                        for k in 0..9 {
                            t[k] = s[k] as f32 * inv;
                        }
                    }
                    let rgb = c.lin.eval(&t).map(|v| (v + 0.5).clamp(0.0, 255.0) as u8);
                    let factor = if !shading {
                        255
                    } else if c.water {
                        220
                    } else {
                        match hn {
                            None => 220,
                            Some(hn) if c.height > hn => 255,
                            Some(hn) if c.height == hn => 220,
                            Some(_) => 180,
                        }
                    };
                    if let Some(h_out) = h_row.as_deref_mut() {
                        h_out[x] = (c.ground - min_y + 1).clamp(1, i32::from(u16::MAX)) as u16;
                    }
                    if let Some(tr) = tile_row.as_deref_mut() {
                        let o = x * 4;
                        tr[o] = scale(rgb[0], factor);
                        tr[o + 1] = scale(rgb[1], factor);
                        tr[o + 2] = scale(rgb[2], factor);
                        tr[o + 3] = c.alpha;
                    }
                }

                // Advance vertical running sum to row `z + 1`.
                if z + 1 + radius < BLEND_N {
                    let ring = ((z + 1 + radius) >> 2) & 15;
                    let hrow = &self.row_h[ring * BLEND_N..(ring + 1) * BLEND_N];
                    for (c, h) in self.row_colsum.iter_mut().zip(hrow) {
                        for k in 0..10 {
                            c[k] += u32::from(h[k]);
                        }
                    }
                }
                if z >= radius {
                    let ring = ((z - radius) >> 2) & 15;
                    let hrow = &self.row_h[ring * BLEND_N..(ring + 1) * BLEND_N];
                    for (c, h) in self.row_colsum.iter_mut().zip(hrow) {
                        for k in 0..10 {
                            c[k] -= u32::from(h[k]);
                        }
                    }
                }
            }
        }
        self.last_south_border = prev_height;
        Ok(rendered)
    }

    /// Partial render with blended tints. The wanted chunks (plus the south neighbour, as in the
    /// plain path) are drawn. Their blur needs the 3x3 chunk neighbourhood, so those chunks are
    /// decoded too. Neighbours in other regions are not, so the blur there excludes them, exactly
    /// as the full render does at a region edge. Cost: up to 9 decodes per wanted chunk.
    #[allow(clippy::too_many_arguments)]
    fn render_partial_blend(
        &mut self,
        region_dir: &Path,
        rx: i32,
        rz: i32,
        region: Option<&Region>,
        list: &[(u32, u32)],
        tile: &mut Image,
        mut heights: Option<&mut HeightImage>,
    ) -> Result<usize> {
        self.ensure_blend_buffers();
        let radius = self.blend_radius();
        let mut want = [false; 1024];
        for &(lx, lz) in list {
            if lx >= 32 || lz >= 32 {
                continue;
            }
            want[(lz * 32 + lx) as usize] = true;
            if lz + 1 < 32 {
                want[((lz + 1) * 32 + lx) as usize] = true;
            }
        }
        let mut fill = [false; 1024];
        for idx in (0..1024usize).filter(|&i| want[i]) {
            let (lx, lz) = ((idx % 32) as i32, (idx / 32) as i32);
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let (nx, nz) = (lx + dx, lz + dz);
                    if (0..32).contains(&nx) && (0..32).contains(&nz) {
                        fill[(nz * 32 + nx) as usize] = true;
                    }
                }
            }
        }

        // Forget the previous render's records: only chunks decoded below may be present.
        for c in &mut self.blend_cols {
            c.present = false;
        }
        self.blend_samples.fill([0; 10]);

        let mut north: [Option<[i32; 16]>; 32] = [None; 32];
        let north_region = if want[..32].iter().any(|&w| w) { self.open_or_count(region_dir, rx, rz - 1) } else { None };
        if let Some(nr) = north_region {
            for lx in 0..32u32 {
                if want[lx as usize] {
                    north[lx as usize] = self.load_bottom(&nr, lx);
                }
            }
        }
        for idx in (0..1024usize).filter(|&i| fill[i]) {
            let (lx, lz) = ((idx % 32) as u32, (idx / 32) as u32);
            let Some(cur) = region.filter(|reg| reg.chunk_present(lx, lz)) else { continue };
            if self.load(cur, lx, lz) {
                self.fill_blend_chunk(lx, lz);
            }
        }
        self.evaluate_blend(radius);

        let mut rendered = 0;
        for idx in (0..1024usize).filter(|&i| want[i]) {
            let (lx, lz) = ((idx % 32) as u32, (idx / 32) as u32);
            if !self.blend_present(lx, lz) {
                clear_chunk(tile, lx, lz);
                if let Some(h) = heights.as_deref_mut() {
                    clear_height_chunk(h, lx, lz);
                }
                continue;
            }
            let north_row = if lz == 0 { north[lx as usize] } else { self.row_above(lx, lz) };
            let cols = self.gather_blend(lx, lz);
            shade_and_blit(&cols, north_row.as_ref(), &self.opts, lx, lz, tile);
            if let Some(h) = heights.as_deref_mut() {
                blit_heights(&cols, self.min_y, lx, lz, h);
            }
            rendered += 1;
        }
        Ok(rendered)
    }

    fn evaluate_blend(&mut self, radius: usize) {
        evaluate_blend(
            &self.blend_cols,
            &self.blend_samples,
            radius,
            &mut self.blend_h,
            &mut self.blend_colsum,
            &mut self.blend_out,
        );
    }

    /// Number of corrupt chunks (failed decompression or NBT decoding) seen by the last
    /// `render_region` call.
    pub fn last_errors(&self) -> usize {
        self.errors
    }

    /// Render (or patch) one region's lod-0 tile.
    ///
    /// `only`: if Some, re-render only these local chunks (lx, lz) into the existing `tile`,
    /// clearing those that are absent; else render the whole region into a cleared tile.
    /// Returns the number of chunks blitted. Corrupt chunks are skipped and counted in
    /// `last_errors`.
    pub fn render_region(
        &mut self,
        region_dir: &Path,
        rx: i32,
        rz: i32,
        only: Option<&[(u32, u32)]>,
        tile: &mut Image,
    ) -> Result<usize> {
        self.render_region_with_heights(region_dir, rx, rz, only, tile, None)
    }

    /// Loads the bottom-row heights of the north neighbour region `(rx, rz - 1)` for shading row 0.
    /// Returns all `None` when shading is off or the north region is absent.
    pub fn load_north_border(&mut self, region_dir: &Path, rx: i32, rz: i32) -> [Option<i32>; BLEND_N] {
        let mut prev_height = [None; BLEND_N];
        if self.opts.shading
            && let Some(nr) = self.open_or_count(region_dir, rx, rz - 1)
        {
            for lx in 0..32u32 {
                if let Some(row) = self.load_bottom(&nr, lx) {
                    let base = lx as usize * 16;
                    for x in 0..16usize {
                        prev_height[base + x] = Some(row[x]);
                    }
                }
            }
        }
        prev_height
    }

    /// Decodes and walks chunk rows `lz_start..lz_end` (in `0..=32`) of an already-opened region
    /// into a [`StripData`] that can be finalised in parallel with [`Self::finish_strip`].
    pub fn render_strip(&mut self, region: &Region, lz_start: usize, lz_end: usize) -> StripData {
        let lz_start = lz_start.min(32);
        let lz_end = lz_end.clamp(lz_start, 32);
        let chunk_rows = lz_end - lz_start;
        let pixel_rows = chunk_rows * 16;
        let radius = self.blend_radius();
        let mut rendered = 0usize;
        let mut min_y = None;

        if radius > 0 {
            let mut blend_cols = vec![BlendCol::default(); pixel_rows * BLEND_N];
            let mut cells = vec![[[0; 10]; BLEND_N / 4]; chunk_rows * 4];
            for (rel_lz, lz) in (lz_start..lz_end).enumerate() {
                for lx in 0..32usize {
                    if self.load(region, lx as u32, lz as u32) {
                        rendered += 1;
                        let c_min_y = self.chunk.min_y();
                        min_y = Some(c_min_y);
                        for z in 0..16usize {
                            let row_base = (rel_lz * 16 + z) * BLEND_N + lx * 16;
                            for x in 0..16usize {
                                let top = column_top(&self.chunk, &self.palette, &self.opts, x as u32, z as u32);
                                let lc = walk_column_lin_from_top(
                                    &self.chunk, &self.palette, &self.opts, x as u32, z as u32, top,
                                );
                                blend_cols[row_base + x] = BlendCol {
                                    lin: lc.lin,
                                    height: lc.height,
                                    ground: lc.ground,
                                    alpha: lc.alpha,
                                    water: lc.water,
                                    present: true,
                                };
                                if (x & 3) == 0 && (z & 3) == 0 {
                                    let y = (top - 1).max(c_min_y);
                                    let c = self.palette.biome_colors(self.chunk.biome(x as u32, y, z as u32));
                                    cells[rel_lz * 4 + (z >> 2)][lx * 4 + (x >> 2)] = [
                                        c.grass[0], c.grass[1], c.grass[2],
                                        c.foliage[0], c.foliage[1], c.foliage[2],
                                        c.water[0], c.water[1], c.water[2],
                                        1,
                                    ];
                                }
                            }
                        }
                    }
                }
            }
            StripData {
                lz_start,
                lz_end,
                blend_cols,
                cells,
                plain_cols: Vec::new(),
                plain_present: Vec::new(),
                rendered,
                min_y,
            }
        } else {
            let mut plain_cols = vec![Column::default(); pixel_rows * BLEND_N];
            let mut plain_present = vec![false; chunk_rows * 32];
            for (rel_lz, lz) in (lz_start..lz_end).enumerate() {
                for lx in 0..32usize {
                    if self.load(region, lx as u32, lz as u32) {
                        rendered += 1;
                        min_y = Some(self.chunk.min_y());
                        plain_present[rel_lz * 32 + lx] = true;
                        walk_chunk(&self.chunk, &self.palette, &self.opts, &mut self.cols);
                        for z in 0..16usize {
                            let row_base = (rel_lz * 16 + z) * BLEND_N + lx * 16;
                            plain_cols[row_base..row_base + 16].copy_from_slice(&self.cols[z * 16..(z + 1) * 16]);
                        }
                    }
                }
            }
            StripData {
                lz_start,
                lz_end,
                blend_cols: Vec::new(),
                cells: Vec::new(),
                plain_cols,
                plain_present,
                rendered,
                min_y,
            }
        }
    }

    /// Blurs (when `biome_blend > 0`), shades, and blits strip `strip_idx` directly into its
    /// disjoint slices of `tile.rgba` and `htile.data`. Pure & `Sync`-friendly.
    pub fn finish_strip(
        opts: &RenderOptions,
        strips: &[StripData],
        strip_idx: usize,
        north: &[Option<i32>; BLEND_N],
        min_y: i32,
        tile_slice: &mut [u8],
        mut height_slice: Option<&mut [u16]>,
    ) {
        let strip = &strips[strip_idx];
        let z_start = strip.lz_start * 16;
        let z_end = strip.lz_end * 16;
        let pixel_rows = z_end - z_start;
        if pixel_rows == 0 || tile_slice.len() < pixel_rows * BLEND_N * 4 {
            return;
        }
        tile_slice[..pixel_rows * BLEND_N * 4].fill(0);
        if let Some(h) = height_slice.as_deref_mut()
            && h.len() >= pixel_rows * BLEND_N
        {
            h[..pixel_rows * BLEND_N].fill(0);
        } else {
            height_slice = None;
        }

        let radius = if opts.biome_tint { usize::from(opts.biome_blend).min(BLEND_MAX_RADIUS) } else { 0 };
        let shading = opts.shading;

        if radius > 0 {
            let mut prev_height = [None; BLEND_N];
            if strip_idx == 0 {
                prev_height = *north;
            } else {
                let prev = &strips[strip_idx - 1];
                let last_row = (prev.lz_end - prev.lz_start) * 16 - 1;
                let base = last_row * BLEND_N;
                for x in 0..BLEND_N {
                    let c = &prev.blend_cols[base + x];
                    prev_height[x] = if c.present { Some(c.height) } else { None };
                }
            }

            let cz_lo = z_start.saturating_sub(radius) >> 2;
            let cz_hi = (z_end - 1 + radius).min(BLEND_N - 1) >> 2;
            let num_cz = cz_hi - cz_lo + 1;
            let mut hbuf = vec![[0u16; 10]; num_cz * BLEND_N];
            let rows_per_strip = strips[0].lz_end - strips[0].lz_start;
            for cz in cz_lo..=cz_hi {
                let owner = (cz / 4) / rows_per_strip;
                let cell_row = &strips[owner].cells[cz - strips[owner].lz_start * 4];
                let hrow = &mut hbuf[(cz - cz_lo) * BLEND_N..(cz - cz_lo + 1) * BLEND_N];
                let mut s = [0u32; 10];
                for x in 0..(radius + 1).min(BLEND_N) {
                    add_sample(&mut s, &cell_row[x >> 2], 1);
                }
                for (x, dst) in hrow.iter_mut().enumerate() {
                    *dst = std::array::from_fn(|k| s[k] as u16);
                    if x + 1 + radius < BLEND_N {
                        add_sample(&mut s, &cell_row[(x + 1 + radius) >> 2], 1);
                    }
                    if x >= radius {
                        add_sample(&mut s, &cell_row[(x - radius) >> 2], -1);
                    }
                }
            }

            let mut colsum = vec![[0u32; 10]; BLEND_N];
            for z0 in z_start.saturating_sub(radius)..=(z_start + radius).min(BLEND_N - 1) {
                let hrow = &hbuf[((z0 >> 2) - cz_lo) * BLEND_N..((z0 >> 2) - cz_lo + 1) * BLEND_N];
                for (c, h) in colsum.iter_mut().zip(hrow) {
                    for k in 0..10 {
                        c[k] += u32::from(h[k]);
                    }
                }
            }

            for dz in 0..pixel_rows {
                let z = z_start + dz;
                let col_row = &strip.blend_cols[dz * BLEND_N..(dz + 1) * BLEND_N];
                let tile_row = &mut tile_slice[dz * BLEND_N * 4..(dz + 1) * BLEND_N * 4];
                let mut h_row = height_slice.as_deref_mut().map(|h| &mut h[dz * BLEND_N..(dz + 1) * BLEND_N]);
                for x in 0..BLEND_N {
                    let c = &col_row[x];
                    if !c.present {
                        prev_height[x] = None;
                        continue;
                    }
                    let hn = prev_height[x];
                    prev_height[x] = Some(c.height);
                    if c.alpha == 0 {
                        continue;
                    }
                    let s = &colsum[x];
                    let mut t = [0f32; 9];
                    if s[9] > 0 {
                        let inv = 1.0 / s[9] as f32;
                        for k in 0..9 {
                            t[k] = s[k] as f32 * inv;
                        }
                    }
                    let rgb = c.lin.eval(&t).map(|v| (v + 0.5).clamp(0.0, 255.0) as u8);
                    let factor = if !shading {
                        255
                    } else if c.water {
                        220
                    } else {
                        match hn {
                            None => 220,
                            Some(hn) if c.height > hn => 255,
                            Some(hn) if c.height == hn => 220,
                            Some(_) => 180,
                        }
                    };
                    if let Some(h_out) = h_row.as_deref_mut() {
                        h_out[x] = (c.ground - min_y + 1).clamp(1, i32::from(u16::MAX)) as u16;
                    }
                    let o = x * 4;
                    tile_row[o] = scale(rgb[0], factor);
                    tile_row[o + 1] = scale(rgb[1], factor);
                    tile_row[o + 2] = scale(rgb[2], factor);
                    tile_row[o + 3] = c.alpha;
                }
                if dz + 1 < pixel_rows {
                    if z + 1 + radius < BLEND_N {
                        let idx = ((z + 1 + radius) >> 2) - cz_lo;
                        let hrow = &hbuf[idx * BLEND_N..(idx + 1) * BLEND_N];
                        for (c, h) in colsum.iter_mut().zip(hrow) {
                            for k in 0..10 {
                                c[k] += u32::from(h[k]);
                            }
                        }
                    }
                    if z >= radius {
                        let idx = ((z - radius) >> 2) - cz_lo;
                        let hrow = &hbuf[idx * BLEND_N..(idx + 1) * BLEND_N];
                        for (c, h) in colsum.iter_mut().zip(hrow) {
                            for k in 0..10 {
                                c[k] -= u32::from(h[k]);
                            }
                        }
                    }
                }
            }
        } else {
            let mut prev_height = [None; BLEND_N];
            if strip_idx == 0 {
                prev_height = *north;
            } else {
                let prev = &strips[strip_idx - 1];
                let prev_chunk_rows = prev.lz_end - prev.lz_start;
                let last_row = prev_chunk_rows * 16 - 1;
                let base = last_row * BLEND_N;
                for lx in 0..32usize {
                    if prev.plain_present[(prev_chunk_rows - 1) * 32 + lx] {
                        for x in 0..16usize {
                            prev_height[lx * 16 + x] = Some(prev.plain_cols[base + lx * 16 + x].height);
                        }
                    }
                }
            }
            for dz in 0..pixel_rows {
                let rel_lz = dz / 16;
                let col_row = &strip.plain_cols[dz * BLEND_N..(dz + 1) * BLEND_N];
                let tile_row = &mut tile_slice[dz * BLEND_N * 4..(dz + 1) * BLEND_N * 4];
                let mut h_row = height_slice.as_deref_mut().map(|h| &mut h[dz * BLEND_N..(dz + 1) * BLEND_N]);
                for lx in 0..32usize {
                    if !strip.plain_present[rel_lz * 32 + lx] {
                        for x in 0..16usize {
                            prev_height[lx * 16 + x] = None;
                        }
                        continue;
                    }
                    for x in lx * 16..lx * 16 + 16 {
                        let c = col_row[x];
                        let hn = prev_height[x];
                        prev_height[x] = Some(c.height);
                        if c.rgba[3] == 0 {
                            continue;
                        }
                        let factor = if !shading {
                            255
                        } else if c.water {
                            220
                        } else {
                            match hn {
                                None => 220,
                                Some(hn) if c.height > hn => 255,
                                Some(hn) if c.height == hn => 220,
                                Some(_) => 180,
                            }
                        };
                        if let Some(h_out) = h_row.as_deref_mut() {
                            h_out[x] = (c.ground - min_y + 1).clamp(1, i32::from(u16::MAX)) as u16;
                        }
                        let o = x * 4;
                        tile_row[o] = scale(c.rgba[0], factor);
                        tile_row[o + 1] = scale(c.rgba[1], factor);
                        tile_row[o + 2] = scale(c.rgba[2], factor);
                        tile_row[o + 3] = c.rgba[3];
                    }
                }
            }
        }
    }

    /// Bottom pixel row (`z = 511`) heights of the most recent full render on this renderer.
    pub fn last_south_border(&self) -> [Option<i32>; BLEND_N] {
        self.last_south_border
    }

    /// Like [`render_region_with_heights`](Self::render_region_with_heights), using an already-opened
    /// [`Region`] so the caller does not open and read the region file twice.
    pub fn render_opened_region_with_heights(
        &mut self,
        region_dir: &Path,
        region: &Region,
        only: Option<&[(u32, u32)]>,
        tile: &mut Image,
        heights: Option<&mut HeightImage>,
    ) -> Result<usize> {
        self.render_opened_region_with_north(region_dir, region, only, None, tile, heights)
    }

    /// Like [`render_opened_region_with_heights`](Self::render_opened_region_with_heights), also
    /// accepting a cached north-border height row (`z = 511` of region `(rx, rz - 1)`) so the
    /// north region file does not need to be opened or decompressed again.
    #[allow(clippy::too_many_arguments)]
    pub fn render_opened_region_with_north(
        &mut self,
        region_dir: &Path,
        region: &Region,
        only: Option<&[(u32, u32)]>,
        cached_north: Option<&[Option<i32>; BLEND_N]>,
        tile: &mut Image,
        heights: Option<&mut HeightImage>,
    ) -> Result<usize> {
        self.errors = 0;
        let heights = heights.filter(|_| self.opts.heights);
        let pos = region.pos();
        match only {
            None => self.render_full(region_dir, pos.x, pos.z, Some(region), cached_north, tile, heights),
            Some(list) => self.render_partial(region_dir, pos.x, pos.z, Some(region), list, tile, heights),
        }
    }

    /// As [`render_region`](Self::render_region), also filling `heights` (a 512×512 height tile
    /// with the same layout as `tile`) when `RenderOptions::heights` is on. With heights off the
    /// image is left untouched and no height work is done.
    ///
    /// For a partial render, `heights` must hold the existing height tile on entry, so the chunks
    /// that are not re-rendered keep their values.
    pub fn render_region_with_heights(
        &mut self,
        region_dir: &Path,
        rx: i32,
        rz: i32,
        only: Option<&[(u32, u32)]>,
        tile: &mut Image,
        heights: Option<&mut HeightImage>,
    ) -> Result<usize> {
        self.errors = 0;
        let heights = heights.filter(|_| self.opts.heights);
        // Full (or large partial) renders read the whole region file in one sequential read;
        // small partial renders use per-chunk positioned reads.
        let buffered = only.is_none_or(|l| l.len() > 64);
        let region = if buffered {
            let path = region_dir.join(format!("r.{rx}.{rz}.mca"));
            if path.is_file() {
                Some(Region::open_buffered(&path, std::mem::take(&mut self.region_buf))?)
            } else {
                None
            }
        } else {
            open_region(region_dir, rx, rz)?
        };
        let res = match only {
            None => self.render_full(region_dir, rx, rz, region.as_ref(), None, tile, heights),
            Some(list) => self.render_partial(region_dir, rx, rz, region.as_ref(), list, tile, heights),
        };
        if let Some(r) = region {
            let buf = r.into_buffer();
            if buf.capacity() > 0 {
                self.region_buf = buf;
            }
        }
        res
    }

    #[allow(clippy::too_many_arguments)]
    fn render_full(
        &mut self,
        region_dir: &Path,
        rx: i32,
        rz: i32,
        region: Option<&Region>,
        cached_north: Option<&[Option<i32>; BLEND_N]>,
        tile: &mut Image,
        mut heights: Option<&mut HeightImage>,
    ) -> Result<usize> {
        tile.rgba.fill(0);
        if let Some(h) = heights.as_deref_mut() {
            h.data.fill(0);
        }
        self.last_south_border = [None; BLEND_N];
        let Some(region) = region else { return Ok(0) };
        let radius = self.blend_radius();
        if radius > 0 {
            return self.render_full_blend(region_dir, rx, rz, region, cached_north, tile, radius, heights);
        }
        self.bottom_valid = [false; 32];

        // Row 0 shades against the bottom row of the region to the north (not blitted).
        if self.opts.shading {
            if let Some(cn) = cached_north {
                for lx in 0..32usize {
                    let base = lx * 16;
                    if cn[base].is_some() {
                        self.bottom[lx] = std::array::from_fn(|x| cn[base + x].unwrap_or(0));
                        self.bottom_valid[lx] = true;
                    }
                }
            } else if let Some(north) = self.open_or_count(region_dir, rx, rz - 1) {
                for lx in 0..32u32 {
                    if let Some(row) = self.load_bottom(&north, lx) {
                        self.bottom[lx as usize] = row;
                        self.bottom_valid[lx as usize] = true;
                    }
                }
            }
        }

        let mut rendered = 0;
        for lz in 0..32u32 {
            for lx in 0..32u32 {
                let i = lx as usize;
                if !self.load(region, lx, lz) {
                    self.bottom_valid[i] = false;
                    continue;
                }
                walk_chunk(&self.chunk, &self.palette, &self.opts, &mut self.cols);
                let north = self.bottom_valid[i].then_some(self.bottom[i]);
                shade_and_blit(&self.cols, north.as_ref(), &self.opts, lx, lz, tile);
                if let Some(h) = heights.as_deref_mut() {
                    blit_heights(&self.cols, self.min_y, lx, lz, h);
                }
                self.bottom[i] = bottom_row(&self.cols);
                self.bottom_valid[i] = true;
                rendered += 1;
            }
        }
        for lx in 0..32usize {
            if self.bottom_valid[lx] {
                for x in 0..16usize {
                    self.last_south_border[lx * 16 + x] = Some(self.bottom[lx][x]);
                }
            }
        }
        Ok(rendered)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_partial(
        &mut self,
        region_dir: &Path,
        rx: i32,
        rz: i32,
        region: Option<&Region>,
        list: &[(u32, u32)],
        tile: &mut Image,
        mut heights: Option<&mut HeightImage>,
    ) -> Result<usize> {
        if self.blend_radius() > 0 {
            return self.render_partial_blend(region_dir, rx, rz, region, list, tile, heights);
        }
        // Each requested chunk also re-renders its south neighbour in the same region, because
        // that neighbour's top row shades against this chunk. A south neighbour in the region
        // below (lz = 31) is NOT re-rendered: its top row keeps the old shading until that
        // region is patched itself. Accepted inaccuracy.
        let mut want = [false; 1024];
        for &(lx, lz) in list {
            if lx >= 32 || lz >= 32 {
                continue;
            }
            want[(lz * 32 + lx) as usize] = true;
            if lz + 1 < 32 {
                want[((lz + 1) * 32 + lx) as usize] = true;
            }
        }
        let north_region = if want[..32].iter().any(|&w| w) {
            self.open_or_count(region_dir, rx, rz - 1)
        } else {
            None
        };

        let mut rendered = 0;
        // Index order is row-major (lz outer, lx inner), i.e. sorted by lz then lx.
        for idx in (0..1024usize).filter(|&i| want[i]) {
            let lz = (idx / 32) as u32;
            let lx = (idx % 32) as u32;
            let Some(cur) = region.filter(|r| r.chunk_present(lx, lz)) else {
                clear_chunk(tile, lx, lz);
                if let Some(h) = heights.as_deref_mut() {
                    clear_height_chunk(h, lx, lz);
                }
                continue;
            };
            let north = self.north_row(region, north_region.as_ref(), lx, lz);
            if !self.load(cur, lx, lz) {
                clear_chunk(tile, lx, lz);
                if let Some(h) = heights.as_deref_mut() {
                    clear_height_chunk(h, lx, lz);
                }
                continue;
            }
            walk_chunk(&self.chunk, &self.palette, &self.opts, &mut self.cols);
            shade_and_blit(&self.cols, north.as_ref(), &self.opts, lx, lz, tile);
            if let Some(h) = heights.as_deref_mut() {
                blit_heights(&self.cols, self.min_y, lx, lz, h);
            }
            rendered += 1;
        }
        Ok(rendered)
    }

    /// Bottom row of the chunk directly north of (lx, lz): same region, or the north region
    /// for lz = 0. None when that chunk is absent, not full, or corrupt.
    fn north_row(&mut self, same: Option<&Region>, north: Option<&Region>, lx: u32, lz: u32) -> Option<[i32; 16]> {
        if !self.opts.shading {
            return None;
        }
        let (src, nlz) = if lz == 0 { (north?, 31) } else { (same?, lz - 1) };
        if !self.load(src, lx, nlz) {
            return None;
        }
        Some(chunk_bottom_heights(&self.chunk, &self.palette, &self.opts))
    }

    fn open_or_count(&mut self, region_dir: &Path, rx: i32, rz: i32) -> Option<Region> {
        match open_region(region_dir, rx, rz) {
            Ok(r) => r,
            Err(_) => {
                self.errors += 1;
                None
            }
        }
    }

    /// Reads and decodes a full chunk into `self.chunk`. Returns false when the chunk is absent,
    /// not fully generated, or corrupt (corrupt ones are counted in `self.errors`).
    fn load(&mut self, region: &Region, lx: u32, lz: u32) -> bool {
        match region.read_chunk(lx, lz, &mut self.decompressor, &mut self.nbt) {
            Ok(true) => {}
            Ok(false) => return false,
            Err(_) => {
                self.errors += 1;
                return false;
            }
        }
        // Zero-copy: the chunk takes the NBT buffer and gives back its previous one, which
        // read_chunk refills next time.
        match self.decoder.decode_owned(&mut self.nbt, &mut self.chunk) {
            Ok(full) => {
                self.min_y = self.chunk.min_y();
                full
            }
            Err(_) => {
                self.errors += 1;
                false
            }
        }
    }
}

/// `<out>/tiles/<world>/<lod>/<tx>_<tz>.<ext>`
pub fn tile_path(out: &Path, world: &str, lod: u32, tx: i32, tz: i32, ext: &str) -> PathBuf {
    out.join("tiles").join(world).join(lod.to_string()).join(format!("{tx}_{tz}.{ext}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;
    use std::sync::OnceLock;
    use vibemap_palette::BiomeId;
    use vibemap_world::Section;

    // ---- shared fixtures ----

    /// One palette instance for the whole test run: ids are per instance.
    fn palette() -> Arc<Palette> {
        static P: OnceLock<Arc<Palette>> = OnceLock::new();
        P.get_or_init(|| Arc::new(Palette::builtin())).clone()
    }

    fn walk(chunk: &Chunk, opts: &RenderOptions) -> [Column; 256] {
        let mut cols = [Column::default(); 256];
        walk_chunk(chunk, &palette(), opts, &mut cols);
        cols
    }

    fn col(chunk: &Chunk, x: u32, z: u32) -> Column {
        walk(chunk, &RenderOptions::default())[(x + z * 16) as usize]
    }

    /// Bits per entry for a palette of `len` entries, at least 4 for block data.
    fn bits_for(len: usize) -> u32 {
        if len <= 1 {
            return 0;
        }
        (usize::BITS - (len - 1).leading_zeros()).max(4)
    }

    /// Packs one raw value per entry, `bits` wide, never spanning longs.
    fn pack(raw: &[u64], bits: u32) -> Vec<u64> {
        let epl = (64 / bits) as usize;
        let mut out = vec![0u64; raw.len().div_ceil(epl)];
        for (i, &v) in raw.iter().enumerate() {
            out[i / epl] |= v << ((i % epl) as u32 * bits);
        }
        out
    }

    /// Section from a 4096-entry block grid indexed `(y & 15) << 8 | z << 4 | x`. Plains biome.
    fn section(y: i32, grid: &[BlockId]) -> Section {
        let mut ids: Vec<BlockId> = Vec::new();
        let mut raw = Vec::with_capacity(grid.len());
        for &id in grid {
            let idx = match ids.iter().position(|&p| p == id) {
                Some(i) => i,
                None => {
                    ids.push(id);
                    ids.len() - 1
                }
            };
            raw.push(idx as u64);
        }
        let bits = bits_for(ids.len());
        let data = if bits == 0 { Vec::new() } else { pack(&raw, bits) };
        Section::from_resolved(y as i8, ids, bits as u8, data, vec![BiomeId::PLAINS], 0, Vec::new())
    }

    /// Chunk with `nsec` sections starting at section `min_section`. Surface is computed from
    /// the non-air blocks (as a WORLD_SURFACE heightmap would).
    fn build_chunk(min_section: i32, nsec: usize, block: impl Fn(u32, i32, u32) -> BlockId) -> Chunk {
        let mut chunk = Chunk::default();
        chunk.min_section = min_section;
        chunk.surface = [min_section * 16; 256];
        for s in 0..nsec {
            let y0 = (min_section + s as i32) * 16;
            let mut grid = vec![BlockId::AIR; 4096];
            for ly in 0..16usize {
                for z in 0..16usize {
                    for x in 0..16usize {
                        grid[(ly << 8) | (z << 4) | x] = block(x as u32, y0 + ly as i32, z as u32);
                    }
                }
            }
            chunk.sections.push(section(min_section + s as i32, &grid));
        }
        for z in 0..16u32 {
            for x in 0..16u32 {
                let top = (chunk.min_y()..chunk.max_y())
                    .rev()
                    .find(|&y| chunk.block(x, y, z) != BlockId::AIR)
                    .map_or(chunk.min_y(), |y| y + 1);
                chunk.surface[(x + z * 16) as usize] = top;
            }
        }
        chunk
    }

    /// Replaces the biome of every 4x4x4 cell with `biome(x, y, z)` (cell corner coordinates).
    fn set_biomes(chunk: &mut Chunk, biome: impl Fn(u32, i32, u32) -> BiomeId) {
        for sec in &mut chunk.sections {
            let y0 = i32::from(sec.y) * 16;
            let mut cells = Vec::with_capacity(64);
            for cell in 0..64usize {
                let cx = (cell & 3) as u32;
                let cz = ((cell >> 2) & 3) as u32;
                let cy = ((cell >> 4) & 3) as i32;
                cells.push(biome(cx * 4, y0 + cy * 4, cz * 4));
            }
            let mut palette_ids: Vec<BiomeId> = Vec::new();
            let mut raw = Vec::with_capacity(64);
            for &b in &cells {
                let idx = match palette_ids.iter().position(|&p| p == b) {
                    Some(i) => i,
                    None => {
                        palette_ids.push(b);
                        palette_ids.len() - 1
                    }
                };
                raw.push(idx as u64);
            }
            let bits = if palette_ids.len() <= 1 { 0 } else { bits_for(palette_ids.len()).min(16) };
            sec.set_biomes(palette_ids, bits as u8, if bits == 0 { Vec::new() } else { pack(&raw, bits) });
        }
    }

    fn px(img: &Image, x: u32, z: u32) -> [u8; 4] {
        let i = ((z * img.width + x) * 4) as usize;
        [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2], img.rgba[i + 3]]
    }

    fn mul(a: u8, b: u8) -> u8 {
        mul255(u32::from(a), u32::from(b)) as u8
    }

    // ---- column walk ----

    #[test]
    fn opaque_stone_column_colour_and_height() {
        let p = palette();
        let stone = p.block("minecraft:stone");
        let chunk = build_chunk(-4, 2, |_, y, _| if y <= -61 { stone } else { BlockId::AIR });
        let s = p.color(stone).rgba;
        let c = col(&chunk, 3, 4);
        assert_eq!(c.rgba, [s[0], s[1], s[2], 255]);
        assert_eq!(c.height, -60);
        // Every column of the chunk is the same.
        assert!(walk(&chunk, &RenderOptions::default()).iter().all(|c| c.height == -60 && c.rgba[3] == 255));
    }

    #[test]
    fn grass_tint_differs_between_plains_and_desert() {
        let p = palette();
        let grass = p.block("minecraft:grass_block");
        let stone = p.block("minecraft:stone");
        let make = || build_chunk(-4, 1, |_, y, _| if y == -61 { grass } else if y < -61 { stone } else { BlockId::AIR });
        let base = p.color(grass).rgba;
        let plains_tint = p.biome_colors(BiomeId::PLAINS).grass;
        let desert_tint = p.biome_colors(p.biome("minecraft:desert")).grass;
        assert_ne!(plains_tint, desert_tint);

        let plains = make();
        let mut desert = make();
        set_biomes(&mut desert, |_, _, _| p.biome("minecraft:desert"));

        let expect = |t: [u8; 3]| [mul(base[0], t[0]), mul(base[1], t[1]), mul(base[2], t[2])];
        let got_plains = col(&plains, 5, 5).rgba;
        let got_desert = col(&desert, 5, 5).rgba;
        assert_eq!(got_plains[..3], expect(plains_tint));
        assert_eq!(got_desert[..3], expect(desert_tint));
        assert_ne!(got_plains, got_desert);

        // Tinting disabled: palette colour as is.
        let opts = RenderOptions { biome_tint: false, ..RenderOptions::default() };
        let untinted = walk(&desert, &opts)[5 + 5 * 16];
        assert_eq!(untinted.rgba[..3], base[..3]);
    }

    #[test]
    fn water_darkens_with_depth_over_stone() {
        let p = palette();
        let stone = p.block("minecraft:stone");
        let s = p.color(stone).rgba;
        let water_rgb = p.biome_colors(BiomeId::PLAINS).water;
        let mut reds = Vec::new();
        for d in [1i32, 3, 6, 10] {
            let chunk = build_chunk(-4, 3, |_, y, _| {
                if y < -40 {
                    stone
                } else if y < -40 + d {
                    BlockId::WATER
                } else {
                    BlockId::AIR
                }
            });
            let c = col(&chunk, 2, 2);
            assert_eq!(c.height, -40 + d, "water surface height");
            assert_eq!(c.rgba[3], 255);
            // Expected: floor blended towards water by weight 0.55 + depth * 0.03.
            let a = (550 + d as u32 * 30).min(920);
            let exp_r = (u32::from(s[0]) * (1000 - a) + u32::from(water_rgb[0]) * a + 500) / 1000;
            assert_eq!(u32::from(c.rgba[0]), exp_r);
            reds.push(c.rgba[0]);
        }
        assert!(reds.windows(2).all(|w| w[1] < w[0]), "darkening must grow with depth: {reds:?}");

        // The depth cap limits darkening: depth 10 with a cap of 4 equals depth 4.
        let deep = build_chunk(-4, 3, |_, y, _| if y < -40 { stone } else if y < -30 { BlockId::WATER } else { BlockId::AIR });
        let shallow = build_chunk(-4, 3, |_, y, _| if y < -40 { stone } else if y < -36 { BlockId::WATER } else { BlockId::AIR });
        let capped = RenderOptions { max_water_depth: 4, ..RenderOptions::default() };
        assert_eq!(walk(&deep, &capped)[0].rgba, walk(&shallow, &RenderOptions::default())[0].rgba);
    }

    #[test]
    fn water_without_floor_uses_water_colour() {
        let p = palette();
        let chunk = build_chunk(-4, 2, |_, y, _| if y < -45 { BlockId::WATER } else { BlockId::AIR });
        let c = col(&chunk, 5, 5);
        let w = p.biome_colors(BiomeId::PLAINS).water;
        assert_eq!(c.rgba, [w[0], w[1], w[2], 255]);
        assert_eq!(c.height, -45);
    }

    #[test]
    fn trees_drop_to_the_ground_in_3d_heights_but_log_buildings_do_not() {
        let p = palette();
        let grass = p.block("minecraft:grass_block");
        let log = p.block("minecraft:oak_log");
        let leaves = p.block("minecraft:oak_leaves");
        // Ground top at y=-60 (grass at -61). Column x=1: a tree (trunk to -55, leaves -54..-52).
        // Column x=2: a log tower to -50 with no leaves (a log building). Column x=3: open grass.
        let chunk = build_chunk(-4, 1, |x, y, _| match (x, y) {
            (_, y) if y <= -61 => grass,
            (1, -60..=-55) => log,
            (1, -54..=-52) => leaves,
            (2, -60..=-51) => log,
            _ => BlockId::AIR,
        });
        let tree = col(&chunk, 1, 1);
        assert_eq!(tree.height, -51, "2D shading still sees the treetop");
        assert_eq!(tree.ground, -60, "3D height drops through leaves and trunk to the grass");
        let tower = col(&chunk, 2, 1);
        assert_eq!(tower.ground, -50, "a log building without a canopy keeps its height");
        assert_eq!(col(&chunk, 3, 1).ground, -60);
        // With heights off no extra work is done and ground mirrors height.
        let mut cols = [Column::default(); 256];
        walk_chunk(&chunk, &p, &RenderOptions { heights: false, ..RenderOptions::default() }, &mut cols);
        assert_eq!(cols[1 + 16].ground, cols[1 + 16].height);
    }

    #[test]
    fn translucent_glass_blends_over_stone() {
        let p = palette();
        let glass = p.block("minecraft:glass");
        let stone = p.block("minecraft:stone");
        let chunk = build_chunk(-4, 1, |_, y, _| if y == -61 { glass } else if y < -61 { stone } else { BlockId::AIR });
        let g = p.color(glass).rgba;
        let s = p.color(stone).rgba;
        let a = u32::from(g[3]);
        assert!(a > 0 && a < 255, "glass must be translucent for this test");
        // Front-to-back: the glass weight is a (its accumulator alpha), the stone gets the rest.
        let exp: [u8; 3] = std::array::from_fn(|i| {
            (mul255(u32::from(g[i]), a) + mul255(u32::from(s[i]), 255 - a)) as u8
        });
        let c = col(&chunk, 1, 1);
        assert_eq!(c.rgba, [exp[0], exp[1], exp[2], 255]);
        assert_eq!(c.height, -60, "height is the glass top");
    }

    #[test]
    fn invisible_torch_is_skipped() {
        let p = palette();
        let stone = p.block("minecraft:stone");
        let torch = p.block("minecraft:torch");
        assert!(p.color(torch).is_invisible());
        let chunk = build_chunk(-4, 2, |_, y, _| {
            if y <= -61 {
                stone
            } else if y == -60 {
                torch
            } else {
                BlockId::AIR
            }
        });
        let s = p.color(stone).rgba;
        let c = col(&chunk, 7, 7);
        assert_eq!(c.rgba, [s[0], s[1], s[2], 255]);
        assert_eq!(c.height, -60, "height is the top of the stone, not the torch");
    }

    #[test]
    fn ceiling_skips_a_roof_and_shows_the_floor() {
        let p = palette();
        let bedrock = p.block("minecraft:bedrock");
        let rack = p.block("minecraft:netherrack");
        // Sections 0..8 (y 0..127): floor up to y 31, open cave, roof from y 120 to 127.
        // Column x == 5 is solid netherrack all the way under the roof.
        let chunk = build_chunk(0, 8, |x, y, _| {
            if y >= 120 { bedrock } else if y < 32 || x == 5 { rack } else { BlockId::AIR }
        });
        let roof = walk(&chunk, &RenderOptions::default());
        assert_eq!(roof[0].height, 128);
        let opts = RenderOptions { ceiling: Some(127), ..RenderOptions::default() };
        let cols = walk(&chunk, &opts);
        let r = p.color(rack).rgba;
        assert_eq!(cols[0].height, 32);
        assert_eq!(cols[0].rgba, [r[0], r[1], r[2], 255]);
        // Solid to the ceiling: its top block below the ceiling.
        assert_eq!(cols[5].height, 127);
        // A ceiling above the surface changes nothing.
        let high = RenderOptions { ceiling: Some(200), ..RenderOptions::default() };
        assert_eq!(walk(&chunk, &high)[0].height, 128);
        // The linear (blended) walk agrees.
        assert_eq!(walk_column_lin(&chunk, &p, &opts, 0, 0).height, 32);
    }

    #[test]
    fn ceiling_below_the_world_is_harmless() {
        let p = palette();
        let rack = p.block("minecraft:netherrack");
        let chunk = build_chunk(0, 2, |_, _, _| rack);
        let opts = RenderOptions { ceiling: Some(-100), ..RenderOptions::default() };
        let c = walk(&chunk, &opts)[0];
        assert_eq!(c.height, 0);
        assert_eq!(c.rgba[3], 0);
    }

    #[test]
    fn empty_column_is_transparent_at_min_y() {
        let chunk = build_chunk(-4, 2, |_, _, _| BlockId::AIR);
        let c = col(&chunk, 0, 0);
        assert_eq!(c.rgba, [0, 0, 0, 0]);
        assert_eq!(c.height, -64);
    }

    // ---- shading and blit ----

    fn flat_cols(h: i32) -> [Column; 256] {
        [Column { rgba: [100, 100, 100, 255], height: h, ground: h, water: false }; 256]
    }

    #[test]
    fn shading_higher_equal_lower_and_north_row() {
        let opts = RenderOptions::default();
        let mut cols = flat_cols(10);
        cols[3 + 5 * 16].height = 11; // higher than z=4
        cols[7 + 6 * 16].height = 9; // lower than z=5
        let mut tile = Image::tile();
        shade_and_blit(&cols, None, &opts, 1, 2, &mut tile);
        // Chunk (1, 2) occupies pixels x 16..32, z 32..48.
        assert_eq!(px(&tile, 16 + 3, 32 + 5)[0], 100, "higher -> full brightness");
        assert_eq!(px(&tile, 16 + 3, 32 + 4)[0], 86, "equal -> 220/255");
        assert_eq!(px(&tile, 16 + 7, 32 + 6)[0], 71, "lower -> 180/255");
        assert_eq!(px(&tile, 16, 32), [86, 86, 86, 255], "top row without north is neutral");
        assert_eq!(px(&tile, 0, 0), [0, 0, 0, 0], "other chunks untouched");
    }

    #[test]
    fn north_row_decides_top_row_shading() {
        let opts = RenderOptions::default();
        let cols = flat_cols(10);
        let mut tile = Image::tile();
        shade_and_blit(&cols, Some(&[11; 16]), &opts, 0, 0, &mut tile);
        assert_eq!(px(&tile, 0, 0)[0], 71, "north is higher -> lower shade");
        shade_and_blit(&cols, Some(&[9; 16]), &opts, 0, 0, &mut tile);
        assert_eq!(px(&tile, 0, 0)[0], 100, "north is lower -> full brightness");
        shade_and_blit(&cols, Some(&[10; 16]), &opts, 0, 0, &mut tile);
        assert_eq!(px(&tile, 0, 0)[0], 86, "north equal -> neutral");
    }

    #[test]
    fn transparent_and_water_columns_and_shading_off() {
        let opts = RenderOptions::default();
        let mut cols = flat_cols(10);
        cols[0].rgba[3] = 0;
        cols[5] = Column { rgba: [50, 60, 200, 255], height: 20, ground: 20, water: true };
        let mut tile = Image::tile();
        tile.rgba.fill(9);
        shade_and_blit(&cols, None, &opts, 0, 0, &mut tile);
        assert_eq!(px(&tile, 0, 0), [0, 0, 0, 0], "transparent column is written as zero");
        // Water: fixed 220/255 factor regardless of height.
        assert_eq!(px(&tile, 5, 0), [scale(50, 220), scale(60, 220), scale(200, 220), 255]);

        let off = RenderOptions { shading: false, ..RenderOptions::default() };
        shade_and_blit(&flat_cols(10), Some(&[20; 16]), &off, 0, 0, &mut tile);
        assert_eq!(px(&tile, 1, 1), [100, 100, 100, 255]);
    }

    // ---- region rendering ----

    fn zlib(data: &[u8]) -> Vec<u8> {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    fn named(tag: u8, name: &str, payload: &[u8]) -> Vec<u8> {
        let mut v = vec![tag];
        v.extend_from_slice(&(name.len() as u16).to_be_bytes());
        v.extend_from_slice(name.as_bytes());
        v.extend_from_slice(payload);
        v
    }

    fn comp(entries: Vec<Vec<u8>>) -> Vec<u8> {
        let mut v: Vec<u8> = entries.concat();
        v.push(0);
        v
    }

    fn int(name: &str, x: i32) -> Vec<u8> {
        named(3, name, &x.to_be_bytes())
    }

    fn string(name: &str, s: &str) -> Vec<u8> {
        let mut p = (s.len() as u16).to_be_bytes().to_vec();
        p.extend_from_slice(s.as_bytes());
        named(8, name, &p)
    }

    fn long_array(name: &str, vals: &[u64]) -> Vec<u8> {
        let mut p = (vals.len() as i32).to_be_bytes().to_vec();
        for v in vals {
            p.extend_from_slice(&v.to_be_bytes());
        }
        named(12, name, &p)
    }

    fn compound(name: &str, entries: Vec<Vec<u8>>) -> Vec<u8> {
        named(10, name, &comp(entries))
    }

    fn list_of_compounds(name: &str, items: Vec<Vec<u8>>) -> Vec<u8> {
        let mut p = vec![10u8];
        p.extend_from_slice(&(items.len() as i32).to_be_bytes());
        for i in items {
            p.extend_from_slice(&i);
        }
        named(9, name, &p)
    }

    fn list_of_strings(name: &str, items: &[&str]) -> Vec<u8> {
        let mut p = vec![8u8];
        p.extend_from_slice(&(items.len() as i32).to_be_bytes());
        for s in items {
            p.extend_from_slice(&(s.len() as u16).to_be_bytes());
            p.extend_from_slice(s.as_bytes());
        }
        named(9, name, &p)
    }

    /// Chunk NBT (uncompressed): one section Y=-4 with `layers` full layers of `floor` from the
    /// bottom (air above), plains biomes, status full, no heightmap (surface is scanned).
    fn chunk_nbt(cx: i32, cz: i32, layers: u32, floor: &str) -> Vec<u8> {
        chunk_nbt_biome(cx, cz, layers, floor, "minecraft:plains")
    }

    /// As `chunk_nbt`, with every biome of the section set to `biome`.
    fn chunk_nbt_biome(cx: i32, cz: i32, layers: u32, floor: &str, biome: &str) -> Vec<u8> {
        let mut raw = vec![0u64; 4096];
        for (i, v) in raw.iter_mut().enumerate() {
            if (i >> 8) < layers as usize {
                *v = 1;
            }
        }
        let data = pack(&raw, 4);
        let block_states = compound(
            "block_states",
            vec![
                list_of_compounds(
                    "palette",
                    vec![comp(vec![string("Name", "minecraft:air")]), comp(vec![string("Name", floor)])],
                ),
                long_array("data", &data),
            ],
        );
        let biomes = compound("biomes", vec![list_of_strings("palette", &[biome])]);
        let section = comp(vec![named(1, "Y", &[(-4i8) as u8]), block_states, biomes]);
        let mut doc = vec![10u8, 0, 0];
        doc.extend(comp(vec![
            int("DataVersion", 4325),
            int("xPos", cx),
            int("zPos", cz),
            int("yPos", -4),
            string("Status", "minecraft:full"),
            list_of_compounds("sections", vec![section]),
        ]));
        doc
    }

    /// Writes `r.<rx>.<rz>.mca` with the given `(lx, lz, compressed record payload)` entries.
    fn write_region(dir: &Path, rx: i32, rz: i32, records: &[(u32, u32, Vec<u8>)]) {
        let mut header = vec![0u8; 8192];
        let mut body = Vec::new();
        let mut next_sector = 2u32;
        for (lx, lz, payload) in records {
            let mut rec = ((payload.len() + 1) as u32).to_be_bytes().to_vec();
            rec.push(2); // zlib
            rec.extend_from_slice(payload);
            let sectors = rec.len().div_ceil(4096);
            rec.resize(sectors * 4096, 0);
            let idx = (lx + lz * 32) as usize;
            let loc = (next_sector << 8) | sectors as u32;
            header[idx * 4..idx * 4 + 4].copy_from_slice(&loc.to_be_bytes());
            header[4096 + idx * 4..4096 + idx * 4 + 4].copy_from_slice(&1u32.to_be_bytes());
            body.extend_from_slice(&rec);
            next_sector += sectors as u32;
        }
        header.extend(body);
        std::fs::write(dir.join(format!("r.{rx}.{rz}.mca")), header).unwrap();
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vibemap-render-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn assert_chunk_eq(a: &Image, b: &Image, lx: u32, lz: u32) {
        for z in 0..16 {
            for x in 0..16 {
                let (px_x, px_z) = (lx * 16 + x, lz * 16 + z);
                assert_eq!(px(a, px_x, px_z), px(b, px_x, px_z), "pixel {px_x},{px_z}");
            }
        }
    }

    #[test]
    fn region_full_and_partial_render() {
        let dir = temp_dir("full");
        let stone = "minecraft:stone";
        write_region(
            &dir,
            0,
            0,
            &[
                (0, 0, zlib(&chunk_nbt(0, 0, 4, stone))),
                (1, 0, zlib(&chunk_nbt(1, 0, 4, "minecraft:grass_block"))),
                (0, 1, zlib(&chunk_nbt(0, 1, 4, stone))),
            ],
        );
        let p = palette();
        let mut r = RegionRenderer::new(p.clone(), RenderOptions::default());
        let mut full = Image::tile();
        assert_eq!(r.render_region(&dir, 0, 0, None, &mut full).unwrap(), 3);
        assert_eq!(r.last_errors(), 0);

        // Flat terrain: interior and top-row (no north region) both use 220/255.
        let s = p.color(p.block(stone)).rgba;
        assert_eq!(px(&full, 0, 0), [scale(s[0], 220), scale(s[1], 220), scale(s[2], 220), 255]);
        assert_eq!(px(&full, 16, 0)[3], 255, "grass chunk is opaque");
        assert_eq!(px(&full, 32, 0), [0, 0, 0, 0], "absent chunk is transparent");

        // Partial: (1,0) plus its south neighbour (1,1), which is absent.
        let mut part = Image::tile();
        assert_eq!(r.render_region(&dir, 0, 0, Some(&[(1, 0)]), &mut part).unwrap(), 1);
        assert_chunk_eq(&part, &full, 1, 0);
        assert_eq!(px(&part, 0, 0), [0, 0, 0, 0], "untouched chunk stays empty");

        // Partial: (0,1) reads its north neighbour (0,0) from the same region.
        let mut part2 = Image::tile();
        assert_eq!(r.render_region(&dir, 0, 0, Some(&[(0, 1)]), &mut part2).unwrap(), 1);
        assert_chunk_eq(&part2, &full, 0, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn height_values_for_land_water_and_empty_columns() {
        let p = palette();
        let stone = p.block("minecraft:stone");
        let water = p.block("minecraft:water");
        let opts = RenderOptions::default();
        // Columns x < 8: stone up to y = -61, surface -60 -> 5 (= -60 - (-64) + 1).
        // Columns x >= 8: stone up to -61, water at -60..=-59, surface (water top) -58 -> 7.
        let mixed = build_chunk(-4, 2, |x, y, _| {
            if y <= -61 {
                stone
            } else if y <= -59 && x >= 8 {
                water
            } else {
                BlockId::AIR
            }
        });
        let mut cols = [Column::default(); 256];
        walk_chunk(&mixed, &p, &opts, &mut cols);
        assert_eq!(cols[0].height, -60);
        assert!(cols[8].water, "x >= 8 is water");
        assert_eq!(cols[8].height, -58, "water column reports the water surface");

        // Blit into chunk (1, 2) of a tile: local pixels (16..32, 32..48).
        let mut h = HeightImage::tile();
        blit_heights(&cols, -64, 1, 2, &mut h);
        let at = |x: usize, y: usize| h.data[y * 512 + x];
        assert_eq!(at(16, 32), 5, "land");
        assert_eq!(at(16 + 7, 32 + 15), 5, "land, far corner");
        assert_eq!(at(16 + 8, 32), 7, "water");
        assert_eq!(at(31, 47), 7, "water, far corner");
        assert_eq!(at(0, 0), 0, "outside the chunk is untouched");

        // Empty column: transparent in colour, so 0 in height, even though its surface is min_y.
        let empty = build_chunk(-4, 2, |_, _, _| BlockId::AIR);
        let mut ecols = [Column::default(); 256];
        walk_chunk(&empty, &p, &opts, &mut ecols);
        assert_eq!(ecols[0].height, -64);
        blit_heights(&ecols, -64, 1, 2, &mut h);
        for z in 0..16 {
            assert!(h.data[(32 + z) * 512 + 16..(32 + z) * 512 + 32].iter().all(|&v| v == 0), "row {z}");
        }
        assert_eq!(height_value(&ecols[0], -64), 0);
        // A visible column whose surface sits at min_y still gets 1, never the "no data" value.
        let floor = Column { rgba: [1, 2, 3, 255], height: -64, ground: -64, water: false };
        assert_eq!(height_value(&floor, -64), 1);
    }

    /// Stone-only region: chunks `(0,0)` (4 layers, surface -60 -> 5) and `(1,0)` (8 layers, -56 -> 9).
    fn heights_region(dir: &Path, layers00: u32) {
        write_region(
            dir,
            0,
            0,
            &[
                (0, 0, zlib(&chunk_nbt(0, 0, layers00, "minecraft:stone"))),
                (1, 0, zlib(&chunk_nbt(1, 0, 8, "minecraft:stone"))),
            ],
        );
    }

    #[test]
    fn region_heights_full_partial_and_disabled() {
        let dir = temp_dir("heights");
        heights_region(&dir, 4);
        let p = palette();
        let mut r = RegionRenderer::new(p.clone(), RenderOptions::default());
        let mut tile = Image::tile();
        let mut h = HeightImage::tile();
        r.render_region_with_heights(&dir, 0, 0, None, &mut tile, Some(&mut h)).unwrap();
        let at = |h: &HeightImage, x: usize, y: usize| h.data[y * 512 + x];
        assert_eq!(at(&h, 0, 0), 5);
        assert_eq!(at(&h, 16, 0), 9);
        assert_eq!(at(&h, 80, 80), 0, "absent chunk");
        // A height is non-zero exactly where the colour is visible.
        for i in 0..512 * 512 {
            assert_eq!(h.data[i] == 0, tile.rgba[i * 4 + 3] == 0, "pixel {i}");
        }

        // Partial: (0,0) drops two layers (surface -62 -> 3). (1,0) keeps its value.
        heights_region(&dir, 2);
        let mut tile2 = Image::tile();
        r.render_region_with_heights(&dir, 0, 0, Some(&[(0, 0)]), &mut tile2, Some(&mut h)).unwrap();
        assert_eq!(at(&h, 0, 0), 3);
        assert_eq!(at(&h, 16, 0), 9);

        // Partial over an absent chunk clears only that chunk's heights.
        h.data.fill(99);
        r.render_region_with_heights(&dir, 0, 0, Some(&[(5, 5)]), &mut tile2, Some(&mut h)).unwrap();
        assert_eq!(at(&h, 80, 80), 0);
        assert_eq!(at(&h, 0, 0), 99);

        // Heights off: the image is never touched, and colour is unchanged.
        let mut off = RegionRenderer::new(p, RenderOptions { heights: false, ..RenderOptions::default() });
        let mut h_off = HeightImage::tile();
        h_off.data.fill(77);
        let mut tile3 = Image::tile();
        off.render_region_with_heights(&dir, 0, 0, None, &mut tile3, Some(&mut h_off)).unwrap();
        assert!(h_off.data.iter().all(|&v| v == 77));
        let mut on_tile = Image::tile();
        let mut on_h = HeightImage::tile();
        r.render_region_with_heights(&dir, 0, 0, None, &mut on_tile, Some(&mut on_h)).unwrap();
        assert_eq!(tile3.rgba, on_tile.rgba, "colour does not depend on the heights option");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn north_region_bottom_row_shades_row_zero() {
        // Region (0,0) chunk (0,31) has its floor one block lower than region (0,1) chunk (0,0).
        let with_north = temp_dir("north");
        write_region(&with_north, 0, 0, &[(0, 31, zlib(&chunk_nbt(0, 31, 3, "minecraft:stone")))]);
        write_region(&with_north, 0, 1, &[(0, 0, zlib(&chunk_nbt(0, 32, 4, "minecraft:stone")))]);
        let without_north = temp_dir("north-missing");
        write_region(&without_north, 0, 1, &[(0, 0, zlib(&chunk_nbt(0, 32, 4, "minecraft:stone")))]);

        let p = palette();
        let s = p.color(p.block("minecraft:stone")).rgba;
        let mut r = RegionRenderer::new(p.clone(), RenderOptions::default());
        let mut tile = Image::tile();
        assert_eq!(r.render_region(&with_north, 0, 1, None, &mut tile).unwrap(), 1);
        assert_eq!(px(&tile, 0, 0), [s[0], s[1], s[2], 255], "higher than north -> full brightness");

        let mut tile2 = Image::tile();
        assert_eq!(r.render_region(&without_north, 0, 1, None, &mut tile2).unwrap(), 1);
        assert_eq!(px(&tile2, 0, 0), [scale(s[0], 220), scale(s[1], 220), scale(s[2], 220), 255]);

        let _ = std::fs::remove_dir_all(&with_north);
        let _ = std::fs::remove_dir_all(&without_north);
    }

    #[test]
    fn corrupt_chunks_are_skipped_and_counted() {
        let dir = temp_dir("corrupt");
        write_region(
            &dir,
            0,
            0,
            &[(0, 0, zlib(&chunk_nbt(0, 0, 4, "minecraft:stone"))), (1, 0, vec![1, 2, 3])],
        );
        let mut r = RegionRenderer::new(palette(), RenderOptions::default());
        let mut tile = Image::tile();
        assert_eq!(r.render_region(&dir, 0, 0, None, &mut tile).unwrap(), 1);
        assert_eq!(r.last_errors(), 1);
        assert_eq!(px(&tile, 16, 0), [0, 0, 0, 0]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_region_clears_tile_or_chunk_areas() {
        let dir = temp_dir("missing");
        let mut r = RegionRenderer::new(palette(), RenderOptions::default());
        let mut tile = Image::tile();
        tile.rgba.fill(9);
        assert_eq!(r.render_region(&dir, 5, 5, None, &mut tile).unwrap(), 0);
        assert!(tile.rgba.iter().all(|&b| b == 0));

        tile.rgba.fill(9);
        assert_eq!(r.render_region(&dir, 5, 5, Some(&[(2, 3)]), &mut tile).unwrap(), 0);
        assert_eq!(px(&tile, 2 * 16, 3 * 16), [0, 0, 0, 0]);
        assert_eq!(px(&tile, 0, 0), [9, 9, 9, 9]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn render_full_with(dir: &Path, opts: RenderOptions) -> Image {
        let mut r = RegionRenderer::new(palette(), opts);
        let mut tile = Image::tile();
        r.render_region(dir, 0, 0, None, &mut tile).unwrap();
        tile
    }

    /// Region with a grass chunk at (0,0) and an eastern chunk at (1,0) with biome `east`.
    fn two_biome_region(name: &str, east: &str) -> PathBuf {
        let dir = temp_dir(name);
        write_region(
            &dir,
            0,
            0,
            &[
                (0, 0, zlib(&chunk_nbt(0, 0, 4, "minecraft:grass_block"))),
                (1, 0, zlib(&chunk_nbt_biome(1, 0, 4, "minecraft:grass_block", east))),
                (0, 1, zlib(&chunk_nbt(0, 1, 4, "minecraft:grass_block"))),
                (1, 1, zlib(&chunk_nbt_biome(1, 1, 4, "minecraft:grass_block", east))),
            ],
        );
        dir
    }

    #[test]
    fn blend_off_keeps_exact_per_block_tints() {
        let dir = temp_dir("blend-off");
        write_region(&dir, 0, 0, &[(0, 0, zlib(&chunk_nbt(0, 0, 4, "minecraft:grass_block")))]);
        let p = palette();
        let grass = p.color(p.block("minecraft:grass_block")).rgba;
        let t = p.biome_colors(BiomeId::PLAINS).grass;
        let tile = render_full_with(&dir, RenderOptions { biome_blend: 0, ..RenderOptions::default() });
        let expect = [scale(mul(grass[0], t[0]), 220), scale(mul(grass[1], t[1]), 220), scale(mul(grass[2], t[2]), 220), 255];
        assert_eq!(px(&tile, 5, 5), expect);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn blend_uniform_biome_matches_unblended() {
        // All plains: the blur is the identity, so the blended render only differs by float rounding.
        let dir = temp_dir("blend-uniform");
        write_region(
            &dir,
            0,
            0,
            &[
                (0, 0, zlib(&chunk_nbt(0, 0, 4, "minecraft:grass_block"))),
                (1, 0, zlib(&chunk_nbt(1, 0, 4, "minecraft:stone"))),
                (0, 1, zlib(&chunk_nbt(0, 1, 3, "minecraft:water"))),
                (1, 1, zlib(&chunk_nbt(1, 1, 4, "minecraft:glass"))),
            ],
        );
        let off = render_full_with(&dir, RenderOptions { biome_blend: 0, ..RenderOptions::default() });
        let on = render_full_with(&dir, RenderOptions::default());
        let mut worst = 0i32;
        for i in 0..(TILE_SIZE * TILE_SIZE) as usize {
            let (a, b) = (&off.rgba[i * 4..i * 4 + 4], &on.rgba[i * 4..i * 4 + 4]);
            assert_eq!(a[3], b[3], "alpha at pixel {i}");
            for c in 0..3 {
                worst = worst.max((i32::from(a[c]) - i32::from(b[c])).abs());
            }
        }
        assert!(worst <= 2, "largest channel difference {worst}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_biome_border_blends_over_2r_columns() {
        let dir = two_biome_region("blend-border", "minecraft:desert");
        let p = palette();
        let grass = p.color(p.block("minecraft:grass_block")).rgba;
        let plains = p.biome_colors(BiomeId::PLAINS).grass;
        let desert = p.biome_colors(p.biome("minecraft:desert")).grass;
        let tile = render_full_with(&dir, RenderOptions::default());
        let pure = |t: [u8; 3]| [scale(mul(grass[0], t[0]), 220), scale(mul(grass[1], t[1]), 220), scale(mul(grass[2], t[2]), 220), 255];
        let (a, b) = (pure(plains), pure(desert));
        assert_ne!(a, b);
        // Radius 4: columns 0..=11 see only plains (window ends at 15), 20.. see only desert.
        // Tolerance 1: the blended path evaluates in floats, the pure reference rounds per step.
        for x in 0..=11 {
            assert_near(px(&tile, x, 8), a, 1, &format!("plains at x={x}"));
        }
        for x in 20..32 {
            assert_near(px(&tile, x, 8), b, 1, &format!("desert at x={x}"));
        }
        // The transition covers the 2R = 8 columns 12..=19, monotone and in small steps.
        let mut prev = px(&tile, 11, 8);
        for x in 12..20u32 {
            let cur = px(&tile, x, 8);
            for c in 0..3 {
                let (lo, hi) = (a[c].min(b[c]), a[c].max(b[c]));
                assert!(i32::from(cur[c]) >= i32::from(lo) - 1 && i32::from(cur[c]) <= i32::from(hi) + 1, "x={x} channel {c} outside the two biomes");
                let delta = i32::from(a[c].abs_diff(b[c]));
                let step = (i32::from(cur[c]) - i32::from(prev[c])).abs();
                assert!(step <= (delta + 8) / 9 + 1, "x={x} channel {c} step {step} for delta {delta}");
                // Monotone from plains towards desert (within rounding).
                if a[c] != b[c] {
                    let towards = if b[c] > a[c] { i32::from(cur[c]) >= i32::from(prev[c]) - 1 } else { i32::from(cur[c]) <= i32::from(prev[c]) + 1 };
                    assert!(towards, "x={x} channel {c} not monotone");
                }
            }
            prev = cur;
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn partial_blend_matches_full_across_biome_border() {
        let dir = two_biome_region("blend-partial", "minecraft:desert");
        let full = render_full_with(&dir, RenderOptions::default());
        let mut r = RegionRenderer::new(palette(), RenderOptions::default());
        for (lx, lz) in [(0u32, 0u32), (1, 0), (0, 1), (1, 1)] {
            let mut part = Image::tile();
            assert_eq!(r.render_region(&dir, 0, 0, Some(&[(lx, lz)]), &mut part).unwrap(), 1 + usize::from(lz == 0));
            assert_chunk_eq(&part, &full, lx, lz);
            // The south neighbour of the requested chunk is redrawn too; check it as well.
            if lz == 0 {
                assert_chunk_eq(&part, &full, lx, lz + 1);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn blur_transition_is_gradual_and_excludes_invalid() {
        // 1-row-high grid of 64 columns: plains left of 32, desert right. Radius 4.
        let n = 64;
        let a: Sample = [100, 0, 0, 10, 0, 0, 0, 0, 0, 1];
        let b: Sample = [200, 0, 0, 10, 0, 0, 0, 0, 0, 1];
        let samples: Vec<Sample> = (0..n * n).map(|i| if i % n < 32 { a } else { b }).collect();
        let mut out = vec![[0f32; 9]; n * n];
        let mut h = vec![[0u16; 10]; n * n];
        let mut cs = vec![[0u32; 10]; n];
        blur_each(&samples, n, 4, &mut h, &mut cs, |i, t| out[i] = *t);
        let row = &out[..n];
        for (x, t) in row.iter().enumerate().take(28) {
            assert!((t[0] - 100.0).abs() < 1e-3, "pure plains at {x}");
        }
        for (x, t) in row.iter().enumerate().skip(36) {
            assert!((t[0] - 200.0).abs() < 1e-3, "pure desert at {x}");
        }
        for x in 28..36 {
            assert!(row[x][0] > 100.0 && row[x][0] < 200.0, "mixed at {x}");
            assert!(row[x][0] >= row[x - 1][0] - 1e-3, "monotone at {x}");
            assert!(row[x][0] - row[x - 1][0] <= 100.0 / 9.0 + 1e-3, "step at {x}");
        }
        // Invalid samples (valid flag 0, garbage colour) are excluded from the average.
        let mut bad = vec![[255u8, 255, 255, 255, 255, 255, 255, 255, 255, 0]; n * n];
        bad[4..n].fill(a);
        blur_each(&bad, n, 2, &mut h, &mut cs, |i, t| out[i] = *t);
        assert!((out[4][0] - 100.0).abs() < 1e-3, "invalid samples leaked: {:?}", out[4]);
        assert!((out[5][0] - 100.0).abs() < 1e-3, "invalid samples leaked: {:?}", out[5]);
    }

    /// Asserts two RGBA pixels agree within `tol` per channel (float path vs integer path).
    fn assert_near(got: [u8; 4], want: [u8; 4], tol: i32, what: &str) {
        assert_eq!(got[3], want[3], "{what}: alpha");
        for c in 0..3 {
            let d = (i32::from(got[c]) - i32::from(want[c])).abs();
            assert!(d <= tol, "{what}: {got:?} vs {want:?}");
        }
    }

    #[test]
    fn symbolic_column_matches_direct_walk_for_each_column_type() {
        let p = palette();
        let desert = p.biome("minecraft:desert");
        let grass = p.block("minecraft:grass_block");
        let stone = p.block("minecraft:stone");
        let leaves = p.block("minecraft:oak_leaves");
        let sand = p.block("minecraft:sand");
        let glass = p.block("minecraft:glass");
        assert_eq!(p.color(leaves).tint, Tint::Foliage, "leaves must be foliage-tinted for this test");
        let kinds: Vec<(&str, Chunk)> = vec![
            // Grass on stone.
            ("grass", build_chunk(-4, 2, |_, y, _| if y == -61 { grass } else if y < -61 { stone } else { BlockId::AIR })),
            // Foliage on stone.
            ("foliage", build_chunk(-4, 2, |_, y, _| if y == -61 { leaves } else if y < -61 { stone } else { BlockId::AIR })),
            // Water over sand: water mixes towards the water tint, floor is untinted.
            ("water over sand", build_chunk(-4, 3, |_, y, _| if y < -40 { sand } else if y < -37 { BlockId::WATER } else { BlockId::AIR })),
            // Translucent glass over grass: the glass layer is untinted, the grass is tinted.
            ("glass over grass", build_chunk(-4, 2, |_, y, _| if y == -61 { glass } else if y == -62 { grass } else if y < -62 { stone } else { BlockId::AIR })),
        ];
        let opts = RenderOptions::default();
        for (name, mut chunk) in kinds {
            for biome in [BiomeId::PLAINS, desert] {
                set_biomes(&mut chunk, |_, _, _| biome);
                let direct = walk(&chunk, &opts);
                for z in 0..16u32 {
                    for x in 0..16u32 {
                        let t: [f32; 9] = std::array::from_fn(|k| f32::from(sample_biome(&chunk, &p, &RenderOptions::default(), x, z)[k]));
                        let lc = walk_column_lin(&chunk, &p, &opts, x, z);
                        let got = lc.lin.eval(&t);
                        let d = direct[(x + z * 16) as usize];
                        assert_eq!(lc.height, d.height, "{name}: height");
                        assert_eq!(lc.alpha, d.rgba[3], "{name}: alpha");
                        for c in 0..3 {
                            let diff = (got[c].round() as i32 - i32::from(d.rgba[c])).abs();
                            assert!(diff <= 2, "{name} x={x} z={z} channel {c}: symbolic {} vs direct {}", got[c], d.rgba[c]);
                        }
                    }
                }
            }
        }
    }

    /// Renders the real region `r.0.0` from `VIBEMAP_TEST_REGION_DIR` when set; skipped otherwise.
    #[test]
    fn real_region_renders_mostly_opaque() {
        let Some(dir) = std::env::var_os("VIBEMAP_TEST_REGION_DIR") else {
            eprintln!("VIBEMAP_TEST_REGION_DIR not set, skipping");
            return;
        };
        let dir = PathBuf::from(dir);
        let mut r = RegionRenderer::new(palette(), RenderOptions::default());
        let mut tile = Image::tile();
        let chunks = r.render_region(&dir, 0, 0, None, &mut tile).unwrap();
        // Timing: default options (blend on) against the same walk with blending off.
        let mut off = RegionRenderer::new(palette(), RenderOptions { biome_blend: 0, ..RenderOptions::default() });
        for (name, rend) in [("blend off", &mut off), ("blend on (default)", &mut r)] {
            let t0 = std::time::Instant::now();
            for _ in 0..3 {
                rend.render_region(&dir, 0, 0, None, &mut tile).unwrap();
            }
            eprintln!("timing: {name}: {:?} per full region render (mean of 3)", t0.elapsed() / 3);
        }
        let opaque = tile.rgba.chunks(4).filter(|p| p[3] == 255).count();
        let ratio = opaque as f64 / f64::from(TILE_SIZE * TILE_SIZE);
        let out = std::env::temp_dir().join("vibemap-real-r.0.0.png");
        encode::write_tile(&out, &tile, encode::Format::Png).unwrap();
        eprintln!("real r.0.0: {chunks} chunks, {:.2}% opaque, errors {}, wrote {}", ratio * 100.0, r.last_errors(), out.display());
        assert!(ratio > 0.9, "opaque ratio {ratio:.3}");
    }
}
