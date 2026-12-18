//! What an open Lineage or Sketch shows in a file's own lines, the same in both adapters: the value chips after the
//! text, the line of the step the Lineage is on, the lines a Sketch fades and those its selected line came from. It
//! is empty without either, and in a build without AI, so adapters draw it with no condition of their own.
use std::ops::RangeInclusive;

/// A value after a line's text. Adapters draw `text` on `fill`, `lead` before it in the quiet colour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueChip {
    /// The line, counted from 0.
    pub line: usize,
    /// `e.g. ` before an Agent's example; empty for a recorded value.
    pub lead: &'static str,
    pub text: String,
    pub fill: u32,
    pub fg: u32,
    pub quiet: u32,
}

/// The marks of one tab, lines counted from 0.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentMarks {
    /// At most one a line, in line order.
    pub chips: Vec<ValueChip>,
    /// The line of the step the Lineage is on: the pointer is in its gutter, in [`Self::pointer`]'s colour.
    pub step: Option<usize>,
    pub pointer: u32,
    /// The lines that do not run for the Sketch's Case, with their gutter marks and the colour their text takes.
    pub fades: Vec<(usize, char, u32)>,
    /// The lines the selected Sketch line came from.
    pub origins: Vec<RangeInclusive<usize>>,
    /// The ground of a [`Self::lit`] line: the panel's own selected row's.
    pub ground: u32,
}

impl AgentMarks {
    pub fn is_empty(&self) -> bool { self.chips.is_empty() && self.step.is_none() && self.fades.is_empty() && self.origins.is_empty() }

    pub fn chip(&self, line: usize) -> Option<&ValueChip> { self.chips.binary_search_by_key(&line, |c| c.line).ok().and_then(|at| self.chips.get(at)) }

    /// A faded line's gutter mark and its text's colour.
    pub fn fade(&self, line: usize) -> Option<(char, u32)> { self.fades.iter().find(|(n, ..)| *n == line).map(|&(_, mark, fg)| (mark, fg)) }

    /// Whether `line` is what the panel has selected: its row has [`Self::ground`].
    pub fn lit(&self, line: usize) -> bool { self.step == Some(line) || self.origins.iter().any(|o| o.contains(&line)) }
}
