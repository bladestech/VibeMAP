//! Ensures `web/dist` exists so `rust-embed` can compile even before the UI has been built.

use std::path::PathBuf;

const PLACEHOLDER: &str = "<!doctype html>\n<html><head><meta charset=\"utf-8\"><title>VibeMAP</title></head>\n<body><p>The web UI has not been built. Run <code>npm run build</code> in <code>web/</code>.</p></body></html>\n";

fn main() {
    println!("cargo:rerun-if-changed=../../web/dist");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo"));
    let dist = manifest.join("../../web/dist");
    let index = dist.join("index.html");
    if !index.exists() {
        std::fs::create_dir_all(&dist).expect("create web/dist");
        std::fs::write(&index, PLACEHOLDER).expect("write placeholder web/dist/index.html");
    }
}
