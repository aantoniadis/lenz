//! Content shared by Lenz and its code reader: decoding, line offsets, display transforms, syntax highlighting,
//! themes, fuzzy file-path ranking, in-document find, go to line and soft wrap. Free of either product's sessions,
//! workflow commands and GPUI; declares no global allocator.
#![deny(unsafe_code)] // audited FFI only: `highlight.rs`, `syntax_arena.rs`, `write::rename_noclobber`, `file_clipboard::publish`, `launch_path::extend` and the test-only `memory_probe.rs`
#[cfg(test)]
#[path = "../../../benches/support.rs"]
pub mod perf;
#[cfg(any(test, feature = "perf-probe"))]
pub mod memory_probe;
pub mod about;
pub mod appearance;
pub mod blame;
pub mod branch_bases;
pub mod branches;
pub mod console;
pub mod dirs;
pub mod display;
pub mod double_shift;
pub mod encoding;
pub mod find;
pub mod file_icons;
pub mod file_clipboard;
pub mod fuzzy;
pub mod git;
pub mod goto;
pub mod highlight;
pub mod image;
pub mod icons;
pub mod jinja;
pub mod lines;
pub mod launch_path;
pub mod line_edit;
pub mod field_edit;
pub mod markdown;
pub mod open;
pub mod scrollbar;
pub mod select;
mod syntax_arena;
pub mod theme;
pub mod tree;
pub mod wrap;
pub mod write;
pub mod yaml;
