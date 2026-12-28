# Blood's grammar

`src/` (without `grammar.json` and `node-types.json`), `queries/highlights.scm` and `LICENSE` are those of
[anomalyco/tree-sitter-blood](https://github.com/anomalyco/tree-sitter-blood) at commit
`53868306130cb4039580b2d12bf9d57684f93ab8` (2026-12-22), under its MIT license, unchanged. The repository has no Rust
crate and there is none on crates.io, so `Cargo.toml`, `build.rs` and `lib.rs` are Lenz's.

`src/parser.c` is generated and large (13 MB); compiled it adds about 2.5 MB to a program. It reads 3,629 of the 3,642
files of Blood 0.0.25's own `std`, `pkg`, `apps` and `examples` without an error.

To update, copy the same files from a newer commit, and replace this directory with a dependency when the grammar is
published as a crate.
