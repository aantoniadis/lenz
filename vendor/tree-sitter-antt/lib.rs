//! AnTT's grammar for tree-sitter: see UPSTREAM.md.

use tree_sitter_language::LanguageFn;

extern "C" {
    fn tree_sitter_antt() -> *const ();
}

// SAFETY: the function is the grammar's own, and returns its language.
pub const LANGUAGE: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_antt) };

pub const HIGHLIGHTS_QUERY: &str = include_str!("queries/highlights.scm");
pub const TAGS_QUERY: &str = include_str!("queries/tags.scm");
