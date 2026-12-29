use super::*;
use code_core::sql_metadata::{Column, Relation};

/// A recorded plan: `truth` says for each read, in the plan's order, the byte its place starts at, or none for a view's.
/// It was not worked out here: the statement was run a second time with every place naming a copy of its table.
#[derive(serde::Deserialize)]
struct Recorded { name: String, db: String, sql: String, truth: Vec<Option<usize>>, plan: serde_json::Value }

fn catalog(usual: &str) -> Catalog {
    let table = |name: &str, view: bool, columns: &str| Relation { name: name.replace("public.", usual), view, columns: columns.split(' ').map(|c| Column { name: c.replace('_', " ").replace("  ", "_"), data_type: "text".into() }).collect() };
    let relations = vec![
        table("public.customers", false, "id name country parent__id"), table("public.orders", false, "id customer__id created total note product__id"),
        table("s2.orders", false, "id customer__id created total note product__id"), table("public.products", false, "id name category price"),
        table("public.items", false, "id order__id product__id quantity"), table("public.\"Order Notes\"", false, "id The_Note"), table("public.events", false, "id at kind"),
        table("public.gr", true, "id name country parent__id"), table("public.busy", true, "id n"),
    ];
    Catalog { relations, functions: Vec::new(), file: None }
}

fn views() -> Vec<(String, String)> {
    [("public.gr", "SELECT id, name, country, parent_id FROM customers WHERE (country = 'GR'::text);"), ("public.busy", "SELECT c.id, count(*) AS n FROM (customers c JOIN orders o ON ((o.customer_id = c.id))) GROUP BY c.id HAVING (count(*) > 14);")].map(|(a, b)| (a.to_owned(), b.to_owned())).to_vec()
}

fn recorded(json: &str) -> Vec<(Recorded, Plan)> {
    let all: Vec<Recorded> = serde_json::from_str(json).unwrap();
    all.into_iter().map(|r| {
        let kind = if r.db == "duckdb" { Kind::Duckdb } else { Kind::Postgresql };
        let plan = read(kind, &r.sql, &r.plan.to_string(), true, Some(&catalog(if kind == Kind::Duckdb { "main." } else { "public." })), &views()).unwrap();
        (r, plan)
    }).collect()
}

/// The reads of tables, in the plan's order.
fn reads(plan: &Plan) -> Vec<&Step> { plan.steps.iter().filter(|s| s.kind == StepKind::Read && s.table.as_ref().is_some_and(|t| t.schema.is_some())).collect() }

/// The wrong marks, how many reads have one, and how many of the statement's own reads there are.
fn judge(all: &[(Recorded, Plan)]) -> (Vec<String>, usize, usize) {
    let (mut wrong, mut marked, mut own) = (Vec::new(), 0, 0);
    for (r, plan) in all {
        let reads = reads(plan);
        assert_eq!(reads.len(), r.truth.len(), "{} {}", r.db, r.name);
        for (step, truth) in reads.iter().zip(&r.truth) {
            own += usize::from(truth.is_some());
            match &step.spot {
                Spot::At(at) if Some(at.start) == *truth => marked += 1,
                Spot::At(at) => wrong.push(format!("{} {}: {:?} at {:?}, not {truth:?}\n{}", r.db, r.name, step.table, r.sql.get(at.clone()), r.sql)),
                _ => {}
            }
        }
    }
    (wrong, marked, own)
}

const PLANS: &str = include_str!("../golden/plans.json");

/// Every step but the quiet ones, each with the text of its place.
fn written(all: &[(Recorded, Plan)]) -> String {
    let mut out = String::new();
    for (r, plan) in all {
        out += &format!("-- {}: {}\n", r.db, r.name);
        for (i, s) in plan.steps.iter().enumerate().filter(|(_, s)| !s.quiet) {
            let mut depth = 0;
            let mut up = s.parent;
            while let Some(p) = up.and_then(|p| plan.steps.get(p)) { depth += usize::from(!p.quiet); up = p.parent; }
            let at = match &s.spot {
                Spot::At(at) => format!("{} {}", at.start, r.sql.get(at.clone()).unwrap_or("?").split_whitespace().collect::<Vec<_>>().join(" ")),
                o => format!("{o:?}"),
            };
            assert!(s.parent.is_none_or(|p| p < i));
            out += &format!("{:1$}{2:?} {3}{4} | {at}\n", "", 2 + 2 * depth, s.kind, s.table.as_ref().map_or_else(String::new, |t| t.name.clone()), if s.stopped { " stopped" } else { "" });
        }
    }
    out
}

#[test]
fn no_step_is_marked_in_a_wrong_place() {
    let all = recorded(PLANS);
    for db in ["postgresql", "duckdb"] { assert!(all.iter().filter(|(r, _)| r.db == db).count() >= 40); }
    let (wrong, marked, own) = judge(&all);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(marked * 10 >= own * 9, "{marked} of {own}");
}

/// The places of joins, groupings, sorts and subqueries, which the recording does not know, were read through by a
/// person: `LENZ_WRITE=1` writes them anew, to be read again.
#[test]
fn every_step_has_the_place_it_was_reviewed_with() {
    let now = written(&recorded(PLANS));
    if std::env::var_os("LENZ_WRITE").is_some() { std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/src/golden/plans.txt"), &now).unwrap(); return; }
    for (now, was) in now.split("-- ").zip(include_str!("../golden/plans.txt").split("-- ")) { assert_eq!(now, was); }
}

#[test]
fn white_space_changes_no_place() {
    let all = recorded(PLANS);
    for (r, plan) in &all {
        // Between words only: not in a text or a quoted name.
        let (mut sql, mut quote, mut moved) = (String::new(), None, Vec::new());
        for c in r.sql.chars() {
            moved.extend(std::iter::repeat_n(sql.len(), c.len_utf8()));
            match quote { Some(q) if q == c => quote = None, None if c == '\'' || c == '"' => quote = Some(c), _ => {} }
            sql.push(c);
            if c == ' ' && quote.is_none() { sql += "\n -- é, not a table: from orders\n\t"; }
        }
        let kind = if r.db == "duckdb" { Kind::Duckdb } else { Kind::Postgresql };
        let again = read(kind, &sql, &r.plan.to_string(), true, Some(&catalog(if kind == Kind::Duckdb { "main." } else { "public." })), &views()).unwrap();
        for (a, b) in plan.steps.iter().zip(&again.steps) {
            match (&a.spot, &b.spot) { (Spot::At(a), Spot::At(b)) => assert_eq!(moved.get(a.start), Some(&b.start), "{}", r.name), (a, b) => assert_eq!(a, b, "{}", r.name) }
        }
    }
}

/// With loops, workers, common table expressions and subqueries.
#[test]
fn own_times_add_up_to_the_whole() {
    for (r, plan) in recorded(PLANS) {
        let own: f64 = plan.steps.iter().filter_map(|s| s.own).sum();
        // PostgreSQL's total holds its start and end as well, DuckDB's is the clock's where its steps' are all threads'.
        let whole = plan.steps.first().and_then(|s| s.all).unwrap();
        assert!((own - whole).abs() <= whole * 0.05 + 0.02, "{} {}: {own} of {whole}", r.db, r.name);
        assert!(plan.total.is_some_and(|t| r.db == "duckdb" || own <= t * 1.01 + 0.05), "{} {}: {own} of {:?}", r.db, r.name, plan.total);
    }
}

#[test]
fn a_broken_plan_is_none_or_a_plan() {
    let all: Vec<Recorded> = serde_json::from_str(PLANS).unwrap();
    for r in all.iter().step_by(7) {
        let kind = if r.db == "duckdb" { Kind::Duckdb } else { Kind::Postgresql };
        let text = r.plan.to_string();
        for part in 1..20 { let _ = read(kind, &r.sql, text.get(..text.len() * part / 20).unwrap_or_default(), true, None, &[]); }
        // Every number a text, and every name another's.
        for (from, to) in [(":1", ":\"x\""), ("Node Type", "Node"), ("children", "child"), ("Seq Scan", "Hash Join"), ("SEQ_SCAN", "CTE"), ("Actual Loops", "Loops"), ("(", ")")] { let _ = read(kind, &r.sql, &text.replace(from, to), true, None, &[]); }
        for sql in ["", "select", "é", "delete from orders", "select 1; select 2", &r.sql.replace("select", "with")] { let _ = read(kind, sql, &text, true, None, &[]); }
    }
    for text in ["", "[]", "{}", "null", "[{\"Plan\":{}}]", "{\"operator\":[]}", "[[[[]]]]"] {
        for kind in [Kind::Postgresql, Kind::Duckdb] { let _ = read(kind, "select 1", text, false, None, &[]); }
    }
}

/// Judges the plans recorded in the file `LENZ_PLANS` names, by `scripts/plan-marks.py`.
#[test]
#[ignore = "reads the recording LENZ_PLANS names"]
fn a_recording_has_no_wrong_mark() {
    let all = recorded(&std::fs::read_to_string(std::env::var("LENZ_PLANS").unwrap()).unwrap());
    let (wrong, marked, own) = judge(&all);
    println!("{marked} of {own} marked, {} wrong, {} plans", wrong.len(), all.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
