//! `vibemap colorgen`: derive a palette from the average textures in a client jar.

use crate::cli::ColorgenArgs;
use anyhow::{Context, Result};
use std::fs;

pub fn run(args: ColorgenArgs) -> Result<()> {
    let palette = vibemap_palette::colorgen::generate_from_client_jar(&args.client_jar)
        .with_context(|| format!("reading client jar {}", args.client_jar.display()))?;
    let mut json = serde_json::to_string_pretty(&palette)?;
    json.push('\n');
    if let Some(dir) = args.output.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    fs::write(&args.output, json).with_context(|| format!("writing {}", args.output.display()))?;
    tracing::info!(
        blocks = palette.blocks.len(),
        biomes = palette.biomes.len(),
        output = %args.output.display(),
        "palette written"
    );
    Ok(())
}
