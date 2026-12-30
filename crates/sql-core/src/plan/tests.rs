use super::*;
use code_core::sql_metadata::{Column, Relation};

/// A recorded plan: `truth` says for each read, in the plan's order, the byte its place starts at, or none for a view's.
/// It was not worked out here: the statement was run a second time with every place naming a copy of its table.
#[derive(serde::Deserialize)]
struct Recorded { name: String, db: String, sql: String, truth: Vec<Option<usize>>, plan: serde_json::Value }
impl Recorded { fn kind(&self) -> Kind { match self.db.as_str() { "duckdb" => Kind::Duckdb, "sqlite" => Kind::Sqlite, _ => Kind::Postgresql } } }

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
        let kind = r.kind();
        let plan = read(kind, &r.sql, &r.plan.to_string(), true, Some(&catalog(match kind { Kind::Duckdb => "main.", Kind::Sqlite => "", _ => "public." })), &views()).unwrap();
        (r, plan)
    }).collect()
}

/// The reads of tables, in the plan's order.
fn reads(plan: &Plan) -> Vec<&Step> {
    let lite: Vec<&Step> = plan.steps.iter().filter(|s| matches!(s.name.as_str(), "SCAN" | "SEARCH")).collect();
    if !lite.is_empty() { return lite; }
    plan.steps.iter().filter(|s| s.kind == StepKind::Read && s.table.as_ref().is_some_and(|t| t.schema.is_some())).collect()
}

/// The truth of a read of which the recording does not know what it reads.
const UNKNOWN: usize = 999_999_999;

/// The wrong marks, how many reads have one, and how many of the statement's own reads there are.
fn judge(all: &[(Recorded, Plan)]) -> (Vec<String>, usize, usize) {
    let (mut wrong, mut marked, mut own) = (Vec::new(), 0, 0);
    for (r, plan) in all {
        let reads = reads(plan);
        assert_eq!(reads.len(), r.truth.len(), "{} {}", r.db, r.name);
        for (step, truth) in reads.iter().zip(&r.truth) {
            if *truth == Some(UNKNOWN) { continue; }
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

/// DuckDB 2.0.0 gives a measured step a `type` and no `name`; what is recorded has names, as 2.0.1 writes them.
#[test]
fn a_plan_whose_steps_have_no_name_reads_the_same() {
    fn unnamed(n: &mut serde_json::Value) {
        let step = n.as_object_mut().unwrap();
        let name = step.remove("name").unwrap();
        step.insert("type".into(), if name == "SEQ_SCAN" { "TABLE_SCAN".into() } else { name });
        for c in step.get_mut("children").and_then(|c| c.as_array_mut()).into_iter().flatten() { unnamed(c); }
    }
    let mut all: Vec<serde_json::Value> = serde_json::from_str(PLANS).unwrap();
    all.retain(|r| r["db"] == "duckdb" && r["plan"]["operator"].is_array());
    assert!(all.len() > 20);
    let named = written(&recorded(&serde_json::to_string(&all).unwrap()));
    for r in &mut all { unnamed(&mut r["plan"]["operator"][0]); }
    assert_eq!(written(&recorded(&serde_json::to_string(&all).unwrap())), named);
    let range = r#"{"operator":[{"type":"TABLE_SCAN","extra_info":{"Function":"RANGE"},"children":[]}]}"#;
    assert_eq!(read(Kind::Duckdb, "select * from range(3)", range, true, None, &[]).unwrap().steps[0].name, "RANGE");
}

const PLANS: &str = include_str!("../golden/plans.json");
/// SQLite's, of the same statements and of some made up, whose places alone are known.
const LITE: &str = include_str!("../golden/lite.json");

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
    let now = written(&recorded(PLANS)) + &written(&recorded(LITE));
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
        let kind = r.kind();
        let again = read(kind, &sql, &r.plan.to_string(), true, Some(&catalog(match kind { Kind::Duckdb => "main.", Kind::Sqlite => "", _ => "public." })), &views()).unwrap();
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
        let kind = r.kind();
        let text = r.plan.to_string();
        for part in 1..20 { let _ = read(kind, &r.sql, text.get(..text.len() * part / 20).unwrap_or_default(), true, None, &[]); }
        // Every number a text, and every name another's.
        for (from, to) in [(":1", ":\"x\""), ("Node Type", "Node"), ("children", "child"), ("Seq Scan", "Hash Join"), ("SEQ_SCAN", "CTE"), ("Actual Loops", "Loops"), ("(", ")")] { let _ = read(kind, &r.sql, &text.replace(from, to), true, None, &[]); }
        for sql in ["", "select", "é", "delete from orders", "select 1; select 2", &r.sql.replace("select", "with")] { let _ = read(kind, sql, &text, true, None, &[]); }
    }
    for r in serde_json::from_str::<Vec<Recorded>>(LITE).unwrap().iter().step_by(5) {
        let text = r.plan.to_string();
        for part in 1..20 { let _ = read(Kind::Sqlite, &r.sql, text.get(..text.len() * part / 20).unwrap_or_default(), false, None, &[]); }
        // Rows that name each other or none, and names that are no longer the statement's.
        for (from, to) in [("\"0\"", "\"3\""), ("SCAN ", "SCAN  ("), ("SEARCH", "SCAN"), ("(", ")"), ("SUBQUERY", "MATERIALIZE t"), (",\"", ",null,\"")] { let _ = read(Kind::Sqlite, &r.sql, &text.replace(from, to), false, None, &[]); }
    }
    for text in ["", "[]", "{}", "null", "[{\"Plan\":{}}]", "{\"operator\":[]}", "[[[[]]]]"] {
        for kind in Kind::ALL { let _ = read(kind, "select 1", text, false, None, &[]); }
    }
}

#[test]
fn sqlite_marks_no_step_in_a_wrong_place() {
    let all = recorded(LITE);
    let (wrong, marked, own) = judge(&all);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(own > 100 && marked * 10 >= own * 6, "{marked} of {own}");
}

/// Written after the examples in AWS's documentation: no cluster was at hand.
#[test]
fn redshift_is_read_from_its_text() {
    let sql = "select lastname, catname, sum(pricepaid) from sales s join event e on s.eventid = e.eventid join category c on c.catid = e.catid where s.qtysold > 3 group by lastname, catname order by 3 limit 10";
    let text = r#"XN Limit  (cost=1000815367.16..1000815367.18 rows=10 width=103)
  ->  XN Merge  (cost=1000815367.16..1000815369.80 rows=1058 width=103)
        Merge Key: sum(sales.pricepaid)
        ->  XN Network  (cost=1000815367.16..1000815369.80 rows=1058 width=103)
              Send to leader
              ->  XN Sort  (cost=1000815367.16..1000815369.80 rows=1058 width=103)
                    Sort Key: sum(sales.pricepaid)
                    ->  XN HashAggregate  (cost=815311.41..815314.05 rows=1058 width=103)
                          ->  XN Hash Join DS_BCAST_INNER  (cost=109.98..3871130276.17 rows=172456 width=132)
                                Hash Cond: ("outer".eventid = "inner".eventid)
                                ->  XN Seq Scan on sales s  (cost=0.00..1724.56 rows=172456 width=14)
                                      Filter: (qtysold > 3)
                                ->  XN Hash  (cost=87.98..87.98 rows=8798 width=25)
                                      ->  XN Hash Join DS_DIST_NONE  (cost=0.14..87.98 rows=8798 width=25)
                                            Hash Cond: ("outer".catid = "inner".catid)
                                            ->  XN Seq Scan on event e  (cost=0.00..87.98 rows=8798 width=25)
                                            ->  XN Hash  (cost=0.11..0.11 rows=11 width=10)
                                                  ->  XN Seq Scan on category c  (cost=0.00..0.11 rows=11 width=10)
"#;
    let plan = read(Kind::Redshift, sql, text, false, None, &[]).unwrap();
    let said: Vec<String> = plan.steps.iter().filter(|s| !s.quiet).map(|s| format!("{:?} {} {:?} {}", s.kind, s.table.as_ref().map_or("", |t| &t.name), s.expected.unwrap_or(-1.0), match &s.spot { Spot::At(at) => &sql[at.clone()], _ => "-" })).collect();
    assert_eq!(said, ["Limit  10.0 limit 10", "Sort  1058.0 order by 3", "Group  1058.0 group by lastname, catname", "Join  172456.0 on s.eventid = e.eventid", "Read sales 172456.0 sales", "Join  8798.0 on c.catid = e.catid", "Read event 8798.0 event", "Read category 11.0 category"]);
    let sales = plan.steps.iter().find(|s| s.table.as_ref().is_some_and(|t| t.name == "sales")).unwrap();
    assert_eq!((sales.detail.as_str(), &sales.way), ("qtysold > 3", &Way::Whole));
    for cut in 0..text.len() { let _ = read(Kind::Redshift, sql, &text[..cut], false, None, &[]); }
}

/// Judges the plans recorded in the file `LENZ_PLANS` names, by `scripts/plan-marks.py`.
#[test]
#[ignore = "reads the recording LENZ_PLANS names"]
fn a_recording_has_no_wrong_mark() {
    let all = recorded(&std::fs::read_to_string(std::env::var("LENZ_PLANS").unwrap()).unwrap());
    let (wrong, marked, own) = judge(&all);
    if std::env::var_os("LENZ_UNMARKED").is_some() {
        for (r, plan) in &all { for (step, truth) in reads(plan).iter().zip(&r.truth) {
            if truth.is_some_and(|t| t != UNKNOWN) && !matches!(step.spot, Spot::At(_)) { println!("not marked: {} {}: {:?} {:?} {:?}", r.db, r.name, step.spot, step.table.as_ref().map(|t| (&t.name, &t.alias)), step.way); }
        } }
    }
    println!("{marked} of {own} marked, {} wrong, {} plans", wrong.len(), all.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What stands out and what the lines say, of every recorded plan: `LENZ_WRITE=1` writes them anew, to be read again.
#[test]
fn what_stands_out_is_as_it_was_reviewed() {
    let mut now = String::new();
    for (r, plan) in recorded(PLANS) {
        let points = points::points(&plan);
        let notes = points::notes(&plan, &points, &r.sql);
        now += &format!("-- {}: {}\n", r.db, r.name);
        for p in &points { now += &format!("^ {}\n", p.text); }
        for (n, line) in r.sql.lines().enumerate() { now += &format!("  {line}{}\n", notes.iter().find(|x| x.line == n).map_or(String::new(), |x| format!("  | {}", x.text))); }
    }
    if std::env::var_os("LENZ_WRITE").is_some() { std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/src/golden/points.txt"), &now).unwrap(); return; }
    for (now, was) in now.split("-- ").zip(include_str!("../golden/points.txt").split("-- ")) { assert_eq!(now, was); }
}

/// One table's plan as PostgreSQL has it, under `above`, measured or not.
fn said(plan: &str, measured: bool) -> Vec<String> {
    let plan = read(Kind::Postgresql, "select * from orders order by total limit 10", &format!("[{{\"Plan\":{plan}}}]"), measured, None, &[]).unwrap();
    points::points(&plan).into_iter().map(|p| p.text).collect()
}

#[test]
fn each_rule_speaks_and_stays_silent() {
    let read = |expected: u64, real: u64, removed: u64, ms: f64, loops: u64| format!("{{\"Node Type\":\"Seq Scan\",\"Relation Name\":\"orders\",\"Schema\":\"public\",\"Alias\":\"orders\",\"Plan Rows\":{expected},\"Actual Rows\":{real},\"Actual Loops\":{loops},\"Rows Removed by Filter\":{removed},\"Actual Total Time\":{ms}}}");
    let over = |name: &str, more: &str, expected: u64, real: u64, ms: f64, under: &str| format!("{{\"Node Type\":\"{name}\",{more}\"Plan Rows\":{expected},\"Actual Rows\":{real},\"Actual Loops\":1,\"Actual Total Time\":{ms},\"Plans\":[{under}]}}");
    // Under 5 ms the times say nothing.
    assert_eq!(said(&read(50, 50, 0, 4.9, 1), true), [""; 0]);
    assert_eq!(said(&read(50, 50, 0, 5.1, 1), true), ["Reading orders took 100% of the time"]);
    // Read much to keep little, whatever the time.
    assert_eq!(said(&read(400, 499, 9_501, 1.0, 1), true), ["Read 10,000 rows of orders to keep 499"]);
    assert_eq!(said(&read(400, 500, 9_500, 1.0, 1), true), [""; 0]);
    // Five times and a thousand rows off.
    assert_eq!(said(&read(1_250, 250, 0, 1.0, 1), true), ["Reading orders: 1,250 rows expected, 250 found"]);
    assert_eq!(said(&read(1_249, 250, 0, 1.0, 1), true), [""; 0]);
    assert_eq!(said(&read(1_300, 301, 0, 1.0, 1), true), [""; 0]);
    // A limit stops what is under it, up to the first that takes in all.
    let stopped = over("Limit", "", 10, 10, 1.0, &read(20_000, 10, 0, 0.9, 1));
    assert_eq!(said(&stopped, true), [""; 0]);
    let sorted = over("Limit", "", 10, 10, 9.0, &over("Sort", "\"Sort Key\":[\"total\"],\"Sort Space Type\":\"Disk\",\"Sort Space Used\":49152,", 20_000, 10, 8.9, &read(20_000, 2_000, 0, 1.0, 1)));
    assert_eq!(said(&sorted, true), ["Sorting took 88% of the time", "The sort did not fit in memory: 48 MB on disk", "Reading orders: 20,000 rows expected, 2,000 found"]);
    // Expected numbers alone.
    assert_eq!(said(&read(9_999, 0, 0, 0.0, 1), false), [""; 0]);
    assert_eq!(said(&read(10_000, 0, 0, 0.0, 1), false), ["Reads the whole of orders: 10,000 rows expected"]);
}
