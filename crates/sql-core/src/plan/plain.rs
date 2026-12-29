//! The plans that come as text: SQLite's `EXPLAIN QUERY PLAN`, which has no numbers, and Redshift's `EXPLAIN`, which has
//! the rows it expects. Both say a part of a step's conditions, so what they leave out tells nothing.
use std::collections::{BTreeSet, HashMap};

use super::duckdb;
use super::postgres::bare;
use super::sources::{Sources, Words};
use super::{Evidence, STEPS, Step, StepKind, Steps, Table, Way};

fn partial(words: Words) -> Evidence { Evidence { words: Words { vague: true, ..words }, partial: true, ..Evidence::default() } }

/// SQLite's rows, as [`crate::db::Table`] has them in JSON: id, parent, notused, detail.
pub fn sqlite(answer: &str) -> Option<Steps> {
    let rows: Vec<Vec<Option<String>>> = serde_json::from_str(answer).ok()?;
    let mut under: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for row in &rows {
        let at = |i: usize| row.get(i).cloned().flatten();
        under.entry(at(1)?).or_default().push((at(0)?, at(3)?));
    }
    let mut r = Rows { under, steps: Vec::new(), evidence: Vec::new(), cut: false };
    r.level("0", None);
    (!r.steps.is_empty()).then_some((r.steps, r.evidence, None, r.cut))
}

struct Rows { under: HashMap<String, Vec<(String, String)>>, steps: Vec<Step>, evidence: Vec<Evidence>, cut: bool }

impl Rows {
    /// The rows under `id`. SQLite writes what sorts and groups after the tables it takes: here they are above them.
    fn level(&mut self, id: &str, parent: Option<usize>) {
        // Taken out, so that rows that name each other end.
        let rows = self.under.remove(id).unwrap_or_default();
        let (last, first): (Vec<_>, Vec<_>) = rows.into_iter().partition(|r| r.1.starts_with("USE TEMP B-TREE"));
        let mut parent = parent;
        for (_, said) in last.into_iter().rev() {
            let what = said.trim_start_matches("USE TEMP B-TREE").trim_start_matches(" FOR").trim();
            // A window's rows are sorted in a query that SQLite makes for it.
            let window = parent.and_then(|p| self.steps.get(p)).is_some_and(|p| p.name.ends_with(')') && p.name.contains(" (subquery-"));
            let kind = if !what.ends_with("ORDER BY") { StepKind::Group } else if window { StepKind::Window } else { StepKind::Sort };
            let mut s = Step::new(kind, said.clone(), parent);
            if !matches!(what, "ORDER BY" | "GROUP BY") { s.detail = what.to_lowercase(); }
            let Some(at) = self.push(s, Evidence::default()) else { return };
            parent = Some(at);
        }
        for (id, said) in first {
            let (step, evidence) = one(&said, parent);
            let Some(at) = self.push(step, evidence) else { return };
            self.level(&id, Some(at));
        }
    }

    fn push(&mut self, s: Step, e: Evidence) -> Option<usize> {
        if self.steps.len() >= STEPS { self.cut = true; return None; }
        self.steps.push(s);
        self.evidence.push(e);
        Some(self.steps.len() - 1)
    }
}

/// One of SQLite's lines as a step, its table by the name the statement gives it.
fn one(said: &str, parent: Option<usize>) -> (Step, Evidence) {
    let other = |kind| Step::new(kind, said, parent);
    if let Some(rest) = said.strip_prefix("SCAN ").or_else(|| said.strip_prefix("SEARCH ")) {
        if rest.starts_with("CONSTANT ROW") || rest.split(' ').next().is_some_and(|w| w.bytes().all(|b| b.is_ascii_digit())) { return (Step { quiet: true, ..other(StepKind::Other) }, Evidence::default()); }
        let mut s = Step::new(StepKind::Read, if said.starts_with("SCAN") { "SCAN" } else { "SEARCH" }, parent);
        let rest = rest.strip_prefix("TABLE ").unwrap_or(rest);
        // The name ends where SQLite's own words begin; one with those words in it is cut short and then fits nothing.
        let end = [" USING ", " VIRTUAL TABLE ", " LEFT-JOIN", " EXISTS", " SINGLETON"].iter().filter_map(|w| rest.find(w)).min().unwrap_or(rest.len());
        let (name, using) = rest.split_at_checked(end).unwrap_or((rest, ""));
        // Before 3.36: `orders AS o`.
        let name = name.rsplit_once(" AS ").map_or(name, |n| n.1).trim();
        s.table = Some(Table { schema: None, name: name.to_owned(), alias: Some(name.to_owned()) });
        let conditions = using.find('(').zip(using.rfind(')')).and_then(|(a, b)| using.get(a + 1..b)).unwrap_or_default();
        let index = using.split_once("INDEX ").map(|(before, i)| if before.contains("AUTOMATIC") { "made for this query" } else { i.split(" (").next().unwrap_or(i).trim() });
        s.way = match index {
            Some(i) => Way::Index(i.to_owned()),
            None if using.contains("PRIMARY KEY") => Way::Index("primary key".into()),
            None if s.name == "SCAN" => Way::Whole,
            None => Way::Other,
        };
        s.detail = if s.name == "SCAN" && index.is_some() { "all of the index".into() } else { conditions.to_owned() };
        let columns: BTreeSet<String> = conditions.split(" AND ").filter_map(|c| c.split(['=', '<', '>']).next()).map(|c| c.trim().trim_matches('"').to_lowercase()).filter(|c| !c.is_empty() && c != "rowid" && !c.contains(['(', '?', ' '])).collect();
        return (s, partial(Words { columns, ..Words::default() }));
    }
    if let Some(name) = said.strip_prefix("MATERIALIZE ").or_else(|| said.strip_prefix("CO-ROUTINE ")) {
        // A common table expression or a query in FROM: [`resolve`] finds out which.
        let mut s = other(StepKind::Cte);
        (s.detail, s.aside) = (name.to_owned(), true);
        return (s, Evidence::default());
    }
    if said.contains("SUBQUERY") && !said.starts_with("LEFT-MOST") {
        let mut s = other(StepKind::Subquery);
        s.aside = true;
        if said.starts_with("REUSE") { s.quiet = true; }
        return (s, Evidence::default());
    }
    (Step { quiet: matches!(said, "COMPOUND QUERY" | "LEFT-MOST SUBQUERY") || said.starts_with("INDEX ") || said.starts_with("BLOOM FILTER"), ..other(StepKind::Other) }, Evidence::default())
}

/// SQLite names a table by its alias alone. Gives each read the table that the statement calls so, and nothing where it
/// calls two so; and tells a common table expression from a query in `FROM`.
pub fn resolve(steps: &mut [Step], evidence: &mut [Evidence], found: &Sources) {
    for (s, e) in steps.iter_mut().zip(evidence) {
        let name = match s.kind { StepKind::Cte => s.detail.to_lowercase(), StepKind::Read => s.table.as_ref().map(|t| t.name.to_lowercase()).unwrap_or_default(), _ => continue };
        let named: BTreeSet<(&str, Option<&str>, Option<usize>)> = found.places.iter().filter(|p| p.alias.as_deref().unwrap_or(&p.table) == name).map(|p| (p.table.as_str(), p.schema.as_deref(), p.cte)).collect();
        // One carried out apart goes by its own name, or by the first it is given.
        if s.kind == StepKind::Cte && found.places.iter().any(|p| p.cte.is_some() && p.table == name) { s.detail = name; continue; }
        let queried = found.levels.iter().any(|l| l.name == name);
        let only = match (named.len(), named.first()) { (1, Some(n)) => Some(*n), _ => None };
        match (s.kind, only) {
            (StepKind::Cte, Some((table, _, Some(_)))) if !queried => s.detail = table.to_owned(),
            (StepKind::Cte, _) => { s.kind = StepKind::Other; s.aside = false; s.quiet = !s.name.starts_with("MATERIALIZE"); }
            // The rows of a query in FROM.
            (StepKind::Read, _) if name.starts_with('(') || queried && named.is_empty() => { (s.kind, s.quiet, s.table) = (StepKind::Other, true, None); }
            (_, Some((table, schema, cte))) if !queried => {
                s.table = Some(Table { schema: schema.map(str::to_owned), name: table.to_owned(), alias: Some(name) });
                if cte.is_some() { e.cte = Some(table.to_owned()); }
            }
            // One of several: which is not said.
            _ => e.lost = true,
        }
    }
}

/// Redshift's text: a step a line, `->` before all but the first, and what it does on the lines under it.
pub fn redshift(answer: &str) -> Option<Steps> {
    let (mut steps, mut evidence): (Vec<Step>, Vec<Evidence>) = (Vec::new(), Vec::new());
    let mut above: Vec<(usize, usize)> = Vec::new();
    let mut cut = false;
    for line in answer.lines() {
        let indent = line.len() - line.trim_start().len();
        let text = line.trim();
        let arrow = text.strip_prefix("->");
        let Some((head, cost)) = arrow.unwrap_or(text).trim().split_once("  (cost=") else {
            let (Some(s), Some(e), Some((key, said))) = (steps.last_mut(), evidence.last_mut(), text.split_once(':')) else { continue };
            let said = said.trim();
            match key {
                "Filter" | "Index Cond" if s.kind == StepKind::Read => {
                    s.detail = [s.detail.as_str(), bare(said)].iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join(" AND ");
                    let (words, bounds) = duckdb::words(&s.detail);
                    *e = partial(words);
                    e.bounds = bounds;
                }
                "Hash Cond" | "Merge Cond" | "Join Filter" => s.detail = [s.detail.as_str(), bare(said)].iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join(" AND "),
                "Sort Key" | "Merge Key" if s.detail.is_empty() => s.detail = said.to_owned(),
                _ => {}
            }
            continue;
        };
        if steps.len() >= STEPS { cut = true; break; }
        while above.last().is_some_and(|a| a.0 >= indent) { above.pop(); }
        let name = head.trim().trim_start_matches("XN ").trim_start_matches("LD ");
        let parent = above.last().map(|a| a.1);
        let (what, of) = name.split_once(" on ").map_or((name, None), |(a, b)| (a, Some(b)));
        let kind = match what {
            w if w.contains("Join") || w.starts_with("Nested Loop") => StepKind::Join,
            w if w.contains("Scan") && !w.starts_with("Subquery") && !w.starts_with("Multi") => StepKind::Read,
            w if w.contains("Aggregate") || w == "Unique" || w.contains("SetOp") => StepKind::Group,
            w if w.contains("Window") => StepKind::Window,
            w if w.starts_with("Sort") => StepKind::Sort,
            w if w.starts_with("Limit") => StepKind::Limit,
            _ => StepKind::Other,
        };
        let mut s = Step::new(kind, what, parent);
        s.quiet = matches!(what, "Hash" | "Network" | "Merge" | "Materialize") || what.starts_with("Subquery Scan");
        if let (StepKind::Read, Some(of)) = (kind, of) {
            let (table, alias) = of.split_once(' ').unwrap_or((of, of));
            let (schema, table) = table.rsplit_once('.').map_or((None, table), |(s, t)| (Some(s.trim_matches('"').to_owned()), t));
            s.table = Some(Table { schema, name: table.trim_matches('"').to_owned(), alias: Some(alias.rsplit('.').next().unwrap_or(alias).trim().trim_matches('"').to_owned()) });
        }
        s.way = match what.split_once(" using ") { Some((_, i)) => Way::Index(i.to_owned()), None if what.contains("Seq Scan") => Way::Whole, None => Way::Other };
        s.expected = cost.split_once("rows=").and_then(|(_, r)| r.split(' ').next()).and_then(|r| r.parse().ok());
        above.push((indent, steps.len()));
        steps.push(s);
        evidence.push(partial(Words::default()));
    }
    (!steps.is_empty()).then_some((steps, evidence, None, cut))
}
