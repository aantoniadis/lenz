//! The changes an Agent proposed with an answer: each is one place of one file, with the lines around it. A change is
//! found again by its text, not by its line, so it can be applied and undone one by one, after other edits and after a
//! restart; whether it is applied is read from the file, so the editor's own Undo counts too.
use std::ops::Range;
use std::sync::Arc;

use lenz_agent::change::Changes;
use serde::{Deserialize, Serialize};

use crate::text::TextEdit;

/// Unchanged lines kept around a change, to find it by.
const AROUND: usize = 3;
/// Changes with no more unchanged lines between them are one.
const JOINED: usize = 2;
/// The rows of lines a change shows before it folds by itself.
const SHORT: usize = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// In the file before and after.
    Both,
    Old,
    New,
}

/// What the file says of a change now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// The file reads as before it, and it was never applied.
    #[default]
    Proposed,
    Applied,
    /// The file reads as before it again.
    Undone,
    /// The file reads neither way there.
    Changed,
}

impl State {
    pub fn label(self) -> &'static str {
        match self { State::Proposed => "Proposed", State::Applied => "Applied", State::Undone => "Undone", State::Changed => "Changed since" }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Change {
    pub file: String,
    /// The line it starts at, counted from 1, in the file as the question found it.
    pub line: u32,
    /// Its lines and the unchanged ones among them, with their endings.
    pub lines: Vec<(Side, String)>,
    /// The unchanged lines right before and after it. None there: the file starts or ends.
    before: String,
    after: String,
    /// It was applied at some time: where the file reads as before it, it is Undone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    applied: bool,
    /// As the file said last.
    #[serde(default)]
    pub state: State,
    /// Whether its lines show, once the user folded or unfolded them.
    #[serde(skip)]
    pub open: Option<bool>,
    /// The line it is at now, once that was looked for.
    #[serde(skip)]
    at: u32,
}

impl Change {
    fn side(&self, side: Side) -> String { self.lines.iter().filter(|(of, _)| *of == Side::Both || *of == side).map(|(_, text)| text.as_str()).collect() }

    /// Lines it adds and lines it takes away.
    pub fn counts(&self) -> (usize, usize) {
        let of = |side| self.lines.iter().filter(|(s, _)| *s == side).count();
        (of(Side::New), of(Side::Old))
    }

    /// Whether its lines can be folded away: one that changes a single line always shows it.
    pub fn folds(&self) -> bool { self.lines.len() > 2 }

    pub fn shows_lines(&self) -> bool { !self.folds() || self.open.unwrap_or(self.lines.len() <= SHORT) }

    /// It was just applied, or undone.
    fn set(&mut self, applied: bool) {
        self.applied |= applied;
        self.state = if applied { State::Applied } else { State::Undone };
    }

    /// The line it is at, as far as Lenz knows.
    pub fn now(&self) -> u32 { if self.at > 0 { self.at } else { self.line } }

    /// `cart.rb:3`, with its folders where another of `all` is in a file of the same name.
    pub fn place(&self, all: &[Change]) -> String {
        let name = super::name(&self.file);
        let twice = all.iter().any(|c| c.file != self.file && super::name(&c.file) == name);
        format!("{}:{}", if twice { &self.file } else { name }, self.now())
    }

    /// What pressing its control does, `true` undoes it; None where the code reads neither way.
    pub fn offers(&self) -> Option<bool> { match self.state { State::Proposed | State::Undone => Some(false), State::Applied => Some(true), State::Changed => None } }

    /// The text it keeps, in bytes.
    pub fn bytes(&self) -> usize { self.before.len() + self.after.len() + self.lines.iter().map(|(_, text)| text.len()).sum::<usize>() }

    /// Where the file `text` has it: whether as changed, and the bytes its lines take. `near`: the line it would start
    /// at, which decides between places that read the same.
    /// shortcut: in a run of more equal lines than are kept around a change, one moved by lines above it that Lenz did
    /// not see can be taken a line off; keep more lines around it if that ever shows. None: the text is not there, or Lenz cannot tell where.
    fn find(&self, text: &str, near: u32) -> Option<(bool, Range<usize>)> {
        let (old, new) = (self.side(Side::Old), self.side(Side::New));
        let whole = |part: &str| format!("{}{part}{}", self.before, self.after);
        let forms = [(true, whole(&new), new.len()), (false, whole(&old), old.len())];
        // The shorter form may be a part of the longer one: the longer is looked for first, and the shorter counts at
        // the file's start or end only where the change had nothing before or after it.
        let mut order = [&forms[0], &forms[1]];
        if order[1].1.len() > order[0].1.len() { order.swap(0, 1); }
        let within = order[0].1.contains(order[1].1.as_str());
        let places = order.map(|form| {
            let edges = within && std::ptr::eq(form, order[1]);
            let ends = |at: usize| (!edges || !self.before.is_empty() || at == 0) && (!edges || !self.after.is_empty() || at + form.1.len() == text.len());
            places(text, &form.1).into_iter().filter(|at| ends(*at)).collect::<Vec<_>>()
        });
        let line_start = line_start(text, near.saturating_sub(self.before.matches('\n').count() as u32));
        let here = |form: usize| line_start.is_some_and(|at| places[form].contains(&at));
        let exact = match (here(0), here(1)) {
            // Within a run of equal lines both read the same there: it is as it was known to be.
            (true, true) => Some(usize::from(order[0].0 != (self.state == State::Applied))),
            (first, second) => first.then_some(0).or(second.then_some(1)),
        };
        let (form, at) = match (exact, &places[0][..], &places[1][..]) {
            (Some(form), ..) => (form, line_start?),
            (None, [at], others) if others.iter().all(|other| (*at..*at + order[0].1.len()).contains(other)) => (0, *at),
            (None, [], [at]) => (1, *at),
            _ => return None,
        };
        let start = at + self.before.len();
        Some((order[form].0, start..start + order[form].2))
    }
}

/// The byte where line `line` (from 1) starts.
fn line_start(text: &str, line: u32) -> Option<usize> {
    if line <= 1 { return Some(0); }
    text.match_indices('\n').nth(line as usize - 2).map(|(at, _)| at + 1)
}

/// Where `lines` (whole ones) are in `text`.
fn places(text: &str, lines: &str) -> Vec<usize> {
    if lines.is_empty() { return if text.is_empty() { vec![0] } else { Vec::new() }; }
    let (mut out, mut from) = (Vec::new(), 0);
    while let Some(at) = text.get(from..).and_then(|rest| rest.find(lines)).map(|at| from + at) {
        let end = at + lines.len();
        let starts = at == 0 || text.as_bytes()[at - 1] == b'\n';
        let rest = text.get(end..).unwrap_or_default();
        let ends = lines.ends_with('\n') || rest.is_empty() || rest.starts_with(['\r', '\n']);
        if starts && ends { out.push(at); }
        // The next may overlap it: a run of equal lines.
        from = match text.get(at..).unwrap_or_default().find('\n') { Some(n) => at + n + 1, None => break };
    }
    out
}

/// What `changes` did, file by file and from each file's top: one [`Change`] for each place.
pub fn of(changes: &Changes) -> Vec<Change> { changes.files().flat_map(|(file, c)| between(file, &c.before, &c.after)).collect() }

pub(super) fn between(file: &str, before: &str, after: &str) -> Vec<Change> {
    let (old, new): (Vec<&str>, Vec<&str>) = (before.split_inclusive('\n').collect(), after.split_inclusive('\n').collect());
    let mut groups: Vec<Vec<(Range<usize>, Range<usize>)>> = Vec::new();
    for block in lenz_engine::diff_lines(&old, &new) {
        let block = (block.left.start as usize..block.left.end as usize, block.right.start as usize..block.right.end as usize);
        match groups.last_mut() {
            Some(group) if group.last().is_some_and(|last| block.0.start - last.0.end <= JOINED) => group.push(block),
            _ => groups.push(vec![block]),
        }
    }
    let text = |lines: &[&str]| lines.concat();
    let ends: Vec<(usize, usize)> = groups.iter().filter_map(|g| Some((g.first()?.0.start, g.last()?.0.end))).collect();
    groups.iter().enumerate().map(|(n, group)| {
        let (start, end) = ends[n];
        let above = if n == 0 { 0 } else { ends[n - 1].1 };
        let below = ends.get(n + 1).map_or(old.len(), |next| next.0);
        let (mut lines, mut at) = (Vec::new(), start);
        for (left, right) in group {
            lines.extend(old[at..left.start].iter().map(|l| (Side::Both, (*l).to_owned())));
            lines.extend(old[left.clone()].iter().map(|l| (Side::Old, (*l).to_owned())));
            lines.extend(new[right.clone()].iter().map(|l| (Side::New, (*l).to_owned())));
            at = left.end;
        }
        Change {
            file: file.to_owned(), line: start as u32 + 1, lines,
            before: text(&old[start.saturating_sub(AROUND).max(above)..start]), after: text(&old[end..(end + AROUND).min(below)]),
            applied: false, state: State::Proposed, open: None, at: 0,
        }
    }).collect()
}

/// Goes over the changes of one file from its top, with where its `text` has each.
fn walk(changes: &mut [Change], file: &str, text: &str, mut each: impl FnMut(usize, &mut Change, Option<(bool, Range<usize>)>)) {
    // How far the file's lines have moved, from what was found above.
    let mut moved = 0i64;
    for (n, change) in changes.iter_mut().enumerate().filter(|(_, c)| c.file == file) {
        let found = change.find(text, (i64::from(change.line) + moved).max(1) as u32);
        if let Some((applied, range)) = &found {
            moved = text.get(..range.start).unwrap_or_default().matches('\n').count() as i64 + 1 - i64::from(change.line);
            let (more, fewer) = change.counts();
            if *applied { moved += more as i64 - fewer as i64; }
        }
        each(n, change, found);
    }
}

/// Reads from the files how each change stands. `text` gives a file as the editor has it.
pub fn check(changes: &mut [Change], text: impl Fn(&str) -> Option<Arc<str>>) {
    for file in files(changes) {
        let Some(text) = text(&file) else {
            for change in changes.iter_mut().filter(|c| c.file == file) { change.state = State::Changed; }
            continue;
        };
        walk(changes, &file, &text, |_, change, found| {
            change.applied |= matches!(found, Some((true, _)));
            if let Some((_, range)) = &found { change.at = text.get(..range.start).unwrap_or_default().matches('\n').count() as u32 + 1; }
            change.state = match found { None => State::Changed, Some((true, _)) => State::Applied, Some((false, _)) if change.applied => State::Undone, Some((false, _)) => State::Proposed };
        });
    }
}

/// The files `changes` are in, each once.
pub fn files(changes: &[Change]) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for change in changes { if files.last() != Some(&change.file) && !files.contains(&change.file) { files.push(change.file.clone()); } }
    files
}

/// What applying or undoing some of the changes comes to.
#[derive(Debug, Default)]
pub struct Made {
    /// The edits of each file that has some.
    pub edits: Vec<(String, Vec<TextEdit>)>,
    /// How many changes they make.
    pub count: usize,
    /// How many of those wanted are not there any more. One that is that way already counts in neither.
    pub lost: usize,
}

/// Works out the edits that apply (or `undo`) the changes `wanted`, and leaves `changes` as they stand once those are
/// made. `text` gives a file as the editor has it.
pub fn make(changes: &mut [Change], wanted: &[usize], undo: bool, text: impl Fn(&str) -> Option<Arc<str>>) -> Made {
    check(changes, &text);
    let mut made = Made { lost: wanted.iter().filter(|n| changes.get(**n).is_some_and(|c| c.state == State::Changed)).count(), ..Made::default() };
    let mut texts = std::collections::HashMap::new();
    for file in files(changes) {
        let Some(mut text) = text(&file) else { continue };
        let edits = edits(changes, wanted, undo, &file, &text);
        if !edits.is_empty() {
            let mut after = text.to_string();
            for edit in edits.iter().rev() { after.replace_range(edit.range.clone(), &edit.text); }
            for change in wanted.iter().filter_map(|n| changes.get(*n)).filter(|c| c.file == file) { made.count += usize::from(change.offers() == Some(undo)); }
            for n in wanted { if let Some(change) = changes.get_mut(*n).filter(|c| c.file == file && c.offers() == Some(undo)) { change.set(!undo); } }
            text = after.into();
            made.edits.push((file.clone(), edits));
        }
        texts.insert(file, text);
    }
    check(changes, |file| texts.get(file).cloned());
    made
}

/// What became of them, for the Agent's next question.
pub fn fate(changes: &[Change]) -> Option<String> {
    const NAMED: usize = 20;
    let mut said = Vec::new();
    for (state, what) in [(State::Applied, "In the project now"), (State::Proposed, "Not applied"), (State::Undone, "Applied and undone again"), (State::Changed, "The code there changed since")] {
        let places: Vec<String> = changes.iter().filter(|c| c.state == state).map(|c| format!("{}:{}", c.file, c.now())).collect();
        if places.is_empty() { continue; }
        let more = places.len().saturating_sub(NAMED);
        said.push(format!("{what}: {}{}.", places.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", "), if more > 0 { format!(" and {more} more") } else { String::new() }));
    }
    (!said.is_empty()).then(|| format!("What became of the changes you proposed last. {}", said.join(" ")))
}

/// The edits of `file`, whose text is `text`, that apply (or `undo`) the changes `wanted`, in order; a change that is not
/// there any more, or is already that way, has none.
fn edits(changes: &[Change], wanted: &[usize], undo: bool, file: &str, text: &str) -> Vec<TextEdit> {
    let mut out = Vec::new();
    walk(&mut changes.to_vec(), file, text, |n, change, found| {
        let Some((applied, range)) = found.filter(|(applied, _)| *applied == undo && wanted.contains(&n)) else { return };
        out.push(TextEdit { range, text: change.side(if applied { Side::Old } else { Side::New }).into() });
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CART: &str = "class Cart\n  def add(item, qty)\n    count = qty.to_i\n    @total = count * 2\n  end\n\n  def clear\n    @total = 0\n  end\nend\n";

    fn apply(changes: &mut [Change], wanted: &[usize], undo: bool, text: &str) -> String {
        let made = make(changes, wanted, undo, |_| Some(text.into()));
        let mut out = text.to_owned();
        for edit in made.edits.iter().flat_map(|(_, edits)| edits).rev() { out.replace_range(edit.range.clone(), &edit.text); }
        out
    }

    fn states(changes: &mut [Change], text: &str) -> Vec<State> {
        check(changes, |_| Some(text.into()));
        changes.iter().map(|c| c.state).collect()
    }

    #[test]
    fn each_place_is_a_change_of_its_own_and_is_applied_and_undone_alone() {
        use State::*;
        let after = CART.replace("qty.to_i", "Integer(qty)").replace("@total = 0\n", "@total = 0\n    @count = 0\n");
        let mut c = between("cart.rb", CART, &after);
        assert_eq!(c.iter().map(|c| (c.line, c.counts(), c.folds())).collect::<Vec<_>>(), [(3, (1, 1), false), (9, (1, 0), false)]);
        assert_eq!(states(&mut c, CART), [Proposed, Proposed]);
        let one = apply(&mut c, &[1], false, CART);
        assert_eq!(one, CART.replace("@total = 0\n", "@total = 0\n    @count = 0\n"));
        assert_eq!(states(&mut c, &one), [Proposed, Applied]);
        let both = apply(&mut c, &[0, 1], false, &one);
        assert_eq!(both, after, "one that is applied already is left alone");
        assert_eq!(states(&mut c, &both), [Applied, Applied]);
        assert_eq!(apply(&mut c, &[0], true, &both), one);
        assert_eq!(states(&mut c, &one), [Undone, Applied]);
        assert_eq!(apply(&mut c, &[0, 1], true, &both), CART);
        assert_eq!(states(&mut c, CART), [Undone, Undone]);
    }

    #[test]
    fn a_change_is_found_after_edits_elsewhere_and_not_where_its_own_lines_were_edited() {
        use State::*;
        let after = CART.replace("qty.to_i", "Integer(qty)");
        let mut c = between("cart.rb", CART, &after);
        let edited = format!("# a note\n# and another\n{}", CART.replace("@total = 0", "@total = nil"));
        assert_eq!(states(&mut c, &edited), [Proposed]);
        assert_eq!(apply(&mut c, &[0], false, &edited), edited.replace("qty.to_i", "Integer(qty)"));
        for (text, undo) in [(CART.replace("qty.to_i", "qty.to_f"), false), (after.replace("(qty)\n", "(qty, 10)\n"), true)] {
            assert_eq!(states(&mut c, &text), [Changed]);
            assert!(edits(&c, &[0], undo, "cart.rb", &text).is_empty());
        }
        check(&mut c, |_| None);
        assert_eq!(c[0].state, Changed, "the file is gone");
    }

    #[test]
    fn places_that_read_the_same_are_told_apart_by_their_lines_or_left_alone() {
        use State::*;
        let block = "  it do\n    run\n  end\n";
        let text = block.repeat(6);
        let nth = |n: usize| { let mut blocks = vec![block.to_owned(); 6]; blocks[n] = block.replace("run", "go"); blocks.concat() };
        let mut c = between("a.rb", &text, &nth(3));
        assert_eq!(states(&mut c, &text), [Proposed]);
        assert_eq!(apply(&mut c, &[0], false, &text), nth(3));
        assert_eq!(states(&mut c, &nth(3)), [Applied]);
        assert_eq!(apply(&mut c, &[0], true, &nth(3)), text);
        // Moved by an edit Lenz knows nothing of, one of six equal places cannot be picked.
        let moved = format!("# a note\n{text}");
        assert_eq!(states(&mut c, &moved), [Changed]);
        assert!(edits(&c, &[0], false, "a.rb", &moved).is_empty());
    }

    #[test]
    fn lines_added_or_removed_at_the_files_start_and_end_are_told_apart() {
        use State::*;
        for (before, after) in [("a\nb\n", "a\nb\nc\nd\n"), ("a\nb\nc\n", "a\n"), ("a\nb\n", "x\na\nb\n"), ("x\na\n", "a\n"), ("", "a\nb\n"), ("a\n", ""), ("a", "a\nb"), ("a\nb", "a")] {
            let mut c = between("a.txt", before, after);
            assert_eq!(c.len(), 1, "{before:?} {after:?}");
            assert_eq!(states(&mut c, before), [Proposed], "{before:?} {after:?}");
            assert_eq!(apply(&mut c, &[0], false, before), after);
            assert_eq!(states(&mut c, after), [Applied], "{before:?} {after:?}");
            assert_eq!(apply(&mut c, &[0], true, after), before);
            assert_eq!(states(&mut c, before), [Undone], "{before:?} {after:?}");
        }
        // Text the user put after added lines stays when they are undone; a half-edited addition is not added twice.
        let mut c = between("a.txt", "a\nb\n", "a\nb\nc\nd\n");
        assert_eq!(states(&mut c, "a\nb\nc\nd\nmine\n"), [Applied]);
        assert_eq!(apply(&mut c, &[0], true, "a\nb\nc\nd\nmine\n"), "a\nb\nmine\n");
        assert_eq!(states(&mut c, "a\nb\nc\nD\n"), [Changed]);
    }

    /// Files of few different lines, so that the same text is in many places.
    #[test]
    fn any_of_the_changes_apply_and_undo_to_exactly_the_text_they_describe() {
        let mut seed = 7u64;
        let mut random = |below: usize| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) as usize % below };
        let (mut seen, mut wrong, mut unsure, mut off) = (0, 0, 0, 0);
        for round in 0..6000 {
            let kinds = 2 + round % 12;
            let line = |n: usize| format!("{}\n", ["end", "", "}", "a", "b", "c", "d", "e", "f", "g", "h", "i", "j"][n]);
            let old: Vec<String> = (0..random(40)).map(|_| line(random(kinds))).collect();
            let mut new = old.clone();
            for _ in 0..1 + random(4) {
                let at = random(new.len() + 1);
                let until = (at + random(3)).min(new.len());
                let with: Vec<String> = (0..random(3)).map(|_| line(random(kinds))).collect();
                new.splice(at..until, with);
            }
            let (before, after) = (old.concat(), new.concat());
            let mut c = between("a", &before, &after);
            if c.is_empty() { continue; }
            let all: Vec<usize> = (0..c.len()).collect();
            seen += 1;
            let mut bad = |why: &str| { wrong += 1; if wrong < 6 { eprintln!("{why}\n  {before:?}\n  {after:?}"); } };
            if apply(&mut c, &all, false, &before) != after { bad("all applied"); continue; }
            if apply(&mut c, &all, true, &after) != before { bad("all undone"); continue; }
            let mut c = between("a", &before, &after);
            let some: Vec<usize> = all.iter().copied().filter(|_| random(2) == 0).collect();
            let part = apply(&mut c, &some, false, &before);
            let want: Vec<State> = all.iter().map(|n| if some.contains(n) { State::Applied } else { State::Proposed }).collect();
            if states(&mut c, &part) != want { bad("some applied"); continue; }
            // Moved by lines Lenz knows nothing of: found or left alone, never put elsewhere.
            let moved = format!("note\n{part}");
            check(&mut c, |_| Some(moved.as_str().into()));
            let (found, lost): (Vec<usize>, Vec<usize>) = some.iter().partition(|n| c[**n].state == State::Applied);
            let undone = apply(&mut c, &found, true, &moved);
            if undone != format!("note\n{}", apply(&mut between("a", &before, &after), &lost, false, &before)) { off += 1; }
            unsure += lost.len();
        }
        assert!(wrong == 0 && seen > 5000 && unsure < seen / 20, "{seen} rounds, {wrong} wrong, {unsure} left alone once moved");
        assert!(off <= 1, "{off}: only within a run of equal lines");
    }

    #[test]
    fn changes_close_together_are_one_and_a_long_one_starts_folded() {
        let c = between("a.txt", "a\nb\nc\nd\ne\nf\ng\n", "A\nb\nc\nD\ne\nf\ng\n");
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].lines.iter().map(|(side, text)| (*side, text.trim_end())).collect::<Vec<_>>(),
            [(Side::Old, "a"), (Side::New, "A"), (Side::Both, "b"), (Side::Both, "c"), (Side::Old, "d"), (Side::New, "D")]);
        assert!(c[0].folds() && c[0].shows_lines());
        assert_eq!(between("a.txt", "a\nb\nc\nd\ne\n", "A\nb\nc\nd\nE\n").len(), 2);
        let long: String = (0..20).map(|n| format!("{n}\n")).collect();
        let mut c = between("a.txt", "a\n", &format!("a\n{long}"));
        assert!(c[0].folds() && !c[0].shows_lines());
        c[0].open = Some(true);
        assert!(c[0].shows_lines());
        let kept: Change = serde_json::from_str(&serde_json::to_string(&c[0]).unwrap()).unwrap();
        assert_eq!(kept, Change { open: None, ..c[0].clone() });
        let mut c = between("lib/a.txt", "a\nb\nc\nd\ne\nf\n", "A\nb\nc\nd\ne\nF\n");
        let made = make(&mut c, &[0], false, |_| Some("# note\na\nb\nc\nd\ne\nf\n".into()));
        assert_eq!((made.count, made.lost, c[0].place(&c)), (1, 0, "a.txt:2".into()));
        assert_eq!(fate(&c).unwrap(), "What became of the changes you proposed last. In the project now: lib/a.txt:2. Not applied: lib/a.txt:7.");
        assert_eq!(fate(&[]), None);
    }
}
