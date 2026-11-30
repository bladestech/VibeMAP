//! `vibemap` — CLI and daemon.
//!
//! Subcommands (ARCHITECTURE.md §4.8):
//! - `render <world-dir> --out <dir> [--world-name N] [--threads N] [--palette f] [--format webp|png] [--max-lod 6] [--force]`
//! - `serve --out <dir> [--bind 127.0.0.1:8100]`
//! - `daemon` (protocol on stdin/stdout; logs on stderr)
//! - `colorgen --client-jar <jar> -o palette.json`
//! - `bench <world-dir>` render into a temp dir and print chunks/s, MB/s.

use clap::Parser;
use std::time::Duration;
use tracing_subscriber::EnvFilter;
use vibemap::cli::{Cli, Command};
use vibemap::{cmd_bench, cmd_colorgen, cmd_render, cmd_serve, daemon};

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    match cli.command {
        Command::Render(args) => cmd_render::run(args),
        Command::Colorgen(args) => cmd_colorgen::run(args),
        Command::Bench(args) => cmd_bench::run(args),
        Command::Serve(args) => runtime()?.block_on(cmd_serve::run(args)),
        Command::Daemon => {
            let rt = runtime()?;
            let code = rt.block_on(daemon::run())?;
            // Stdin reads may still be blocked on a runtime thread; do not wait for them.
            rt.shutdown_timeout(Duration::from_secs(1));
            if code != 0 {
                std::process::exit(code);
            }
            Ok(())
        }
    }
}

fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread().enable_all().build()
}
