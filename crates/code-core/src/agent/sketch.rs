//! What a Sketch shows, the same in both adapters: the Case picker (Cases Lenz proposes from the parameters' types,
//! the branches on them and what callers pass, plus one the user types), each Case's run and checked Sketch, the
//! selected line and its Origins, the unit's faded lines (proven by Lenz or proposed by the model, kept apart), and
//! Compare, two Cases' Sketches diffed by the Lenz engine. Adapters draw it; only the session changes it. A class (or
//! module, or Bash file) is Sketched the same way for one state: its fields stand for the parameters and the
//! constants its code assigns them for the callers ([`Scope::Class`]).
use std::collections::{HashMap, HashSet};

use lenz_agent::result::sketch::{Freshness, Sketch};
use lenz_agent::result::{Anchor, Fresh, Lines};
pub use lenz_agent::result::sketch::{Case, FadeBy};
pub use lenz_agent::result::Support;
use lenz_content::field_edit;
use lenz_content::highlight::cases::{Branch, Test, Typed, Unit, Value};

use super::canvas::{LineSpans, Paints, one_row};
use super::chat::rows::visible;
use super::lineage::panel::Waiting;
pub use super::lineage::{Origin, Status, MAX_LOG};

pub mod page;

/// Values a parameter is proposed with, at most.
const PER_PARAMETER: usize = 8;
/// Proposals the picker lists, at most.
const MAX_PROPOSALS: usize = 24;

/// What a Sketch retells: one method for a Case, or a whole class (a module, a Bash file) for one state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Method,
    Class,
}

impl Scope {
    /// What a Case is called: `Case`, or `State` for a class.
    pub fn case_word(self) -> &'static str {
        match self {
            Scope::Method => "Case",
            Scope::Class => "State",
        }
    }

    /// The command that sketches another Case of the same kind.
    pub fn command(self) -> crate::session::CommandId {
        match self {
            Scope::Method => crate::session::CommandId::SketchCase,
            Scope::Class => crate::session::CommandId::SketchClass,
        }
    }
}

/// A Case Lenz proposes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub case: Case,
    /// Calls that pass this value (or leave it to its default).
    pub callers: usize,
    /// The declaration lists it (a boolean, an enum variant, a literal type) or a branch tests it.
    pub declared: bool,
}

impl Proposal {
    /// As the picker lists it: `speed = Speed.EXPRESS · 5 callers`, `debug = true · no caller passes it`.
    pub fn label(&self) -> String { self.label_in(Scope::Method) }

    /// Who passes the value: `5 callers`, `no caller passes it`; for a class the places that assign it (`2 writes`,
    /// `never written`). Empty for a value nothing declares and nothing passes.
    pub fn note(&self, scope: Scope) -> String {
        match (scope, self.callers, self.declared) {
            (_, 0, false) => String::new(),
            (Scope::Method, 0, true) => "no caller passes it".to_owned(),
            (Scope::Method, 1, _) => "1 caller".to_owned(),
            (Scope::Method, n, _) => format!("{n} callers"),
            (Scope::Class, 0, true) => "never written".to_owned(),
            (Scope::Class, 1, _) => "1 write".to_owned(),
            (Scope::Class, n, _) => format!("{n} writes"),
        }
    }

    /// As the picker lists it for `scope`: a class's Cases count the places that assign the value
    /// (`status = :paid · 2 writes`, `status = :lost · never written`).
    pub fn label_in(&self, scope: Scope) -> String {
        let note = self.note(scope);
        let note = if note.is_empty() { note } else { format!(" · {note}") };
        format!("{} = {}{note}", self.case.subject, self.case.value)
    }
}

/// What the call sites say, for proposals: each call's parameter and argument texts.
#[derive(Clone, Debug, Default)]
pub struct Calls {
    pub calls: Vec<Vec<(String, String)>>,
    /// References Lenz did not read.
    pub unread: usize,
}

/// The Case picker, from Sketch for Case… or Compare Cases… until a Case is chosen.
#[derive(Clone, Debug)]
pub struct Picker {
    pub request: u64,
    /// The method: its file, lines and name.
    pub unit: Anchor,
    /// Its name, for titles.
    pub label: String,
    /// Its parameters, for a typed Case without a subject.
    pub subjects: Vec<String>,
    pub proposals: Vec<Proposal>,
    /// Lenz is still reading the parameters and call sites.
    pub loading: bool,
    /// What the proposals rest on, or why there are none: `12 calls read · 3 references not read`.
    pub note: Option<String>,
    /// The selected row: a proposal, or [`Picker::typed_row`] for the typed Case.
    pub selected: usize,
    /// The typed Case: `speed = Speed.SLOW`, or a value for the first parameter.
    pub typed: String,
    pub cursor: field_edit::Cursor,
    /// Picks the second Case of a Compare.
    pub compare: bool,
    /// A method's Cases, or a class's states.
    pub scope: Scope,
}

/// Why a typed Case cannot be asked.
pub const NO_CASE: &str = "Type a Case: a value, or subject = value";

impl Picker {
    pub fn new(request: u64, unit: Anchor, label: String, compare: bool) -> Picker {
        Picker { request, unit, label, subjects: Vec::new(), proposals: Vec::new(), loading: true, note: None, selected: 0, typed: String::new(),
            cursor: field_edit::Cursor::default(), compare, scope: Scope::Method }
    }

    /// The typed Case's row, after the proposals.
    pub fn typed_row(&self) -> usize { self.proposals.len() }

    /// The picker's title: `Sketch cost for Case…`, `Compare cost with Case…`, `Sketch Order for State…`.
    pub fn title(&self) -> String {
        let word = self.scope.case_word();
        if self.compare { format!("Compare {} with {word}…", self.label) } else { format!("Sketch {} for {word}…", self.label) }
    }

    /// The typed Case: `subject = value`, or a value for the first parameter.
    pub fn typed_case(&self) -> Result<Case, &'static str> {
        let text = self.typed.trim();
        if text.is_empty() { return Err(NO_CASE); }
        let split = text.find('=').filter(|&at| !text.get(at..).is_some_and(|t| t.starts_with("==")) && at > 0);
        let (subject, value) = match split {
            Some(at) => (text.get(..at).unwrap_or_default().trim().to_owned(), text.get(at + 1..).unwrap_or_default().trim().to_owned()),
            None => (self.subjects.first().cloned().unwrap_or_else(|| self.label.clone()), text.to_owned()),
        };
        if subject.is_empty() || value.is_empty() { return Err(NO_CASE); }
        Ok(Case { subject, value })
    }

    /// The Case the selected row asks.
    pub fn chosen(&self) -> Result<Case, &'static str> {
        match self.proposals.get(self.selected) {
            Some(proposal) => Ok(proposal.case.clone()),
            None => self.typed_case(),
        }
    }
}

/// One Case's run and what it showed.
#[derive(Clone, Debug)]
pub struct Run {
    /// The run's identity: work for an older request is dropped.
    pub request: u64,
    pub case: Case,
    pub status: Status,
    /// What the run reported, oldest first, at most [`MAX_LOG`].
    pub log: Vec<String>,
    /// What it does now and for how long, while it runs.
    pub wait: super::wait::Wait,
    /// How the run ended and what it used.
    pub report: Option<String>,
    pub sketch: Option<Sketch>,
    pub origin: Option<Origin>,
    /// Which lines edits have made stale, as last checked.
    pub fresh: Option<Freshness>,
    /// The unit's lines Lenz proved cannot run for the Case, from branches on its subject.
    pub proven: Vec<Lines>,
}

impl Run {
    pub fn new(request: u64, case: Case) -> Run {
        Run { request, case, status: Status::Preparing, log: Vec::new(), wait: Default::default(), report: None, sketch: None, origin: None, fresh: None, proven: Vec::new() }
    }

    /// Takes in what the run reported: a finished step is kept as a line.
    pub fn progress(&mut self, p: &lenz_agent::run::Progress) {
        self.wait.saw(p);
        if let Some(step) = p.step() { self.note(step); }
    }

    pub fn note(&mut self, line: String) {
        if self.log.len() == MAX_LOG { self.log.remove(0); }
        self.log.push(line);
    }

    /// The status line: `Asking claude…`, `6 lines · 4 of 12 faded · from the cache`, the failure.
    pub fn status_text(&self) -> String {
        match &self.status {
            Status::Preparing | Status::Asking { .. } => self.wait.line(&self.status).unwrap_or_default(),
            Status::Confirming => "Waiting for the confirmation".into(),
            Status::Done => {
                let Some(sketch) = &self.sketch else { return "No Sketch".into() };
                let lines = if sketch.lines.len() == 1 { "1 line".to_owned() } else { format!("{} lines", sketch.lines.len()) };
                let faded = self.faded_lines(&sketch.unit.anchor).len();
                let claimed = sketch.lines.iter().filter(|l| l.support == Support::Claimed).count();
                let mut text = format!("{lines} · {faded} of {} do not run", sketch.summary.unit);
                if claimed > 0 { text.push_str(&format!(" · {claimed} claimed")); }
                if self.origin.as_ref().is_some_and(|o| o.cached) { text.push_str(" · from the cache"); }
                if self.stale_lines() > 0 { text.push_str(" · the code changed since"); }
                text
            }
            Status::Failed(why) => why.clone(),
            Status::Cancelled => "Cancelled".into(),
        }
    }

    /// The Sketch's lines whose Origins edits have changed.
    pub fn stale_lines(&self) -> usize { self.fresh.as_ref().map_or(0, |f| f.lines.iter().filter(|l| **l == Fresh::Stale).count()) }

    /// Each faded line of the unit (counted from 1) and who faded it, in order; a line Lenz proved is never also
    /// shown as the model's.
    pub fn faded_lines(&self, unit: &Anchor) -> Vec<(u32, FadeBy)> {
        let mut out: Vec<(u32, FadeBy)> = Vec::new();
        let within = |n: u32| unit.start <= n && n <= unit.end;
        let retold = |n: u32| self.sketch.as_ref().is_some_and(|s| s.lines.iter().flat_map(|l| &l.origins).any(|o| o.anchor.start <= n && n <= o.anchor.end));
        for lines in &self.proven {
            out.extend((lines.start..=lines.end).filter(|n| within(*n) && !retold(*n)).map(|n| (n, FadeBy::Proven)));
        }
        for fade in self.sketch.iter().flat_map(|s| &s.faded) {
            out.extend((fade.lines.start..=fade.lines.end).filter(|n| within(*n)).map(|n| (n, fade.by)));
        }
        out.sort_by_key(|(n, by)| (*n, *by != FadeBy::Proven));
        out.dedup_by_key(|(n, _)| *n);
        out
    }
}

/// Two Cases' Sketches lined up by the Lenz engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparison {
    /// The Change Blocks between the first Sketch's lines (left) and the second's (right).
    pub blocks: Vec<lenz_engine::ChangeBlock>,
    /// Lines both Sketches share (left index, right index) whose values differ.
    pub differing: Vec<(usize, usize)>,
}

/// A row of a Comparison, in order: a line both share, or one only one Case has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Shared { left: usize, right: usize, values_differ: bool },
    Left(usize),
    Right(usize),
}

impl Comparison {
    /// The rows side by side: shared lines, and each Change Block's left lines then its right lines.
    pub fn rows(&self, left: usize, right: usize) -> Vec<Row> {
        let mut out = Vec::new();
        let (mut l, mut r) = (0usize, 0usize);
        let shared = |out: &mut Vec<Row>, l: &mut usize, r: &mut usize, until: (usize, usize)| {
            while *l < until.0 && *r < until.1 {
                out.push(Row::Shared { left: *l, right: *r, values_differ: self.differing.contains(&(*l, *r)) });
                *l += 1;
                *r += 1;
            }
        };
        for block in &self.blocks {
            shared(&mut out, &mut l, &mut r, (block.left.start as usize, block.right.start as usize));
            out.extend((block.left.start as usize..block.left.end as usize).map(Row::Left));
            out.extend((block.right.start as usize..block.right.end as usize).map(Row::Right));
            (l, r) = (block.left.end as usize, block.right.end as usize);
        }
        shared(&mut out, &mut l, &mut r, (left, right));
        out
    }
}

/// Lines up two Sketches by their text, ignoring spacing at the ends, and marks shared lines whose values differ.
pub fn compare(left: &Sketch, right: &Sketch) -> Comparison {
    let texts = |s: &Sketch| s.lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>();
    let (a, b) = (texts(left), texts(right));
    let (a, b): (Vec<&str>, Vec<&str>) = (a.iter().map(String::as_str).collect(), b.iter().map(String::as_str).collect());
    let options = lenz_engine::Options { whitespace: lenz_engine::WhitespaceMode::Trim, ..lenz_engine::Options::default() };
    let blocks = lenz_engine::compare_lines(&a, &b, &options);
    let mut differing = Vec::new();
    let (mut l, mut r) = (0usize, 0usize);
    let mut check = |l: usize, r: usize| {
        let value = |s: &Sketch, i: usize| s.lines.get(i).and_then(|line| line.value.as_ref()).map(|v| v.text.clone());
        if value(left, l) != value(right, r) { differing.push((l, r)); }
    };
    for block in &blocks {
        while l < block.left.start as usize && r < block.right.start as usize { check(l, r); l += 1; r += 1; }
        (l, r) = (block.left.end as usize, block.right.end as usize);
    }
    while l < a.len() && r < b.len() { check(l, r); l += 1; r += 1; }
    Comparison { blocks, differing }
}

/// The Cases Lenz proposes for a view's unit, read while the view is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cases {
    pub proposals: Vec<Proposal>,
    /// The unit's parameters (a class's fields), for a typed Case without a subject.
    pub subjects: Vec<String>,
    /// Lenz is still reading the parameters and call sites.
    pub loading: bool,
    /// What the proposals rest on, or why there are none.
    pub note: Option<String>,
    /// The read's identity: a report for an older one is dropped.
    pub request: u64,
}

/// What a press on a chip of the panel's strip asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    /// Proposal `i`: the Case to show or, while comparing, the second Case.
    Case(usize),
    /// Type a Case that is not proposed.
    Other,
    /// Compare with another Case, or go back to one.
    Compare,
}

/// How a chip reads; adapters pick the colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipState {
    Plain,
    /// The Case the Sketch retells, or the one it is compared with.
    Shown,
    /// The Case another one is compared with.
    First,
    /// A press would do nothing yet: Compare before a Sketch is shown.
    Off,
}

/// A chip of the strip: a proposed Case with who passes it, `Other…`, `Compare`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub label: String,
    /// `3 callers`, `never written`; empty for the controls.
    pub note: String,
    pub state: ChipState,
    pub pick: Pick,
}

impl Chip {
    /// The chip's text in one line: `:express · 3 callers`.
    pub fn text(&self) -> String { if self.note.is_empty() { self.label.clone() } else { format!("{} · {}", self.label, self.note) } }
}

/// The strip under the panel's title: what the chips choose, then the chips.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Strip {
    /// `speed =`, `Case`, or what Lenz is reading.
    pub lead: String,
    pub chips: Vec<Chip>,
}

/// A line of the unit, as the file has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OriginalLine {
    /// Its line in the file, from 1.
    pub number: u32,
    /// Its text, tabs as spaces.
    pub text: String,
    /// It cannot run for the Case, and who says so.
    pub fade: Option<FadeBy>,
    /// The selected Sketch line came from it.
    pub lit: bool,
}

/// A line that runs, as it shows: on one row, with its indentation.
pub fn retold_text(text: &str) -> String { visible(text.trim_end()).replace(['\n', '\t'], " ") }

/// One Sketch for Case… and its Compare, while open.
#[derive(Clone, Debug)]
pub struct SketchView {
    /// The view's identity while it is open, whichever Case it shows: the chat keeps one card for it.
    pub id: u64,
    /// The chat's conversation it was opened in: see [`super::lineage::LineageView::conversation`].
    pub conversation: u64,
    /// The method: its file, lines and name.
    pub unit: Anchor,
    pub label: String,
    /// The Cases proposed for the unit, as the strip's chips.
    pub cases: Cases,
    /// The chips pick the Case to compare with.
    pub comparing: bool,
    /// The chip the keys are on; `None`: they are in the list.
    pub chip: Option<usize>,
    /// The first Case's run, then the compared Case's. None until a Case is picked.
    pub runs: Vec<Run>,
    /// A method for a Case, or a class for a state.
    pub scope: Scope,
    /// The unit's lines as last read; none when its file cannot be read.
    pub original: Option<Vec<String>>,
    /// The selected Sketch line: which run and which line. Its Origins are highlighted in the code.
    pub selected: Option<(usize, usize)>,
    /// Both runs' Sketches lined up, once both are shown.
    pub comparison: Option<Comparison>,
    /// The unit's open document as the selection and freshness were last checked.
    pub(crate) seen: Option<crate::text::SnapshotKey>,
    /// The stretches opened or closed by hand, by their first line.
    pub(crate) folds: HashSet<u32>,
    pub(crate) paints: Paints,
    /// The colours may not be those of what shows.
    pub(crate) wants: bool,
    /// The colours of the unit's lines, and by run of the lines that run.
    pub(crate) spans: Vec<LineSpans>,
    pub(crate) retold: Vec<Vec<LineSpans>>,
    pub(crate) generation: u64,
}

/// Lines in a row that do not run in any shown Case, or that a class's State does not touch: one row opens and closes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub lines: Lines,
    /// Who says they do not run; none: the State does not touch them.
    pub by: Option<FadeBy>,
    pub open: bool,
}

impl Stretch {
    /// What its row says.
    pub fn text(&self) -> String {
        let what = match self.by { Some(FadeBy::Proven) => "cannot run, proven by Lenz", Some(FadeBy::Model) => "left out, says the Agent", None => "are not touched for this State" };
        format!("Lines {}–{} {what}", self.lines.start, self.lines.end)
    }
}

/// The least lines a stretch has: that do not run, and that a State does not touch.
const STRETCH: u32 = 3;
const UNTOUCHED: u32 = 8;

impl SketchView {
    pub fn new(unit: Anchor, label: String, run: Run) -> SketchView { SketchView { runs: vec![run], ..SketchView::chooser(unit, label, Scope::Method) } }

    /// A view that shows the unit and its Cases, before one is picked.
    pub fn chooser(unit: Anchor, label: String, scope: Scope) -> SketchView {
        SketchView { id: 0, conversation: 0, unit, label, cases: Cases::default(), comparing: false, chip: None, runs: Vec::new(), scope, original: None, selected: None, comparison: None, seen: None,
            folds: HashSet::new(), paints: Paints::default(), wants: true, spans: Vec::new(), retold: Vec::new(), generation: 0 }
    }

    /// Grows whenever the session may have changed the view, so that its layout can be kept.
    pub fn generation(&self) -> u64 { self.generation }
    pub(crate) fn touch(&mut self) { self.generation += 1; }

    /// Takes the colours of the unit's lines and of the lines that run; false when they are the same. Until a worker has
    /// coloured a text again it keeps the colours it had, where it reads the same.
    pub(crate) fn paint(&mut self, spans: Vec<LineSpans>, retold: Vec<Vec<LineSpans>>) -> bool {
        self.wants = false;
        if self.spans == spans && self.retold == retold { return false; }
        (self.spans, self.retold) = (spans, retold);
        true
    }

    /// The colours of line `number` of the file, and of line `line` of run `run`.
    pub fn spans(&self, number: u32) -> &[(std::ops::Range<usize>, lenz_content::highlight::Capture)] { number.checked_sub(self.unit.start).and_then(|i| self.spans.get(i as usize)).map_or(&[], Vec::as_slice) }
    pub fn retold(&self, run: usize, line: usize) -> &[(std::ops::Range<usize>, lenz_content::highlight::Capture)] { self.retold.get(run).and_then(|r| r.get(line)).map_or(&[], Vec::as_slice) }

    /// The unit's lines as last read: each with its fade for every shown Case and whether the selected line came from it.
    pub fn code(&self) -> Vec<OriginalLine> {
        let (faded, origins) = (self.left_out(), self.origins());
        (self.unit.start..=self.unit.end).zip(self.original.iter().flatten()).map(|(number, text)| {
            let fade = faded.binary_search_by_key(&number, |(n, _)| *n).ok().and_then(|i| faded.get(i)).map(|(_, by)| *by);
            OriginalLine { number, text: visible(text).into_owned(), fade, lit: origins.iter().any(|l| l.start <= number && number <= l.end) }
        }).collect()
    }

    /// The lines that run in none of the shown Cases; Lenz proved it only where it did for each of them.
    fn left_out(&self) -> Vec<(u32, FadeBy)> {
        let mut runs = self.runs.iter().filter(|r| r.sketch.is_some()).map(|r| r.faded_lines(&self.unit));
        let first = runs.next().unwrap_or_default();
        runs.fold(first, |kept, run| kept.into_iter().filter_map(|(n, by)| {
            let (_, other) = run.get(run.binary_search_by_key(&n, |(n, _)| *n).ok()?)?;
            Some((n, if *other == FadeBy::Proven { by } else { *other }))
        }).collect())
    }

    /// The stretches of the unit, in order. Those Lenz proved and those a State does not touch start closed; what only the
    /// Agent leaves out stays in sight.
    pub fn stretches(&self) -> Vec<Stretch> {
        if self.runs.iter().all(|r| r.sketch.is_none()) { return Vec::new(); }
        let mut out: Vec<Stretch> = Vec::new();
        let faded = self.left_out();
        let mut add = |number: u32, by: Option<FadeBy>| match out.last_mut().filter(|s| s.lines.end + 1 == number && s.by == by) {
            Some(last) => last.lines.end = number,
            None => out.push(Stretch { lines: Lines { start: number, end: number }, by, open: false }),
        };
        if self.scope == Scope::Class {
            let used = |n: u32| self.runs.iter().flat_map(|r| &r.sketch).flat_map(|s| s.lines.iter().flat_map(|l| l.origins.iter().map(|o| (o.anchor.start, o.anchor.end))).chain(s.faded.iter().map(|f| (f.lines.start, f.lines.end)))).any(|(a, b)| a <= n && n <= b)
                || self.runs.iter().flat_map(|r| &r.proven).any(|l| l.start <= n && n <= l.end);
            let mut faded = faded.iter().peekable();
            for n in self.unit.start..=self.unit.end {
                if let Some((_, by)) = faded.next_if(|(at, _)| *at == n) { add(n, Some(*by)); } else if !used(n) { add(n, None); }
            }
        } else {
            for (n, by) in faded { add(n, Some(by)); }
        }
        out.retain_mut(|s| {
            s.open = (s.by == Some(FadeBy::Model)) != self.folds.contains(&s.lines.start);
            s.lines.end + 1 - s.lines.start >= if s.by.is_some() { STRETCH } else { UNTOUCHED }
        });
        out
    }

    /// Opens or closes the stretch that starts at `line`, or all: closes them while any is open. False when there is none.
    pub(crate) fn fold(&mut self, line: Option<u32>) -> bool {
        let stretches = self.stretches();
        let open = stretches.iter().any(|s| s.open);
        let turn: Vec<u32> = stretches.iter().filter(|s| line.map_or(s.open == open, |line| line == s.lines.start)).map(|s| s.lines.start).collect();
        for start in &turn { if !self.folds.remove(start) { self.folds.insert(*start); } }
        !turn.is_empty()
    }

    /// What its page is titled, whatever the Case: `Sketch of cost`.
    pub fn heading(&self) -> String { format!("Sketch of {}", self.label) }

    /// How the Case asked last goes, or why it has no Sketch. None when every Case has one, and before one is picked.
    pub fn waiting(&self) -> Option<Waiting> {
        let run = self.runs.iter().find(|r| r.sketch.is_none())?;
        let live = run.wait.line(&run.status).is_some();
        Some(Waiting { status: one_row(&run.status_text()), meter: live.then(|| run.wait.meter(std::time::Instant::now())), failed: matches!(run.status, Status::Failed(_)),
            notes: run.log.iter().chain(run.report.as_ref()).filter(|note| **note != run.status_text()).map(|note| one_row(note)).collect() })
    }

    /// Which line of the list the user is on, of how many.
    pub fn counted(&self) -> Option<String> {
        let rows = self.list();
        match self.selected_row(&rows) { Some(at) => Some(format!("Line {} of {}", at + 1, rows.len())), None => (!rows.is_empty()).then(|| format!("{} lines", rows.len())) }
    }

    /// How much of the method runs for the Case, or how far the two Cases of a Compare agree.
    pub fn summary(&self) -> String {
        if self.comparison.is_none() { return self.runs.first().map(Run::status_text).unwrap_or_default(); }
        let rows = self.list();
        let shared = rows.iter().filter(|r| r.left.is_some() && r.right.is_some()).count();
        format!("{shared} shared · {} differ", rows.len() - shared)
    }

    /// Since when the Case asked last is worked on.
    pub fn since(&self) -> std::time::Instant { self.runs.iter().find(|r| r.sketch.is_none()).map_or_else(std::time::Instant::now, |r| r.wait.since()) }

    /// Its tab's title: `Sketch: cost`.
    pub fn tab_title(&self) -> String { format!("Sketch: {}", super::chat::rows::visible(&self.label)) }

    /// The panel's title: `cost for speed = Speed.EXPRESS`, `cost: speed = A vs speed = B`.
    pub fn title(&self) -> String {
        let case = |r: &Run| format!("{} = {}", r.case.subject, r.case.value);
        match self.runs.as_slice() {
            [one] => format!("{} for {}", self.label, case(one)),
            [one, two, ..] => format!("{}: {} vs {}", self.label, case(one), case(two)),
            [] => self.heading(),
        }
    }

    /// What the panel is: said beside its title.
    pub const ASIDE: &'static str = "Rewritten for reading: the file is as it was.";

    /// What stands where the lines will, before a Case is picked.
    pub fn pick_hint(&self) -> String {
        let (word, what) = match self.scope { Scope::Method => ("Case", "method"), Scope::Class => ("State", "class") };
        format!("Pick a {word} above: the {what} is retold for that {word} only.")
    }

    /// The strip's chips: each proposed Case, `Other…` to type one, and `Compare` (`One Case` while comparing). While
    /// comparing the first Case is the first chip, which shows it alone again, and the others pick the second.
    pub fn strip(&self) -> Strip {
        let word = self.scope.case_word();
        let case = |c: &Case| format!("{} = {}", c.subject, c.value);
        let first = self.runs.first().map(|r| &r.case);
        let second = self.runs.get(1).map(|r| &r.case);
        let shown = if self.comparing { second } else { first };
        let proposals: Vec<(usize, &Proposal)> = self.cases.proposals.iter().enumerate().filter(|(_, p)| !(self.comparing && Some(&p.case) == first)).collect();
        // One subject: it leads and the chips are its values.
        let subject = proposals.first().map(|(_, p)| p.case.subject.as_str()).filter(|s| proposals.iter().all(|(_, p)| p.case.subject == *s));
        let lead = match (self.comparing, first) {
            (true, Some(first)) => if subject.is_none_or(|s| s == first.subject) { format!("{} =", first.subject) } else { word.to_owned() },
            _ if proposals.is_empty() && self.cases.loading => match self.scope {
                Scope::Method => "Reading the parameters and the callers…".to_owned(),
                Scope::Class => "Reading the fields and where they are set…".to_owned(),
            },
            _ if proposals.is_empty() => match &self.cases.note {
                Some(note) => format!("No {word} proposed ({note})"),
                None => format!("No {word} proposed"),
            },
            _ => subject.map_or_else(|| word.to_owned(), |s| format!("{s} =")),
        };
        let first = first.filter(|_| self.comparing);
        let within = subject.or(first.map(|f| f.subject.as_str())).filter(|s| first.is_none_or(|f| f.subject == *s));
        let mut chips: Vec<Chip> = first.map(|f| Chip { label: if within.is_some() { f.value.clone() } else { case(f) }, note: String::new(), state: ChipState::First, pick: Pick::Compare }).into_iter().chain(proposals.iter().map(|(i, p)| Chip {
            label: if within.is_some() { p.case.value.clone() } else { case(&p.case) },
            note: p.note(self.scope),
            state: if Some(&p.case) == shown { ChipState::Shown } else { ChipState::Plain },
            pick: Pick::Case(*i),
        })).collect();
        // A typed Case is shown too, though nothing proposed it.
        if let Some(typed) = shown.filter(|c| !self.cases.proposals.iter().any(|p| p.case == **c)) {
            chips.push(Chip { label: if within == Some(typed.subject.as_str()) { typed.value.clone() } else { case(typed) }, note: "typed".into(), state: ChipState::Shown, pick: Pick::Other });
        }
        chips.push(Chip { label: "Other…".into(), note: String::new(), state: ChipState::Plain, pick: Pick::Other });
        let can_compare = self.comparing || self.runs.len() > 1 || (self.runs.first().is_some_and(|r| r.sketch.is_some()) && !self.running());
        let label = if self.comparing || self.runs.len() > 1 { if self.scope == Scope::Class { "One State" } else { "One Case" } } else { "Compare" };
        chips.push(Chip { label: label.into(), note: String::new(), state: if can_compare { ChipState::Plain } else { ChipState::Off }, pick: Pick::Compare });
        Strip { lead, chips }
    }

    /// The run a request belongs to.
    pub fn run_of(&mut self, request: u64) -> Option<&mut Run> { self.runs.iter_mut().find(|r| r.request == request) }

    /// The first run Lenz or an Agent works on.
    pub fn working(&self) -> Option<&Run> { self.runs.iter().find(|r| r.status.works()) }

    /// Whether any run is working.
    pub fn running(&self) -> bool { self.runs.iter().any(|r| r.status.running()) }

    /// Lines both Sketches up once both are shown.
    pub fn compare(&mut self) {
        self.comparison = match self.runs.as_slice() {
            [a, b] => a.sketch.as_ref().zip(b.sketch.as_ref()).map(|(a, b)| compare(a, b)),
            _ => None,
        };
    }

    /// Selects line `line` of run `run`'s Sketch; false when it has no such line.
    pub fn select(&mut self, run: usize, line: usize) -> bool {
        let exists = self.runs.get(run).and_then(|r| r.sketch.as_ref()).is_some_and(|s| line < s.lines.len());
        if exists { self.selected = Some((run, line)); }
        exists
    }

    /// The selected line's Origins, as lines of the unit's file.
    pub fn origins(&self) -> Vec<Lines> {
        let Some((run, line)) = self.selected else { return Vec::new() };
        let Some(line) = self.runs.get(run).and_then(|r| r.sketch.as_ref()).and_then(|s| s.lines.get(line)) else { return Vec::new() };
        line.origins.iter().map(|o| Lines { start: o.anchor.start, end: o.anchor.end }).collect()
    }

    /// The faded lines the editor shows: the selected run's, else the first run's.
    pub fn faded_lines(&self) -> Vec<(u32, FadeBy)> {
        let run = self.selected.map_or(0, |(r, _)| r);
        self.runs.get(run).or(self.runs.first()).map(|r| r.faded_lines(&self.unit)).unwrap_or_default()
    }
}

/// A faded line's gutter mark: `×` Lenz proved it cannot run for the Case, `~` the Agent says it does not.
pub fn fade_mark(by: FadeBy) -> &'static str {
    match by {
        FadeBy::Proven => "×",
        FadeBy::Model => "~",
    }
}

/// A Sketch line as the panel shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub run: usize,
    pub line: usize,
    pub text: String,
    pub value: Option<String>,
    /// The Origins as lines of the file: `L4–5, L7`.
    pub origins: String,
    /// Kept from a last attempt without checked Origins.
    pub claimed: bool,
    /// An edit changed its Origins since it was asked.
    pub stale: bool,
}

/// A row of the panel's list: one Case's line or, in a Compare, a line both share (side by side) or one only one
/// Case has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListRow {
    pub left: Option<Cell>,
    pub right: Option<Cell>,
    /// A line both share whose values differ.
    pub differs: bool,
    /// The row lines up two Cases.
    pub compare: bool,
}

impl ListRow {
    /// The cell a key or a click on the row selects: the left one, else the right one.
    pub fn first(&self) -> Option<&Cell> { self.left.as_ref().or(self.right.as_ref()) }

    /// Whether the row holds the selected line.
    pub fn holds(&self, selected: Option<(usize, usize)>) -> bool {
        [&self.left, &self.right].into_iter().flatten().any(|c| Some((c.run, c.line)) == selected)
    }

}

impl SketchView {
    /// The panel's list: the first Case's lines or, once both Sketches of a Compare are shown, the lines both share
    /// side by side and those only one has.
    pub fn list(&self) -> Vec<ListRow> {
        let cell = |run: usize, line: usize| self.cell(run, line);
        let lines = |run: usize| self.runs.get(run).and_then(|r| r.sketch.as_ref()).map_or(0, |s| s.lines.len());
        match &self.comparison {
            Some(comparison) => comparison.rows(lines(0), lines(1)).into_iter().map(|row| match row {
                Row::Shared { left, right, values_differ } => ListRow { left: cell(0, left), right: cell(1, right), differs: values_differ, compare: true },
                Row::Left(line) => ListRow { left: cell(0, line), right: None, differs: false, compare: true },
                Row::Right(line) => ListRow { left: None, right: cell(1, line), differs: false, compare: true },
            }).collect(),
            None => (0..lines(0)).map(|line| ListRow { left: cell(0, line), right: None, differs: false, compare: false }).collect(),
        }
    }

    /// The Sketch in words, for a question asked after it: the method, then each answered Case's lines. None before
    /// there is an answer.
    pub fn told(&self) -> Option<String> {
        let one_line = |text: &str| crate::agent::chat::rows::visible(text.trim()).replace(['\n', '\t'], " ");
        let mut out = format!("Sketch: {} (lines {}–{} of {})", one_line(&self.title()), self.unit.start, self.unit.end, self.unit.file);
        let before = out.len();
        for (at, run) in self.runs.iter().enumerate() {
            let Some(sketch) = &run.sketch else { continue };
            let faded: Vec<String> = run.faded_lines(&sketch.unit.anchor).iter().map(|(line, _)| line.to_string()).collect();
            let skips = if faded.is_empty() { String::new() } else { format!(", where lines {} do not run", faded.join(", ")) };
            out.push_str(&format!("\nFor {} = {}{skips}:", one_line(&run.case.subject), one_line(&run.case.value)));
            for cell in (0..sketch.lines.len()).filter_map(|line| self.cell(at, line)) {
                let value = cell.value.as_ref().map_or_else(String::new, |v| format!("  = {v}"));
                let from = if cell.origins.is_empty() { String::new() } else { format!("  ← {}", cell.origins) };
                let note = if cell.stale { " (its code changed since)" } else if cell.claimed { " (claimed)" } else { "" };
                out.push_str(&format!("\n{}. {}{note}", cell.line + 1, one_line(&format!("{}{value}{from}", cell.text))));
            }
        }
        (out.len() > before).then_some(out)
    }

    fn cell(&self, run: usize, line: usize) -> Option<Cell> {
        let r = self.runs.get(run)?;
        let l = r.sketch.as_ref()?.lines.get(line)?;
        let origins = l.origins.iter().map(|o| if o.anchor.start == o.anchor.end { format!("L{}", o.anchor.start) } else { format!("L{}–{}", o.anchor.start, o.anchor.end) });
        Some(Cell { run, line, text: l.text.clone(), value: l.value.as_ref().map(|v| v.text.clone()), origins: origins.collect::<Vec<_>>().join(", "),
            claimed: l.support == Support::Claimed, stale: r.fresh.as_ref().and_then(|f| f.lines.get(line)) == Some(&Fresh::Stale) })
    }

    /// The command that selects row `at` of the list: its `right` cell where it has one, else the other.
    pub fn select_row(&self, rows: &[ListRow], at: usize, right: bool) -> Option<crate::session::SketchCommand> {
        let row = rows.get(at)?;
        let cell = if right { row.right.as_ref().or(row.left.as_ref()) } else { row.first() }?;
        Some(crate::session::SketchCommand::Select { run: cell.run, line: cell.line })
    }

    /// The list's row holding the selected line.
    pub fn selected_row(&self, rows: &[ListRow]) -> Option<usize> { rows.iter().position(|r| r.holds(self.selected)) }

    /// One line per Case, for its card in the chat: `3 lines · 4 of 12 do not run`; in a Compare each starts with its Case.
    /// `true` marks a failure.
    pub fn status_lines(&self) -> Vec<(String, bool)> {
        let failed = |r: &Run| matches!(r.status, Status::Failed(_));
        match self.runs.as_slice() {
            [one] => vec![(one.status_text(), failed(one))],
            runs => runs.iter().map(|r| (format!("{} = {}: {}", r.case.subject, r.case.value, r.status_text()), failed(r))).collect(),
        }
    }

    /// The header's controls, from the right: Go to Code, and Cancel while a Case runs or its Cases are read. The Cases and
    /// Compare are the strip's chips ([`Self::strip`]).
    pub fn controls(&self) -> Vec<(crate::session::CommandId, &'static str)> {
        use crate::session::CommandId;
        let mut out = vec![(CommandId::OpenResultCode, "Go to Code")];
        if self.running() || self.cases.loading { out.push((CommandId::CancelSketch, "Cancel")); }
        out
    }
}

impl Picker {
    /// The picker's lines below its title: why there are no proposals or what they rest on, then each proposal.
    pub fn rows(&self) -> Vec<String> { self.proposals.iter().map(|p| p.label_in(self.scope)).collect() }

    /// The proposals in rows of `cols` columns, each whole and with its place among them: what goes on is a little further in.
    pub fn lines(&self, cols: usize) -> Vec<(usize, String)> {
        use super::canvas::chart::{Columns, Face, Measure};
        let room = cols.saturating_sub(2).max(1) as f32;
        self.rows().iter().enumerate().flat_map(|(i, row)| {
            let rows = if lenz_content::wrap::width(row) <= cols { std::iter::once(0..row.len()).collect() } else { Columns.wrap(Face::Value, row, room) };
            rows.into_iter().enumerate().map(|(n, at)| (i, format!("{}{}", if n > 0 { "  " } else { "" }, row.get(at).unwrap_or_default().trim_end()))).collect::<Vec<_>>()
        }).collect()
    }

    /// The line above the proposals: reading, the note, or that nothing was proposed.
    pub fn heading(&self) -> String {
        if self.loading {
            return if self.scope == Scope::Class { "Reading the fields and where they are set…" } else { "Reading the parameters and the callers…" }.into();
        }
        match (&self.note, self.proposals.is_empty()) {
            (Some(note), true) => format!("No {} proposed ({note}): type one below", self.scope.case_word()),
            (None, true) => format!("No {} proposed: type one below", self.scope.case_word()),
            (Some(note), false) => format!("Proposed from {note}"),
            (None, false) => format!("Proposed {}s", self.scope.case_word()),
        }
    }

    /// The typed row's label: `Other Case: `, `Other State: `.
    pub fn typed_label(&self) -> &'static str {
        match self.scope {
            Scope::Method => "Other Case: ",
            Scope::Class => "Other State: ",
        }
    }

    /// The keys, as a hint line.
    pub const KEYS: &'static str = "↑↓ choose · Enter sketches · type subject = value · Esc cancels";

    /// The button that asks the selected Case: `Sketch` or `Compare`, and why it cannot yet.
    pub fn choose(&self) -> (&'static str, Result<(), &'static str>) {
        (if self.compare { "Compare" } else { "Sketch" }, self.chosen().map(|_| ()))
    }
}

/// A Case value as compared: quotes and a qualifier dropped (`Speed.EXPRESS` and `EXPRESS` are one value), a Ruby
/// symbol kept apart from a string.
fn norm(value: &str) -> String {
    let v = value.trim();
    let quoted = v.len() >= 2 && (v.starts_with('"') || v.starts_with('\'') || v.starts_with('`')) && v.ends_with(v.chars().next().unwrap_or('"'));
    if quoted { return v.get(1..v.len() - 1).unwrap_or_default().to_owned(); }
    if v.starts_with(':') { return v.to_owned(); }
    v.rsplit("::").next().unwrap_or(v).rsplit('.').next().unwrap_or(v).to_owned()
}

/// Whether a typed Case value is a literal or a named constant (a variable could hold anything).
fn constant(value: &str, words: bool) -> bool {
    let v = value.trim();
    let first = v.chars().next().unwrap_or(' ');
    words || matches!(first, '"' | '\'' | '`' | ':' | '-') || first.is_ascii_digit() || first.is_uppercase() || v.contains('.') || v.contains("::")
        || matches!(v, "true" | "false" | "nil" | "null" | "undefined")
}

fn truthy(value: &str) -> Option<bool> {
    match value.trim() {
        "true" | "True" => Some(true),
        "false" | "False" | "nil" | "None" | "null" | "undefined" => Some(false),
        _ => None,
    }
}

/// Whether `test` selects its arm when the subject is `value`: `None` when Lenz cannot tell. `words`: every value is
/// a string (Bash).
fn decide(test: &Test, value: &str, words: bool) -> Option<bool> {
    let is = |values: &[Value]| -> Option<bool> {
        if values.iter().any(|v| norm(&v.text) == norm(value)) { return Some(true); }
        (values.iter().all(|v| v.constant) && constant(value, words)).then_some(false)
    };
    match test {
        Test::Is(values) => is(values),
        Test::IsNot(values) => is(values).map(|b| !b),
        Test::Truthy => truthy(value),
        Test::Falsy => truthy(value).map(|b| !b),
        Test::Otherwise => Some(true),
        Test::Other => None,
    }
}

/// The lines (counted from 1) that cannot run when `subject` is `value`, from the branches that test it: an arm no
/// test can select, or one after an arm that surely runs, unless a `switch` falls through into it.
pub fn proven(branches: &[Branch], subject: &str, value: &str, words: bool) -> Vec<Lines> {
    let subject = subject.trim().trim_start_matches(['@', '$']).trim_start_matches("self.").trim_start_matches("this.");
    let mut out: Vec<Lines> = Vec::new();
    for branch in branches.iter().filter(|b| b.subject == subject) {
        let (mut taken, mut previous) = (false, None::<(bool, bool)>);
        for arm in &branch.arms {
            let decided = decide(&arm.test, value, words);
            let by_test = decided != Some(false) && !taken;
            let by_falling = branch.falls_through && previous.is_some_and(|(reached, jumps)| reached && !jumps);
            let reached = by_test || by_falling;
            if !reached && let Some((start, end)) = arm.lines { out.push(Lines { start: start + 1, end: end + 1 }); }
            taken |= decided == Some(true);
            previous = Some((reached, arm.jumps));
        }
    }
    out.sort_by_key(|l| (l.start, l.end));
    out
}

/// The Cases Lenz proposes for a unit: per parameter (those its branches test first), the values its declaration
/// lists or its branches test, then literal values callers pass, each with how many calls pass it.
pub fn propose(unit: &Unit, variants: &HashMap<String, Vec<String>>, calls: &Calls, words: bool) -> Vec<Proposal> {
    let tested = |p: &Typed| unit.branches.iter().any(|b| b.subject == p.name);
    let mut parameters: Vec<&Typed> = unit.parameters.iter().collect();
    parameters.sort_by_key(|p| !tested(p));
    let mut out = Vec::new();
    for parameter in parameters {
        let mut declared: Vec<String> = parameter.choices.clone();
        if let Some(listed) = parameter.ty.as_ref().and_then(|t| variants.get(t)) { declared.extend(listed.iter().cloned()); }
        for branch in unit.branches.iter().filter(|b| b.subject == parameter.name) {
            for arm in &branch.arms {
                match &arm.test {
                    Test::Is(values) | Test::IsNot(values) => declared.extend(values.iter().filter(|v| v.constant).map(|v| v.text.clone())),
                    Test::Truthy | Test::Falsy if declared.is_empty() => declared.extend(["true".to_owned(), "false".to_owned()]),
                    _ => {}
                }
            }
        }
        let mut passed: Vec<(String, usize)> = Vec::new();
        for call in &calls.calls {
            for (name, text) in call.iter().filter(|(name, _)| *name == parameter.name) {
                let _ = name;
                match passed.iter_mut().find(|(v, _)| norm(v) == norm(text)) {
                    Some((_, n)) => *n += 1,
                    None => passed.push((text.clone(), 1)),
                }
            }
        }
        let count = |value: &str| passed.iter().filter(|(v, _)| norm(v) == norm(value)).map(|(_, n)| *n).sum::<usize>();
        let mut mine: Vec<Proposal> = Vec::new();
        // One value written two ways (`PAID` in a `case`, `Status.PAID` elsewhere) is listed once, qualified.
        let same = |mine: &mut Vec<Proposal>, value: &str| match mine.iter_mut().find(|p| norm(&p.case.value) == norm(value)) {
            Some(p) => {
                if value.len() > p.case.value.len() && value.ends_with(p.case.value.as_str()) { p.case.value = value.to_owned(); }
                true
            }
            None => false,
        };
        for value in declared {
            if same(&mut mine, &value) { continue; }
            mine.push(Proposal { callers: count(&value), case: Case { subject: parameter.name.clone(), value }, declared: true });
        }
        passed.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        for (value, n) in passed {
            if !constant(&value, words) || same(&mut mine, &value) { continue; }
            mine.push(Proposal { callers: n, case: Case { subject: parameter.name.clone(), value }, declared: false });
        }
        mine.truncate(PER_PARAMETER);
        out.extend(mine);
    }
    out.truncate(MAX_PROPOSALS);
    out
}

#[cfg(test)]
mod tests;
