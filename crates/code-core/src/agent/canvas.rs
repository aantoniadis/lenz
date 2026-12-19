//! The Agent's canvas as Lenz shows it, for the window and the terminal alike: where its stops and lines go
//! ([`lines`]). The document itself, and what the project confirms of it, are in [`lenz_agent::result::canvas`].
use std::sync::Arc;

use lenz_agent::result::canvas::{Canvas, Checked, Drawing};
use lenz_agent::result::{Snapshot, lineage::Evidence};

pub mod lines;
#[cfg(test)]
mod tests;

use lines::{Layout, MAX_LANES};

/// Canvases a chat keeps.
pub const MAX_CANVASES: usize = 16;

/// A canvas by its chat ([`super::chat::ChatView::id`]) and the name the Agent gave it there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanvasId { pub chat: u64, pub name: String }

/// A drawing the Agent made in a chat, laid out and checked on the worker that took it.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub name: String,
    pub canvas: Arc<Canvas>,
    pub checked: Checked,
    pub layout: Layout,
}

impl Drawn {
    /// Takes `drawing` into a chat that has the canvases `names`, or says why it cannot be shown.
    pub fn take(drawing: Drawing, names: &[String], snapshot: &dyn Snapshot, evidence: &dyn Evidence) -> Result<Drawn, String> {
        let Drawing { id: name, canvas } = drawing;
        if names.len() >= MAX_CANVASES && !names.contains(&name) {
            return Err(format!("this chat has {} canvases; draw again under one of their ids: {}", names.len(), names.join(", ")));
        }
        let layout = lines::layout(&canvas);
        if layout.wide > MAX_LANES {
            return Err(format!("it needs {} lines side by side, and a reader can follow {MAX_LANES}; leave out side ways or draw two canvases", layout.wide));
        }
        Ok(Drawn { name, checked: canvas.checked(snapshot, evidence), canvas: Arc::new(canvas), layout })
    }

    /// What the Agent is told of it.
    pub fn told(&self) -> String {
        let (solid, ways) = (self.checked.solid.iter().filter(|solid| **solid).count(), self.checked.solid.len());
        let confirms = match ways {
            0 => String::new(),
            _ if solid == ways => " Lenz confirms every way.".into(),
            _ => format!(" Lenz confirms {solid} of {ways} ways; the others are drawn hollow."),
        };
        format!("Shown to the user as \"{}\": {}.{confirms} Draw again under the same id to change it.", self.canvas.title, self.stops())
    }

    /// `15 stops`.
    pub fn stops(&self) -> String { let n = self.canvas.nodes.len(); format!("{n} stop{}", if n == 1 { "" } else { "s" }) }
}
