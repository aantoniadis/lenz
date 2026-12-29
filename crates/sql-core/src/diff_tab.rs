//! Comparing the shown result with another: choosing it, what rows are matched by, and the comparison's tab.
use std::{path::Path, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};

use code_core::session::Session;

use crate::{Area, Choice, Dialog, Event, Pick, PickKind, PickRow, Prompt, PromptField, PromptKind, Ready, Results, Sql, State, Statement, active_file, diff::{AT_ONCE, By, Diff, Made, Side, Step, Wish}, rows_word, work::NO_RESULT};

const NONE_YET: &str = "Keep a result first (k), then run again and compare";

/// How small a difference is none, as typed: a plain number above zero, `None` for every difference.
fn under(text: &str) -> Result<Option<String>, &'static str> {
    let text = text.trim();
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    let plain = !text.is_empty() && text.len() <= 40 && text.bytes().any(|b| b.is_ascii_digit()) && text.split_once('.').map_or_else(|| digits(text), |(a, b)| digits(a) && digits(b));
    if text.is_empty() || plain && text.bytes().all(|b| b == b'0' || b == b'.') { return Ok(None); }
    if plain { Ok(Some(text.to_owned())) } else { Err("Type a number such as 0.01, or 0") }
}

fn comparable(s: &Statement) -> bool { s.state == State::Done && s.diff.is_none() && s.plan.is_none() && !s.rows.columns().is_empty() }

impl Sql {
    /// The results the shown one can be compared with: the active file's, those kept first, then other files'.
    fn rivals(&self, editor: &Session) -> Vec<(&Path, &Results, &Statement)> {
        let file = active_file(editor);
        let shown = self.results(editor).and_then(Results::shown).map(|s| s.id);
        let mut found: Vec<_> = self.results.iter().flat_map(|(f, r)| r.statements.iter().map(move |s| (f.as_path(), r, s))).filter(|(_, _, s)| comparable(s) && Some(s.id) != shown).collect();
        found.sort_by_key(|(f, _, s)| (Some(*f) != file.as_deref(), !s.kept, *f, std::cmp::Reverse(s.id)));
        found
    }

    pub(crate) fn diff_ready(&self, step: Step, editor: &Session) -> Ready {
        let s = self.results(editor).and_then(Results::shown).ok_or(NO_RESULT)?;
        if let Some(diff) = &s.diff { return diff.ready(step); }
        if s.plan.is_some() { return Err("A plan is not compared: show a result first"); }
        if step != Step::With { return Err("No comparison is shown"); }
        if !comparable(s) { return Err("Only a result with rows is compared"); }
        if self.rivals(editor).is_empty() { Err(NONE_YET) } else { Ok(()) }
    }

    pub(crate) fn diff_run(&mut self, step: Step, editor: &Session) {
        match step {
            Step::With => {
                // The one kept is meant; with none or several, a list asks.
                let kept: Vec<u64> = self.rivals(editor).iter().filter(|(_, _, s)| s.kept).map(|(_, _, s)| s.id).collect();
                if let [one] = kept.as_slice() { self.compare_with(*one, editor); }
                else { self.dialog = Some(Dialog::Pick(Pick { kind: PickKind::Compared, selected: 0, filter: String::new() })); }
            }
            Step::Show(_) | Step::Next => self.with_shown(editor, |s| {
                if let Some(diff) = &mut s.diff { diff.show(step); }
                (s.cursor, s.anchor) = ((0, s.cursor.1), None);
                s.reorder();
            }),
            Step::Match => {
                let Some(diff) = self.results(editor).and_then(Results::shown).and_then(|s| s.diff.as_ref()) else { return };
                self.dialog = Some(Dialog::MatchBy { selected: 0, by: diff.columns().into_iter().map(|c| c.1).collect() });
            }
            Step::Under => {
                let Some((id, diff)) = self.results(editor).and_then(Results::shown).and_then(|s| Some((s.id, s.diff.as_ref()?))) else { return };
                self.dialog = Some(Dialog::Prompt(Prompt { kind: PromptKind::Under { statement: id }, title: "Ignore Differences Under".into(),
                    note: "Two numbers that differ by less than this are the same; 0: every difference counts.".into(),
                    fields: vec![PromptField { label: "Under".into(), value: diff.wish.under.clone().unwrap_or_else(|| "0".into()), choices: Vec::new() }], focus: 0, submit: "Compare" }));
            }
            Step::About => {
                let Some(diff) = self.results(editor).and_then(Results::shown).and_then(|s| s.diff.as_ref()) else { return };
                self.dialog = Some(Dialog::Pages { title: crate::Command::Diff(step).label().to_owned(), pages: diff.pages(), page: 0 });
            }
        }
    }

    /// The command the grid's difference key means: compare the shown result, or on a comparison the next kind of row.
    pub fn diff_key(&self, editor: &Session) -> crate::Command {
        let compared = self.results(editor).and_then(Results::shown).is_some_and(|s| s.diff.is_some());
        crate::Command::Diff(if compared { Step::Next } else { Step::With })
    }

    /// The results to compare with, for the list: what each is, how old and where from.
    pub(crate) fn rival_rows(&self, editor: &Session) -> Vec<PickRow> {
        let file = active_file(editor);
        let mut rows: Vec<PickRow> = self.rivals(editor).into_iter().map(|(f, r, s)| {
            let place = if Some(f) == file.as_deref() { String::new() } else { format!("{} · ", f.file_name().unwrap_or_default().to_string_lossy()) };
            let kept = if s.kept { "kept, " } else { "" };
            PickRow { label: s.title(), detail: format!("{place}{kept}ran {} · {} {} · {}", crate::history::ago(s.at.elapsed().as_secs()), s.rows.len(), rows_word(s.rows.len()), r.connection), ..PickRow::default() }
        }).collect();
        if rows.is_empty() { rows.push(PickRow { label: "No other result".into(), ready: Err(NONE_YET), ..PickRow::default() }); }
        rows
    }

    pub(crate) fn choose_rival(&mut self, at: usize, editor: &Session) {
        let Some(id) = self.rivals(editor).get(at).map(|(_, _, s)| s.id) else { return };
        self.dialog = None;
        self.compare_with(id, editor);
    }

    /// Opens a tab with the shown result compared with result `other`, the one that ran first as the one before.
    fn compare_with(&mut self, other: u64, editor: &Session) {
        let Some(file) = active_file(editor) else { return };
        let side = |r: &Results, s: &Statement| Side {
            statement: s.id, title: s.title(), sql: s.text().trim().to_owned(), rows: s.rows.clone(), ran: s.at, key: s.primary_key(), names: (0..s.rows.columns().len()).map(|c| s.is_key(c)).collect(),
            connection: (self.connections.iter().find(|c| c.name == r.connection).map_or(String::new(), |c| c.id.clone()), r.connection.clone()),
        };
        let Some(mut before) = self.rivals(editor).into_iter().find(|(_, _, s)| s.id == other).map(|(_, r, s)| side(r, s)) else { return };
        let Some(mut after) = self.results(editor).and_then(|r| r.shown().map(|s| side(r, s))) else { return };
        if (before.ran, before.statement) > (after.ran, after.statement) { std::mem::swap(&mut before, &mut after); }
        let pair = [before.statement, after.statement];
        // What was chosen the last time this earlier result was compared holds, as far as the columns are still there.
        let wish = self.wished.as_ref().filter(|w| w.0 == before.statement).map(|w| w.1.clone()).unwrap_or_default();
        let diff = match Diff::new([before, after], wish) { Ok(diff) => diff, Err(why) => { self.notice = Some(why.to_owned()); return; } };
        self.serial += 1;
        let mut s = Statement::new(self.serial, 0..0, String::new(), Instant::now());
        s.rows = Arc::new(diff.heads());
        s.diff = Some(Box::new(diff));
        s.state = State::Running;
        let id = s.id;
        let Some(results) = self.results.get_mut(&file) else { return };
        // The same two again take the place of their comparison.
        match results.statements.iter().position(|o| o.diff.as_ref().is_some_and(|d| d.sides.each_ref().map(|s| s.statement) == pair)) {
            Some(i) => {
                if let Some(old) = results.statements.get_mut(i) {
                    if let Some((_, stop)) = old.diff.as_ref().and_then(|d| d.working.as_ref()) { stop.store(true, Ordering::Relaxed); }
                    s.kept = old.kept;
                    *old = s;
                }
                results.shown = i;
            }
            None => { results.statements.push(s); results.shown = results.statements.len() - 1; }
        }
        self.area = Area::Results;
        self.make_diff(id);
    }

    /// Makes comparison `statement`: at once when it is small, else beside the frame.
    fn make_diff(&mut self, statement: u64) {
        self.serial += 1;
        let (request, outbox) = (self.serial, self.outbox.clone());
        let Some(diff) = self.find(statement).and_then(|s| s.diff.as_mut()) else { return };
        if let Some((_, stop)) = &diff.working { stop.store(true, Ordering::Relaxed); }
        let (job, stop) = (diff.job(), Arc::new(AtomicBool::new(false)));
        diff.working = Some((request, stop.clone()));
        let started = Instant::now();
        if diff.size() > AT_ONCE {
            let sent = std::thread::Builder::new().name("lenz-sql-compare".into()).spawn(move || {
                if let Some(made) = job.run(&stop) {
                    drop(job);
                    let _ = outbox.send_blocking(Event::Compared { statement, request, made: Box::new(made), elapsed: started.elapsed() });
                }
            });
            if let Err(e) = sent { self.stop_diff(statement); self.notice = Some(format!("Cannot compare: {e}")); }
            return;
        }
        let Some(made) = job.run(&stop) else { return };
        self.diff_made(statement, request, made, started.elapsed());
    }

    /// A comparison is made; one stopped or asked for again meanwhile is dropped.
    pub(crate) fn diff_made(&mut self, statement: u64, request: u64, made: Made, elapsed: Duration) {
        let Some(s) = self.find(statement) else { return };
        let Some(diff) = s.diff.as_mut().filter(|d| d.working.as_ref().is_some_and(|w| w.0 == request)) else { return };
        diff.working = None;
        diff.took = elapsed;
        diff.take(made);
        (s.state, s.elapsed) = (State::Done, Some(elapsed));
        (s.cursor, s.anchor) = ((0, s.cursor.1), None);
        s.reorder();
    }

    /// Whether a comparison is on its way, in any file.
    pub(crate) fn diff_busy(&self) -> bool { self.results.values().flat_map(|r| &r.statements).any(|s| s.diff.as_ref().is_some_and(|d| d.working.is_some())) }

    /// Stops comparison `statement`: one made before stays as it was.
    pub(crate) fn stop_diff(&mut self, statement: u64) -> bool {
        let Some(s) = self.find(statement) else { return false };
        let Some((_, stop)) = s.diff.as_mut().and_then(|d| d.working.take()) else { return false };
        stop.store(true, Ordering::Relaxed);
        if s.state == State::Running { s.state = State::Stopped; }
        self.notice = Some("Stopped comparing".into());
        true
    }

    /// Match Rows By: a row per column both results have, then what the boxes come to.
    pub(crate) fn match_rows(&self, editor: &Session, by: &[bool]) -> Option<(String, Vec<Choice>)> {
        let diff = self.results(editor).and_then(Results::shown)?.diff.as_ref()?;
        let columns = diff.columns();
        let chosen: Vec<&str> = columns.iter().zip(by).filter(|(_, by)| **by).map(|(c, _)| c.0.as_str()).collect();
        let done = if chosen.is_empty() { "Match whole rows".to_owned() } else { format!("Match by {}", chosen.join(", ")) };
        let mut rows: Vec<Choice> = columns.iter().zip(by).map(|(c, by)| (c.0.clone(), Some(*by))).collect();
        rows.push((done, None));
        Some(("Match Rows By".to_owned(), rows))
    }

    pub(crate) fn choose_match(&mut self, editor: &Session) {
        let Some(Dialog::MatchBy { selected, by }) = &mut self.dialog else { return };
        if let Some(b) = by.get_mut(*selected) { *b = !*b; return; }
        let by = std::mem::take(by);
        self.dialog = None;
        let Some((id, diff)) = self.results(editor).and_then(Results::shown).and_then(|s| Some((s.id, s.diff.as_ref()?))) else { return };
        let names = diff.columns().into_iter().zip(by).filter(|(_, by)| *by).map(|(c, _)| c.0).collect();
        let wish = Wish { by: By::Columns(names), ..diff.wish.clone() };
        self.wish(id, wish);
    }

    pub(crate) fn under_ready(text: &str) -> Ready { under(text).map(|_| ()) }

    pub(crate) fn set_under(&mut self, statement: u64, text: &str) {
        let (Ok(under), Some(diff)) = (under(text), self.find(statement).and_then(|s| s.diff.as_ref())) else { return };
        let wish = Wish { under, ..diff.wish.clone() };
        self.wish(statement, wish);
    }

    /// Compares again as `wish` says, and the next time with the same earlier result too.
    fn wish(&mut self, statement: u64, wish: Wish) {
        let Some(diff) = self.find(statement).and_then(|s| s.diff.as_mut()) else { return };
        diff.wish = wish.clone();
        self.wished = Some((diff.sides[0].statement, wish));
        self.make_diff(statement);
    }

    /// The memory of the rows kept results and comparisons hold, those they share once.
    pub(crate) fn kept_bytes(&self) -> usize {
        let mut seen = std::collections::HashSet::new();
        self.results.values().flat_map(|r| &r.statements).filter(|s| s.kept || s.diff.is_some())
            .flat_map(|s| std::iter::once(&s.rows).chain(s.diff.iter().flat_map(|d| d.holds()))).filter(|r| seen.insert(Arc::as_ptr(r))).map(|r| r.held()).sum()
    }

    /// The names and rows an export of the shown comparison writes.
    pub(crate) fn diff_table(&self, editor: &Session) -> Option<(Vec<String>, Vec<Vec<crate::result::Value>>)> {
        let s = self.results(editor).and_then(Results::shown)?;
        Some(s.diff.as_ref()?.table(&s.order))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_small_difference_is_a_plain_number() {
        let under = |t: &str| super::under(t);
        assert_eq!(under(" 0.01 "), Ok(Some("0.01".into())));
        assert_eq!((under(""), under("0"), under("0.00")), (Ok(None), Ok(None), Ok(None)));
        for wrong in ["-1", "1e-3", ".", "one", "1.2.3", "٣"] { assert!(under(wrong).is_err(), "{wrong}"); }
    }
}
