//! How the Sketch panel shares out its cells, the same in both adapters: the strip's chips in rows, what stands over
//! each column, the two columns (the original beside the Sketch, or a Compare's Cases) and what goes first when the
//! panel is short. Adapters turn the rows and columns into their own rectangles, and draw and hit-test those.
use std::ops::Range;

use lenz_content::theme::{contrast, mix, Palette};
use lenz_content::wrap;

use super::{Part, SketchView, Status, Strip, Tint, FADE_LEGEND};
use crate::agent::chat::rows;
use crate::chrome::ellipsize;

/// The narrowest panel, in columns, that shows two columns; narrower ones show the Sketch alone and a Compare unified.
pub const TWO_COLUMNS: usize = 72;
/// The strip's rows of chips, at most.
const STRIP_ROWS: usize = 3;

/// The panel's rows, its title's included, in a window with `room` rows for it and the text above it. None when the
/// text would have no room left.
pub fn height(room: usize) -> usize { if room < 6 { 0 } else { (room / 2).clamp(3, 24) } }

/// `scroll` moved as little as it takes to show `rows` in a list of `visible` rows; their start when they do not fit.
pub fn reveal(scroll: usize, rows: Range<usize>, visible: usize) -> usize {
    if rows.start < scroll || rows.len() >= visible { rows.start } else { scroll.max(rows.end.saturating_sub(visible)) }
}

/// A chip of the strip in its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// Its index in [`Strip::chips`].
    pub chip: usize,
    pub row: usize,
    /// Its columns, one of padding at each end included.
    pub columns: Range<usize>,
}

/// A text over a column, and whether it reports a failure.
pub type Head = (String, bool);

/// The panel's last row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Footer {
    pub text: String,
    /// A Compare's tints, each said on its own ground.
    pub tints: Vec<(Tint, String)>,
}

/// What the panel shows below its title row, in rows from the top: the strip, the heads, the body, the footer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The lead's columns in the strip's first row; none once the keys moved the chips past it.
    pub lead: Option<usize>,
    pub chips: Vec<Placed>,
    /// The strip's rows.
    pub strip: usize,
    /// What stands over the left column (or the only one) and over the right one, row by row.
    pub heads: Vec<[Option<Head>; 2]>,
    pub footer: Option<Footer>,
    /// The left column's columns; none: one column.
    pub split: Option<usize>,
    /// What the Sketch's column says while it has no lines, wrapped, oldest first.
    pub notes: Vec<Head>,
}

/// What an adapter last drew of a Sketch: the view's id, the selected line and the runs' count. The list follows the
/// selection when one of them changes, and else stays where the user scrolled it.
pub type Seen = (u64, Option<(usize, usize)>, usize);

impl Tint {
    /// The tint's ground and the text on it: the diff's own grounds, moved toward the panel's where the text would
    /// not read on them at 4.5:1.
    pub fn colors(self, p: &Palette) -> (u32, u32) {
        let ground = |block: u32| [0.0, 0.2, 0.4, 0.6, 0.8].into_iter().map(|t| mix(block, p.sidebar_bg, t)).find(|g| contrast(p.fg, *g) >= 4.5).unwrap_or(p.sidebar_bg);
        match self {
            Tint::First => (ground(p.block[1]), p.fg),
            Tint::Second => (ground(p.block[0]), p.fg),
            Tint::Changed => rows::Value::Changed.chip(p, p.sidebar_bg),
        }
    }
}

impl Part {
    /// The part's ground on a row of `on`, and its text there; a `stale` row is quiet throughout. A value's ground is
    /// its chip.
    pub fn colors(self, p: &Palette, on: u32, stale: bool) -> (u32, u32) {
        let (fill, fg) = match self {
            Part::Text => (on, p.fg),
            Part::Value => rows::Value::Plain.chip(p, on),
            Part::Changed => rows::Value::Changed.chip(p, on),
            Part::Dim | Part::Note | Part::Origins => (on, rows::quiet(p, on)),
        };
        if stale { (on, rows::quiet(p, on)) } else { (fill, fg) }
    }
}

impl SketchView {
    /// The panel in `cols` columns and `rows` rows, its title's included. `original`: the unit's lines can be read.
    pub fn plan(&self, strip: &Strip, cols: usize, rows: usize, original: bool) -> Plan {
        let below = rows.saturating_sub(1);
        let (lead, chips, strip_rows) = place(strip, cols, (below / 3).clamp(1, STRIP_ROWS).min(below), self.chip);
        let split = (cols >= TWO_COLUMNS && (original || self.comparison.is_some())).then_some(cols / 2);
        let mut status = self.status_lines();
        let mut heads: Vec<[Option<Head>; 2]> = match split {
            // Each Case over its own column.
            Some(_) if self.comparison.is_some() => {
                let second = status.pop();
                vec![[status.pop(), second]]
            }
            Some(_) => {
                if let [(only, _)] = status.as_mut_slice() { only.insert_str(0, "Sketch · "); }
                if status.is_empty() { status.push(("Sketch".into(), false)); }
                let mut over = Some((format!("Original · {}", self.original_head()), false));
                status.into_iter().map(|line| [over.take(), Some(line)]).collect()
            }
            None => status.into_iter().map(|line| [Some(line), None]).collect(),
        };
        // The body keeps a row whatever the others take; the footer goes first, then the heads.
        let left = below.saturating_sub(strip_rows);
        if heads.len() >= left { heads.clear(); }
        let footer = (left - heads.len().min(left) >= 3).then(|| self.footer());
        let notes = self.notes(cols - split.unwrap_or(0), heads.is_empty());
        Plan { lead, chips, strip: strip_rows, heads, footer, split, notes }
    }

    /// What the tints or the gutter marks mean, else the panel's keys.
    fn footer(&self) -> Footer {
        if let Some((text, tints)) = self.legend() { return Footer { text, tints: tints.into() }; }
        let word = self.scope.case_word();
        let text = match self.runs.first() {
            Some(run) if run.sketch.is_some() && !self.faded_lines().is_empty() => FADE_LEGEND.to_owned(),
            Some(run) if run.sketch.is_some() => format!("↑↓ choose a line · n another {word} · c compares · Esc closes"),
            _ => format!("←→ choose a {word} · Enter sketches it · Esc closes"),
        };
        Footer { text, tints: Vec::new() }
    }

    /// How to pick a Case, or how the first Case's run goes: what it reported, then why it failed where the head
    /// above has no room to say so.
    fn notes(&self, cols: usize, headless: bool) -> Vec<Head> {
        let cols = cols.saturating_sub(2).max(1);
        let mut out = Vec::new();
        let mut say = |text: &str, failed: bool| out.extend(rows::wrapped(text, cols).into_iter().filter_map(|at| Some((text.get(at)?.trim_end().to_owned(), failed))));
        let Some(run) = self.runs.first() else {
            say(&self.pick_hint(), false);
            return out;
        };
        for line in self.log() { say(&line, false); }
        if let Status::Failed(why) = &run.status && (headless || wrap::width(why) + "Sketch · ".len() > cols) { say(why, true); }
        out
    }

    /// The Original column's rows the selected line came from.
    pub fn lit_rows(&self) -> Option<Range<usize>> {
        let origins = self.origins();
        let row = |line: u32| line.saturating_sub(self.unit.start) as usize;
        Some(row(origins.iter().map(|l| l.start).min()?)..row(origins.iter().map(|l| l.end).max()?) + 1)
    }
}

/// The lead and the chips in at most `most` rows. When they need more, `Other…` and `Compare` (the last two, always
/// in reach: `Other…` lists every Case) keep the last rows and the Cases scroll in the others to the chip `focus`.
fn place(strip: &Strip, cols: usize, most: usize, focus: Option<usize>) -> (Option<usize>, Vec<Placed>, usize) {
    if most == 0 { return (None, Vec::new(), 0); }
    let lead = wrap::width(&strip.lead).min(cols);
    let widths: Vec<usize> = std::iter::once(lead).chain(strip.chips.iter().map(|c| wrap::width(&c.text()) + 2)).collect();
    let count = |spots: &[(usize, Range<usize>)]| spots.last().map_or(0, |(row, _)| row + 1);
    let (mut spots, mut fixed) = (rows::chips(&widths, cols, 1), Vec::new());
    let cases = widths.len().saturating_sub(2);
    if count(&spots) > most {
        let controls = rows::chips(&widths[cases..], cols, 1);
        if count(&controls) < most {
            spots.truncate(cases);
            fixed = controls;
        }
    }
    let room = (most - count(&fixed)).min(count(&spots));
    let at = focus.and_then(|chip| spots.get(chip + 1)).map_or(0, |(row, _)| *row);
    let first = (at + 1).saturating_sub(room);
    let mut chips: Vec<Placed> = spots.iter().enumerate().skip(1).filter(|(_, (row, _))| (first..first + room).contains(row))
        .map(|(i, (row, columns))| Placed { chip: i - 1, row: row - first, columns: columns.clone() }).collect();
    let used = room + count(&fixed);
    chips.extend(fixed.into_iter().enumerate().map(|(i, (row, columns))| Placed { chip: cases + i - 1, row: room + row, columns }));
    ((first == 0).then_some(lead), chips, used)
}

/// A line's parts in `cols` columns: its Origins end at the right edge. When it is too long its note goes first, then
/// the Origins, then the code is cut before the value, which keeps up to half.
pub fn fit(mut parts: Vec<(String, Part)>, cols: usize) -> Vec<(String, Part)> {
    let wide = |parts: &[(String, Part)], which: fn(&Part) -> bool| parts.iter().filter(|(_, p)| which(p)).map(|(t, _)| wrap::width(t)).sum::<usize>();
    if wide(&parts, |_| true) > cols { parts.retain(|(_, p)| *p != Part::Note); }
    let total = wide(&parts, |_| true);
    if total <= cols {
        if let Some(at) = parts.iter().position(|(_, p)| *p == Part::Origins) { parts.insert(at, (" ".repeat(cols - total), Part::Dim)); }
        return parts;
    }
    parts.retain(|(_, p)| *p != Part::Origins);
    if wide(&parts, |_| true) > cols {
        let room = cols.saturating_sub(wide(&parts, |p| *p == Part::Dim));
        let value = wide(&parts, |p| matches!(p, Part::Value | Part::Changed)).min(cols / 2).min(room);
        let code = room - value;
        for (text, part) in &mut parts {
            match part {
                Part::Text => *text = ellipsize(text, code),
                Part::Value | Part::Changed => *text = ellipsize(text, value),
                Part::Dim | Part::Note | Part::Origins => {}
            }
        }
    }
    parts
}
