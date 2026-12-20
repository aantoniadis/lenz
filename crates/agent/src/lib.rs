//! Claude Code beside Lenz, without any frontend. A `claude` the user runs in Lenz's terminal finds the window it runs in
//! ([`companion`]): it hears what is selected, and asks Lenz to show a [`canvas`], whose places are checked against the
//! project's own text ([`anchor`]). Nothing here starts an agent, reads a setting of one or changes a file of the project.
pub mod anchor;
pub mod canvas;
#[cfg(unix)]
pub mod companion;
