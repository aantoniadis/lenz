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

    /// Waits until an agent's query runs.
    fn endless(&mut self, agent: &Agent) -> std::thread::JoinHandle<(String, bool)> {
        let call = self.calls(agent, "query", json!({ "sql": ENDLESS }));
        self.settle(|s, _| s.agent_status().is_some());
        call
    }

    fn listed(&self) -> String { std::fs::read_to_string(self.dir.path().join("config/lenz-sql/connections.toml")).unwrap() }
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
    assert!(said.contains("on the connection `Shop` (SQLite); you may read its rows.") && said.contains("console.sql"), "{said}");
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
    // Writes need the file alone: the agent's session goes, and says why.
    f.sql.run(Command::AllowWrites, &mut f.editor).unwrap();
    f.settle(|s, _| s.links.first().is_some_and(|l| l.writes && l.catalog.is_some()));
    let (said, refused) = f.ask(&agent, "query", json!({ "sql": "select a from t" }));
    assert!(refused && said.contains("allowed writes"), "{said}");
    f.run(Command::ReadOnly);
    f.settle(|s, _| s.links.first().is_some_and(|l| !l.writes && l.catalog.is_some()));
    assert_eq!(f.rows(&agent, "select a from t")["rows"], json!([[1]]));
}
