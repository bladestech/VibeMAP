//! Command-line interface (clap derive). See ARCHITECTURE.md §4.8.

use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;
use vibemap_render::encode::Format;

#[derive(Debug, Parser)]
#[command(name = "vibemap", version, about = "VibeMAP top-down Minecraft map renderer and daemon")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Render a world's region files into tiles, without a server.
    Render(RenderArgs),
    /// Serve an existing output directory over HTTP.
    Serve(ServeArgs),
    /// Run the plugin protocol on stdin/stdout (logs go to stderr).
    Daemon,
    /// Generate a palette JSON from a Minecraft client jar.
    Colorgen(ColorgenArgs),
    /// Render a world into a temporary directory and print throughput numbers.
    Bench(BenchArgs),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ImageFormat {
    Webp,
    Png,
}

impl From<ImageFormat> for Format {
    fn from(f: ImageFormat) -> Self {
        match f {
            ImageFormat::Webp => Format::WebpLossless,
            ImageFormat::Png => Format::Png,
        }
    }
}

#[derive(Debug, Args)]
pub struct RenderArgs {
    /// World directory (or a region directory containing r.*.mca files).
    pub world_dir: PathBuf,
    /// Output directory (tiles, state).
    #[arg(long)]
    pub out: PathBuf,
    /// Name used for the tiles directory. Defaults to the world directory name.
    #[arg(long)]
    pub world_name: Option<String>,
    /// Render threads; 0 uses all cores.
    #[arg(long, default_value_t = 0)]
    pub threads: usize,
    /// Palette JSON merged over the built-in palette.
    #[arg(long)]
    pub palette: Option<PathBuf>,
    /// Tile image format.
    #[arg(long, value_enum, default_value_t = ImageFormat::Webp)]
    pub format: ImageFormat,
    /// Highest zoom level (lod) to build.
    #[arg(long, default_value_t = 6)]
    pub max_lod: u32,
    /// Ignore render state and re-render every chunk.
    #[arg(long)]
    pub force: bool,
    /// Do not write height tiles (`.h.png`). Existing height tiles of rendered regions are removed.
    #[arg(long)]
    pub no_heights: bool,
    /// Dimension to render.
    #[arg(long, default_value = "minecraft:overworld")]
    pub dimension: String,
}

#[derive(Debug, Args)]
pub struct ServeArgs {
    /// Output directory written by `render` or the daemon.
    #[arg(long)]
    pub out: PathBuf,
    /// Address to bind.
    #[arg(long, default_value = "127.0.0.1:8100")]
    pub bind: String,
}

#[derive(Debug, Args)]
pub struct ColorgenArgs {
    /// Path to a Minecraft client jar (read-only).
    #[arg(long)]
    pub client_jar: PathBuf,
    /// Output palette JSON.
    #[arg(short = 'o', long)]
    pub output: PathBuf,
}

#[derive(Debug, Args)]
pub struct BenchArgs {
    /// World directory (or region directory).
    pub world_dir: PathBuf,
    /// Render threads; 0 uses all cores.
    #[arg(long, default_value_t = 0)]
    pub threads: usize,
    /// Tile image format.
    #[arg(long, value_enum, default_value_t = ImageFormat::Webp)]
    pub format: ImageFormat,
    /// Do not write height tiles, to measure the colour-only baseline.
    #[arg(long)]
    pub no_heights: bool,
    /// Dimension to render.
    #[arg(long, default_value = "minecraft:overworld")]
    pub dimension: String,
}
