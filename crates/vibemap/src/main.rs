//! `vibemap` — CLI and daemon.
//!
//! Subcommands (ARCHITECTURE.md §4.8):
//! - `render <world-dir> --out <dir> [--world-name N] [--threads N] [--palette f] [--format webp|png] [--max-lod 6] [--force]`
//! - `serve --out <dir> [--bind 127.0.0.1:8080]`
//! - `daemon` (protocol on stdin/stdout; logs on stderr)
//! - `colorgen --client-jar <jar> -o palette.json`
//! - `bench <world-dir>` render into a temp dir and print chunks/s, MB/s.

mod protocol;

fn main() -> anyhow::Result<()> {
    todo!()
}
