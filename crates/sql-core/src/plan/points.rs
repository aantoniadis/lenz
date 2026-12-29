//! What stands out in a plan, by rules over its numbers alone: what the database measured, never advice.
use super::tab::{Folded, by, ms, size, spoken};
use super::{Plan, Spot, Step, StepKind, Way};
use code_core::host::HostNote;
use std::collections::BTreeMap;
use crate::diff::{grouped, plural};

/// The most lines said.
const MOST: usize = 4;
/// Below this many milliseconds in all, times are mostly noise.
const NOISE: f64 = 5.0;
/// The part of the time from which a step is named.
const SHARE: f64 = 0.2;

/// One thing that stands out, and the step it is about.
#[derive(Clone, Debug, PartialEq)]
pub struct Point { pub text: String, pub step: usize }

fn n(rows: f64) -> String { grouped(rows.round().clamp(0.0, 9e18) as usize) }
fn table(s: &Step) -> Option<&str> { s.table.as_ref().map(|t| t.name.as_str()) }

/// At most four lines, the slowest first.
pub fn points(plan: &Plan) -> Vec<Point> {
    let mut all = if plan.measured { measured(plan) } else { expected(plan) };
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    all.into_iter().map(|a| a.1).take(MOST).collect()
}

/// Tables read whole, where many rows are expected.
fn expected(plan: &Plan) -> Vec<(f64, Point)> {
    plan.steps.iter().enumerate().filter_map(|(step, s)| {
        let rows = s.expected.filter(|r| *r >= 10_000.0 && s.way == Way::Whole)?;
        Some((rows, Point { step, text: format!("Reads the whole of {}: {} rows expected", table(s)?, n(rows)) }))
    }).collect()
}

fn measured(plan: &Plan) -> Vec<(f64, Point)> {
    let folded = Folded::new(plan, false);
    let sum = folded.sum;
    let share = |t: f64| if sum >= NOISE { t / sum } else { 0.0 };
    let percent = |t: f64| format!("{:.0}%", (share(t) * 100.0).min(100.0));
    // The rows a step is folded into, for what a step without a row says.
    let row = |mut i: usize| { while let Some(p) = plan.steps.get(i).filter(|s| s.quiet).and_then(|s| s.parent) { i = p; } i };
    let mut out: Vec<(f64, Point)> = Vec::new();
    // Steps whose time a line already tells of.
    let mut told = vec![false; plan.steps.len()];
    let mut wasted = vec![false; plan.steps.len()];

    for (i, s) in plan.steps.iter().enumerate() {
        let Some(all) = s.all.filter(|t| s.runs >= 10.0 && matches!(s.kind, StepKind::Subquery) && share(*t) >= SHARE) else { continue };
        if told.get(i) == Some(&true) { continue; }
        let within: Vec<usize> = (i..plan.steps.len()).take_while(|j| *j == i || under(plan, *j, i)).collect();
        let most = within.iter().filter_map(|j| plan.steps.get(*j)).filter(|r| r.kind == StepKind::Read && r.way == Way::Whole).filter_map(|r| Some((r.read? / s.runs, table(r)?))).max_by(|a, b| a.0.total_cmp(&b.0));
        let read = most.filter(|m| m.0 >= 100.0).map_or(String::new(), |(rows, t)| format!(" and read all {} rows of {t} each time", n(rows)));
        out.push((all, Point { step: i, text: format!("A subquery ran {} times{read}: {} of the time", n(s.runs), percent(all)) }));
        for j in within { if let Some(t) = told.get_mut(j) { *t = true; } }
    }
    for &i in &folded.shown {
        let Some(s) = plan.steps.get(i) else { continue };
        let own = folded.own.get(i).copied().unwrap_or(0.0);
        let slow = share(own) >= SHARE && told.get(i) != Some(&true);
        let wasteful = s.kind == StepKind::Read && told.get(i) != Some(&true) && s.read.zip(s.rows).is_some_and(|(read, kept)| read >= 10_000.0 && kept < read * 0.05);
        let name = table(s).unwrap_or("a table");
        if let Some(w) = wasted.get_mut(i) { *w = wasteful; }
        let text = match (wasteful, slow) {
            (true, slow) => {
                let (read, kept) = (s.read.unwrap_or(0.0), s.rows.unwrap_or(0.0));
                format!("Read {} rows of {name} to keep {}{}{}", n(read), n(kept), if off(s) { format!(" ({} expected)", n(s.expected.unwrap_or(0.0))) } else { String::new() }, if slow { format!(": {} of the time", percent(own)) } else { String::new() })
            }
            (false, true) => {
                let times = if s.runs >= 10.0 { format!("{} times, ", n(s.runs)) } else { String::new() };
                let what = match s.kind {
                    StepKind::Read => format!("Reading {name}"),
                    StepKind::Join => "A join".into(),
                    StepKind::Group => "Grouping".into(),
                    StepKind::Window => "A window function".into(),
                    StepKind::Sort => "Sorting".into(),
                    StepKind::Write => format!("Writing {name}"),
                    _ => spoken(&s.name),
                };
                format!("{what} took {times}{} of the time", percent(own)).replace("took ", if s.runs >= 10.0 { "ran " } else { "took " })
            }
            _ => continue,
        };
        out.push((own, Point { step: i, text }));
    }
    for (i, s) in plan.steps.iter().enumerate() {
        let Some(kb) = s.disk else { continue };
        let at = row(i);
        let what = match plan.steps.get(at).map(|s| s.kind) { Some(StepKind::Sort) => "The sort", Some(StepKind::Join) => "The join", Some(StepKind::Group) => "The grouping", _ => "A step" };
        out.push((folded.own.get(at).copied().unwrap_or(0.0), Point { step: at, text: format!("{what} did not fit in memory: {} on disk", size(kb)) }));
    }
    // Of steps that expect wrongly one upon the other, the first to do so is named.
    let mut wrong = vec![false; plan.steps.len()];
    for (i, s) in plan.steps.iter().enumerate().rev() {
        let below = wrong.get(i) == Some(&true);
        let off = off(s);
        // A read whose line says what it kept says there what was expected.
        if off && !below && wasted.get(i) != Some(&true) {
            let (e, r) = (s.expected.unwrap_or(0.0), s.rows.unwrap_or(0.0));
            let (what, unit) = match s.kind { StepKind::Read => (format!("Reading {}", table(s).unwrap_or("a table")), "rows"), StepKind::Join => ("A join".into(), "rows"), StepKind::Group => ("Grouping".into(), "groups"), _ => (super::tab::label(s), "rows") };
            out.push((folded.own.get(i).copied().unwrap_or(0.0) / 1000.0, Point { step: i, text: format!("{what}: {} {unit} expected, {} found", n(e), n(r)) }));
        }
        if (off || below) && let Some(w) = s.parent.and_then(|p| wrong.get_mut(p)) { *w = true; }
    }
    out
}

/// Whether a step that ran to its end found another number of rows than expected, by enough to matter. What a subquery
/// answers is its parts' to say.
fn off(s: &Step) -> bool {
    !s.stopped && !s.quiet && !matches!(s.kind, StepKind::Limit | StepKind::Subquery)
        && s.expected.zip(s.rows).is_some_and(|(e, r)| (e - r).abs() >= 1000.0 && e.max(r) >= 5.0 * e.min(r).max(1.0))
}

/// Whether step `i` is under step `top`.
fn under(plan: &Plan, i: usize, top: usize) -> bool {
    let mut at = plan.steps.get(i).and_then(|s| s.parent);
    while let Some(p) = at { if p == top { return true; } if p < top { return false; } at = plan.steps.get(p).and_then(|s| s.parent); }
    false
}

/// What a step says at the end of its line in the statement.
fn note(plan: &Plan, i: usize, own: f64, sum: f64) -> Option<String> {
    let s = plan.steps.get(i)?;
    // What it writes is not expected in numbers.
    if s.kind == StepKind::Write && !plan.measured { return None; }
    let mut all: Vec<String> = Vec::new();
    let about = if s.rounded { "about " } else { "" };
    if s.runs >= 2.0 { all.push(plural(s.runs.round() as usize, "time", "times")); }
    if plan.measured {
        match (s.read, s.rows) {
            (Some(read), Some(kept)) if read > kept => { all.push(format!("read {}", n(read))); all.push(format!("kept {about}{}", n(kept))); }
            (_, Some(rows)) => all.push(format!("{about}{}", plural(rows.round().max(0.0) as usize, "row", "rows"))),
            _ => {}
        }
        let time = if matches!(s.kind, StepKind::Subquery | StepKind::Cte) { s.all.unwrap_or(0.0) } else { own };
        if sum > 0.0 { all.push(if sum >= NOISE && time / sum >= SHARE { format!("{}, {:.0}%", ms(time), (time / sum * 100.0).min(100.0)) } else { ms(time) }); }
    } else if let Some(e) = s.expected { all.push(format!("{} expected", plural(e.round().max(0.0) as usize, "row", "rows"))); }
    match &s.way { Way::Whole if !plan.measured => all.push("whole table".into()), Way::Index(x) => all.push(by(x)), _ => {} }
    if s.kind == StepKind::Sort && s.expected.is_none() && s.rows.is_none() { all.push("sorted apart".into()); }
    if s.kind == StepKind::Group && s.expected.is_none() && s.rows.is_none() { all.push("grouped apart".into()); }
    if let Some(kb) = s.disk { all.push(format!("{} on disk", size(kb))); }
    (!all.is_empty()).then(|| all.join(" · "))
}

/// What the lines of statement `sql` say at their ends: of several steps on a line, one that stands out or else the
/// slowest speaks, and the others are counted. Its first line is 0.
pub fn notes(plan: &Plan, points: &[Point], sql: &str) -> Vec<HostNote> {
    let folded = Folded::new(plan, false);
    let ends: Vec<usize> = sql.match_indices('\n').map(|(i, _)| i).collect();
    let mut lines: BTreeMap<usize, Vec<(bool, f64, usize)>> = BTreeMap::new();
    for (i, s) in plan.steps.iter().enumerate() {
        let Spot::At(at) = &s.spot else { continue };
        let own = folded.own.get(i).copied().unwrap_or(0.0);
        let weight = if !plan.measured { s.expected.unwrap_or(0.0) } else if matches!(s.kind, StepKind::Subquery | StepKind::Cte) { s.all.unwrap_or(own) } else { own };
        lines.entry(ends.partition_point(|e| *e < at.start)).or_default().push((points.iter().any(|p| p.step == i), weight, i));
    }
    lines.into_iter().filter_map(|(line, mut steps)| {
        steps.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
        let mut said = steps.iter().filter_map(|(loud, _, i)| Some((*loud, note(plan, *i, folded.own.get(*i).copied().unwrap_or(0.0), folded.sum)?)));
        let (loud, text) = said.next()?;
        let more = said.count();
        Some(HostNote { line, text: format!("{}{text}{}", if loud { "▲ " } else { "" }, if more > 0 { format!(" +{more}") } else { String::new() }), loud })
    }).collect()
}
