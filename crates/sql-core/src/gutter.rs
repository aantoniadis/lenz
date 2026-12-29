//! The run gutter: one control on each statement's first line of an open SQL file, in the column of Lenz Code's test
//! controls. It shows ▶ until the statement ran, then the outcome of its last run: a statement keeps it while lines
//! move above it, and an edit inside it returns it to ▶.

use std::hash::{Hash, Hasher};
use std::ops::Range;

use code_core::host::HostRun;
use code_core::test_results::{Mark, Outcome};

use crate::connections::Kind;
use crate::{Results, State, Statement};

/// One file's statements as last placed, and the controls they show.
pub(crate) struct Gutter {
    /// The text they were placed in, the kind of connection that split it, and the results they were matched with
    /// (see [`signature`]).
    pub key: code_core::text::SnapshotKey,
    pub kind: Kind,
    pub results: u64,
    statements: Vec<Placed>,
    pub runs: Vec<HostRun>,
    /// Each control's result tab, when it shows an outcome.
    shown: Vec<Option<usize>>,
}

struct Placed {
    start: usize,
    line: usize,
    sql: String,
}

impl Gutter {
    /// The statements of `text` and their controls against `results`.
    pub fn new(key: code_core::text::SnapshotKey, kind: Kind, text: &str, results: Option<&Results>) -> Self {
        let mut line = (0, 0);
        let statements = crate::split::statements(text, kind).into_iter().map(|r| {
            line.0 += text.get(line.1..r.start).map_or(0, |t| t.matches('\n').count());
            line.1 = r.start;
            Placed { start: r.start, line: line.0, sql: text.get(r).unwrap_or_default().to_owned() }
        }).collect();
        let mut gutter = Self { key, kind, results: 0, statements, runs: Vec::new(), shown: Vec::new() };
        gutter.mark(results);
        gutter
    }

    /// Each statement's control: the outcome of the result of the same text, matched in order (so a statement moved
    /// by lines above keeps it, and one edited loses it), else ▶.
    pub fn mark(&mut self, results: Option<&Results>) {
        self.results = signature(results);
        let ran = results.map_or(&[][..], |r| &r.statements[..]);
        let mut next = 0;
        (self.runs, self.shown) = self.statements.iter().map(|p| {
            let found = ran[next.min(ran.len())..].iter().position(|s| !s.earlier && s.plan.is_none() && s.sql == p.sql).map(|i| next + i);
            if let Some(i) = found { next = i + 1; }
            let shown = found.filter(|&i| ran[i].state != State::Queued);
            let run = match shown.map(|i| &ran[i]) {
                Some(s) => HostRun { line: p.line, mark: mark(&s.state), tip: tip(s) },
                None => HostRun { line: p.line, mark: Mark::NotRun, tip: "Run this statement".into() },
            };
            (run, shown)
        }).unzip();
    }

    /// Where `sql` stands: its first byte and 0-based line, as a statement or a part of one, the nearest to byte
    /// `near` of several.
    pub fn find(&self, sql: &str, near: usize) -> Option<(usize, usize)> {
        if sql.is_empty() { return None; }
        let whole = self.statements.iter().filter(|p| p.sql == sql).map(|p| (p.start, p.line)).min_by_key(|at| at.0.abs_diff(near));
        whole.or_else(|| self.statements.iter().flat_map(|p| p.sql.match_indices(sql).map(move |(i, _)| (p, i))).min_by_key(|(p, i)| (p.start + i).abs_diff(near))
            .map(|(p, i)| (p.start + i, p.line + p.sql.get(..i).map_or(0, |t| t.matches('\n').count()))))
    }

    /// The control on 0-based `line`: its statement's start and the result tab it shows, if any.
    pub fn at(&self, line: usize) -> Option<(usize, Option<usize>)> {
        let i = self.statements.iter().position(|p| p.line == line)?;
        Some((self.statements[i].start, self.shown[i]))
    }
}

/// What a file's results look like to the gutter: changes when a run starts or a statement's state changes.
pub(crate) fn signature(results: Option<&Results>) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    for s in results.map_or(&[][..], |r| &r.statements[..]) {
        (s.id, s.earlier, std::mem::discriminant(&s.state)).hash(&mut h);
    }
    h.finish()
}

fn mark(state: &State) -> Mark {
    match state {
        State::Queued => Mark::NotRun,
        State::Running => Mark::Running,
        State::Done => Mark::Ended(Outcome::Passed),
        State::Failed(_) => Mark::Ended(Outcome::Failed),
        State::Stopped | State::Skipped => Mark::Ended(Outcome::Skipped),
    }
}

fn tip(s: &Statement) -> String {
    match &s.state {
        State::Failed(e) => format!("{}: {} · click to show its result", s.summary(), e.lines().next().unwrap_or_default()),
        _ => format!("{} · click to show its result", s.summary()),
    }
}

/// The statement a control runs: the one starting at `start`, among `ranges`.
pub(crate) fn starting(ranges: &[Range<usize>], start: usize) -> Option<Range<usize>> {
    ranges.iter().find(|r| r.start == start).cloned()
}
