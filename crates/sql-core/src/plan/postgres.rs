//! PostgreSQL's `EXPLAIN (FORMAT JSON, VERBOSE)`, with or without `ANALYZE`. Its rows and times are the mean of a
//! step's runs, and a step's time holds that of the steps under it.
use std::collections::BTreeSet;

use serde_json::Value;
use sqlparser::dialect::PostgreSqlDialect;
use sqlparser::tokenizer::{Token, Tokenizer};

use super::sources::{Words, of_null, parts_of, value};
use super::{Evidence, STEPS, Shows, Step, StepKind, Steps, Table, Way};

pub fn steps(answer: &str) -> Option<Steps> {
    let document: Value = serde_json::from_str(answer).ok()?;
    let top = document.get(0)?;
    let mut r = Reader { steps: Vec::new(), evidence: Vec::new(), extra: Vec::new(), cut: false };
    r.node(top.get("Plan")?, None, 1.0, 1.0);
    let measured = r.steps.first()?.all.is_some();
    if measured { r.own_times(); }
    let total = top.get("Execution Time").and_then(Value::as_f64);
    Some((r.steps, r.evidence, total, r.cut))
}

struct Reader { steps: Vec<Step>, evidence: Vec<Evidence>, extra: Vec<Extra>, cut: bool }

/// What is needed to share out the times.
#[derive(Default, Clone)]
struct Extra { init: bool, cte: Option<String>, text: String }

fn text<'a>(n: &'a Value, key: &str) -> &'a str { n.get(key).and_then(Value::as_str).unwrap_or_default() }
fn number(n: &Value, key: &str) -> Option<f64> { n.get(key).and_then(Value::as_f64) }
fn list(n: &Value, key: &str) -> String { n.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default() }

/// A condition without the parentheses around the whole of it.
pub fn bare(text: &str) -> &str {
    let t = text.trim();
    let Some(inner) = t.strip_prefix('(').and_then(|t| t.strip_suffix(')')) else { return t };
    let (mut depth, mut quoted) = (0i32, false);
    for c in inner.chars() {
        match c { '\'' => quoted = !quoted, '(' if !quoted => depth += 1, ')' if !quoted => depth -= 1, _ => {} }
        if depth < 0 { return t; }
    }
    bare(inner)
}

impl Reader {
    /// Adds `n` and the steps under it; `processes`: how many carry it out beside each other, `planned`: for how many
    /// its expected rows are divided.
    fn node(&mut self, n: &Value, parent: Option<usize>, processes: f64, planned: f64) {
        if self.steps.len() >= STEPS { self.cut = true; return; }
        let name = text(n, "Node Type").to_owned();
        let mut parent = parent;
        let around = text(n, "Subplan Name");
        // A subquery or a common table expression: a step of its own above what carries it out.
        let cte = around.strip_prefix("CTE ");
        if !around.is_empty() {
            let mut s = Step::new(if cte.is_some() { StepKind::Cte } else { StepKind::Subquery }, around, parent);
            (s.detail, s.aside) = (cte.unwrap_or_default().to_owned(), true);
            let extra = Extra { init: cte.is_none() && around.starts_with("InitPlan"), cte: cte.map(str::to_owned), text: String::new() };
            self.push(s, Evidence::default(), extra);
            parent = Some(self.steps.len() - 1);
        }
        let runs = number(n, "Actual Loops");
        let partial = text(n, "Partial Mode") == "Partial";
        let kind = match name.as_str() {
            "Seq Scan" | "Index Scan" | "Index Only Scan" | "Bitmap Heap Scan" | "Tid Scan" | "Tid Range Scan" | "Sample Scan" | "Foreign Scan" | "CTE Scan" | "WorkTable Scan" | "Custom Scan"
            | "Function Scan" | "Table Function Scan" | "Values Scan" => StepKind::Read,
            "Hash Join" | "Merge Join" | "Nested Loop" => StepKind::Join,
            "Aggregate" | "Group" | "Unique" | "SetOp" => StepKind::Group,
            "WindowAgg" => StepKind::Window,
            "Sort" | "Incremental Sort" => StepKind::Sort,
            "Limit" => StepKind::Limit,
            "ModifyTable" => StepKind::Write,
            _ => StepKind::Other,
        };
        let mut s = Step::new(kind, name.clone(), parent);
        s.quiet = partial || n.get("Plans").is_some() && matches!(name.as_str(), "Hash" | "Gather" | "Gather Merge" | "Materialize" | "Memoize" | "Result" | "ProjectSet" | "LockRows" | "Subquery Scan")
            || matches!(name.as_str(), "Bitmap Index Scan" | "BitmapAnd" | "BitmapOr");
        let mut evidence = Evidence::default();
        let mut conditions: Vec<&str> = ["Index Cond", "Recheck Cond", "TID Cond", "Filter"].iter().map(|k| text(n, k)).filter(|t| !t.is_empty()).collect();
        if let Some(table) = n.get("Relation Name").and_then(Value::as_str) {
            let alias = n.get("Alias").and_then(Value::as_str).map(str::to_owned);
            s.table = Some(Table { schema: n.get("Schema").and_then(Value::as_str).map(str::to_owned), name: table.to_owned(), alias });
        }
        for key in ["CTE Name", "Function Name"] { if let Some(cte) = n.get(key).and_then(Value::as_str) {
            if key == "CTE Name" { evidence.cte = Some(cte.to_lowercase()); }
            s.table = Some(Table { schema: None, name: cte.to_owned(), alias: n.get("Alias").and_then(Value::as_str).map(str::to_owned) });
        } }
        s.way = match name.as_str() { "Seq Scan" => Way::Whole, _ => index(n).map_or(Way::Other, |i| Way::Index(i.to_owned())) };
        if s.kind == StepKind::Read && let Some(t) = &s.table {
            let alias = t.alias.clone().unwrap_or_else(|| t.name.clone());
            index_conditions(n, &mut conditions);
            (evidence.words, evidence.joined) = words(&conditions.join(" AND "), &alias);
            // It hands on all it has where that costs nothing; from an index alone, all of the index.
            if name != "Index Only Scan" { evidence.shows = Shows::NeededOrAll; }
            evidence.shown = n.get("Output").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).flat_map(|o| words(o, &alias).0.columns).collect());
        }
        let joined = ["Hash Cond", "Merge Cond", "Join Filter"].iter().map(|k| bare(text(n, k))).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" AND ");
        s.detail = match kind {
            StepKind::Read => conditions.iter().map(|c| bare(c)).fold(Vec::new(), |mut v, c| { if !v.contains(&c) { v.push(c); } v }).join(" AND "),
            StepKind::Join => joined,
            StepKind::Sort => list(n, "Sort Key"),
            StepKind::Group => list(n, "Group Key"),
            _ => bare(text(n, "Filter")).to_owned(),
        };
        // Carried out by several processes, the rows are the mean of theirs and the times run beside each other.
        let loops = runs.unwrap_or(1.0);
        s.runs = (loops / processes).max(1.0);
        s.expected = number(n, "Plan Rows").map(|r| r * planned * if runs.is_some() { s.runs } else { 1.0 });
        s.rows = number(n, "Actual Rows").map(|r| r * loops);
        s.rounded = loops > 1.0 && s.rows.is_some_and(|r| r > 0.0);
        let removed: f64 = ["Rows Removed by Filter", "Rows Removed by Join Filter", "Rows Removed by Index Recheck"].iter().filter_map(|k| number(n, k)).sum();
        s.read = (kind == StepKind::Read).then(|| s.rows.map(|r| r + removed * loops)).flatten();
        // One of several processes may do it alone, as under a parallel append: a share of what they all took.
        s.all = number(n, "Actual Total Time").map(|t| t * loops / processes);
        s.disk = if text(n, "Sort Space Type") == "Disk" { number(n, "Sort Space Used") } else { number(n, "Disk Usage").filter(|d| *d > 0.0) };
        if number(n, "Hash Batches").is_some_and(|b| b > 1.0) { s.disk = Some(0.0); }
        if let Some(up) = parent && !around.is_empty() && let Some(up) = self.steps.get_mut(up) { (up.runs, up.all, up.rows, up.rounded, up.expected) = (s.runs, s.all, s.rows, s.rounded, s.expected); }
        let extra = Extra { text: ["Filter", "Index Cond", "Join Filter", "Hash Cond"].iter().map(|k| text(n, k)).collect::<Vec<_>>().join(" ") + &list(n, "Output"), ..Default::default() };
        self.push(s, evidence, extra);
        let me = self.steps.len() - 1;
        let gather = matches!(name.as_str(), "Gather" | "Gather Merge");
        let workers = |key| number(n, key).unwrap_or(0.0);
        // The planner counts the leader for less the more workers it has.
        let planned_workers = workers("Workers Planned");
        let below = if gather { (workers("Workers Launched") + 1.0, planned_workers + (1.0 - 0.3 * planned_workers).max(0.0)) } else { (processes, planned) };
        let plans = n.get("Plans").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let room = STEPS.saturating_sub(self.steps.len());
        // The partitions of one table past what is kept are one step.
        if plans.len() > room.min(STEPS / 2) && matches!(name.as_str(), "Append" | "Merge Append") {
            let keep = room.min(STEPS / 2).saturating_sub(1);
            for c in plans.iter().take(keep) { self.node(c, Some(me), below.0, below.1); }
            let mut rest = Step::new(StepKind::Other, "More partitions", Some(me));
            rest.parts = plans.len() - keep;
            let sum = |key: &str| plans.iter().skip(keep).map(|p| number(p, key).unwrap_or(0.0) * number(p, "Actual Loops").unwrap_or(1.0)).sum::<f64>();
            rest.expected = Some(sum("Plan Rows"));
            if runs.is_some() { (rest.rows, rest.all) = (Some(sum("Actual Rows")), Some(sum("Actual Total Time") / below.0)); }
            self.push(rest, Evidence::default(), Extra::default());
        } else { for c in plans { self.node(c, Some(me), below.0, below.1); } }
    }

    fn push(&mut self, s: Step, e: Evidence, x: Extra) { self.steps.push(s); self.evidence.push(e); self.extra.push(x); }

    /// Each step's own time: its time less that of the steps under it. The first scan of a common table expression
    /// carries that out, and a subquery run once is timed in the step that first asks for its value.
    fn own_times(&mut self) {
        let all: Vec<f64> = self.steps.iter().map(|s| s.all.unwrap_or(0.0)).collect();
        let mut own = all.clone();
        let mut moved: Vec<(f64, Vec<usize>)> = Vec::new();
        for i in 0..self.steps.len() {
            let Some((s, x, time)) = self.steps.get(i).zip(self.extra.get(i)).zip(all.get(i)).map(|((s, x), t)| (s, x, *t)) else { continue };
            if matches!(s.kind, StepKind::Subquery | StepKind::Cte) { if let Some(o) = own.get_mut(i) { *o = 0.0; } }
            let Some(parent) = s.parent else { continue };
            if let Some(cte) = &x.cte {
                moved.push((time, (0..self.steps.len()).filter(|j| self.evidence.get(*j).is_some_and(|e| e.cte.as_deref() == Some(cte.to_lowercase().as_str()))).collect()));
                continue;
            }
            // Above it stands only the step made for its name, which has no time.
            if matches!(self.steps.get(parent).map(|p| p.kind), Some(StepKind::Subquery | StepKind::Cte)) { continue; }
            if x.init {
                // Named by its number: `$1`, or `(InitPlan 1)` since PostgreSQL 17.
                let returns: Vec<String> = s.name.split("(returns ").nth(1).map(|r| r.trim_end_matches(')').split(',').map(|p| p.trim().to_owned()).collect()).unwrap_or_else(|| vec![s.name.clone()]);
                let mut users: Vec<usize> = (parent..self.steps.len()).filter(|j| self.extra.get(*j).is_some_and(|e| returns.iter().any(|r| mentions(&e.text, r)))).collect();
                // Its value is found before processes are started that ask for it: in the step that starts them.
                for u in &mut users {
                    let mut at = *u;
                    while let Some(up) = self.steps.get(at).and_then(|s| s.parent).filter(|_| at != parent) {
                        at = up;
                        if self.steps.get(at).is_some_and(|s| s.name.starts_with("Gather")) { *u = at; }
                    }
                }
                users.sort_by(|a, b| own.get(*b).partial_cmp(&own.get(*a)).unwrap_or(std::cmp::Ordering::Equal));
                users.push(parent);
                moved.push((time, users));
                continue;
            }
            if let Some(o) = own.get_mut(parent) { *o -= time; }
        }
        for (mut time, users) in moved {
            for j in users { if let Some(o) = own.get_mut(j) && *o > 0.0 { let take = time.min(*o); *o -= take; time -= take; } }
        }
        for (s, o) in self.steps.iter_mut().zip(own) { s.own = Some(o.max(0.0)); }
    }
}

/// Whether `text` holds `name` and not a longer one that starts the same: `$1` and not `$10`.
fn mentions(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| !text.get(at + name.len()..).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit())))
}

/// The index a step reads by: its own, or that of the bitmap under it.
fn index(n: &Value) -> Option<&str> {
    n.get("Index Name").and_then(Value::as_str).or_else(|| (text(n, "Node Type").starts_with("Bitmap")).then(|| n.get("Plans").and_then(Value::as_array)?.iter().find_map(index)).flatten())
}

fn index_conditions<'a>(n: &'a Value, out: &mut Vec<&'a str>) {
    for c in n.get("Plans").and_then(Value::as_array).into_iter().flatten().filter(|c| text(c, "Node Type").starts_with("Bitmap")) {
        if !text(c, "Index Cond").is_empty() { out.push(text(c, "Index Cond")); }
        index_conditions(c, out);
    }
}

/// What a condition says of `alias`, as PostgreSQL writes it, where every column has its table; and its columns that
/// are compared with another table's.
fn words(condition: &str, alias: &str) -> (Words, BTreeSet<String>) {
    let (mut out, mut joined) = (Words::default(), BTreeSet::new());
    let Ok(tokens) = Tokenizer::new(&PostgreSqlDialect {}, condition).tokenize() else { return (out, joined) };
    let tokens: Vec<Token> = tokens.into_iter().filter(|t| !matches!(t, Token::Whitespace(_))).collect();
    for part in parts_of(&tokens).into_iter().filter(|p| !of_null(p)) {
        let (mut columns, mut values, mut others, mut counted) = (BTreeSet::new(), BTreeSet::new(), false, 0);
        for (i, t) in part.iter().enumerate() {
            match (t, part.get(i + 1), part.get(i + 2)) {
                (Token::Word(a), Some(Token::Period), Some(Token::Word(c))) => if a.value == alias { columns.insert(c.value.to_lowercase()); } else { others = true; },
                // `(SubPlan 3)`: its number is no value.
                (Token::Word(w), Some(Token::Number(..)), _) if matches!(w.value.as_str(), "SubPlan" | "InitPlan") => counted = i + 1,
                (Token::Number(n, _), ..) => if counted != i || i == 0 { values.insert(value(n)); },
                (Token::Placeholder(_), ..) => out.vague = true,
                (Token::SingleQuotedString(s), ..) => match s.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                    // The list of an IN.
                    Some(list) => values.extend(list.split(',').map(|v| value(v.trim_matches('"')))),
                    None => { values.insert(value(s)); }
                },
                _ => {}
            }
        }
        if others { joined.extend(columns); } else { out.add(&columns, &values); }
    }
    (out, joined)
}
