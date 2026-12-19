//! What a Sketch shows, the same in both adapters: the Case picker (Cases Lenz proposes from the parameters' types,
//! the branches on them and what callers pass, plus one the user types), each Case's run and checked Sketch, the
//! selected line and its Origins, the unit's faded lines (proven by Lenz or proposed by the model, kept apart), and
//! Compare, two Cases' Sketches diffed by the Lenz engine. Adapters draw it; only the session changes it. A class (or
//! module, or Bash file) is Sketched the same way for one state: its fields stand for the parameters and the
//! constants its code assigns them for the callers ([`Scope::Class`]).
use std::collections::HashMap;

use lenz_agent::result::sketch::{Freshness, Sketch};
use lenz_agent::result::{Anchor, Fresh, Lines};
pub use lenz_agent::result::sketch::{Case, FadeBy};
pub use lenz_agent::result::Support;
use lenz_content::field_edit;
use lenz_content::highlight::cases::{Branch, Test, Typed, Unit, Value};

pub use super::lineage::{Origin, Status, MAX_LOG};

pub mod panel;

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
                let mut text = format!("{lines} · {faded} of {} faded", sketch.summary.unit);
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
    /// `speed =`, `Case`, `speed = :express compared with`, or what Lenz is reading.
    pub lead: String,
    pub chips: Vec<Chip>,
}

/// A line of the unit as the panel's Original column shows it.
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

/// A Compare's tints: a line only the first Case has, one only the second has, a shared line whose values differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    First,
    Second,
    Changed,
}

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
}

impl SketchView {
    pub fn new(unit: Anchor, label: String, run: Run) -> SketchView { SketchView { runs: vec![run], ..SketchView::chooser(unit, label, Scope::Method) } }

    /// A view that shows the unit and its Cases, before one is picked.
    pub fn chooser(unit: Anchor, label: String, scope: Scope) -> SketchView {
        SketchView { id: 0, conversation: 0, unit, label, cases: Cases::default(), comparing: false, chip: None, runs: Vec::new(), scope, original: None, selected: None, comparison: None, seen: None }
    }

    /// Its tab's title: `Sketch: cost`.
    pub fn tab_title(&self) -> String { format!("Sketch: {}", super::chat::rows::visible(&self.label)) }

    /// The panel's title: `cost for speed = Speed.EXPRESS`, `cost: speed = A vs speed = B`.
    pub fn title(&self) -> String {
        let case = |r: &Run| format!("{} = {}", r.case.subject, r.case.value);
        match self.runs.as_slice() {
            [one] => format!("{} for {}", self.label, case(one)),
            [one, two, ..] => format!("{}: {} vs {}", self.label, case(one), case(two)),
            [] => format!("Sketch of {}", self.label),
        }
    }

    /// What the panel is: said beside its title.
    pub const BADGE: &'static str = "rewritten for reading · read-only";

    /// What the Sketch column says before a Case is picked.
    pub fn pick_hint(&self) -> String {
        let (word, what) = match self.scope { Scope::Method => ("Case", "method"), Scope::Class => ("State", "class") };
        format!("Pick a {word} above: the {what} is retold for that {word} only.")
    }

    /// The unit's lines.
    pub fn original_len(&self) -> usize { (self.unit.end.saturating_sub(self.unit.start) as usize).saturating_add(1) }

    /// The Original column's head: what its faded lines mean for the shown Case.
    pub fn original_head(&self) -> String {
        match self.runs.first().filter(|r| r.sketch.is_some()) {
            Some(run) => format!("faded lines do not run for {}", run.case.value),
            None => format!("{} lines", self.original_len()),
        }
    }

    /// The strip's chips: each proposed Case, `Other…` to type one, and `Compare` (`One Case` while comparing). While
    /// comparing the first Case leads and the chips pick the second.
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
            (true, Some(first)) => format!("{} compared with", case(first)),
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
        let within = subject.filter(|_| !self.comparing || first.is_some_and(|f| Some(f.subject.as_str()) == subject));
        let mut chips: Vec<Chip> = proposals.iter().map(|(i, p)| Chip {
            label: if within.is_some() { p.case.value.clone() } else { case(&p.case) },
            note: p.note(self.scope),
            state: if Some(&p.case) == shown { ChipState::Shown } else { ChipState::Plain },
            pick: Pick::Case(*i),
        }).collect();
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

    /// A Compare's footer: how many lines both Cases share, then what each tint means.
    pub fn legend(&self) -> Option<(String, [(Tint, String); 3])> {
        let comparison = self.comparison.as_ref()?;
        let (first, second) = (self.runs.first()?, self.runs.get(1)?);
        let lines = |r: &Run| r.sketch.as_ref().map_or(0, |s| s.lines.len());
        let rows = comparison.rows(lines(first), lines(second));
        let shared = rows.iter().filter(|r| matches!(r, Row::Shared { .. })).count();
        let summary = format!("{shared} shared · {} differ", rows.len() - shared);
        let case = |r: &Run| format!("only {}", r.case.value);
        Some((summary, [(Tint::First, case(first)), (Tint::Second, case(second)), (Tint::Changed, "same line, another value".into())]))
    }

    /// The run a request belongs to.
    pub fn run_of(&mut self, request: u64) -> Option<&mut Run> { self.runs.iter_mut().find(|r| r.request == request) }

    /// The first run Lenz or an Agent works on.
    pub fn working(&self) -> Option<&Run> { self.runs.iter().find(|r| r.status.works()) }

    /// The wait behind a head of the tab, whose run an Agent works on.
    pub fn waits(&self, head: &str) -> Option<&super::wait::Wait> { self.runs.iter().find(|r| r.status.works() && head.ends_with(&r.status_text())).map(|r| &r.wait) }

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

/// What the gutter marks of faded lines mean, for the panel's hint line.
pub const FADE_LEGEND: &str = "× cannot run for this Case · ~ the Agent says it does not run";

/// How a part of a shown line reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The retold code.
    Text,
    /// The line's value for the Case.
    Value,
    /// A value that differs from the other Case's on a line both share.
    Changed,
    /// The Claimed mark, Compare's `-` `+` marks and the space between parts.
    Dim,
    /// What a Lineage step is: `passed · transform`. The first to go where the row is short.
    Note,
    /// Where the line came from: `← L4–5`.
    Origins,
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

impl Cell {
    /// The cell's parts in order: `┄ ` when Claimed, the code, `  = value`, `  ← L4–5`.
    pub fn parts(&self, changed: bool) -> Vec<(String, Part)> {
        let mut out = vec![(if self.claimed { "┄ " } else { "  " }.to_owned(), Part::Dim), (self.text.clone(), Part::Text)];
        if let Some(value) = &self.value { out.extend([("  ".to_owned(), Part::Dim), (format!("= {value}"), if changed { Part::Changed } else { Part::Value })]); }
        if !self.origins.is_empty() { out.push((format!("  ← {}", self.origins), Part::Origins)); }
        out
    }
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

    /// The row in one column, for narrow panels: `- ` a line only the first Case has, `+ ` one only the second has,
    /// a shared line with both values when they differ (`= 21 → 4`).
    pub fn unified(&self) -> Vec<(String, Part)> {
        match (&self.left, &self.right) {
            (Some(left), Some(right)) => {
                let mut parts = left.parts(self.differs);
                if self.differs && let Some((value, _)) = parts.iter_mut().find(|(_, part)| *part == Part::Changed) {
                    value.push_str(&format!(" → {}", right.value.as_deref().unwrap_or("—")));
                }
                parts
            }
            (Some(only), None) | (None, Some(only)) => {
                let mut parts = only.parts(false);
                if self.compare && let Some((mark, _)) = parts.first_mut() {
                    *mark = format!("{}{}", if self.left.is_some() { "-" } else { "+" }, mark.get(1..).unwrap_or_default());
                }
                parts
            }
            (None, None) => Vec::new(),
        }
    }

    /// One side of the row where the Cases stand side by side: a line only that Case has keeps its `- ` or `+ `, so
    /// its tint is never the only sign.
    pub fn side(&self, right: bool) -> Vec<(String, Part)> {
        match if right { &self.right } else { &self.left } {
            Some(cell) if self.left.is_some() && self.right.is_some() => cell.parts(self.differs),
            Some(_) => self.unified(),
            None => Vec::new(),
        }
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
                let parts: String = cell.parts(false).into_iter().map(|(text, _)| text).collect();
                let note = if cell.stale { " (its code changed since)" } else if cell.claimed { " (claimed)" } else { "" };
                out.push_str(&format!("\n{}. {}{note}", cell.line + 1, one_line(parts.trim_start_matches(['┄', ' ']))));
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

    /// One status line per Case: `3 lines · 4 of 12 faded`; in a Compare each starts with its Case. `true` marks a
    /// failure.
    pub fn status_lines(&self) -> Vec<(String, bool)> {
        let failed = |r: &Run| matches!(r.status, Status::Failed(_));
        match self.runs.as_slice() {
            [one] => vec![(one.status_text(), failed(one))],
            runs => runs.iter().map(|r| (format!("{} = {}: {}", r.case.subject, r.case.value, r.status_text()), failed(r))).collect(),
        }
    }

    /// While the first Case has no Sketch: what its run reported last and how it ended.
    pub fn log(&self) -> Vec<String> {
        let Some(run) = self.runs.first().filter(|r| r.sketch.is_none()) else { return Vec::new() };
        run.log.iter().chain(run.report.as_ref()).cloned().collect()
    }

    /// The header's controls, from the right: Open Code, and Cancel while a Case runs or its Cases are read. The Cases and
    /// Compare are the strip's chips ([`Self::strip`]).
    pub fn controls(&self) -> Vec<(crate::session::CommandId, &'static str)> {
        use crate::session::CommandId;
        let mut out = vec![(CommandId::OpenResultCode, "Open Code")];
        if self.running() || self.cases.loading { out.push((CommandId::CancelSketch, "Cancel")); }
        out
    }
}

impl Picker {
    /// The picker's lines below its title: why there are no proposals or what they rest on, then each proposal.
    pub fn rows(&self) -> Vec<String> { self.proposals.iter().map(|p| p.label_in(self.scope)).collect() }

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
