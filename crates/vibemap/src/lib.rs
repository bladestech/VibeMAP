//! VibeMAP daemon and renderer internals. The binary (`main.rs`) is a thin CLI over this library
//! so that integration tests can drive the engine directly.

pub mod cli;
pub mod cmd_bench;
pub mod cmd_colorgen;
pub mod cmd_render;
pub mod cmd_serve;
pub mod daemon;
pub mod engine;
pub mod protocol;
pub mod state;
pub mod worldpath;

#[cfg(test)]
mod protocol_tests;
#[cfg(test)]
pub(crate) mod testutil;
