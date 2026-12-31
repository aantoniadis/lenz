//! Columns of a dbt project's models through the Session command seam: they lead to where they are made, are listed, documented,
//! suggested and renamed, a name that is not there is a problem, and their lineage shows, from the project's files alone.
use super::dbt::{caret, here, on, said, show};
use super::*;
use crate::semantics::{diagnostics::Severity, hierarchy::Direction};
use crate::text::EditKind;

const TOTALS: &str = "select o.customer, sum(o.total) as paid\nfrom {{ ref('stg_orders') }} o\ngroup by o.customer\n";

fn project(d: &Path, file: &str) -> Session {
    let root = d.join("work");
    for (path, text) in [
        ("dbt_project.yml", "name: shop\n"), ("seeds/raw_orders.csv", "id,customer,amount\n1,ann,3\n"),
        ("models/stg_orders.sql", "with source as (\n    select * from {{ ref('raw_orders') }}\n)\nselect id as order_id, customer, {{ cents('amount') }} as total from source\n"),
        ("models/totals.sql", TOTALS), ("models/top.py", "def model(dbt, session):\n    return dbt.ref('totals')\n"),
        ("models/schema.yml", "models:\n  - name: stg_orders\n    description: \"{{ doc('orders') }}\"\n    columns:\n      - name: total\n        data_type: decimal\n        description: What was paid.\n"),
        ("models/texts.md", "{% docs orders %}\nAll *orders*.\n{% enddocs %}\n"), ("macros/cents.sql", "{% macro cents(c) %}{{ c }} / 100{% endmacro %}\n"),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut s = session(d);
    s.dispatch(Command::OpenRoot(root));
    settle(&mut s, scanned);
    show(&mut s, file);
    s.enable_text_input_for_test();
    s
}
fn after(s: &mut Session, text: &str) { let at = source_text(s.state().current_source().unwrap()).find(text).unwrap() + text.len(); caret(s, at); }
fn leads(s: &mut Session) -> (String, usize) {
    let from = here(s);
    s.dispatch(Command::Definition { peek: false });
    settle(s, |s| s.state().asking().is_none() && s.state().current_source().is_some() && here(s) != from);
    here(s)
}
pub(super) fn write(s: &mut Session, text: &str) {
    let (tab, expected, len) = { let doc = s.state().current_source().unwrap(); (s.state().active().unwrap().id(), doc.key(), doc.len_bytes()) };
    s.dispatch(Command::Edit { tab, expected, edits: vec![crate::text::TextEdit { range: 0..len, text: text.into() }], kind: EditKind::Replace });
}
fn problems(s: &Session) -> Vec<(Severity, String)> {
    s.state().diagnostics(s.state().active().unwrap().id()).map(|f| f.items.iter().filter(|d| d.source.as_deref() == Some("dbt project")).map(|d| (d.severity, d.message.clone())).collect()).unwrap_or_default()
}
fn rename(s: &mut Session, to: &str) {
    assert_eq!(s.disabled(CommandId::RenameSymbol), None);
    s.dispatch(Command::RenameSymbol(to.into()));
    settle(s, |s| !s.workspace_busy());
}
fn apply(s: &mut Session) { s.dispatch(Command::ApplyWorkspaceEdit); settle(s, |s| !s.workspace_busy()); }

#[test]
fn a_column_leads_to_where_it_is_made_and_is_listed_and_documented() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path(), "models/totals.sql");
    after(&mut s, "o.to");
    assert_eq!(leads(&mut s), ("models/stg_orders.sql".into(), 3));
    assert_eq!(leads(&mut s), ("seeds/raw_orders.csv".into(), 0), "from what it is made of, a macro's text among it");
    show(&mut s, "models/schema.yml");
    after(&mut s, "- name: to");
    assert_eq!(leads(&mut s), ("models/stg_orders.sql".into(), 3), "a column's name in YAML");
    show(&mut s, "models/schema.yml");
    after(&mut s, "- name: stg");
    assert_eq!(leads(&mut s), ("models/stg_orders.sql".into(), 0), "and a model's");
    show(&mut s, "models/schema.yml");
    after(&mut s, "doc('or");
    assert_eq!(leads(&mut s), ("models/texts.md".into(), 0));
    show(&mut s, "models/top.py");
    after(&mut s, "ref('to");
    assert_eq!(leads(&mut s), ("models/totals.sql".into(), 0));
    after(&mut s, "o.to");
    s.dispatch(Command::Documentation);
    settle(&mut s, |s| s.state().documentation().is_some());
    let shown = s.state().documentation().unwrap().preview.doc.text.to_string();
    for part in ["total", "stg_orders", "decimal", "What was paid.", "raw_orders.amount"] { assert!(shown.contains(part), "{part}: {shown}"); }
    s.dispatch(Command::Usages);
    settle(&mut s, |s| s.state().results().is_some_and(|r| r.kind == ResultsKind::Usages && !r.hits().is_empty()));
    let hits: Vec<(String, usize)> = s.state().results().unwrap().hits().iter().map(|h| (Path::new(&*h.path).file_name().unwrap().to_string_lossy().into_owned(), h.line)).collect();
    assert_eq!(hits, [("schema.yml".to_owned(), 4), ("stg_orders.sql".to_owned(), 3), ("totals.sql".to_owned(), 0)]);
}

#[test]
fn a_name_that_is_not_there_is_a_problem_until_it_is() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path(), "models/totals.sql");
    write(&mut s, &TOTALS.replace("o.total", "o.totl"));
    settle(&mut s, |s| !problems(s).is_empty());
    assert_eq!(problems(&s), [(Severity::Warning, "No column totl in o. It has order_id, customer, total".into())]);
    // Another file's draft counts.
    show(&mut s, "models/stg_orders.sql");
    assert!(problems(&s).is_empty());
    write(&mut s, "select 1 as customer, 2 as totl");
    show(&mut s, "models/totals.sql");
    settle(&mut s, |s| problems(s).is_empty());
    write(&mut s, "select * from {{ ref('gone') }}");
    settle(&mut s, |s| !problems(s).is_empty());
    assert_eq!(problems(&s), [(Severity::Error, "No model, seed or snapshot is named gone".into())]);
    show(&mut s, "models/schema.yml");
    settle(&mut s, |s| problems(s) == [(Severity::Warning, "stg_orders has no column total. It has customer, totl".to_owned())]);
}

#[test]
fn typing_suggests_columns_without_an_sql_dialect() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path(), "models/totals.sql");
    let labels = |s: &Session| -> Vec<String> { s.state().completion().map(|c| c.rows().map(|r| r.label.clone()).collect()).unwrap_or_default() };
    let text = "select o from {{ ref('stg_orders') }} o\n";
    write(&mut s, text);
    caret(&mut s, "select o".len());
    s.dispatch(Command::InsertText { text: ".".into(), kind: EditKind::Typing });
    settle(&mut s, |s| s.state().completion().is_some());
    assert_eq!(labels(&s), ["order_id", "customer", "total"], "in the order that they are written");
    s.dispatch(Command::InsertText { text: "t".into(), kind: EditKind::Typing });
    settle(&mut s, |s| labels(s) == ["total"] || labels(s).first().is_some_and(|l| l == "total"));
    // With a dialect, its own names too.
    s.dispatch(Command::SetSqlDialect(Some(crate::sql_dialect::Dialect::PostgreSql)));
    write(&mut s, "select su from {{ ref('stg_orders') }} o\n");
    caret(&mut s, "select su".len());
    assert_eq!(s.disabled(CommandId::Completion), None);
    s.dispatch(Command::Complete);
    settle(&mut s, |s| labels(s).iter().any(|l| l == "sum"));
}

#[test]
fn a_rename_is_reviewed_and_reaches_every_file() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path(), "models/totals.sql");
    let root = s.state().project().unwrap().root().to_owned();
    after(&mut s, "o.to");
    rename(&mut s, "euros");
    let preview = s.workspace_preview().unwrap();
    assert_eq!(preview.files().iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["models/schema.yml", "models/stg_orders.sql", "models/totals.sql"]);
    assert!(preview.text().contains("Rename the column total to euros"), "{}", preview.text());
    apply(&mut s);
    assert_eq!(source_text(s.state().current_source().unwrap()), TOTALS.replace("o.total", "o.euros"));
    assert_eq!(std::fs::read_to_string(root.join("models/totals.sql")).unwrap(), TOTALS, "only drafts change");
    // A model's file gets the new name with it, its draft and all.
    after(&mut s, "ref('stg");
    rename(&mut s, "orders");
    assert!(s.workspace_preview().unwrap().text().contains("Renames the file models/stg_orders.sql to orders.sql"), "{}", s.workspace_preview().unwrap().text());
    assert!(root.join("models/stg_orders.sql").exists(), "nothing happens before it is applied");
    apply(&mut s);
    assert!(!root.join("models/stg_orders.sql").exists() && root.join("models/orders.sql").exists());
    assert!(source_text(s.state().current_source().unwrap()).contains("ref('orders')"));
    show(&mut s, "models/orders.sql");
    assert!(source_text(s.state().current_source().unwrap()).contains("as euros"));
    show(&mut s, "models/totals.sql");
    settle(&mut s, |s| problems(s).is_empty());
    // What cannot be done says why, and changes nothing.
    after(&mut s, "ref('or");
    rename(&mut s, "totals");
    assert!(s.workspace_preview().is_none() && said(&s, "There is a model, seed or snapshot totals already"), "{:?}", s.state().notices());
    on(&mut s, "select");
    rename(&mut s, "x");
    assert!(s.workspace_preview().is_none() && said(&s, "no such name"));
}

#[test]
fn a_columns_lineage_shows_both_ways() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path(), "models/totals.sql");
    let shown = |s: &Session| -> Vec<String> { s.state().results().map(|r| (0..r.hits().len()).filter_map(|i| r.call(i)).map(|c| format!("{}{} {}", "  ".repeat(c.depth.into()), c.name, c.label)).collect()).unwrap_or_default() };
    after(&mut s, "as pa");
    assert_eq!(s.disabled(CommandId::DbtColumnUpstream), None);
    s.dispatch(Command::Dbt(DbtCommand::Here(DbtAct::of(CommandId::DbtColumnUpstream).unwrap())));
    settle(&mut s, |s| shown(s).len() == 2);
    assert_eq!(shown(&s), ["paid column", "  stg_orders.total model"]);
    s.dispatch(Command::ToggleCall(1));
    settle(&mut s, |s| shown(s).len() == 3);
    assert_eq!(shown(&s)[2], "    raw_orders.amount seed");
    show(&mut s, "models/stg_orders.sql");
    after(&mut s, "as to");
    s.dispatch(Command::Dbt(DbtCommand::Here(DbtAct::Column(Direction::Downstream))));
    settle(&mut s, |s| shown(s).get(1).is_some_and(|l| l.contains("paid")));
    assert_eq!(shown(&s), ["total column", "  totals.paid model"]);
}

#[test]
fn a_file_that_is_open_before_the_project_is_read_is_checked_after() {
    let d = tempfile::tempdir().unwrap();
    drop(project(d.path(), "models/totals.sql"));
    let root = d.path().join("work");
    std::fs::write(root.join("models/totals.sql"), "select o.nope from {{ ref('stg_orders') }} o\n").unwrap();
    let mut s = session(d.path());
    s.dispatch(Command::OpenRoot(root.clone()));
    s.dispatch(Command::Open(root.join("models/totals.sql")));
    settle(&mut s, |s| s.state().current_source().is_some() && problems(s).len() == 1);
    assert!(scanned(&s));
}
