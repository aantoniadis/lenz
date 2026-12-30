//! dbt run through the Session command seam. A stand-in plays dbt in most tests; `real_dbt_…` runs the one in the Python
//! environment that `LENZ_DBT` names, on DuckDB or, with `LENZ_DBT_PROFILE`, on the warehouse of that `profiles.yml`.
use super::{dbt::{caret, here, said, show}, dbt_columns::write, java_debug::slow, *};
use crate::{navigation::{Chosen, Scope}, test_results::Outcome};
use lenz_content::git::testing::{commit_all, git, write as put};

const PROFILES: &str = "shop:\n  target: dev\n  outputs:\n    dev: {type: duckdb, path: shop.duckdb, threads: 2}\n    prod: {type: duckdb, path: prod.duckdb, threads: 2}\n";

/// A dbt project in `analytics/`, committed, with a model that fails one of its tests.
fn project(d: &Path, trusted: bool) -> Session {
    let root = d.join("work");
    for (file, text) in [
        ("analytics/dbt_project.yml", "name: shop\nversion: '1.0'\nprofile: shop\n"), ("analytics/profiles.yml", PROFILES),
        ("analytics/seeds/raw_orders.csv", "id,amount\n1,100\n2,250\n3,\n"),
        ("analytics/models/stg_orders.sql", "select id, {{ cents('amount') }} as amount from {{ ref('raw_orders') }}\n"),
        ("analytics/models/orders.sql", "select\n  id,\n  amount\nfrom {{ ref('stg_orders') }}\n"),
        ("analytics/models/totals.sql", "select sum(amount) as total from {{ ref('orders') }}\n"),
        ("analytics/models/schema.yml", "models:\n  - name: orders\n    columns:\n      - name: id\n        data_tests: [unique]\n      - name: amount\n        data_tests:\n          - not_null\n"),
        ("analytics/macros/money.sql", "{% macro cents(column) %}{{ column }} / 100.0{% endmacro %}\n"),
        (".gitignore", "*.duckdb\ntarget/\nlogs/\n.venv\ntools/\ntold\n.user.yml\n"),
    ] { put(&root, file, text); }
    if let Some(profile) = std::env::var_os("LENZ_DBT_PROFILE") { std::fs::copy(profile, root.join("analytics/profiles.yml")).unwrap(); }
    git(&root, &["init", "-qb", "main"]);
    commit_all(&root, "one");
    let mut s = session(d);
    if trusted { let _ = s.state.semantics.set_trust(std::fs::canonicalize(&root).unwrap(), true, false, None); }
    s.dispatch(Command::OpenRoot(root));
    settle(&mut s, |s| scanned(s) && s.state().has_dbt());
    show(&mut s, "analytics/models/orders.sql");
    s.enable_text_input_for_test();
    s
}

fn choices(s: &mut Session, query: &str) -> Vec<(String, String, Option<&'static str>)> {
    s.dispatch(Command::SearchEverywhere { scope: Scope::Dbt, query: query.into() });
    s.state().navigation().unwrap().rows.iter().map(|r| (r.label.clone(), r.detail.clone(), r.disabled)).collect()
}

/// Takes the choice that starts with `label`, as Enter on it does.
fn choose(s: &mut Session, label: &str) {
    s.dispatch(Command::CloseSearchEverywhere);
    let rows = choices(s, "");
    let index = rows.iter().position(|r| r.0.starts_with(label)).unwrap_or_else(|| panic!("no {label} in {rows:#?}"));
    let revision = s.state().navigation().unwrap().revision;
    let Some(Chosen::Command(command)) = s.navigation_choice(revision, index) else { panic!("{label} does nothing: {:?}", rows[index]) };
    s.dispatch(Command::CloseSearchEverywhere);
    s.dispatch(command);
}

fn results(s: &Session) -> Vec<(String, String, u32, Outcome)> {
    let results = s.state().test_results();
    let root = s.state().project().unwrap().root().join("analytics");
    let mut all: Vec<_> = results.files().flat_map(|f| results.entries(f).iter().map(|e| (f.strip_prefix(&root).unwrap_or(f).to_string_lossy().into_owned(), e.name.clone(), e.line, e.outcome)).collect::<Vec<_>>()).collect();
    all.sort_by(|a, b| (&a.0, a.2, &a.1).cmp(&(&b.0, b.2, &b.1)));
    all
}

fn over(s: &mut Session, what: &str) { slow(s, what, |s| !s.state().test_results().running() && s.state().test_results().files().next().is_some()); }
fn idle(s: &mut Session, what: &str) { slow(s, what, |s| s.disabled(CommandId::DbtStop).is_some()); }
fn beside(s: &Session) -> (String, String) {
    let tab = s.state().shown(1).unwrap();
    (tab.title().to_string(), s.state().source(tab.id()).map(|t| source_text(t)).unwrap_or_default())
}

fn save(s: &mut Session) {
    let tab = s.state().active().unwrap().id();
    s.dispatch(Command::Save { tab });
    settle(s, |s| !s.state().tab_dirty(tab));
}

/// A `dbt` in the project's environment that notes its folder and arguments in `told`, and does `more`.
fn stand_in(root: &Path, more: &str) {
    super::go_debug::tool(&root.join("analytics/.venv/bin/python"), "");
    std::fs::write(root.join("analytics/.venv/pyvenv.cfg"), "version = 3.12.1\n").unwrap();
    super::go_debug::tool(&root.join("analytics/.venv/bin/dbt"), &format!("{{ echo \"${{PWD##*/}}\"; for a in \"$@\"; do echo \"$a\"; done; }} >> '{}/told'\n{more}", root.display()));
}
fn told(d: &Path) -> Vec<String> { std::fs::read_to_string(d.join("work/told")).unwrap_or_default().lines().map(str::to_owned).collect() }
fn labels<'a>(rows: &'a [(String, String, Option<&'static str>)]) -> Vec<&'a str> { rows.iter().map(|r| r.0.as_str()).collect() }

#[test]
fn the_choices_are_of_the_carets_place_and_say_where_they_run() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path(), true);
    let rows = choices(&mut s, "");
    assert_eq!(labels(&rows), [
        "Build orders", "Build orders and what uses it", "Build orders and what it needs", "Run orders without its tests", "Test orders", "Build orders from scratch",
        "Show rows of orders", "Show the SQL that dbt makes of orders", "Compare the SQL of orders with the last commit's", "What orders needs", "What uses orders",
        "Build local changes and what uses them", "Build branch changes and what uses them", "Compare the SQL of local changes with the last commit's", "Compare the SQL of branch changes with the base's",
        "Build the whole project", "Use target prod from now on",
    ]);
    assert_eq!((rows[0].1.as_str(), rows[1].1.as_str(), rows[5].1.as_str()), ("dev (duckdb) · dbt build --select orders --target dev", "dev (duckdb) · dbt build --select orders+ --target dev", "dev (duckdb) · dbt build --select orders --target dev --full-refresh"));

    // What is typed filters them, and is itself the last.
    let rows = choices(&mut s, "rows");
    assert_eq!(labels(&rows), ["Show rows of orders", "build “rows”"]);
    assert_eq!(choices(&mut s, "dbt test --select tag:nightly +orders").last().unwrap().1, "dev (duckdb) · dbt test --select tag:nightly +orders --target dev");
    assert!(choices(&mut s, "orders --full-refresh").last().unwrap().2.is_some(), "an option is not a selection");

    // The next runs are on another target when that is chosen, and every row says so.
    choose(&mut s, "Use target prod");
    assert!(said(&s, "dbt runs on prod (duckdb)"), "{:?}", s.state().notices());
    let rows = choices(&mut s, "");
    assert!(rows[0].1.starts_with("prod (duckdb) · dbt build --select orders --target prod"), "{rows:#?}");
    assert_eq!(rows.last().unwrap().0, "Use target dev from now on");
    s.dispatch(Command::CloseSearchEverywhere);

    // An unsaved model runs only as its rows; a seed and a test have choices of their own.
    s.dispatch(Command::InsertText { text: " ".into(), kind: crate::text::EditKind::Typing });
    let rows = choices(&mut s, "");
    let of = |label: &str| rows.iter().find(|r| r.0.starts_with(label)).unwrap_or_else(|| panic!("{label}: {rows:#?}")).2;
    assert_eq!((of("Build orders"), of("Show rows of orders as it is, unsaved"), of("Build the whole project")), (Some("Save the file first"), None, None));
    s.dispatch(Command::CloseSearchEverywhere);
    show(&mut s, "analytics/seeds/raw_orders.csv");
    let rows = choices(&mut s, "");
    assert!(labels(&rows).contains(&"Run raw_orders without its tests") && !labels(&rows).iter().any(|l| l.contains("needs") || l.contains("SQL that")), "{rows:#?}");
    assert!(rows.iter().any(|r| r.1.contains("dbt seed --select raw_orders")));
    s.dispatch(Command::CloseSearchEverywhere);
    show(&mut s, "analytics/models/schema.yml");
    settle(&mut s, |s| s.state().active().unwrap().tests.is_some());
    assert!(s.dbt_choose_at(7));
    assert_eq!(labels(&choices(&mut s, ""))[..3], ["Test not_null_orders_amount", "Show the rows that fail not_null_orders_amount", "Show the SQL that dbt makes of not_null_orders_amount"]);
    s.dispatch(Command::CloseSearchEverywhere);
    assert!(s.dbt_choose_at(1));
    assert_eq!(choices(&mut s, "")[0].0, "Build orders");
    s.dispatch(Command::CloseSearchEverywhere);
    show(&mut s, "analytics/macros/money.sql");
    assert_eq!(choices(&mut s, "")[0].0, "Build local changes and what uses them", "a macro is run by no one");
    assert_eq!(s.disabled(CommandId::DbtActions), None);
}

#[test]
fn nothing_runs_in_a_folder_that_is_not_trusted_or_with_unsaved_files() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path(), false);
    stand_in(&d.path().join("work"), "");
    for label in ["Build orders", "Show rows of orders", "Show the SQL", "Build local changes", "Compare the SQL of branch"] {
        choose(&mut s, label);
        assert!(said(&s, "This folder is restricted, and dbt runs its code"), "{label}: {:?}", s.state().notices());
        // Asked once.
        assert_eq!(s.trust_text().is_some_and(|t| t.contains("dbt, which runs")), label == "Build orders", "{label}");
        assert!(!s.state().test_results().running() && s.disabled(CommandId::DbtStop).is_some(), "{label}");
        s.dispatch(Command::TrustChoice(TrustChoice::StayRestricted));
    }
    assert!(told(d.path()).is_empty());
    let _ = s.state.semantics.set_trust(std::fs::canonicalize(d.path().join("work")).unwrap(), true, false, None);
    show(&mut s, "analytics/macros/money.sql");
    s.dispatch(Command::InsertText { text: " ".into(), kind: crate::text::EditKind::Typing });
    assert!(s.state().tab_dirty(s.state().active().unwrap().id()));
    show(&mut s, "analytics/models/orders.sql");
    for label in ["Build orders", "Show the SQL", "Build the whole project"] {
        choose(&mut s, label);
        assert!(said(&s, "Save money.sql"), "{label}: {:?}", s.state().notices());
    }
    assert!(told(d.path()).is_empty());
}

#[test]
fn a_run_has_its_target_and_work_behind_the_editor_stops() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path(), true);
    stand_in(&d.path().join("work"), "[ \"$1\" = show ] && { trap 'echo cancelled >> told; exit 1' INT; while :; do sleep 0.05; done; }; exit 0");
    choose(&mut s, "Build orders and what uses it");
    slow(&mut s, "the run", |s| !told(d.path()).is_empty() && !s.state().test_results().running());
    let args = told(d.path());
    assert_eq!(args[..2], ["analytics", "build"], "{:?}", s.state().notices());
    assert!(args.windows(2).any(|a| a == ["--select", "orders+"]) && args.windows(2).any(|a| a == ["--target", "dev"]), "{args:?}");

    std::fs::remove_file(d.path().join("work/told")).unwrap();
    s.dispatch(Command::Dbt(DbtCommand::Here(DbtAct::Rows)));
    slow(&mut s, "its start", |_| told(d.path()).iter().any(|a| a == "--profiles-dir"));
    let args = told(d.path());
    let own = d.path().join("work/analytics").to_string_lossy().into_owned();
    assert!(args.windows(2).any(|a| a[0] == "--target-path" && !a[1].starts_with(&own)) && args.windows(2).any(|a| a == ["--limit", "500"]), "{args:?}");
    let rows = choices(&mut s, "");
    assert_eq!(rows[0].0, "Stop: reading rows of orders on dev (duckdb)");
    choose(&mut s, "Stop");
    assert_eq!(s.disabled(CommandId::DbtStop), Some("dbt does nothing behind the editor now"));
    assert!(said(&s, "stopped reading rows"), "{:?}", s.state().notices());
    // Told as from a terminal, so that it cancels its query; so it is when Lenz closes.
    let cancelled = || std::fs::read_to_string(d.path().join("work/analytics/told")).unwrap_or_default().lines().count();
    slow(&mut s, "the cancelling", |_| cancelled() == 1);
    std::fs::remove_file(d.path().join("work/told")).unwrap();
    s.dispatch(Command::Dbt(DbtCommand::Here(DbtAct::Rows)));
    slow(&mut s, "its start again", |_| told(d.path()).iter().any(|a| a == "--profiles-dir"));
    drop(s);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while cancelled() < 2 { assert!(std::time::Instant::now() < until, "it goes on after Lenz"); std::thread::sleep(Duration::from_millis(10)); }
}

#[test]
fn the_table_beside_a_model_is_not_opened_in_the_next_session() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path(), true);
    stand_in(&d.path().join("work"), "echo '[{\"id\": 1}]'");
    s.dispatch(Command::Dbt(DbtCommand::Here(DbtAct::Rows)));
    slow(&mut s, "the table", |s| s.state().shown(1).is_some_and(|t| t.title() == "orders (dev).csv"));
    s.dispatch(Command::FocusPane(1));
    s.checkpoint_workspace();
    let saved = s.state().places.workspace.clone().unwrap();
    assert_eq!(saved.tabs.iter().map(|t| t.path.file_name().unwrap().to_str().unwrap()).collect::<Vec<_>>(), ["orders.sql"]);
    // Asked again, the open table is read again.
    stand_in(&d.path().join("work"), "echo '[{\"id\": 1}, {\"id\": 2}]'");
    s.dispatch(Command::FocusPane(0));
    s.dispatch(Command::Dbt(DbtCommand::Here(DbtAct::Rows)));
    slow(&mut s, "the new rows", |s| beside(s).1.lines().count() == 3);
    assert_eq!(s.state().tabs().iter().filter(|t| t.title() == "orders (dev).csv").count(), 1);
}

#[test]
fn a_model_shows_what_it_needs_and_what_uses_it() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path(), false);
    let shown = |s: &Session| -> Vec<String> { let r = s.state().results().unwrap(); (0..r.hits().len()).filter_map(|i| r.call(i)).map(|c| format!("{}{} {}", "  ".repeat(c.depth.into()), c.name, c.label)).collect() };
    s.dispatch(Command::Dbt(DbtCommand::Here(DbtAct::Lineage(crate::semantics::hierarchy::Direction::Upstream))));
    settle(&mut s, |s| shown(s).len() == 2);
    assert_eq!(shown(&s), ["orders model", "  stg_orders model"]);
    assert!(s.state().results().unwrap().kind().starts_with("What orders needs"), "{}", s.state().results().unwrap().kind());
    s.dispatch(Command::ToggleCall(1));
    settle(&mut s, |s| shown(s).len() == 3);
    assert_eq!(shown(&s)[2], "    raw_orders seed");
    s.dispatch(Command::Dbt(DbtCommand::Here(DbtAct::Lineage(crate::semantics::hierarchy::Direction::Downstream))));
    settle(&mut s, |s| shown(s).len() == 2);
    assert_eq!(shown(&s), ["orders model", "  totals model"], "it turns around");
}

#[test]
fn real_dbt_compares_a_branch_and_runs_what_is_typed_on_a_chosen_target() {
    let Some(venv) = std::env::var_os("LENZ_DBT") else { return };
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("work");
    std::fs::create_dir_all(root.join("analytics")).unwrap();
    std::os::unix::fs::symlink(venv, root.join("analytics/.venv")).unwrap();
    let mut s = project(d.path(), true);
    git(&root, &["checkout", "-qb", "topic"]);
    put(&root, "analytics/models/totals.sql", "select max(amount) as total from {{ ref('orders') }}\n");
    commit_all(&root, "two");
    s.dispatch(Command::Dbt(DbtCommand::Here(DbtAct::Compare(crate::session::dbt_work::run::Against::Branch))));
    idle(&mut s, "the comparison");
    let (before, after) = s.dbt.runs.compared().unwrap_or_else(|| panic!("{:?}", s.state().notices()));
    assert!(std::fs::read_to_string(before).unwrap().contains("sum(") && std::fs::read_to_string(after).unwrap().contains("max("));
    choose(&mut s, "Use target prod");
    s.dispatch(Command::CloseSearchEverywhere);
    let last = choices(&mut s, "seed raw_orders").len() - 1;
    let revision = s.state().navigation().unwrap().revision;
    let Some(Chosen::Command(command)) = s.navigation_choice(revision, last) else { panic!() };
    s.dispatch(command);
    over(&mut s, "the seed");
    assert_eq!(results(&s), [("seeds/raw_orders.csv".into(), "raw_orders".into(), 1, Outcome::Passed)], "{:?}", s.state().notices());
    if std::env::var_os("LENZ_DBT_PROFILE").is_none() { assert!(root.join("analytics/prod.duckdb").is_file()); }
}

#[test]
fn real_dbt_builds_reads_compiles_and_compares() {
    let Some(venv) = std::env::var_os("LENZ_DBT") else { return };
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("work");
    std::fs::create_dir_all(root.join("analytics")).unwrap();
    std::os::unix::fs::symlink(venv, root.join("analytics/.venv")).unwrap();
    let mut s = project(d.path(), true);

    // Rows leave nothing beside the project's files (but for the database).
    s.dispatch(Command::Dbt(DbtCommand::Here(DbtAct::Rows)));
    idle(&mut s, "the refusal of rows that are not there");
    assert!(!root.join("analytics/.user.yml").exists() && !root.join("analytics/logs").exists() && !root.join("analytics/target").exists());

    choose(&mut s, "Build orders and what it needs");
    over(&mut s, "the build");
    let found = results(&s);
    assert_eq!(found, [
        ("models/orders.sql".into(), "orders".into(), 1, Outcome::Passed), ("models/schema.yml".into(), "orders › unique_orders_id".into(), 5, Outcome::Passed),
        ("models/schema.yml".into(), "orders › not_null_orders_amount".into(), 8, Outcome::Failed), ("models/stg_orders.sql".into(), "stg_orders".into(), 1, Outcome::Passed), ("seeds/raw_orders.csv".into(), "raw_orders".into(), 1, Outcome::Passed),
    ], "{:?}", s.state().notices());

    // Only what failed runs again, on the same target.
    s.dispatch(Command::RerunTests { failed: true });
    assert!(s.state().test_results().running(), "{:?}", s.state().notices());
    over(&mut s, "the failed test");
    assert_eq!(s.test_runs.last_configuration().unwrap().name, "dbt build 1 that did not pass · dev");

    s.dispatch(Command::Dbt(DbtCommand::Here(DbtAct::Rows)));
    idle(&mut s, "the rows");
    slow(&mut s, "the table", |s| s.state().shown(1).is_some_and(|t| s.state().source(t.id()).is_some()));
    let (title, text) = beside(&s);
    assert_eq!(title, "orders (dev).csv", "{:?}", s.state().notices());
    assert!(text.starts_with("id,amount\n1") && text.lines().count() == 4 && text.contains("NULL"), "{text}");
    assert!(s.state().csv(s.state().shown(1).unwrap().id()).is_some(), "as a table");
    assert_eq!(here(&s).0, "analytics/models/orders.sql", "the keys stay in the model");

    // The rows of what is typed and not saved.
    let end = source_text(s.state().current_source().unwrap()).len();
    caret(&mut s, end);
    s.dispatch(Command::InsertText { text: "where id = 2\n".into(), kind: crate::text::EditKind::Typing });
    assert_eq!(s.disabled(CommandId::DbtCompiled), Some("Save the file first"));
    s.dispatch(Command::Dbt(DbtCommand::Here(DbtAct::Rows)));
    idle(&mut s, "the unsaved rows");
    slow(&mut s, "the table again", |s| beside(s).1.lines().count() == 2);
    assert!(said(&s, "1 row of orders, unsaved on dev"), "{:?}", s.state().notices());

    save(&mut s);
    s.dispatch(Command::Dbt(DbtCommand::Here(DbtAct::Compiled)));
    idle(&mut s, "the SQL");
    slow(&mut s, "its tab", |s| beside(s).0 == "orders.sql" && !beside(s).1.is_empty());
    assert!(beside(&s).1.contains("stg_orders") && !beside(&s).1.contains("ref("), "{:?}", beside(&s));

    choose(&mut s, "Compare the SQL of orders");
    idle(&mut s, "the comparison");
    assert!(s.test_difference_pending(), "{:?}", s.state().notices());
    let (before, after) = s.dbt.runs.compared().unwrap();
    assert!(!std::fs::read_to_string(before).unwrap().contains("id = 2") && std::fs::read_to_string(after).unwrap().contains("id = 2"));

    // A macro changes what uses it: the SQL of stg_orders alone, and a build of all below it.
    put(&root, "analytics/macros/money.sql", "{% macro cents(column) %}{{ column }} / 10.0{% endmacro %}\n");
    choose(&mut s, "Compare the SQL of local changes");
    idle(&mut s, "the comparison of all");
    let (before, after) = s.dbt.runs.compared().unwrap_or_else(|| panic!("{:?}", s.state().notices()));
    assert!(before.join("models/stg_orders.sql").is_file() && after.join("models/orders.sql").is_file() && !after.join("models/totals.sql").exists());
    choose(&mut s, "Build local changes");
    slow(&mut s, "the build of changes", |s| s.state().test_results().running());
    over(&mut s, "the build of changes");
    // The seed's result is that of the build before.
    let names: Vec<String> = results(&s).into_iter().map(|r| r.1).collect();
    assert_eq!(names, ["orders", "orders › unique_orders_id", "orders › not_null_orders_amount", "stg_orders", "totals", "raw_orders"], "{:?}", s.state().notices());
    assert_eq!(git(&root, &["status", "--porcelain"]), " M analytics/macros/money.sql\n M analytics/models/orders.sql\n", "nothing of Lenz's is left in the project");

    // What dbt says of a mistake is said.
    s.dispatch(Command::InsertText { text: "{{ ref('nope') }}\n".into(), kind: crate::text::EditKind::Typing });
    save(&mut s);
    s.dispatch(Command::Dbt(DbtCommand::Here(DbtAct::Compiled)));
    idle(&mut s, "the refusal");
    assert!(said(&s, "nope"), "{:?}", s.state().notices());
}

/// Waits until the workspace of the shown file is known.
fn here_settled(s: &mut Session) {
    settle(s, |s| s.state.semantics.resolved_source(s.state().current_source().unwrap().source_meta()).is_some_and(|(_, root)| root.is_some()));
}

#[test]
fn dbt_1_has_no_server_and_is_not_said_to_miss_one() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path(), true);
    let root = d.path().join("work");
    let of = |s: &Session| s.state.semantics.view_source(s.state().current_source().unwrap().source_meta(), false);
    here_settled(&mut s);
    assert!(of(&s).is_none(), "{:?}", of(&s).map(|v| v.status));
    // Where the project's environment has a dbt 2, it serves the project's SQL.
    stand_in(&root, "");
    std::fs::create_dir_all(root.join("analytics/.venv/lib/python3.12/site-packages/dbt-2.0.20.dist-info")).unwrap();
    let project = std::fs::canonicalize(root.join("analytics")).unwrap();
    assert_eq!(crate::run_config::dbt::second(&project, Some(&project), Some("/none".as_ref())), Some(project.join(".venv/bin/dbt")));
    std::fs::rename(root.join("analytics/.venv/lib/python3.12/site-packages/dbt-2.0.20.dist-info"), root.join("analytics/.venv/lib/python3.12/site-packages/dbt_core-1.12.8.dist-info")).unwrap();
    assert_eq!(crate::run_config::dbt::second(&project, Some(&project), Some("/none".as_ref())), None);
}

/// dbt 2's own server finds what only it can: a column whose type does not fit.
#[test]
fn real_dbt_2_reports_what_its_server_finds() {
    let Some(venv) = std::env::var_os("LENZ_DBT") else { return };
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("work");
    put(&root, "analytics/dbt_project.yml", "");
    std::os::unix::fs::symlink(venv, root.join("analytics/.venv")).unwrap();
    // Its types are checked where the project asks for it.
    let strict = "name: shop\nversion: '1.0'\nprofile: shop\nmodels:\n  shop:\n    +static_analysis: strict\nseeds:\n  shop:\n    +static_analysis: strict\n";
    let mut s = project(d.path(), true);
    put(&root, "analytics/dbt_project.yml", strict);
    let second = crate::run_config::dbt::second(&root.join("analytics"), Some(&root), Some("/none".as_ref())).is_some();
    if !second { assert!(s.state.semantics.view_source(s.state().current_source().unwrap().source_meta(), false).is_none()); return }
    super::test_runs::provider(&mut s, d.path(), "dbt", "executable", "dbt".into());
    show(&mut s, "analytics/models/totals.sql");
    slow(&mut s, "dbt's server", |s| s.state.semantics.view_source(s.state().current_source().unwrap().source_meta(), false).is_some_and(|v| v.status == semantics::Status::Ready));
    let tab = s.state().active().unwrap().id();
    // It says what Lenz cannot know, and a wrong column once, whoever finds it.
    for (text, says) in [("select date_trunc(id, amount) as x from {{ ref('orders') }}\n", "date_trunc"), ("select nope from {{ ref('orders') }}\n", "nope")] {
        write(&mut s, text);
        save(&mut s);
        slow(&mut s, "a problem of dbt's", |s| s.state().diagnostics(tab).is_some_and(|f| f.items.iter().any(|i| i.source.as_deref() == Some("dbt") && i.message.contains(says))));
        settle(&mut s, |s| s.state().diagnostics(tab).is_some_and(|f| f.items.len() == 1));
    }
    assert!(std::fs::read_to_string(root.join(".gitignore")).unwrap().ends_with(".user.yml\n"));
}
