//! Agents in Lenz SQL, through the real port: a stand-in for Claude Code calls the tools, and what it hears and what the
//! user sees are checked on real files.
use super::*;
use crate::connections::Kind;
use code_core::session::Command as Code;
use lenz_agent::companion::{Folders, stand_in::{self, Claude}};
use serde_json::{Value as Json, json};

const SHOP: &str = "create table customers(id integer primary key, name text, photo blob);
    create table orders(id integer primary key, customer_id integer not null references customers(id), total decimal, note text);
    create view big as select * from orders where total > 15;
    insert into customers values (1, 'Ada', x'0102'), (2, 'Bob', null);
    insert into orders values (1, 1, 10.5, ''), (2, 2, 20, null), (3, 1, 30, 'third');";
/// Runs until it is stopped.
const ENDLESS: &str = "with recursive c(x) as (select 1 union all select x + 1 from c) select count(*) from c";

pub(super) struct Agent { pub claude: Claude }

impl Fixture {
    /// Turns AI Features on and connects a stand-in, with `console` in front.
    pub(super) fn agent(&mut self, console: &str) -> Agent {
        let real = self.dir.path().canonicalize().unwrap();
        for dir in ["claude", "run"] { std::fs::create_dir_all(real.join(dir)).unwrap(); }
        self.editor.set_claude_folders(Folders { claude: Some(real.join("claude")), runtime: real.join("run") });
        self.open(&self.console(console), "select 1");
        let env = self.editor.claude_env_for_test();
        let claude = std::thread::spawn(move || Claude::start(&env, 1).unwrap());
        self.settle(|_, e| !e.claudes_for_test().is_empty());
        Agent { claude: claude.join().unwrap() }
    }

    /// Starts a call, which goes on while Lenz SQL is driven.
    pub(super) fn calls(&self, agent: &Agent, tool: &str, given: Json) -> std::thread::JoinHandle<(String, bool)> {
        let ((port, token), tool) = (agent.claude.address(), tool.to_owned());
        std::thread::spawn(move || stand_in::tool(port, &token, &tool, &given).unwrap())
    }

    /// A call's answer, and whether it is a refusal.
    pub(super) fn answer(&mut self, call: std::thread::JoinHandle<(String, bool)>) -> (String, bool) {
        self.settle(|_, _| call.is_finished());
        call.join().unwrap()
    }

    pub(super) fn ask(&mut self, agent: &Agent, tool: &str, given: Json) -> (String, bool) {
        let call = self.calls(agent, tool, given);
        self.answer(call)
    }

    /// The JSON of an answer to `query`, after its first line.
    fn rows(&mut self, agent: &Agent, sql: &str) -> Json {
        let (said, refused) = self.ask(agent, "query", json!({ "sql": sql }));
        assert!(!refused, "{said}");
        let body = said.split_once('\n').unwrap().1;
        let end = body.rfind('}').unwrap();
        serde_json::from_str(&body[..=end]).unwrap()
    }

    /// Waits until an agent's query runs, which is not the one before it that still ends.
    fn endless(&mut self, agent: &Agent) -> std::thread::JoinHandle<(String, bool)> {
        self.settle(|s, _| s.agent_status().is_none());
        let call = self.calls(agent, "query", json!({ "sql": ENDLESS }));
        self.settle(|s, _| s.agent_status().is_some());
        call
    }

    fn listed(&self) -> String { std::fs::read_to_string(self.dir.path().join("config/lenz-sql/connections.toml")).unwrap() }
}

/// A window looks after Lenz Code's session only when that says something changed.
#[test]
fn what_an_agent_says_is_a_change_of_the_session() {
    let mut f = fixture(&[("Shop", SHOP)]);
    let agent = f.agent("Shop");
    let call = f.calls(&agent, "schema", json!({}));
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < until, "no call came");
        let Ok(c) = f.editor.completions().try_recv() else { std::thread::sleep(Duration::from_millis(1)); continue };
        let effect = f.editor.dispatch(c);
        let words = f.editor.agent_words();
        if words.is_empty() { continue; }
        assert!(effect.repaint);
        break;
    }
    // Nobody answers this one: its words are dropped here.
    drop(call);
}

#[test]
fn an_agent_reads_the_schema_and_rows_in_a_session_of_its_own() {
    let mut f = fixture(&[("Shop", SHOP), ("Other", SHOP)]);
    let agent = f.agent("Shop");
    let (said, refused) = f.ask(&agent, "schema", json!({}));
    assert!(!refused, "{said}");
    let schema: Json = serde_json::from_str(&said).unwrap();
    assert_eq!(schema["connections"], json!([{ "id": "Shop", "name": "Shop", "kind": "SQLite", "production": false, "you_may_read_rows": true }]));
    assert_eq!(schema["tables"].as_array().unwrap().len(), 3);
    assert_eq!(schema["tables"][0], json!({ "view": "big", "columns": "id INTEGER, customer_id INTEGER, total decimal, note TEXT" }));
    // Narrowed by a column's name.
    let (said, _) = f.ask(&agent, "schema", json!({ "find": "PHOTO" }));
    assert_eq!(serde_json::from_str::<Json>(&said).unwrap()["tables"].as_array().unwrap().len(), 1);
    // In full, by a name in another case; an unknown one is said.
    let (said, refused) = f.ask(&agent, "schema", json!({ "tables": ["Orders", "nothing"] }));
    assert!(!refused, "{said}");
    let (body, left) = said.split_once('\n').unwrap();
    let table = &serde_json::from_str::<Json>(body).unwrap()["tables"][0];
    assert_eq!((&table["name"], &table["primary_key"], &table["references"]), (&json!("orders"), &json!(["id"]), &json!([{ "columns": ["customer_id"], "table": "customers", "its_columns": ["id"] }])));
    assert_eq!(left, "There is no table or view nothing.");

    let got = f.rows(&agent, "select o.id, o.total, o.note, c.photo from orders o join customers c on c.id = o.customer_id order by 1;");
    assert_eq!(got["rows"], json!([[1, 10.5, "", "<2 bytes>"], [2, 20, null, null], [3, 30, "third", "<2 bytes>"]]), "NULL apart from empty text");
    assert_eq!((&got["columns"][0], &got["more"]), (&json!(["id", "INTEGER"]), &json!(false)));
    let (said, _) = f.ask(&agent, "query", json!({ "sql": "select id from orders", "limit": 2 }));
    assert!(said.starts_with(crate::agent::DATA) && said.ends_with("There are more rows than these 2."), "{said}");
    // The database's own message, without where the file is.
    let (said, refused) = f.ask(&agent, "query", json!({ "sql": "select nope from orders" }));
    assert!(refused && said.contains("nope"), "{said}");
    let (said, _) = f.ask(&agent, "query", json!({ "sql": "select file from pragma_database_list" }));
    assert!(!said.contains(".db"), "{said}");
    // The user's pane shows none of it; the history lists each by who ran it.
    assert!(f.sql.results(&f.editor).is_none());
    let rows = f.sql.history_rows(&f.editor);
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|r| r.detail.ends_with(" · Claude")), "{rows:?}");
    assert!(rows[1].failed);
    // Only the connection in front.
    let (said, refused) = f.ask(&agent, "query", json!({ "sql": "select 1", "connection": "Other" }));
    assert!(refused && said.contains("`Shop`"), "{said}");
}

#[test]
fn only_one_statement_that_reads_runs() {
    use crate::agent::readable;
    let kinds = Kind::ALL;
    for sql in ["select 1", "  -- a note\n select 1 ;", "(select 1) union (select 2)", "with a as (select 1) select * from a", "values (1)", "explain select 1", "EXPLAIN ANALYZE select 1",
        "explain (analyze, buffers) select 1", "explain query plan select 1", "explain (select 1)", "select 'insert into t', \"delete\" from t", "select query from pg_stat_activity"] {
        for kind in kinds { assert!(readable(sql, kind).is_ok(), "{sql} on {kind:?}: {:?}", readable(sql, kind)); }
    }
    for sql in ["", "-- nothing", "select 1; select 2", "insert into t values (1)", "update t set a = 1", "delete from t", "drop table t", "attach 'x.db' as x", "pragma user_version = 3", "copy t to 'x.csv'",
        "explain analyze insert into t values (1)", "explain analyze copy t to 'x.csv'", "explain (analyze) copy t to 'x.csv'", "vacuum into 'x.db'", "set a = 1", "call f()", "do $$ begin end $$",
        "install httpfs", "begin", "commit", "\"select\" 1", "select load_extension('x')"] {
        for kind in kinds { assert!(readable(sql, kind).is_err(), "{sql} on {kind:?}"); }
    }
    for sql in ["select pg_terminate_backend(1)", "select PG_CATALOG . pg_cancel_backend (1)", "select \"pg_reload_conf\"()", "select set_config('a', 'b', false)", "select pg_advisory_lock(1)",
        "select pg_try_advisory_xact_lock(1)", "select pg_read_file('/etc/passwd')", "select * from pg_ls_dir('/')", "select lo_import('/etc/passwd')", "select * from dblink('a', 'b') as t(a int)",
        "select query_to_xml('delete from t', true, true, '')", "select U&\"pg_reload\\005fconf\"()", "select pg_switch_wal /* now */ ()", "with a as (select pg_notify('a', 'b')) select * from a"] {
        for kind in [Kind::Postgresql, Kind::Redshift] { assert!(readable(sql, kind).is_err(), "{sql} on {kind:?}"); }
    }
    assert_eq!(readable(" select 1 ; -- done", Kind::Sqlite).unwrap(), "select 1");
}

#[test]
fn a_connections_rows_are_for_agents_only_where_the_user_says_so() {
    let mut f = fixture(&[("Shop", SHOP)]);
    let agent = f.agent("Shop");
    f.rows(&agent, "select 1");
    let link = f.sql.links[0].serial;
    let running = f.endless(&agent);
    f.run(Command::AgentRows);
    let (said, refused) = f.answer(running);
    assert!(refused && said.contains("keeps this connection's rows"), "{said}");
    assert!(f.listed().contains("agent_rows = false"), "{}", f.listed());
    let (said, refused) = f.ask(&agent, "query", json!({ "sql": "select 1" }));
    assert!(refused && said.contains("Agent Sees Rows"), "{said}");
    let (said, _) = f.ask(&agent, "schema", json!({}));
    assert!(said.contains("\"you_may_read_rows\":false") && said.contains("customers"), "{said}");
    f.run(Command::AgentRows);
    assert!(!f.listed().contains("agent_rows"), "what goes without saying is not written: {}", f.listed());
    f.rows(&agent, "select 1");
    assert_eq!(f.sql.links[0].serial, link, "the user's own session stayed open");

    // A Production one has no rows for agents, unless the list says so.
    let list = f.dir.path().join("config/lenz-sql/connections.toml");
    let text = f.listed();
    for (more, rows) in [("production = true\n", false), ("production = true\nagent_rows = true\n", true), ("agent_rows = false\n", false)] {
        std::fs::write(&list, format!("{text}{more}")).unwrap();
        f.sql.run(Command::Reload, &mut f.editor).unwrap();
        assert_eq!(f.sql.connections()[0].agent_rows(), rows, "{more}");
    }
}

#[test]
fn the_form_asks_what_agents_may_do_and_a_production_tag_takes_rows_back() {
    let mut f = fixture(&[("Shop", SHOP)]);
    f.run(Command::AddConnection);
    let shown = |f: &Fixture| match f.sql.dialog() { Some(Dialog::Form(form)) => (form.fields().contains(&Field::AgentRows), form.value(Field::AgentRows).to_owned()), _ => panic!() };
    assert!(!shown(&f).0, "nothing about agents while AI Features are off");
    f.run(Command::Dismiss);
    f.agent("Shop");
    f.run(Command::AddConnection);
    assert_eq!(shown(&f), (true, "yes".into()));
    f.run(Command::FormFocus(Stop::Field(Field::Production)));
    f.run(Command::FormText("yes".into()));
    assert_eq!(shown(&f), (true, "no".into()));
    f.run(Command::FormFocus(Stop::Field(Field::AgentRows)));
    f.run(Command::FormText("yes".into()));
    assert_eq!(shown(&f), (true, "yes".into()), "the user can give them back");
    let path = f.dir.path().join("Shop.db").display().to_string();
    for (field, text) in [(Field::Name, "Live"), (Field::Path, path.as_str())] {
        f.run(Command::FormFocus(Stop::Field(field)));
        f.run(Command::FormText(text.into()));
    }
    f.run(Command::FormSave);
    assert!(f.listed().contains("production = true\nagent_rows = true"), "{}", f.listed());
}

#[test]
fn whatever_ends_a_query_answers_its_agent_and_leaves_the_users_run_alone() {
    let mut f = fixture(&[("Shop", SHOP)]);
    let agent = f.agent("Shop");
    let running = f.endless(&agent);
    assert!(f.sql.status(&f.editor).starts_with("Claude: querying Shop · "), "{}", f.sql.status(&f.editor));
    // The user's own run goes on beside it.
    f.sql.run(Command::Run, &mut f.editor).unwrap();
    f.settle(|s, _| s.run.is_none());
    assert_eq!(f.states(), [State::Done]);
    let waits = f.calls(&agent, "query", json!({ "sql": "select 2" }));
    f.settle(|s, _| s.desk.waiting() == 1);
    f.sql.run(Command::StopAgentQuery, &mut f.editor).unwrap();
    for call in [running, waits] { let (said, refused) = f.answer(call); assert!(refused && said.contains("stopped this query"), "{said}"); }
    f.settle(|s, _| !s.busy());
    assert_eq!(f.sql.ready(&Command::StopAgentQuery, &f.editor), Err("No agent runs a query"));
    assert!(f.sql.history_rows(&f.editor).iter().any(|r| r.detail.contains("stopped · Claude")));

    // Time.
    let running = f.endless(&agent);
    let ahead = Instant::now() + Duration::from_secs(46);
    f.sql.config.clock = Arc::new(move || ahead);
    let (said, refused) = f.answer(running);
    assert!(refused && said.contains("Stopped after 45 s"), "{said}");
    f.sql.config.clock = Arc::new(Instant::now);

    // A full queue.
    let running = f.endless(&agent);
    let mut waiting = Vec::new();
    for n in 1..=8 {
        waiting.push(f.calls(&agent, "query", json!({ "sql": "select 2" })));
        f.settle(|s, _| s.desk.waiting() == n);
    }
    let (said, refused) = f.ask(&agent, "query", json!({ "sql": "select 2" }));
    assert!(refused && said.contains("Too many"), "{said}");

    // The connection closes.
    f.sql.run(Command::Disconnect, &mut f.editor).unwrap();
    for call in waiting.into_iter().chain([running]) { let (said, refused) = f.answer(call); assert!(refused && said.contains("closed or changed"), "{said}"); }
    let (said, refused) = f.ask(&agent, "query", json!({ "sql": "select 2" }));
    assert!(refused && said.contains("not connected"), "{said}");
    f.sql.run(Command::Connect, &mut f.editor).unwrap();
    f.settle(|s, _| !s.busy());

    // AI Features off: the call is answered, and nothing about agents is left.
    let running = f.endless(&agent);
    f.editor.dispatch(Code::SetAiFeatures(false));
    f.settle(|s, _| s.desk.seats() == 0);
    let _ = running.join();
    f.run(Command::ShowCommands);
    assert!(f.sql.menu(&f.editor).iter().all(|(c, _)| !AGENT_MENU.contains(c)));
}

#[test]
fn a_long_answer_is_cut_and_says_so_and_an_idle_session_closes() {
    let mut f = fixture(&[("Shop", SHOP)]);
    let agent = f.agent("Shop");
    let (said, _) = f.ask(&agent, "query", json!({ "sql": "with recursive c(x) as (select 1 union all select x + 1 from c where x < 400) select x, printf('%.*c', 400, 'x') from c", "limit": 400 }));
    assert!(said.chars().count() < 41_000 && said.contains("rows fit in an answer"), "{}", said.len());
    let got = f.rows(&agent, "select printf('%.*c', 700, 'y')");
    assert_eq!(got["rows"][0][0].as_str().unwrap().chars().count(), 500 + "… (700 characters)".chars().count());
    assert_eq!(f.sql.desk.seats(), 1);
    let ahead = Instant::now() + Duration::from_secs(301);
    f.sql.config.clock = Arc::new(move || ahead);
    f.sql.sync(&mut f.editor);
    assert_eq!(f.sql.desk.seats(), 0);
    f.rows(&agent, "select 1");
}

#[test]
fn a_prompt_goes_with_where_the_user_is_and_agents_start_beside_its_consoles() {
    let mut f = fixture(&[("Shop", SHOP), ("Other", SHOP)]);
    let agent = f.agent("Shop");
    let (port, token) = agent.claude.address();
    let prompt = std::thread::spawn(move || stand_in::report(port, &token, "UserPromptSubmit", json!({ "prompt": "how much?" })).unwrap());
    f.settle(|_, _| prompt.is_finished());
    let said = prompt.join().unwrap().to_string();
    assert!(said.contains("on the connection `Shop` (SQLite; you may read its rows).") && said.contains("console.sql"), "{said}");
    assert_eq!(f.sql.desk.place(), Some(f.sql.consoles().join("Shop").as_path()));
    f.open(&f.console("Other"), "select 1");
    f.sql.sync(&mut f.editor);
    assert_eq!(f.sql.desk.place(), Some(f.sql.consoles().join("Other").as_path()));
}

#[test]
fn an_agents_duckdb_session_reads_files_only_in_folders_the_user_allowed() {
    let Ok(cli) = crate::duckdb::executable(None, Path::new("settings.json")) else { return eprintln!("no duckdb: skipped") };
    let mut f = fixture(&[]);
    let dir = f.dir.path().canonicalize().unwrap();
    for folder in ["data", "private"] { std::fs::create_dir_all(dir.join(folder)).unwrap(); }
    std::fs::write(dir.join("private/b.csv"), "secret\nunseen-value\n").unwrap();
    std::fs::write(dir.join("data/a.csv"), "x\n5\n").unwrap();
    std::os::unix::fs::symlink(dir.join("private/b.csv"), dir.join("data/link.csv")).unwrap();
    let file = dir.join("d.duckdb");
    let sql = format!("create table t(a int); insert into t values (1); create view v as select * from read_csv('{}')", dir.join("data/a.csv").display());
    assert!(std::process::Command::new(cli).arg(&file).arg(sql).status().unwrap().success());
    std::fs::write(dir.join("config/lenz-sql/connections.toml"), format!("[[connection]]\nname = \"D\"\nkind = \"duckdb\"\npath = {:?}\n", file.display().to_string())).unwrap();
    f.sql.run(Command::Reload, &mut f.editor).unwrap();
    let agent = f.agent("D");
    assert_eq!(f.rows(&agent, "select a from t")["rows"], json!([[1]]));
    let (said, refused) = f.ask(&agent, "query", json!({ "sql": "select * from v" }));
    assert!(refused && said.contains(&format!("has not opened {}", dir.join("data").display())), "{said}");
    assert!(f.sql.notice().unwrap().contains("Allow This Folder"), "{:?}", f.sql.notice());
    let link = f.sql.links[0].serial;
    f.run(Command::AllowFolder);
    assert!(f.listed().contains("agent_folders = ["), "{}", f.listed());
    assert_eq!(f.rows(&agent, "select * from v")["rows"], json!([[5]]));
    assert_eq!(f.sql.links[0].serial, link, "the user's own session stayed open");
    for path in ["private/b.csv", "data/../private/b.csv", "data/link.csv"] {
        let (said, refused) = f.ask(&agent, "query", json!({ "sql": format!("select * from read_csv('{}')", dir.join(path).display()) }));
        assert!(refused && !said.contains("unseen-value"), "{path}: {said}");
    }
    let (said, refused) = f.ask(&agent, "query", json!({ "sql": "select * from 'https://example.com/a.csv'" }));
    assert!(refused && said.contains("from the web"), "{said}");
    // An answer of more than a page, and with the rows kept: a mistake is said, what is in a file is not.
    let many = "select i as x, i * 1.5 as y from range(1200) r(i)";
    let (said, refused) = f.ask(&agent, "show_result", json!({ "title": "Many", "sql": many, "chart": { "kind": "line", "x": "x", "y": ["y"] } }));
    assert!(!refused && said.contains("of all 1200 rows"), "{said}");
    f.ask(&agent, "show_result", json!({ "title": "Table", "sql": many }));
    f.shows();
    assert_eq!(f.results().shown().unwrap().rows.len(), 500);
    assert_eq!(f.rows(&agent, "select 1")["rows"], json!([[1]]));
    f.settle(|s, _| !s.agent_busy());
    assert!(f.sql.ready(&Command::FetchMore, &f.editor).is_err(), "DuckDB keeps one result open: the agent's next query ends it");
    f.run(Command::AgentRows);
    let (said, refused) = f.ask(&agent, "show_result", json!({ "title": "Kept", "sql": "select a from t" }));
    assert!(!refused && said.contains("There were rows."), "{said}");
    let (said, refused) = f.ask(&agent, "show_result", json!({ "title": "Kept", "sql": "select nope from t" }));
    assert!(refused && said.contains("nope"), "{said}");
    std::fs::write(dir.join("data/c.csv"), "x\nunseen-value\n").unwrap();
    let (said, refused) = f.ask(&agent, "show_result", json!({ "title": "Kept", "sql": format!("select x::int from read_csv('{}')", dir.join("data/c.csv").display()) }));
    assert!(refused && !said.contains("unseen-value"), "{said}");
    f.run(Command::AgentRows);
    // Writes need the file alone: the agent's session goes, and says why.
    f.sql.run(Command::AllowWrites, &mut f.editor).unwrap();
    f.settle(|s, _| s.links.first().is_some_and(|l| l.writes && l.catalog.is_some()));
    let (said, refused) = f.ask(&agent, "query", json!({ "sql": "select a from t" }));
    assert!(refused && said.contains("allowed writes"), "{said}");
    f.run(Command::ReadOnly);
    f.settle(|s, _| s.links.first().is_some_and(|l| !l.writes && l.catalog.is_some()));
    assert_eq!(f.rows(&agent, "select a from t")["rows"], json!([[1]]));
}

impl Fixture {
    /// The user has the answers that wait shown.
    fn shows(&mut self) {
        self.sql.run(Command::ShowAnswer, &mut self.editor).unwrap();
        self.settle(|s, e| s.desk.held() == 0 && active_file(e).is_some_and(|f| f.ends_with("agent.sql")));
    }
}

const MANY: &str = "with recursive c(x) as (select 1 union all select x + 1 from c where x < 1200) select x, x % 3 as part, x * 1.5 as total from c";

#[test]
fn an_answer_has_the_colours_asked_for() {
    let mut f = fixture(&[("Shop", SHOP)]);
    let agent = f.agent("Shop");
    let mut given = json!({ "id": "totals", "title": "Totals", "sql": "select customer_id, sum(total) as total from orders group by 1", "chart": { "kind": "bar", "x": "customer_id", "colors": "color_blind_safe", "color": { "total": "Red" } } });
    let (said, refused) = f.ask(&agent, "show_result", given.clone());
    assert!(!refused, "{said}");
    f.shows();
    assert!(f.text().contains(", colors color-blind-safe, color total red\n"), "{}", f.text());
    given["chart"]["color"] = json!({ "total": "reddish" });
    let (said, refused) = f.ask(&agent, "show_result", given);
    assert!(refused && said.contains("`chart.color` of total: name a color"), "{said}");
}

#[test]
fn an_answer_opens_as_a_chart_beside_its_sql_with_what_was_run_before_it() {
    let mut f = fixture(&[("Shop", SHOP)]);
    let agent = f.agent("Shop");
    f.rows(&agent, "select count(*) from orders");
    let (_, refused) = f.ask(&agent, "query", json!({ "sql": "select nope from orders" }));
    assert!(refused);
    let given = json!({ "id": "totals", "title": "Total by customer", "sql": "select c.name, sum(o.total) as total from orders o join customers c on c.id = o.customer_id group by 1 order by 1",
        "assumptions": ["Orders without a customer\nare left out"], "chart": { "kind": "horizontal_bar", "x": "NAME", "y": ["total"], "sort": "value" } });
    let (said, refused) = f.ask(&agent, "show_result", given.clone());
    assert!(!refused && said.starts_with("“Total by customer” is ready.") && said.contains("Its Horizontal Bar chart is of all 2 rows.") && said.contains("[\"Ada\",40.5]"), "{said}");
    // The user is in a console of their own: nothing moves until they say so.
    assert!(f.text() == "select 1" && f.sql.results(&f.editor).is_none());
    assert_eq!(f.sql.answer_waiting().as_deref(), Some("✻ New answer: Total by customer"));
    f.shows();
    assert_eq!(f.text(), "-- chart: Total by customer\n-- horizontal bar, x name, y total, sort value\n-- Assumes: Orders without a customer are left out\nselect c.name, sum(o.total) as total from orders o join customers c on c.id = o.customer_id group by 1 order by 1;\n");
    let s = f.results().shown().unwrap();
    assert_eq!((s.title().as_str(), &f.text()[s.range.clone()]), ("✻ Total by customer", s.sql.as_str()));
    let (chart, answer) = (s.chart.as_ref().unwrap(), s.answer.as_ref().unwrap());
    assert_eq!((chart.kind, chart.x, chart.ys.as_slice(), chart.sort), (crate::chart::Kind::HorizontalBar, 0, &[1][..], crate::chart::Sort::Value));
    assert!(s.plot.is_some() && answer.checks.len() == 2 && answer.checks[1].outcome == crate::history::Outcome::Failed);
    assert_eq!(answer.line(), "✻ Claude assumes: Orders without a customer are left out · 2 queries before this answer");
    f.run(Command::AboutAnswer);
    let Some(Dialog::Pages { pages, .. }) = f.sql.dialog() else { panic!("no dialog") };
    assert_eq!(pages.iter().map(|p| p.label.as_str()).collect::<Vec<_>>(), ["Answer", "SQL", "Queries Before It (2)"]);
    assert!(pages[2].text.contains("select count(*) from orders;") && pages[2].text.contains("failed"), "{}", pages[2].text);
    f.run(Command::Dismiss);
    // Its rows are the agents' session's: what needs the user's own says so, the rest works.
    for command in [Command::EditCell, Command::CountRows, Command::DeleteRows, Command::InsertRow] { assert_eq!(f.sql.ready(&command, &f.editor), Err(crate::answer::ANSWERED), "{command:?}"); }
    for command in [Command::ShowTable, Command::ExportResult, Command::KeepResult] { assert_eq!(f.sql.ready(&command, &f.editor), Ok(()), "{command:?}"); }
    // As one edit.
    let tab = f.editor.state().active().unwrap().id();
    f.editor.dispatch(Code::Undo { tab });
    assert_eq!(f.text(), "");
    f.editor.dispatch(Code::Redo { tab });

    // The same id again takes its place, there and in the tabs, with what was run since.
    f.rows(&agent, "select 5");
    let mut again = given;
    (again["title"], again["assumptions"]) = (json!("Total by customer, again"), json!([]));
    f.ask(&agent, "show_result", again.clone());
    f.shows();
    assert!(f.text().starts_with("-- chart: Total by customer, again\n-- horizontal bar, x name, y total, sort value\nselect") && f.text().matches("select").count() == 1, "{}", f.text());
    assert_eq!(f.results().statements.len(), 1);
    assert_eq!(f.results().shown().unwrap().answer.as_ref().unwrap().line(), "✻ Claude · 1 query before this answer");
    // Text the user changed stays, and the new one comes after it.
    f.caret(0);
    f.editor.dispatch(Code::InsertText { text: "-- mine\nselect 7".into(), kind: code_core::text::EditKind::Paste });
    f.ask(&agent, "show_result", json!({ "id": "totals", "title": "Third", "sql": "select 3" }));
    f.shows();
    f.ask(&agent, "show_result", json!({ "title": "Fourth", "sql": "select 4" }));
    f.shows();
    assert!(f.text().starts_with("-- mine\nselect 7") && f.text().ends_with("-- Third\nselect 3;\n\n-- Fourth\nselect 4;\n"), "{}", f.text());
    assert_eq!(f.results().statements.iter().map(Statement::title).collect::<Vec<_>>(), ["✻ Third", "✻ Fourth"]);
    // The user's own run of the file replaces them, but for one kept.
    f.run(Command::KeepResult);
    f.caret(f.text().find("select 4").unwrap());
    f.run(Command::Run);
    assert_eq!(f.sqls(), ["select 4", "select 4"]);
    assert!(f.results().statements[0].earlier && f.results().statements[0].answer.is_some() && f.results().statements[1].answer.is_none());
}

#[test]
fn a_chart_of_an_answer_is_of_every_row_and_a_table_fetches_as_the_user_asks() {
    let mut f = fixture(&[("Shop", SHOP)]);
    let agent = f.agent("Shop");
    let (said, refused) = f.ask(&agent, "show_result", json!({ "title": "All", "sql": MANY, "chart": { "kind": "line", "x": "x", "y": ["total"], "series": "part" } }));
    assert!(!refused && said.contains("Its Line chart is of all 1200 rows.") && said.contains("There are more rows than these 20."), "{said}");
    f.shows();
    let plot = f.results().shown().unwrap().plot.clone().unwrap();
    assert_eq!((plot.plotted, plot.series.len()), (1200, 3));

    f.ask(&agent, "show_result", json!({ "title": "Table", "sql": MANY }));
    f.shows();
    assert!(f.results().shown().unwrap().plot.is_none() && f.results().shown().unwrap().rows.len() == 500);
    f.run(Command::FetchMore);
    assert_eq!(f.results().shown().unwrap().rows.len(), 1000);
    // Another query of the agent's does not end it.
    f.rows(&agent, "select 1");
    f.run(Command::FetchAll);
    assert_eq!(f.results().shown().unwrap().rows.len(), 1200);
    // The user's connection never ran them.
    f.ask(&agent, "show_result", json!({ "title": "Table", "sql": MANY }));
    f.shows();
    assert_eq!(f.results().statements.len(), 2, "without an id its title names it");
    f.sql.desk.leave();
    f.settle(|_, _| true);
    assert_eq!(f.sql.ready(&Command::FetchMore, &f.editor), Err("The database stopped reading this result: run it again"));
    f.run(Command::CloseResult(1));
    f.run(Command::CloseResult(0));
    assert!(f.sql.results(&f.editor).is_none());
}

#[test]
fn what_cannot_be_drawn_is_said_with_the_columns_and_the_table_is_there() {
    let mut f = fixture(&[("Shop", SHOP)]);
    let agent = f.agent("Shop");
    let sql = "select name, id, id as ID from customers";
    for (chart, why) in [
        (json!({ "y": ["revenue"] }), "There is no column `revenue`."),
        (json!({ "y": ["name"] }), "`name` as a Y column: "),
        (json!({ "x": "Id" }), "Several columns are called `Id`"),
        (json!({ "kind": "scatter", "x": "id", "y": ["ID"], "sort": "name" }), "`sort`: This kind of chart does not use it."),
        (json!({ "by": "month" }), "`by`: The X column holds no dates."),
    ] {
        let (said, refused) = f.ask(&agent, "show_result", json!({ "id": "a", "title": "T", "sql": sql, "chart": chart }));
        assert!(refused && said.contains(why) && said.contains("The columns are name (TEXT), id (INTEGER), ID (INTEGER).") && said.contains("same id, `a`"), "{chart}: {said}");
    }
    f.shows();
    assert!(f.results().statements.len() == 1 && f.results().shown().unwrap().plot.is_none());
    // Words that are none are refused before anything runs.
    let ran = f.sql.history_rows(&f.editor).len();
    for given in [json!({ "sql": "select 1" }), json!({ "title": "T" }), json!({ "title": "T", "sql": "delete from orders" }), json!({ "title": "T", "sql": "select 1", "chart": { "kind": "radar" } }),
        json!({ "title": "T", "sql": "select 1", "chart": { "top": 7 } }), json!({ "title": "T", "sql": "select 1", "chart": { "colour": "red" } }), json!({ "title": "T", "sql": "select 1", "assumptions": ["1", "2", "3", "4", "5", "6"] })] {
        assert!(f.ask(&agent, "show_result", given.clone()).1, "{given}");
    }
    assert_eq!(f.sql.history_rows(&f.editor).len(), ran);
}

#[test]
fn an_agent_shows_rows_it_may_not_read() {
    let mut f = fixture(&[("Shop", SHOP)]);
    let agent = f.agent("Shop");
    f.run(Command::AgentRows);
    let (said, refused) = f.ask(&agent, "show_result", json!({ "title": "Names", "sql": "select name, id from customers", "chart": { "x": "name", "y": ["id"] } }));
    assert!(!refused && said.contains("They see a Bar chart.") && said.contains("The columns are name (TEXT), id (INTEGER). There were rows.") && !said.contains("Ada") && !said.contains("2 rows"), "{said}");
    f.shows();
    assert_eq!(f.results().shown().unwrap().plot.as_ref().unwrap().plotted, 2, "the user sees them all the same");
    let (said, _) = f.ask(&agent, "show_result", json!({ "title": "None", "sql": "select name from customers where 0" }));
    assert!(said.contains("There were no rows."), "{said}");
    // A mistake in the query is said; what a value did while it ran is not.
    let (said, refused) = f.ask(&agent, "show_result", json!({ "title": "T", "sql": "select nope from customers" }));
    assert!(refused && said.contains("nope"), "{said}");
    let (said, refused) = f.ask(&agent, "show_result", json!({ "title": "T", "sql": "select json(name) from customers" }));
    assert!(refused && said.contains("does not say why") && !said.contains("JSON"), "{said}");
    assert!(f.sql.notice().is_some_and(|n| n.contains("query failed on Shop") && n.contains("JSON")), "{:?}", f.sql.notice());
}

#[test]
fn stopping_an_answer_that_still_comes_keeps_what_came() {
    let mut f = fixture(&[("Shop", SHOP)]);
    let agent = f.agent("Shop");
    // Each row takes a while, so the most Lenz SQL holds are far off when it is stopped, on a busy machine too.
    let slow = "with recursive c(x) as (select 1 union all select x + 1 from c), \
        k(n) as (select 1 union all select n + 1 from k where n < 1000) select x, (select sum(n * x) from k) as y from c";
    let call = f.calls(&agent, "show_result", json!({ "title": "Long", "sql": slow, "chart": { "x": "x", "y": ["y"] } }));
    f.settle(|s, e| s.ready(&Command::ShowAnswer, e).is_ok());
    f.run(Command::StopAgentQuery);
    let (said, refused) = f.answer(call);
    assert!(refused && said.contains("stopped this query"), "{said}");
    f.shows();
    f.settle(|s, _| !s.agent_busy());
    let s = f.results().shown().unwrap();
    assert!(s.rows.len() >= 500 && s.rows.cut && !s.fetching && !s.rows.more, "{}", s.rows.len());
    f.rows(&agent, "select 1");
}

#[test]
fn an_agent_reaches_the_active_connection_and_those_the_user_adds() {
    let mut f = fixture(&[("Orders", NUMBERS), ("Shop", SHOP)]);
    let agent = f.agent("Shop");
    let ids = |f: &mut Fixture| {
        let (said, refused) = f.ask(&agent, "schema", json!({}));
        assert!(!refused, "{said}");
        let schema: Json = serde_json::from_str(&said).unwrap();
        schema["connections"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(ids(&mut f), ["Shop"]);
    assert_eq!(f.sql.agent_connections(&f.editor).as_deref(), Some("Agent: Shop"));
    let orders = json!({ "sql": "select count(*) from customers", "connection": "Orders" });
    let (said, refused) = f.ask(&agent, "query", orders);
    assert!(refused && said.contains("You reach `Shop` only") && said.contains("Agent Connections"), "{said}");

    // Added from the checklist, which connects it: the active one stays first.
    f.sql.run(Command::AgentConnections, &mut f.editor).unwrap();
    let rows = f.sql.checklist(&f.editor).unwrap().1;
    assert_eq!(rows.iter().map(|r| r.1).collect::<Vec<_>>(), [Some(false), Some(true), None], "{rows:?}");
    assert!(rows[1].0.contains("SQLite, active, schema and rows"), "{rows:?}");
    f.sql.run(Command::MenuPick(0), &mut f.editor).unwrap();
    f.sql.run(Command::MenuPick(2), &mut f.editor).unwrap();
    assert!(f.sql.dialog().is_none());
    f.settle(|s, _| s.links.iter().any(|l| l.connection.id == "Orders" && l.catalog.is_some()));
    assert_eq!(ids(&mut f), ["Shop", "Orders"]);
    assert_eq!(f.sql.agent_connections(&f.editor).as_deref(), Some("Agent: Shop +1"));
    let count = json!({ "sql": "select count(*) as n from sqlite_master", "connection": "Orders" });
    let (said, refused) = f.ask(&agent, "query", count.clone());
    assert!(!refused, "{said}");
    assert!(f.sql.agent_context(&f.editor, String::new()).contains("You also reach `Orders` (SQLite; you may read its rows)"));

    // The active one can go too, and comes back without staying when another console is in front.
    f.sql.agent_reach_toggle("Shop", &f.editor);
    assert_eq!(ids(&mut f), ["Orders"]);
    assert!(f.sql.agent_context(&f.editor, String::new()).starts_with("In Lenz SQL you reach `Orders`"));
    f.sql.agent_reach_toggle("Shop", &f.editor);
    f.sql.agent_reach_toggle("Orders", &f.editor);
    assert_eq!(ids(&mut f), ["Shop"]);
    let (_, refused) = f.ask(&agent, "query", count);
    assert!(refused);
    f.open(&f.console("Orders"), "select 1");
    assert_eq!(ids(&mut f), ["Orders"], "the active one follows the console in front");
}

impl Fixture {
    /// Asks about what has the keys and returns what the prompt gives the agent, after checking what the status bar says
    /// goes along and which of the file's lines are put into the prompt.
    #[track_caller]
    fn asks_about(&mut self, agent: &mut Agent, title: &str, lines: Option<(u64, u64)>) -> String {
        while agent.claude.told(Duration::from_millis(20)).is_some() {}
        self.sql.run(Command::AskAgent, &mut self.editor).unwrap();
        assert_eq!(self.sql.agent_about(), Some(format!("About: {title} ×")));
        assert!(self.sql.area() == Area::Editor);
        // Lenz tells an agent that just connected nothing at first.
        let wait = Duration::from_millis(if lines.is_some() { 5000 } else { 200 });
        let given = std::iter::from_fn(|| agent.claude.told(wait)).find(|n| n["method"] == "at_mentioned")
            .map(|n| (n["params"]["lineStart"].as_u64().unwrap(), n["params"]["lineEnd"].as_u64().unwrap()));
        assert_eq!(given, lines);
        let said = self.prompts(agent);
        assert_eq!(self.sql.agent_about(), None, "it goes along once");
        said
    }

    /// What goes along with a prompt.
    fn prompts(&mut self, agent: &Agent) -> String {
        let (port, token) = agent.claude.address();
        let prompt = std::thread::spawn(move || stand_in::report(port, &token, "UserPromptSubmit", json!({ "prompt": "why?" })).unwrap());
        self.settle(|_, _| prompt.is_finished());
        prompt.join().unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap_or_default().to_owned()
    }
}

#[test]
fn what_the_user_points_at_goes_along_with_their_next_prompt() {
    let mut f = fixture(&[("Shop", SHOP), ("Other", SHOP)]);
    assert_eq!(f.sql.ready(&Command::AskAgent, &f.editor), Err("Turn on AI Features first"));
    let mut agent = f.agent("Shop");
    f.open(&f.dir.path().join("empty.sql"), "");
    f.run(Command::Dismiss);
    assert_eq!(f.sql.ready(&Command::AskAgent, &f.editor), Err("This file has no connection"));

    // The console: the statement at the caret, and the database's words once it failed.
    let text = "select 1;\n\nselect id,\n  nme from customers;\nselect id, note, total from orders order by id;\n";
    let console = f.console("Shop").with_file_name("asks.sql");
    f.open(&console, text);
    f.caret(13);
    let said = f.asks_about(&mut agent, "asks.sql, lines 3–4", Some((2, 3)));
    assert!(said.contains("```sql\nselect id,\n  nme from customers\n```") && !said.contains("failed") && !said.contains("select 1"), "{said}");
    f.run(Command::Run);
    let said = f.asks_about(&mut agent, "failed statement, asks.sql, lines 3–4", Some((2, 3)));
    assert!(said.contains("It failed: ") && said.contains("nme"), "{said}");

    // The table: the selected cells with their columns, in the order shown.
    f.caret(50);
    f.run(Command::Run);
    f.sql.area = Area::Results;
    f.sql.with_shown(&f.editor, |s| { s.cursor = (1, 0); s.anchor = Some((2, 1)); });
    let said = f.asks_about(&mut agent, "2 × 2 values of orders", Some((4, 4)));
    assert!(said.contains(super::super::agent::DATA) && said.contains("{\"columns\":[\"id\",\"note\"],\"rows\":[\n[2,null],\n[3,\"third\"]]}") && !said.contains("10.5"), "{said}");

    // The chart: its settings and the marked points. Its statement was edited since, so the prompt names no lines.
    f.run(Command::ShowChart);
    let plot = f.results().shown().unwrap().plot.clone().unwrap();
    let mark = plot.step(None, GridMove::Right, false).unwrap();
    f.run(Command::MarkChart(Some(mark)));
    f.editor.dispatch(Code::InsertText { text: "-- first\n".into(), kind: code_core::text::EditKind::Typing });
    f.sql.area = Area::Results;
    f.sql.run(Command::AskAgent, &mut f.editor).unwrap();
    let title = f.sql.agent_about().unwrap();
    assert!(title.starts_with("About: chart, "), "{title}");
    f.sql.run(Command::DropAbout, &mut f.editor).unwrap();
    assert!(f.sql.agent_about().is_none() && !f.prompts(&agent).contains("They ask about"));
    assert_eq!(f.sql.ready(&Command::DropAbout, &f.editor), Err("Nothing goes along with your next prompt"));
    f.sql.area = Area::Results;
    let said = f.asks_about(&mut agent, title.trim_start_matches("About: ").trim_end_matches(" ×"), None);
    assert!(said.contains("They see it as a chart: Kind ") && said.contains("They marked "), "{said}");

    // The Database panel: another connection's table, which the agent reaches from then on.
    f.run(Command::PanelToggle(row_at(&f.sql, "Other")));
    f.settle(|s, _| s.panel().rows().iter().any(|r| r.connection == "Other" && r.label == "Schema"));
    let schema = f.sql.panel().rows().iter().position(|r| r.connection == "Other" && r.label == "Schema").unwrap();
    f.run(Command::PanelToggle(schema));
    f.settle(|s, _| s.panel().rows().iter().any(|r| r.connection == "Other" && r.label == "orders"));
    let table = f.sql.panel().rows().iter().position(|r| r.connection == "Other" && r.label == "orders").unwrap();
    f.run(Command::PanelSelect(table));
    let said = f.asks_about(&mut agent, "table orders", None);
    assert!(said.contains("They ask about the table orders, on the connection `Other`.") && said.contains("You also reach `Other`"), "{said}");
    f.run(Command::PanelToggle(table));
    f.settle(|s, _| s.panel().rows().iter().any(|r| r.connection == "Other" && r.label == "total"));
    let column = f.sql.panel().rows().iter().position(|r| r.connection == "Other" && r.label == "total").unwrap();
    f.run(Command::PanelSelect(column));
    assert!(f.asks_about(&mut agent, "column orders.total", None).contains("the column orders.total"));

    // Turned off, nothing is attached or offered; without an agent there is no one to ask.
    f.sql.run(Command::AskAgent, &mut f.editor).unwrap();
    drop(agent);
    f.settle(|_, e| !e.agent_connected());
    assert_eq!(f.sql.ready(&Command::AskAgent, &f.editor), Err("Start Claude Code or pi first"));
    f.editor.dispatch(Code::SetAiFeatures(false));
    f.sql.sync(&mut f.editor);
    assert!(f.sql.agent_about().is_none() && !f.sql.grid_menu().contains(&Command::AskAgent) && !f.sql.row_commands().contains(&Command::AskAgent));
}

#[test]
fn asking_about_a_result_gives_no_value_where_rows_are_kept_from_agents() {
    let mut f = fixture(&[("Shop", SHOP)]);
    let mut agent = f.agent("Shop");
    f.sql.run(Command::AgentRows, &mut f.editor).unwrap();
    f.settle(|s, _| s.connections.iter().all(|c| !c.agent_rows()));
    f.open(&f.console("Shop").with_file_name("asks.sql"), "select note, total from orders where id = 3;\nselect json(note) from orders;\n");
    f.caret(0);
    f.run(Command::Run);
    f.sql.area = Area::Results;
    let table = f.asks_about(&mut agent, "result of orders", Some((0, 0)));
    f.run(Command::ShowChart);
    let mark = f.results().shown().unwrap().plot.clone().unwrap().step(None, GridMove::Right, false).unwrap();
    f.run(Command::MarkChart(Some(mark)));
    f.sql.area = Area::Results;
    f.sql.run(Command::AskAgent, &mut f.editor).unwrap();
    let chart = f.prompts(&agent);
    f.caret(50);
    f.run(Command::Run);
    assert!(matches!(f.states().last(), Some(State::Failed(_))), "{:?}", f.states());
    let failed = f.asks_about(&mut agent, "failed statement, asks.sql, line 2", Some((1, 1)));
    for said in [&table, &chart, &failed] {
        assert!(said.contains("They ask about") && said.contains("keeps this connection's rows from you") && !said.contains("third") && !said.contains("30") && !said.contains("malformed"), "{said}");
    }
}

#[test]
fn asking_about_a_comparison_gives_its_changed_rows_only_where_both_connections_do() {
    let mut f = fixture(&[("Shop", SHOP), ("Other", SHOP)]);
    let mut agent = f.agent("Shop");
    f.open(&f.console("Other"), "select id, total from orders;");
    f.run(Command::Run);
    f.run(Command::KeepResult);
    f.open(&f.console("Shop"), "select id, total + (id = 2) * 7 as total from orders where id > 1;");
    f.run(Command::Run);
    f.run(Command::Diff(crate::diff::Step::With));
    f.sql.area = Area::Results;
    let title = "comparison, orders: Other → Shop";
    let said = f.asks_about(&mut agent, title, None);
    for part in ["Before, on the connection `Other`:", "After, on the connection `Shop`:", "select id, total from orders", "1 changed · 1 gone · 1 the same. Rows were matched by id.", "\"before\":20", "\"after\":27", "You also reach `Other`"] { assert!(said.contains(part), "no {part}: {said}"); }
    // One of the two keeps its rows: no value goes along, the counts do.
    f.open(&f.console("Other"), "select id, total from orders;");
    f.sql.run(Command::AgentRows, &mut f.editor).unwrap();
    f.settle(|s, _| s.connections.iter().any(|c| !c.agent_rows()));
    f.open(&f.console("Shop"), "select id, total + (id = 2) * 7 as total from orders where id > 1;");
    f.sql.area = Area::Results;
    let said = f.asks_about(&mut agent, title, None);
    assert!(said.contains("1 changed") && said.contains("keeps the rows of one of these connections from you") && !said.contains("27") && !said.contains("before\":"), "{said}");
}

#[test]
fn a_large_selection_and_a_long_statement_are_cut_and_say_so() {
    let mut f = fixture(&[("Shop", SHOP)]);
    let mut agent = f.agent("Shop");
    let long = format!("with recursive c(x) as (select 1 union all select x + 1 from c limit 500) select x, x * 2 as y from c /* {} */ where x > 0", "é".repeat(30_000));
    f.open(&f.console("Shop").with_file_name("long.sql"), &long);
    f.run(Command::Run);
    f.sql.area = Area::Results;
    f.sql.with_shown(&f.editor, |s| { s.cursor = (0, 0); s.anchor = Some((299, 1)); });
    f.sql.run(Command::AskAgent, &mut f.editor).unwrap();
    let title = f.sql.agent_about().unwrap();
    assert!(title.starts_with("About: 300 × 2 values of ") && title.chars().count() < 80, "{title}");
    f.sql.area = Area::Results;
    let said = f.asks_about(&mut agent, title.trim_start_matches("About: ").trim_end_matches(" ×"), Some((0, 0)));
    assert!(said.contains("[100,200]]}\nThese are the first 100 of 300 selected rows.") && said.contains("(cut here: it is longer)") && said.chars().count() < 25_000, "{}", said.len());
}

const ORDERS: &str = "create table orders(id integer primary key, placed_at text, country text, total real);
    with recursive k(i) as (select 0 union all select i + 1 from k where i < 299)
    insert into orders select i, date('2026-01-01', '+' || (i % 240) || ' days'), case i % 3 when 0 then 'Greece' when 1 then 'Spain' else 'Japan' end, i from k;";

fn front(f: &Fixture) -> String { f.text() }

#[test]
fn an_agent_saves_charts_and_makes_a_dashboard_of_them_that_the_user_undoes() {
    let mut f = fixture(&[("Shop", ORDERS)]);
    let agent = f.agent("Shop");
    let by_country = json!({ "title": "Revenue by country", "sql": "select country, sum(total) as total from orders where placed_at >= :from and placed_at < :to group by 1", "assumptions": ["Revenue is orders.total"],
        "chart": { "kind": "horizontal_bar", "x": "country", "y": ["total"] }, "parameters": [{ "name": "period", "kind": "period", "value": "2026-01-01 to 2026-12-31" }] });
    let (said, refused) = f.ask(&agent, "save_chart", by_country.clone());
    assert!(!refused && said.contains("Saved as `Shop/charts/Revenue by country`. It is drawn as: horizontal bar, x country, y ") && said.contains("Its columns are country, total."), "{said}");
    let file = f.sql.consoles().join("Shop/charts/Revenue by country.sql");
    let text = std::fs::read_to_string(&file).unwrap();
    // As a file runs: the parameters' names stay in it.
    assert!(text.starts_with("-- chart: Revenue by country\n-- horizontal bar, x country, y ") && text.contains("\n-- Assumes: Revenue is orders.total\nselect country,") && text.contains(":from and placed_at < :to group by 1;\n"), "{text}");
    assert!(f.sql.panel().rows().iter().any(|r| r.label == "Shop"));

    // What cannot be drawn, or run, is not saved.
    for (given, why) in [
        (json!({ "title": "A", "sql": "select country, total from orders where id < :n" }), "Needs a value for :n. Give it in `parameters`."),
        (json!({ "title": "A", "sql": "select country, total from orders where id < 0" }), "gives no rows"),
        (json!({ "title": "A", "sql": "select country, total from orders", "chart": { "x": "land" } }), "There is no column `land`. The columns are country, total."),
        (json!({ "title": "A", "sql": "select nope from orders" }), "no such column"),
        (json!({ "title": "A", "sql": "delete from orders returning id" }), "Only statements that read"),
        (json!({ "title": "A", "sql": "select 1", "parameters": [{ "name": "n", "kind": "number", "value": "one" }] }), "n takes a number"),
        (json!({ "title": "A", "sql": "select 1", "parameters": [{ "name": "n", "kind": "colour", "value": "one" }] }), "`kind` is one of text, number"),
    ] {
        let (said, refused) = f.ask(&agent, "save_chart", given);
        assert!(refused && said.contains(why), "{said}");
    }
    assert!(!f.sql.consoles().join("Shop/charts/A.sql").exists());
    // Its own it replaces, until the user changed it.
    let mut again = by_country.clone();
    again["chart"]["kind"] = json!("bar");
    assert!(!f.ask(&agent, "save_chart", again.clone()).1);
    assert!(std::fs::read_to_string(&file).unwrap().contains("\n-- bar, x country"));
    std::fs::write(&file, text.replace("sum(total)", "avg(total)")).unwrap();
    let (said, refused) = f.ask(&agent, "save_chart", again);
    assert!(refused && said.contains("stays as it is") && std::fs::read_to_string(&file).unwrap().contains("avg(total)"), "{said}");
    // Words alone are a table's, and a title is a file's name whatever is in it.
    let (said, _) = f.ask(&agent, "save_chart", json!({ "title": "../Countries: all\n;", "sql": "select distinct country from orders" }));
    assert!(said.contains("Saved as `Shop/charts/-Countries- all ;`. It has no numbers to draw"), "{said}");
    assert!(std::fs::read_dir(f.sql.consoles().join("Shop/charts")).unwrap().count() == 2);

    // The schema lists what there is.
    let (said, _) = f.ask(&agent, "schema", json!({}));
    assert!(said.contains("\"saved_charts\":[\"Shop/charts/-Countries- all ;\",\"Shop/charts/Revenue by country\"]") && !said.contains("dashboards"), "{said}");

    // A dashboard: refused as a whole where a part is wrong.
    let page = json!({ "title": "Shop sales", "colors": "warm", "color": { "total": "red" }, "parameters": [{ "name": "period", "kind": "period", "value": "2026-01-01 to 2026-12-31" }],
        "charts": [{ "chart": "Shop/charts/Revenue by country", "width": 8, "height": 14 }, { "chart": "Shop/charts/-Countries- all ;.sql", "show": "table", "width": 4 }, { "text": "What it is of", "place": "row", "width": 12 }] });
    for (at, wrong, why) in [("charts", json!([{ "chart": "Shop/charts/None" }]), "Chart 1: there is no saved chart `Shop/charts/None`. There are Shop/charts/"), ("charts", json!([{}]), "Chart 1: give a `chart`, or a `text`."),
        ("charts", json!([{ "text": "a", "width": 13 }]), "`width` is a number from 2 to 12"), ("charts", json!([{ "chart": "../../../etc/passwd" }]), "there is no saved chart"), ("parameters", json!([]), "Chart 1: Needs a value for :from"), ("charts", json!([]), "one at least")] {
        let mut given = page.clone();
        given[at] = wrong;
        let (said, refused) = f.ask(&agent, "save_dashboard", given);
        assert!(refused && said.contains(why), "{said}");
    }
    assert!(f.sql.dashboards().is_empty() && f.sql.answer_waiting().is_none());
    let (said, refused) = f.ask(&agent, "save_dashboard", page.clone());
    assert!(!refused && said.contains("“Shop sales” is ready. The user is elsewhere in Lenz SQL"), "{said}");
    // The user is in a console of their own: nothing moves until they say so.
    assert_eq!((front(&f).as_str(), f.sql.answer_waiting().as_deref()), ("select 1", Some("✻ New dashboard: Shop sales")));
    f.run(Command::ShowAnswer);
    f.settle(|s, e| s.board(e).is_some_and(|b| b.cells.len() == 3 && b.cells.iter().all(|c| !c.reading)) && !s.dash_busy());
    let b = f.sql.board(&f.editor).unwrap();
    assert_eq!((b.title(), b.trouble(0), b.trouble(1), b.sheet.colors), ("Shop sales", None, None, crate::colors::Colors::Warm));
    assert_eq!(f.sql.answer_waiting(), None);
    // The whole of it is one change, not saved.
    assert!(front(&f).contains("file = \"../consoles/Shop/charts/Revenue by country.sql\"\nwidth = 8\nheight = 14\n"), "{}", front(&f));
    assert_eq!(std::fs::read_to_string(&f.sql.dashboards()[0]).unwrap(), "[lenz-dashboard]\ntitle = \"Shop sales\"\n");
    let tab = f.editor.state().active().unwrap().id();
    let said = f.sql.agent_context(&f.editor, String::new());
    assert!(said.starts_with("In Lenz SQL the user is on the connection `Shop` (SQLite; you may read its rows).") && said.contains("The dashboard “Shop sales” is in front."), "{said}");

    // Changed by hand, the agent hears of it before it may replace it.
    f.run(Command::Dash(crate::dash::Dash::Select(0)));
    f.run(Command::Dash(crate::dash::Dash::EditLayout));
    f.run(Command::Dash(crate::dash::Dash::Wider));
    let wide = front(&f);
    assert!(wide.contains("width = 9"), "{wide}");
    let (said, refused) = f.ask(&agent, "save_dashboard", page.clone());
    assert!(refused && said.contains("the user changed it since, so nothing was done") && said.contains("\"width\":9") && said.contains("\"color\":{\"total\":\"red\"}"), "{said}");
    let (said, _) = f.ask(&agent, "save_dashboard", json!({ "title": "Shop sales" }));
    let mut read: Json = serde_json::from_str(&said).unwrap();
    assert_eq!((read["charts"][1]["chart"].as_str(), read["parameters"][0]["value"].as_str()), (Some("Shop/charts/-Countries- all ;"), Some("2026-01-01 to 2026-12-31")));
    // What it was given, it can give back.
    read["charts"].as_array_mut().unwrap().remove(1);
    let (said, refused) = f.ask(&agent, "save_dashboard", read);
    assert!(!refused, "{said}");
    f.run(Command::ShowAnswer);
    f.settle(|s, e| s.board(e).is_some_and(|b| b.cells.len() == 2));
    assert!(front(&f).contains("width = 9"));
    f.editor.dispatch(Code::Undo { tab });
    assert_eq!(front(&f), wide);
    // One the user changes while it waits stays theirs.
    f.ask(&agent, "save_dashboard", json!({ "title": "Shop sales" }));
    f.ask(&agent, "save_dashboard", page);
    f.run(Command::Dash(crate::dash::Dash::Wider));
    f.run(Command::ShowAnswer);
    f.settle(|s, _| s.answer_waiting().is_none());
    f.sql.sync(&mut f.editor);
    assert!(front(&f).contains("width = 10"), "{}", front(&f));
    let (said, refused) = f.ask(&agent, "save_dashboard", json!({ "title": "None" }));
    assert!(refused && said.contains("There is no dashboard “None”. There are “Shop sales”."), "{said}");
}

#[test]
fn a_chart_saved_where_rows_are_kept_from_agents_tells_no_value() {
    let mut f = fixture(&[("Shop", SHOP)]);
    let agent = f.agent("Shop");
    f.sql.run(Command::AgentRows, &mut f.editor).unwrap();
    f.settle(|s, _| s.connections.iter().all(|c| !c.agent_rows()));
    let (said, refused) = f.ask(&agent, "save_chart", json!({ "title": "Notes", "sql": "select note, total from orders where note = 'third'" }));
    assert!(!refused && said.contains("Its columns are note, total.") && !said.contains("30"), "{said}");
    let (said, refused) = f.ask(&agent, "save_chart", json!({ "title": "Fails", "sql": "select json(note) from orders where id = 3" }));
    assert!(refused && !said.contains("third") && !said.contains("malformed"), "{said}");
    assert!(!f.sql.consoles().join("Shop/charts/Fails.sql").exists());
}

/// On a server (`LENZ_PG_TESTS`): what an agent may do is the server's word, not only the check's before it.
#[test]
fn an_agent_on_a_postgres_server_reads_beside_the_user_and_cannot_write() {
    let Some(db) = crate::postgres::tests::Container::start_or_use() else { return };
    db.sql("drop schema if exists shop cascade; create schema shop; create table shop.customers(id int primary key, name text not null, country text); \
        create table shop.orders(id int primary key, customer_id int references shop.customers, placed_at timestamptz, total numeric(20,2)); \
        insert into shop.customers values (1, 'Ada', 'Greece'), (2, 'Lin', 'Spain'); \
        insert into shop.orders values (1, 1, '2026-01-05 10:00+00', 12345678901234567.89), (2, 2, '2026-02-07 10:00+00', 20.50), (3, 2, null, null); \
        create function shop.note() returns int language sql as $$ insert into shop.customers values (9, 'Eve', 'Nowhere') returning id $$").unwrap();
    let mut f = fixture(&[]);
    f.sql.run(Command::AddConnection, &mut f.editor).unwrap();
    f.sql.run(Command::FormKind(connections::Kind::Postgresql), &mut f.editor).unwrap();
    let port = db.port.to_string();
    for (field, text) in [(Field::Name, "Warehouse"), (Field::Host, "localhost"), (Field::Port, port.as_str()), (Field::Database, "lenz"), (Field::User, "lenz"),
        (Field::Secret, "plaintext"), (Field::Password, "pw"), (Field::Tls, "disable")] {
        f.type_in(field, text);
    }
    f.sql.run(Command::FormSave, &mut f.editor).unwrap();
    let agent = f.agent("Warehouse");
    f.settle(|s, _| s.links.first().is_some_and(|l| l.catalog.is_some()));

    // The schema, with a table in full, and no host, user or password.
    let (said, refused) = f.ask(&agent, "schema", json!({}));
    assert!(!refused && said.contains("shop.orders") && !said.contains("localhost") && !said.contains(&port) && !said.contains("\"pw\""), "{said}");
    let (said, refused) = f.ask(&agent, "schema", json!({ "tables": ["shop.orders"] }));
    assert!(!refused && said.contains("customer_id") && said.contains("shop.customers"), "{said}");
    // Values keep their digits, and NULL is null.
    let got = f.rows(&agent, "select o.id, o.total, c.country from shop.orders o join shop.customers c on c.id = o.customer_id order by 1");
    assert_eq!(got["rows"].to_string(), json!([[1, "12345678901234567.89", "Greece"], [2, "20.50", "Spain"], [3, null, "Spain"]]).to_string());

    // What the check lets through and would write, the server refuses.
    for sql in ["select shop.note()", "with a as (insert into shop.customers values (8, 'Mallory', '') returning id) select * from a", "select nextval(pg_get_serial_sequence('shop.customers', 'id')), shop.note()"] {
        let (said, refused) = f.ask(&agent, "query", json!({ "sql": sql }));
        assert!(refused && said.contains("read-only"), "{sql}: {said}");
    }
    assert_eq!(db.sql("select count(*) from shop.customers").unwrap(), "2");
    // And it goes on after a failure.
    assert_eq!(f.rows(&agent, "select count(*) as n from shop.customers")["rows"], json!([[2]]));

    // The user writes in a transaction of their own: the agent sees nothing of it before Commit, and waits for no lock.
    f.run(Command::AllowWrites);
    let console = f.console("Warehouse");
    f.open(&console.with_file_name("writes.sql"), "update shop.customers set country = 'Portugal' where id = 2;\n");
    f.caret(0);
    f.run(Command::Run);
    assert_eq!(f.states(), [State::Done]);
    let country = "select country from shop.customers where id = 2";
    assert_eq!(f.rows(&agent, country)["rows"], json!([["Spain"]]));
    let (said, refused) = f.ask(&agent, "query", json!({ "sql": "select shop.note()" }));
    assert!(refused && said.contains("read-only"), "also while the user may write: {said}");
    f.run(Command::Commit);
    assert_eq!(f.rows(&agent, country)["rows"], json!([["Portugal"]]));

    // Stop ends the query on the server too.
    let sleeping = "select count(*) from pg_stat_activity where wait_event = 'PgSleep'";
    let call = f.calls(&agent, "query", json!({ "sql": "select pg_sleep(50)" }));
    f.settle(|s, _| s.agent_status().is_some());
    f.settle(|_, _| db.sql(sleeping).unwrap() == "1");
    f.run(Command::StopAgentQuery);
    let (said, refused) = f.answer(call);
    assert!(refused && said.contains("stopped this query"), "{said}");
    f.settle(|_, _| db.sql(sleeping).unwrap() == "0");

    // A chart for the user, by month in time zones as the server has them.
    let call = f.calls(&agent, "show_result", json!({ "id": "by-month", "title": "Orders", "sql": "select placed_at, total from shop.orders where total < 100 or placed_at is null", "assumptions": [], "chart": { "kind": "bar", "x": "placed_at", "y": ["total"] } }));
    let (said, refused) = f.answer(call);
    assert!(!refused, "{said}");

    // Without the rows: a mistake in the statement is told, a value in a failure is not.
    f.run(Command::AgentRows);
    let show = |sql: &str| json!({ "id": "hidden", "title": "Hidden", "sql": sql, "assumptions": [] });
    let (said, refused) = f.ask(&agent, "show_result", show("select nope from shop.customers"));
    assert!(refused && said.contains("nope"), "{said}");
    let (said, _) = f.ask(&agent, "show_result", show("select name::int from shop.customers"));
    assert!(!said.contains("Ada") && !said.contains("Lin"), "{said}");
    db.sql("drop schema shop cascade").unwrap();
}
