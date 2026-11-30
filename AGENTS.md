# Rules for implementation agents

1. Read `ARCHITECTURE.md` first. The public signatures in the stub you are given are a contract.
   Don't rename or remove public items. You may add private items, extra public helpers, and
   extra modules inside your own crate.
2. **Only edit files inside your assigned directory.** Never edit the root `Cargo.toml`, other
   crates, or `Cargo.lock` by hand. If you truly need a new dependency, stop and say so in your
   final report instead of adding it. (Dependencies already listed in your crate's Cargo.toml are
   fine to use; you may enable a workspace dep for your crate only if it already exists in the root
   `[workspace.dependencies]`.)
3. Build with your own target dir to avoid lock contention with parallel agents:
   `CARGO_TARGET_DIR=target-<crate> cargo test -p <crate>` (Bash) or
   `$env:CARGO_TARGET_DIR="target-<crate>"; cargo test -p <crate>` (PowerShell).
4. Every crate must be well tested with **synthetic** data built inside the tests (no real
   world files). Aim for edge cases: empty input, truncated input, boundaries, negative coords.
5. Performance matters: no per-item allocation in hot loops, reuse buffers, avoid `String` where
   `&[u8]`/`&str` works, `#[inline]` on tiny hot accessors. Never panic on malformed input; return errors.
6. `cargo clippy -p <crate> -- -D warnings` and `cargo test -p <crate>` must pass when you finish.
7. Do not run `git commit`. Do not touch the network except through cargo.
8. Finish with a short report: what you implemented, test count, any deviations or concerns.
