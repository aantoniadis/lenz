//! Lenz Code's terminal adapter. The `lenz-code-tui` binary runs [`main`]; another app can draw an editor pane
//! with [`Pane`].
#![forbid(unsafe_code)]

mod app;
mod projects;
mod fields;
mod terminal;
mod render;
mod runtime;
mod source;
mod keys;

pub use render::Pane;
pub use runtime::{clipboard, main};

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
