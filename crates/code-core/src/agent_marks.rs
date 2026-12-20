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
    /// What an open Walkthrough shows in the file.
    pub walk: FileWalk,
}

/// What a Walkthrough shows in one file; lines are counted from 0, steps by their row on its canvas.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileWalk {
    /// One a line, in line order.
    pub stops: Vec<Mark>,
    pub ways: Vec<Segment>,
    pub exits: Vec<Exit>,
    pub jumps: Vec<Jump>,
    /// In line order.
    pub notes: Vec<Note>,
}

impl FileWalk {
    pub fn is_empty(&self) -> bool { self.stops.is_empty() }
    pub fn mark(&self, line: usize) -> Option<&Mark> { self.stops.binary_search_by_key(&line, |m| m.line).ok().and_then(|at| self.stops.get(at)) }

    /// The same where folds are closed: what is inside one stands on the line that shows it, which `shown` says.
    pub fn folded(mut self, shown: impl Fn(usize) -> usize) -> FileWalk {
        for mark in std::mem::take(&mut self.stops) {
            let line = shown(mark.line);
            let Some(same) = self.stops.last_mut().filter(|m| m.line == line) else { self.stops.push(Mark { line, ..mark }); continue };
            same.rows.extend(mark.rows);
            same.rows.sort_unstable();
            if !same.label.is_empty() { same.label = Mark::label(&same.rows); }
            same.when = match (same.when, mark.when) { (When::Now, _) | (_, When::Now) => When::Now, (When::Past, _) | (_, When::Past) => When::Past, _ => When::Next };
            same.changed |= mark.changed;
        }
        for way in &mut self.ways { (way.from, way.to) = (shown(way.from), shown(way.to)); }
        for exit in &mut self.exits { (exit.from, exit.to) = (shown(exit.from), shown(exit.to)); }
        self.ways.retain(|w| w.from != w.to);
        self.exits.retain(|e| e.from != e.to);
        for jump in &mut self.jumps { jump.line = shown(jump.line); }
        for note in &mut self.notes { note.line = shown(note.line); }
        self
    }
}

/// Where a step stands from the one the user is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When { Past, Now, Next }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub line: usize,
    /// The steps of the line; a click goes to the first.
    pub rows: Vec<usize>,
    /// Their numbers, `2·4`; empty for notes, which have no order.
    pub label: String,
    pub when: When,
    /// The code reads differently than when the step was drawn.
    pub changed: bool,
}

impl Mark {
    /// The numbers of the steps in `rows`, as both adapters write them.
    pub fn label(rows: &[usize]) -> String { rows.iter().map(|row| (row + 1).to_string()).collect::<Vec<_>>().join("·") }
}

/// The line beside the code from one step to the next one in the file, which may be above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub from: usize,
    pub to: usize,
    pub past: bool,
    /// The project confirms every way between the two.
    pub solid: bool,
}

/// An arrow to where a step ends early, or back to an earlier step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exit { pub from: usize, pub to: usize }

/// The button after a line from which a way leads into another file: `3 in pricing.ts`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jump { pub line: usize, pub row: usize, pub label: String }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub row: usize,
    pub line: usize,
    pub title: String,
    pub text: Option<String>,
    /// The step the user is on, unless they closed it.
    pub open: bool,
    pub changed: bool,
}

/// Where the notes beside the code stand in a column of `height`: by note, in line order, the top it would have at its line
/// and its height. The open one stays at its line as far as the column allows; the others move away from it and from each
/// other. None: there is no room, or the line is not on screen.
pub fn place_notes(notes: &[(f32, f32)], open: Option<usize>, height: f32, gap: f32) -> Vec<Option<f32>> {
    let mut placed = vec![None; notes.len()];
    let open = open.and_then(|at| Some((at, notes.get(at)?)));
    let (mut above, mut below) = (Vec::new(), Vec::new());
    for (i, &(y, h)) in notes.iter().enumerate().filter(|(_, (y, h))| *y + *h > 0. && *y < height) {
        match open { Some((at, _)) if i == at => {} Some((at, _)) if i < at => above.push((i, y, h)), _ => below.push((i, y, h)) }
    }
    let (mut top, mut foot) = (0., height);
    if let Some((at, &(y, h))) = open {
        let y = y.min(height - h).max(0.);
        placed[at] = Some(y);
        (foot, top) = (y - gap, y + h + gap);
    }
    // Those nearest to the open one come first. Each stays at its line, or moves away from the one before it, as far as leaves
    // room for the rest.
    let fits = |left: &mut f32, h: f32| { let fits = h <= *left; if fits { *left -= h + gap; } fits };
    let mut left = height - top;
    below.retain(|&(_, _, h)| fits(&mut left, h));
    let mut rest: f32 = below.iter().map(|(_, _, h)| h + gap).sum();
    for (i, y, h) in below {
        let at = y.max(top).min(height - rest + gap);
        rest -= h + gap;
        placed[i] = Some(at);
        top = at + h + gap;
    }
    above.reverse();
    let mut left = foot;
    above.retain(|&(_, _, h)| fits(&mut left, h));
    let mut rest: f32 = above.iter().map(|(_, _, h)| h + gap).sum();
    for (i, y, h) in above {
        rest -= h + gap;
        let at = y.min(foot - h).max(rest);
        placed[i] = Some(at);
        foot = at - gap;
    }
    placed
}

impl AgentMarks {
    pub fn is_empty(&self) -> bool { self.chips.is_empty() && self.step.is_none() && self.fades.is_empty() && self.origins.is_empty() && self.walk.is_empty() }

    pub fn chip(&self, line: usize) -> Option<&ValueChip> { self.chips.binary_search_by_key(&line, |c| c.line).ok().and_then(|at| self.chips.get(at)) }

    /// A faded line's gutter mark and its text's colour.
    pub fn fade(&self, line: usize) -> Option<(char, u32)> { self.fades.iter().find(|(n, ..)| *n == line).map(|&(_, mark, fg)| (mark, fg)) }

    /// Whether `line` is what the panel has selected: its row has [`Self::ground`].
    pub fn lit(&self, line: usize) -> bool { self.step == Some(line) || self.origins.iter().any(|o| o.contains(&line)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_closed_fold_hides_stands_on_its_line() {
        let mark = |line, row: usize, when, changed| Mark { line, rows: vec![row], label: (row + 1).to_string(), when, changed };
        let way = |from, to| Segment { from, to, past: false, solid: true };
        let note = |row, line| Note { row, line, title: String::new(), text: None, open: false, changed: false };
        let walk = FileWalk {
            stops: vec![mark(1, 0, When::Past, false), mark(5, 3, When::Next, true), mark(6, 2, When::Now, false), mark(20, 4, When::Next, false)],
            ways: vec![way(1, 6), way(6, 5), way(5, 20)],
            exits: vec![Exit { from: 1, to: 2 }, Exit { from: 5, to: 7 }],
            jumps: vec![Jump { line: 6, row: 9, label: "10 in pay.ts".into() }],
            notes: vec![note(0, 1), note(3, 5), note(2, 6), note(4, 20)],
        };
        // Lines 5 to 8 are closed under line 4.
        let walk = walk.folded(|line| if (5..=8).contains(&line) { 4 } else { line });
        assert_eq!(walk.stops, [mark(1, 0, When::Past, false), Mark { line: 4, rows: vec![2, 3], label: "3·4".into(), when: When::Now, changed: true }, mark(20, 4, When::Next, false)]);
        assert_eq!((walk.ways, walk.exits), (vec![way(1, 4), way(4, 20)], vec![Exit { from: 1, to: 2 }]));
        assert_eq!((walk.jumps[0].line, walk.notes.iter().map(|n| n.line).collect::<Vec<_>>()), (4, vec![1, 4, 4, 20]));
    }

    #[test]
    fn notes_stand_at_their_lines_and_make_room_for_the_open_one() {
        let closed = 20.;
        assert_eq!(place_notes(&[(10., closed), (50., closed)], None, 200., 5.), [Some(10.), Some(50.)]);
        // The open one covers the next line: the note there moves down, and the one before it up.
        assert_eq!(place_notes(&[(40., closed), (55., 80.), (75., closed), (190., closed)], Some(1), 200., 5.), [Some(30.), Some(55.), Some(140.), Some(180.)]);
        // At the foot of the pane it stays inside, and those below it have no room.
        assert_eq!(place_notes(&[(100., closed), (180., 80.), (190., closed)], Some(1), 200., 5.), [Some(95.), Some(120.), None]);
        // Taller than the pane it starts at the top.
        assert_eq!(place_notes(&[(10., closed), (60., 500.)], Some(1), 200., 5.), [None, Some(0.)]);
        // Lines that are scrolled away have no note beside the others; the open one waits at the edge.
        assert_eq!(place_notes(&[(-400., closed), (-300., 80.), (20., closed), (900., closed)], Some(1), 200., 5.), [None, Some(0.), Some(85.), None]);
    }

    #[test]
    fn placed_notes_never_overlap() {
        // A fixed generator: the same sets in each run.
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = |most: u64| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed % most };
        for set in 0..200 {
            let (n, height, gap) = (1 + next(120) as usize, 40. + next(1200) as f32, next(12) as f32);
            let mut wanted: Vec<f32> = (0..n).map(|_| next(1600) as f32 - 200.).collect();
            wanted.sort_by(f32::total_cmp);
            let notes: Vec<(f32, f32)> = wanted.into_iter().map(|y| (y, 12. + next(40) as f32)).collect();
            let open = (next(4) > 0).then(|| next(n as u64) as usize);
            let notes: Vec<(f32, f32)> = notes.iter().enumerate().map(|(i, (y, h))| (*y, if Some(i) == open { 60. + next(700) as f32 } else { *h })).collect();
            let placed = place_notes(&notes, open, height, gap);
            assert_eq!(placed.len(), n);
            if let Some(open) = open { assert!(placed[open].is_some(), "set {set}: the open one"); }
            let mut end = None;
            for (i, (y, (_, h))) in placed.iter().zip(&notes).enumerate().filter_map(|(i, (y, note))| Some((i, (((*y)?), note)))) {
                assert!(y >= 0. && (y + h <= height + 0.01 || (Some(i) == open && y == 0.)), "set {set}, note {i}: {y} and {h} in {height}");
                if let Some(end) = end { assert!(y + 0.01 >= end + gap, "set {set}, note {i}: {y} after {end}"); }
                end = Some(y + h);
            }
            // With room for all of them, each has its place.
            let seen: Vec<usize> = (0..n).filter(|i| Some(*i) == open || (notes[*i].0 > -notes[*i].1 && notes[*i].0 < height)).collect();
            if open.is_none() && seen.iter().map(|i| notes[*i].1 + gap).sum::<f32>() <= height { assert!(seen.iter().all(|i| placed[*i].is_some()), "set {set}"); }
        }
    }
}
