//! dbt files through the Session command seam: names lead to files, usages list, documentation shows and names are
//! suggested, from the project's files alone; SQL with Jinja in it is not reported as broken, reformatted or left unsaved.
use super::*;
use crate::sql_dialect::Dialect;
use crate::text::EditKind;

const ORDERS: &str = "{{ config(materialized='table') }}\nselect id, {{ cents('amount') }} as amount\nfrom {{ ref('stg_orders') }}\n";

/// A dbt project in `analytics/`, a folder of the opened one, with a plain SQL file beside it; `file` is open.
fn ready(d: &Path, file: &str) -> Session {
    let root = d.join("work");
    for (path, text) in [
        ("query.sql", "select 1 from orders"),
        ("analytics/dbt_project.yml", "name: shop\n"),
        ("analytics/models/orders.sql", ORDERS),
        ("analytics/models/stg_orders.sql", "select id, amount from {{ source('raw', 'orders') }}\n"),
        ("analytics/models/schema.yml", "models:\n  - name: stg_orders\n    description: Orders as the shop sends them\n    columns:\n      - name: id\nsources:\n  - name: raw\n    tables:\n      - name: orders\n  - name: rates\n    tables:\n      - name: vat\n        data_tests:\n          - relationships:\n              to: ref('stg_orders')\n"),
        ("analytics/macros/money.sql", "{% macro cents(column) %}round({{ column }} / 100.0, 2){% endmacro %}\n"),
        ("analytics/dbt_packages/util/dbt_project.yml", "name: util\n"),
        ("analytics/dbt_packages/util/macros/star.sql", "{% macro star() %}{{ inner() }}{% endmacro %}\n{% macro inner() %}*{% endmacro %}\n"),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut s = session(d);
    s.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut s, scanned);
    show(&mut s, file);
    s.enable_text_input_for_test();
    s
}

pub(super) fn show(s: &mut Session, file: &str) {
    let path = s.state().project().unwrap().root().join(file);
    s.dispatch(Command::OpenRetained(path.clone()));
    settle(s, |s| s.state().current_source().is_some_and(|d| d.source() == path));
}
fn text(s: &Session) -> String { source_text(s.state().current_source().unwrap()) }
pub(super) fn caret(s: &mut Session, at: usize) { s.dispatch(Command::Select(Selection { anchor: at, head: at })); }
/// The caret inside the first `name`.
pub(super) fn on(s: &mut Session, name: &str) { let at = text(s).find(name).unwrap() + 1; caret(s, at); }
pub(super) fn typed(s: &mut Session, typed: &str) { for c in typed.chars() { s.dispatch(Command::InsertText { text: c.to_string(), kind: EditKind::Typing }); } }
fn labels(s: &Session) -> Vec<String> { s.state().completion().map(|c| c.rows().map(|r| r.label.clone()).collect()).unwrap_or_default() }
pub(super) fn here(s: &Session) -> (String, usize) {
    let doc = s.state().current_source().unwrap();
    let file = doc.source().strip_prefix(s.state().project().unwrap().root()).unwrap().to_string_lossy().replace('\\', "/");
    (file, doc.line_of(s.state().selection().map_or(0, |s| s.head)))
}
fn definition(s: &mut Session, name: &str) -> (String, usize) {
    on(s, name);
    let from = here(s);
    assert_eq!(s.disabled(CommandId::Definition), None);
    s.dispatch(Command::Definition { peek: false });
    let until = std::time::Instant::now() + Duration::from_secs(5);
    settle(s, |s| {
        assert!(std::time::Instant::now() < until, "{name}: still at {from:?}, asking {:?}, said {:?}", s.state().asking(), s.state().notices());
        s.state().asking().is_none() && s.state().current_source().is_some() && here(s) != from
    });
    here(s)
}
pub(super) fn said(s: &Session, what: &str) -> bool { s.state().notices().iter().any(|n| n.contains(what)) }

#[test]
fn names_lead_to_their_files_without_dbt_or_a_language_server() {
    let d = tempfile::tempdir().unwrap();
    let mut s = ready(d.path(), "analytics/models/orders.sql");
    assert_eq!(definition(&mut s, "stg_orders"), ("analytics/models/stg_orders.sql".into(), 0));
    assert_eq!(definition(&mut s, "orders') }}"), ("analytics/models/schema.yml".into(), 8), "a source is declared in YAML");
    // YAML names models too, whether or not its language server runs.
    assert_eq!(definition(&mut s, "stg_orders')"), ("analytics/models/stg_orders.sql".into(), 0));
    s.dispatch(Command::Back);
    s.dispatch(Command::Back);
    show(&mut s, "analytics/models/orders.sql");
    assert_eq!(definition(&mut s, "cents"), ("analytics/macros/money.sql".into(), 0));
    show(&mut s, "analytics/dbt_packages/util/macros/star.sql");
    assert_eq!(definition(&mut s, "inner()"), ("analytics/dbt_packages/util/macros/star.sql".into(), 1), "a package's file belongs to the project that installed it");
}

#[test]
fn what_is_not_a_known_name_says_so() {
    let d = tempfile::tempdir().unwrap();
    let mut s = ready(d.path(), "analytics/models/orders.sql");
    on(&mut s, "select");
    s.dispatch(Command::Definition { peek: false });
    settle(&mut s, |s| s.state().asking().is_none());
    assert!(said(&s, "have no such name"), "{:?}", s.state().notices());
    let tab = s.state().active().unwrap().id();
    let expected = s.state().current_source().unwrap().key();
    s.dispatch(Command::Edit { tab, expected, edits: vec![crate::text::TextEdit { range: 0..ORDERS.len(), text: "from {{ ref('gone') }}".into() }], kind: EditKind::Replace });
    on(&mut s, "gone");
    s.dispatch(Command::Definition { peek: false });
    settle(&mut s, |s| s.state().asking().is_none());
    assert!(said(&s, "no model, seed or snapshot named gone"), "{:?}", s.state().notices());
    // Outside the dbt project, and in its YAML away from a name, nothing changed.
    show(&mut s, "query.sql");
    caret(&mut s, 0);
    assert_eq!(s.disabled(CommandId::Definition), Some("No language server for this language"));
    show(&mut s, "analytics/models/schema.yml");
    on(&mut s, "description");
    settle(&mut s, |s| s.disabled(CommandId::Definition) == Some("The language server is unavailable (see the status bar)"));
}

#[test]
fn usages_and_documentation() {
    let d = tempfile::tempdir().unwrap();
    let mut s = ready(d.path(), "analytics/models/orders.sql");
    on(&mut s, "stg_orders");
    assert_eq!((s.disabled(CommandId::Usages), s.disabled(CommandId::Documentation)), (None, None));
    s.dispatch(Command::Documentation);
    settle(&mut s, |s| s.state().documentation().is_some());
    let shown = s.state().documentation().unwrap();
    assert!(shown.preview.doc.text.contains("Orders as the shop sends them"), "{}", shown.preview.doc.text);
    s.dispatch(Command::Usages);
    settle(&mut s, |s| s.state().results().is_some_and(|r| r.kind == ResultsKind::Usages && !r.hits().is_empty()));
    let root = s.state().project().unwrap().root().to_owned();
    let hits: Vec<(String, usize)> = s.state().results().unwrap().hits().iter().map(|h| (Path::new(&*h.path).strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"), h.line)).collect();
    assert_eq!(hits, [("analytics/models/orders.sql".to_owned(), 2), ("analytics/models/schema.yml".to_owned(), 14)]);
    // Resting the pointer on the name links and documents it, although it is in a string.
    let at = ORDERS.lines().nth(2).unwrap().find("stg").unwrap() + 2;
    let tab = s.state().tabs().iter().find(|t| t.source.ends_with("orders.sql")).unwrap().id();
    settle(&mut s, |s| s.state().view(tab).is_some_and(|v| v.highlights().is_some()));
    assert_eq!(s.state().view(tab).unwrap().linkable(2, at), Some(at - 2..at + 8));
    assert_eq!(s.state().view(tab).unwrap().linkable(0, ORDERS.find("table").unwrap()), None, "another string is not a link");
}

#[test]
fn typing_suggests_models_sources_and_macros() {
    let d = tempfile::tempdir().unwrap();
    let mut s = ready(d.path(), "analytics/models/orders.sql");
    let tab = s.state().active().unwrap().id();
    let write = |s: &mut Session, before: &str| {
        let (key, len) = { let doc = s.state().current_source().unwrap(); (doc.key(), doc.len_bytes()) };
        s.dispatch(Command::Edit { tab, expected: key, edits: vec![crate::text::TextEdit { range: 0..len, text: before.into() }], kind: EditKind::Replace });
        caret(s, before.len());
    };
    write(&mut s, "select * from {{ ref(");
    typed(&mut s, "'");
    settle(&mut s, |s| s.state().completion().is_some());
    assert_eq!(labels(&s), ["stg_orders"], "the quote opens it, without this model itself");
    typed(&mut s, "stg");
    assert_eq!(labels(&s), ["stg_orders"]);
    s.dispatch(Command::AcceptCompletion);
    assert!(text(&s).starts_with("select * from {{ ref('stg_orders"), "{}", text(&s));
    write(&mut s, "select * from {{ source('");
    assert_eq!(s.disabled(CommandId::Completion), None, "no SQL dialect is needed");
    s.dispatch(Command::Complete);
    settle(&mut s, |s| s.state().completion().is_some());
    assert_eq!(labels(&s), ["rates", "raw"]);
    write(&mut s, "select * from {{ source('rates', '");
    s.dispatch(Command::Complete);
    settle(&mut s, |s| s.state().completion().is_some());
    assert_eq!(labels(&s), ["vat"]);
    write(&mut s, "select {{ ");
    typed(&mut s, "ce");
    settle(&mut s, |s| s.state().completion().is_some());
    assert_eq!(labels(&s).first().map(String::as_str), Some("cents"));
    // An answer for a place the caret has left is dropped.
    write(&mut s, "from {{ ref('");
    s.dispatch(Command::Complete);
    caret(&mut s, 0);
    let rx = s.completions();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let c = rx.recv_blocking_timeout().unwrap_or(Completion::AnalysisWake);
        let last = matches!(c, Completion::Dbt { .. });
        s.dispatch(c);
        if last { break; }
        assert!(std::time::Instant::now() < until);
    }
    assert!(s.state().completion().is_none());
}

#[test]
fn a_model_is_neither_broken_reformatted_nor_kept_from_saving() {
    let d = tempfile::tempdir().unwrap();
    let mut s = ready(d.path(), "analytics/models/orders.sql");
    let tab = s.state().active().unwrap().id();
    s.dispatch(Command::SetSqlDialect(Some(Dialect::PostgreSql)));
    settle(&mut s, |s| s.problems_details().contains("Jinja"));
    assert!(s.state().diagnostics(tab).is_none_or(|f| f.items.is_empty()));
    s.dispatch(Command::Format(super::super::format_work::FormatKind::Format));
    settle(&mut s, |s| s.state().asking().is_none() && said(s, "Jinja"));
    assert_eq!(text(&s), ORDERS);
    // Completion of the query itself reads around the tags.
    let at = ORDERS.find(" as amount").unwrap();
    let expected = s.state().current_source().unwrap().key();
    let query = "with paid as (select 1 as total from {{ ref('stg_orders') }}) select paid. from paid -- {{ x }}";
    s.dispatch(Command::Edit { tab, expected, edits: vec![crate::text::TextEdit { range: 0..ORDERS.len(), text: query.into() }], kind: EditKind::Replace });
    assert!(at > 0);
    caret(&mut s, query.find("paid. ").unwrap() + 5);
    s.dispatch(Command::Complete);
    settle(&mut s, |s| s.state().completion().is_some());
    assert_eq!(labels(&s), ["total"]);
    let path = s.state().current_source().unwrap().source().to_owned();
    s.dispatch(Command::SetFormatOnSave(true));
    s.dispatch(Command::Save { tab });
    settle(&mut s, |s| !s.state().tab_dirty(tab));
    assert_eq!(std::fs::read_to_string(path).unwrap(), query);
    // Plain SQL is still checked.
    show(&mut s, "query.sql");
    s.dispatch(Command::SetSqlDialect(Some(Dialect::PostgreSql)));
    let tab = s.state().active().unwrap().id();
    settle(&mut s, |s| s.state().diagnostics(tab).is_some());
}

#[test]
fn unsaved_macros_and_moved_lines_are_followed() {
    let d = tempfile::tempdir().unwrap();
    let mut s = ready(d.path(), "analytics/macros/money.sql");
    caret(&mut s, 0);
    typed(&mut s, "\n\n");
    show(&mut s, "analytics/models/orders.sql");
    assert_eq!(definition(&mut s, "cents"), ("analytics/macros/money.sql".into(), 2), "the draft's line, not the saved file's");
}

/// A model of 60 lines and 20 columns on the next one, in chains of 100.
fn column_model(n: usize) -> String {
    if n % 100 == 99 { return format!("select {}", (0..20).map(|c| format!("{c} as c{c}")).collect::<Vec<_>>().join(", ")); }
    let from = format!("{{{{ ref('wide_{}') }}}}", n + 1);
    let columns: Vec<String> = (0..20).map(|c| format!("        cast(source.c{c} as varchar) as c{c}")).collect();
    let cases: Vec<String> = (0..20).map(|c| format!("    case when renamed.c{c} > 1 then coalesce(renamed.c{c}, 0) else renamed.c{c} end as c{c}")).collect();
    format!("with source as (\n    select * from {from}\n), renamed as (\n    select\n{}\n    from source\n)\nselect\n{}\nfrom renamed\nwhere renamed.c1 is not null\n", columns.join(",\n"), cases.join(",\n"))
}

/// What dbt files cost: whether a command is available and where the caret is, asked on every frame and key, and the
/// first and later answers in a project of 2,000 models with 200 macros.
#[test]
#[ignore = "release probe: run alone"]
fn dbt_costs_in_a_large_project() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("work/analytics");
    std::fs::create_dir_all(root.join("macros")).unwrap();
    let body = "select id, amount, status, created_at from source where amount > 0\n".repeat(60);
    for n in 0..2_000 {
        let dir = root.join(format!("models/m{}", n % 40));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("model_{n}.sql")), format!("with source as (select * from {{{{ ref('model_{}') }}}})\n{body}", n + 1)).unwrap();
        if n % 10 == 0 {
            std::fs::write(root.join(format!("macros/m{n}.sql")), format!("{{% macro m{n}(x) %}}{{{{ x }}}}{{% endmacro %}}\n")).unwrap();
            std::fs::write(dir.join(format!("m{n}.yml")), format!("models:\n  - name: model_{n}\n    description: Model {n}\n    columns: [{{name: id}}, {{name: amount}}]\n")).unwrap();
        }
    }
    std::fs::create_dir_all(root.join("models/wide")).unwrap();
    for n in 0..2_000 { std::fs::write(root.join(format!("models/wide/wide_{n}.sql")), column_model(n)).unwrap(); }
    let mut s = ready(d.path(), "query.sql");
    let time = |name: &str, n: usize, run: &mut dyn FnMut()| {
        let mut us: Vec<f64> = (0..n).map(|_| { let t = std::time::Instant::now(); run(); t.elapsed().as_secs_f64() * 1e6 }).collect();
        us.sort_by(f64::total_cmp);
        eprintln!("PROBE {name} median_us={:.1} p95_us={:.1} max_us={:.1}", us[n / 2], us[n * 95 / 100], us[n - 1]);
    };
    for (file, name) in [("query.sql", "orders"), ("analytics/models/m0/model_0.sql", "model_1"), ("analytics/models/schema.yml", "description")] {
        show(&mut s, file);
        on(&mut s, name);
        time(&format!("available {file}"), 1_000, &mut || { std::hint::black_box(s.disabled(CommandId::Definition)); });
        time(&format!("typed-key check {file}"), 1_000, &mut || { std::hint::black_box(s.state.dbt_completes()); });
    }
    // Columns: a check of a model that has all the others below it, and who uses one of its columns.
    show(&mut s, "analytics/models/wide/wide_0.sql");
    let tab = s.state().active().unwrap().id();
    for round in 0..6 {
        let expected = s.state().current_source().unwrap().key();
        let t = std::time::Instant::now();
        s.dispatch(Command::Edit { tab, expected, edits: vec![crate::text::TextEdit { range: 0..0, text: " ".into() }], kind: EditKind::Typing });
        let typed = t.elapsed();
        settle(&mut s, |s| { let v = s.state().view(tab).unwrap().snapshot().clone(); s.state().dbt_problems.get(&v.key().buffer).is_some_and(|f| f.describes(&v)) });
        eprintln!("PROBE column check round={round} key_ms={:.2} ms={:.2} rss_mib={:?}", typed.as_secs_f64() * 1e3, t.elapsed().as_secs_f64() * 1e3, memory_mib());
        on(&mut s, "c3 as");
        let t = std::time::Instant::now();
        s.dispatch(Command::Usages);
        settle(&mut s, |s| s.state().asking().is_none());
        eprintln!("PROBE column usages round={round} ms={:.2} hits={}", t.elapsed().as_secs_f64() * 1e3, s.state().results().unwrap().hits().len());
        show(&mut s, "analytics/models/wide/wide_0.sql");
    }
    show(&mut s, "analytics/models/m0/model_0.sql");
    on(&mut s, "model_1");
    for round in 0..6 {
        let t = std::time::Instant::now();
        s.dispatch(Command::Usages);
        settle(&mut s, |s| s.state().asking().is_none());
        eprintln!("PROBE usages round={round} ms={:.2} rss_mib={:?}", t.elapsed().as_secs_f64() * 1e3, memory_mib());
        let hits = s.state().results().unwrap().hits().len();
        assert_eq!(hits, 1);
        show(&mut s, "analytics/models/m0/model_0.sql");
        on(&mut s, "model_1");
    }
}
