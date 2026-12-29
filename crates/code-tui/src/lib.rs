//! Lenz Code's terminal adapter. The `lenz-code-tui` binary runs [`main`]; another app (Lenz SQL) hosts the whole
//! view through [`Editor`].
#![forbid(unsafe_code)]

mod app;
mod projects;
mod fields;
mod run_dialog;
mod tools_page;
mod debug_panel;
mod test_panel;
mod evaluate_window;
mod terminal;
mod render;
mod runtime;
mod source;
mod host;

pub use host::{Editor, Parts};
pub use runtime::{Restore, main, pointer, run_in_terminal, take_terminal};

#[cfg(all(test, feature = "gui-test"))]
mod parity_tests;
#[cfg(all(test, feature = "gui-test"))]
mod foundation_parity_tests;

#[cfg(test)]
mod explorer_tests;
#[cfg(test)]
mod results_bench;
#[cfg(test)]
mod hierarchy_bench;
