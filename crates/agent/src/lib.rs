//! Lenz's AI agents, without any frontend: their settings in `agents.toml` ([`config`], written by [`store`]), where
//! their keys live ([`secrets`]), which one a feature asks in a project ([`policy`]) and whether it is ready
//! ([`status`]), and the anchored results agents answer with ([`result`]). A question runs through Lenz's [`tools`],
//! none of which writes a file: an endpoint Agent in Lenz's own loop ([`endpoint`], [`run`]), a command-line agent headless with those
//! tools over MCP ([`cli`], [`mcp`]). A Claude Code the user runs in Lenz's terminal is another matter: it reads and edits by
//! itself, and Lenz shows what it sends ([`companion`]). Nothing here runs at startup: callers read the file when an AI command or the
//! AI Agents dialog needs it, and **Reload Agents** reads it again.
pub mod ask;
pub mod cache;
pub mod change;
pub mod cli;
#[cfg(unix)]
pub mod companion;
pub mod config;
pub mod context;
pub mod endpoint;
pub mod live;
pub mod markers;
pub mod mcp;
pub mod policy;
pub mod result;
pub mod run;
pub mod secrets;
pub mod setup;
pub mod status;
pub mod store;
pub mod tools;
pub mod trial;

pub use config::{Agent, Config, Feature, Key, Kind, Mode, Project};
pub use policy::Choice;
pub use status::Status;
