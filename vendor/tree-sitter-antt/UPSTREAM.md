# AnTT's grammar

`src/scanner.c`, `queries/` and `LICENSE` are those of `antt/editors/tree-sitter` and `antt/` in
[anthropics/rattle](https://github.com/anthropics/rattle) at commit `3237c1496bb7566637d2bacf51c67d8c984d4e56`
(2026-12-17), under its Apache-2.0 license, unchanged; `NOTICE` is that repository's own. It does not keep the generated
parser, so `src/parser.c` and `src/tree_sitter/` were written by `tree-sitter generate` 0.26.9 from its `grammar.js`.
`Cargo.toml`, `build.rs` and `lib.rs` are Lenz's.

Compiled it adds about 0.1 MB to a program. It reads 38,977 of the 39,028 `.antt` files of that commit without an error.

To update, run `tree-sitter generate` in the same folder of a newer commit and copy the same files.
