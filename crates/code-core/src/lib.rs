//! Lenz Code's headless core: immutable versioned documents, the reloadable-content cache and the
//! session that owns every semantic state transition. Free of GPUI; adapters translate input into commands
//! and present the state snapshot.
#![deny(unsafe_code)] // audited FFI only: the macOS terminal's `os` module in `terminal/worker.rs`

pub mod actions;
#[cfg(feature = "ai")]
pub mod agent;
pub mod agent_marks;

/// `lenz-code mcp <file>` and `lenz-code-tui mcp <file>`: a command-line agent's connection to Lenz's tools for
/// the run that wrote `file` (see `lenz_agent::mcp`). `None` for any other arguments, or without the `ai` feature.
pub fn mcp_command(args: &[std::ffi::OsString]) -> Option<std::process::ExitCode> {
    #[cfg(feature = "ai")]
    if let [command, file] = args && command == "mcp" {
        return Some(match lenz_agent::mcp::relay(std::path::Path::new(file)) {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("lenz mcp: {e}");
                std::process::ExitCode::FAILURE
            }
        });
    }
    let _ = args;
    None
}
pub mod archive;
pub mod archive_tree;
mod analysis;
mod draft;
pub mod save;
pub mod close;
pub mod create;
pub mod relocate;
pub mod trash;
pub mod external;
pub mod host;
mod explorer_copy;
pub mod blame;
pub mod branches;
pub mod cache;
pub mod chrome;
pub mod decor;
pub mod csv;
pub mod document;
mod edit_ops;
pub mod expand;
pub mod find;
pub mod folds;
pub mod index;
mod index_work;
mod index_cache;
pub mod jobs;
pub mod keymap;
pub mod libraries;
pub mod markdown;
pub mod markdown_authoring;
pub mod markers;
pub mod places;
pub mod preferences;
pub mod recovery;
pub mod reconcile;
pub mod project;
pub mod projects;
pub mod start;
pub mod postgres_assistance;
pub mod search;
pub mod selection;
pub mod semantics;
mod snippet;
pub mod session;
pub mod shown;
pub mod breadcrumbs;
mod reference;
mod relevant;
mod ruby_declarations;
mod test_scaffold;
pub mod test_items;
pub mod test_run;
#[cfg(any(test, feature = "test-support"))]
pub mod test_profile;
pub mod test_results;
pub mod tabs;
pub mod template;
pub mod watch;

pub mod workspace;

pub mod navigation;
pub mod line_edit;
pub mod scratch;

pub mod text;

mod sql_assistance;
mod sql_process;
pub mod sql_metadata;
pub mod sql_dialect;
pub mod duckdb_assistance;
pub mod projection;
mod projection_jobs;
pub mod layout;
mod layout_jobs;

pub mod native;
pub mod open_path;
pub mod terminal;
mod test_report;
