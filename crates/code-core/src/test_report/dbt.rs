//! dbt's results, from the log of events that both its versions write while they run: what starts, how each ends, and, for
//! what failed, dbt's words about it. The project's files say where each model and test is. The terminal's thread reads the
//! log when dbt has printed something, and writes each result into the run's report as Ruby's reporter does ([`super::Reader`]).

use std::{collections::{HashMap, HashSet}, fs::File, io::{Read, Seek, SeekFrom, Write}, path::{Path, PathBuf}, time::{Duration, Instant, SystemTime}};

use serde_json::{Value, json};

use super::{CHUNK, LINE_LIMIT, RUN_LIMIT, java::{cut, lost, push}};
use crate::dbt::{Cache, PROJECT_FILE, Project, graph::{Graph, Spot}, items::APART};

/// Where dbt's results are, and where they go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DbtTap {
    /// The run's report.
    pub file: PathBuf,
    /// The log of this run alone.
    pub log: PathBuf,
    /// The project's folder.
    pub home: PathBuf,
    /// Where dbt writes what it compiles, and `run_results.json`.
    pub target: PathBuf,
}

/// How often dbt's log is looked at while it prints.
const PAUSE: Duration = Duration::from_millis(100);
/// The most shown of what dbt says of one failure, and read of `run_results.json`.
const MESSAGE: usize = 64 << 10;
const RESULTS: u64 = 64 << 20;
const FRAMES: usize = 10;
/// The most failures of the project itself.
const TROUBLES: usize = 50;

/// What ended badly, or with a warning.
struct Ended { status: &'static str, seconds: f64, short: Option<String> }

pub(crate) struct DbtText {
    tap: DbtTap,
    out: File,
    since: SystemTime,
    looked: Option<Instant>,
    printed: bool,
    offset: u64,
    partial: Vec<u8>,
    /// Read from the project's files for the first result.
    spots: Option<HashMap<String, Spot>>,
    done: HashSet<String>,
    ended: Vec<(String, Spot, Ended)>,
    /// dbt's words, and the SQL it ran, by id.
    said: HashMap<String, String>,
    compiled: HashMap<String, PathBuf>,
    /// What is wrong with the project itself, by file.
    troubles: Vec<(PathBuf, u32, String)>,
    counts: (u64, u64),
}

impl DbtText {
    pub(crate) fn new(tap: &DbtTap) -> std::io::Result<Self> {
        let out = File::options().create(true).append(true).open(&tap.file)?;
        // The system's own time for files, which is a little behind the clock.
        let since = out.metadata()?.modified()?;
        Ok(Self { tap: tap.clone(), out, since, looked: None, printed: false, offset: 0, partial: Vec::new(), spots: None, done: HashSet::new(), ended: Vec::new(), said: HashMap::new(), compiled: HashMap::new(), troubles: Vec::new(), counts: (0, 0) })
    }

    pub(crate) fn printed(&mut self) { self.printed = true }

    pub(crate) fn due(&self) -> Option<Duration> { self.printed.then(|| self.looked.map_or(Duration::ZERO, |at| PAUSE.saturating_sub(at.elapsed()))) }

    /// Writes the results that are new; whether there were any. An error is the report's: nothing more can be written there.
    pub(crate) fn look(&mut self) -> std::io::Result<bool> {
        (self.printed, self.looked) = (false, Some(Instant::now()));
        let mut lines = Vec::new();
        self.read(&mut lines);
        self.out.write_all(&lines).map(|()| !lines.is_empty())
    }

    pub(crate) fn end(&mut self) -> std::io::Result<()> {
        self.look()?;
        let mut lines = Vec::new();
        // The last line may lack its end.
        let last = std::mem::take(&mut self.partial);
        if let Ok(event) = serde_json::from_slice(&last) { self.event(&event, &mut lines); }
        self.finish(&mut lines);
        self.out.write_all(&lines)
    }

    fn read(&mut self, out: &mut Vec<u8>) {
        let Ok(mut file) = File::open(&self.tap.log) else { return };
        if file.seek(SeekFrom::Start(self.offset)).is_err() { return }
        let mut chunk = vec![0; CHUNK];
        while self.offset < RUN_LIMIT && let Ok(n @ 1..) = file.read(&mut chunk) {
            self.offset += n as u64;
            let mut bytes = chunk.get(..n).unwrap_or_default();
            while let Some(end) = bytes.iter().position(|&b| b == b'\n') {
                let (line, rest) = bytes.split_at(end);
                self.partial.extend_from_slice(line);
                bytes = rest.get(1..).unwrap_or_default();
                let line = std::mem::take(&mut self.partial);
                if line.trim_ascii().is_empty() { continue; }
                match serde_json::from_slice(&line) { Ok(event) => self.event(&event, out), Err(_) => lost(out) }
            }
            if self.partial.len() < LINE_LIMIT { self.partial.extend_from_slice(bytes) }
        }
    }

    fn event(&mut self, event: &Value, out: &mut Vec<u8>) {
        let (info, data) = (&event["info"], &event["data"]);
        let (name, node) = (info["name"].as_str().unwrap_or_default(), &data["node_info"]);
        let Some(id) = node["unique_id"].as_str().filter(|id| !id.is_empty()) else { return self.trouble(name, info, data) };
        // Hooks and the like have no place in the files.
        if id.starts_with("operation.") { return; }
        match name {
            "LogStartLine" => {
                let spot = self.spot(id, node, data);
                push(out, &json!({"event": "begin", "file": spot.path, "line": spot.line, "name": spot.name}));
            }
            "RunResultError" | "RunResultWarningMessage" => { if let Some(text) = data["msg"].as_str() { self.said.insert(id.to_owned(), text.trim().to_owned()); } }
            "SQLCompiledPath" => { if let Some(path) = data["path"].as_str() { self.compiled.insert(id.to_owned(), self.tap.home.join(path)); } }
            _ if name.starts_with("Log") && name.ends_with("Result") || name == "SkippingDetails" || name == "LogSkipBecauseError" => {
                if !self.done.insert(id.to_owned()) { return; }
                let spot = self.spot(id, node, data);
                let failures = data["num_failures"].as_u64().filter(|n| *n > 0);
                let rows = |n: u64| format!("{n} row{} did not pass", if n == 1 { "" } else { "s" });
                let (status, short) = match node["node_status"].as_str().or(data["status"].as_str()).unwrap_or_default() {
                    "skipped" | "no-op" => ("skipped", None),
                    "fail" => ("failed", failures.map(rows)),
                    "warn" => ("passed", Some(failures.map_or("Warned".into(), |n| format!("Warned: {}", rows(n))))),
                    "error" | "runtime error" => ("error", None),
                    _ if info["level"] == "error" => ("error", None),
                    _ => ("passed", None),
                };
                let ended = Ended { status, seconds: data["execution_time"].as_f64().unwrap_or_default(), short };
                self.counts.0 += 1;
                self.counts.1 += u64::from(matches!(status, "failed" | "error"));
                push(out, &example(&spot, &ended, ended.short.as_deref(), &[], false));
                if matches!(status, "failed" | "error") || ended.short.is_some() { self.ended.push((id.to_owned(), spot, ended)); }
            }
            // Version 2 says why before it says that.
            _ if info["level"] == "error" => {
                let text = plain(info["msg"].as_str().unwrap_or_default());
                let said = self.said.entry(id.to_owned()).or_default();
                if !said.contains(&text) { *said = format!("{said}\n{text}").trim().to_owned(); }
            }
            _ => {}
        }
    }

    /// An error of no model or test: the project cannot be read, or its warehouse cannot be reached.
    fn trouble(&mut self, name: &str, info: &Value, data: &Value) {
        if info["level"] != "error" || self.troubles.len() >= TROUBLES || name.starts_with("RunResult") || name == "EndOfRunSummary" { return; }
        let text = data["exc"].as_str().map_or_else(|| plain(info["msg"].as_str().unwrap_or_default()), |t| t.trim().to_owned());
        if text.is_empty() { return; }
        let place = places(&text, &self.tap.home).into_iter().next();
        let (path, line) = place.unwrap_or_else(|| (self.tap.home.join(PROJECT_FILE), 1));
        match self.troubles.iter_mut().find(|(p, ..)| *p == path) {
            Some((.., said)) => { if !said.contains(&text) { *said += "\n\n"; *said += &text; } }
            None => self.troubles.push((path, line, text)),
        }
    }

    /// Where the project's files have `id`; else what they have it of, or the file that dbt names.
    fn spot(&mut self, id: &str, node: &Value, data: &Value) -> Spot {
        let home = &self.tap.home;
        let spots = self.spots.get_or_insert_with(|| Project::read(home, home, &[], &HashMap::new(), &mut Cache::default(), &|| true).map(|p| Graph::new(&p).spots()).unwrap_or_default());
        // A generic test's ends in letters that dbt makes.
        let known = id.rsplit_once('.').filter(|(_, end)| id.starts_with("test.") && end.len() == 10 && end.bytes().all(|b| b.is_ascii_hexdigit())).map_or(id, |(start, _)| start);
        if let Some(spot) = spots.get(known) { return spot.clone(); }
        let name = known.splitn(3, '.').nth(2).unwrap_or(known);
        let of = |id: &str| id.split_once('.').and_then(|(_, rest)| spots.get(&format!("of.{rest}")));
        if known.starts_with("source.") && let Some(spot) = of(known) { return spot.clone(); }
        if let Some(spot) = data["attached_node"].as_str().and_then(of) { return Spot { name: format!("{}{APART}{name}", spot.name), ..spot.clone() }; }
        let path = node["node_path"].as_str().map(|p| home.join(p)).filter(|p| p.is_file()).unwrap_or_else(|| home.join(PROJECT_FILE));
        Spot { path, line: 1, name: name.to_owned() }
    }

    /// What is said of a failure only when all is over.
    fn finish(&mut self, out: &mut Vec<u8>) {
        let results = if self.ended.iter().any(|(id, ..)| !self.said.contains_key(id) || !self.compiled.contains_key(id)) { self.results() } else { HashMap::new() };
        for (id, spot, ended) in std::mem::take(&mut self.ended) {
            let result = results.get(&id);
            let said = self.said.get(&id).filter(|t| !t.is_empty()).cloned().or_else(|| result?["message"].as_str().map(plain))
                // What version 2 says of a test is only that.
                .filter(|t| !["", "Error", "Fail", "Warn"].contains(&t.as_str()));
            let message = match (&ended.short, said) { (Some(short), Some(said)) => Some(format!("{short}\n{said}")), (short, said) => said.or(short.clone()) };
            let mut frames: Vec<(PathBuf, u32, &str)> = message.iter().flat_map(|m| places(m, &self.tap.home)).map(|(p, line)| (p, line, "")).collect();
            let quoted = message.as_deref().and_then(quoted);
            if let Some(line) = quoted.and_then(|q| line_of(&spot.path, q)) { match frames.iter_mut().find(|(p, ..)| *p == spot.path) { Some(frame) => frame.1 = line, None => frames.insert(0, (spot.path.clone(), line, "")) } }
            if let Some(sql) = self.compiled.get(&id).cloned().or_else(|| self.sql(&id, &spot)).filter(|p| p.is_file()) {
                let line = quoted.and_then(|q| line_of(&sql, q)).unwrap_or(1);
                frames.push((sql, line, "compiled SQL"));
            }
            push(out, &example(&spot, &ended, message.as_deref(), &frames, true));
        }
        for (path, line, text) in std::mem::take(&mut self.troubles) {
            // What a model's own failure already says.
            self.counts = (self.counts.0 + 1, self.counts.1 + 1);
            let frames: Vec<_> = places(&text, &self.tap.home).into_iter().map(|(p, l)| (p, l, "")).collect();
            let spot = Spot { path, line, name: "The project does not run".into() };
            let mut event = example(&spot, &Ended { status: "error", seconds: 0.0, short: None }, Some(&text), &frames, false);
            event["extent"] = "package".into();
            push(out, &event);
        }
        push(out, &json!({"event": "finish", "examples": self.counts.0, "failures": self.counts.1}));
    }

    /// `run_results.json` by id, when this run wrote it.
    fn results(&self) -> HashMap<String, Value> {
        let path = self.tap.target.join("run_results.json");
        let read = || {
            let file = File::open(&path).ok()?;
            let about = file.metadata().ok()?;
            if about.len() > RESULTS || about.modified().ok()? < self.since { return None; }
            let mut text = Vec::new();
            file.take(RESULTS).read_to_end(&mut text).ok()?;
            serde_json::from_slice::<Value>(&text).ok()
        };
        let Some(Value::Array(all)) = read().map(|mut v| v["results"].take()) else { return HashMap::new() };
        all.into_iter().filter_map(|r| Some((r["unique_id"].as_str()?.to_owned(), r))).collect()
    }

    /// The SQL that dbt wrote for `id`.
    fn sql(&self, id: &str, spot: &Spot) -> Option<PathBuf> {
        let package = id.split('.').nth(1)?;
        let name = spot.name.rsplit_once(APART).map_or(spot.name.as_str(), |(_, test)| test);
        crate::dbt::graph::compiled(&self.tap.target, package, spot.path.strip_prefix(&self.tap.home).ok()?, name)
    }
}

fn example(spot: &Spot, ended: &Ended, message: Option<&str>, frames: &[(PathBuf, u32, &str)], again: bool) -> Value {
    let frames: Vec<Value> = frames.iter().take(FRAMES).map(|(file, line, label)| json!({"file": file, "line": line, "label": label})).collect();
    json!({"event": "example", "file": spot.path, "line": spot.line, "name": spot.name, "status": ended.status, "duration": ended.seconds, "message": message.map(|m| cut(m, MESSAGE)), "backtrace": frames, "again": again})
}

/// `text` without its colours and the word that version 2 begins an error with.
fn plain(text: &str) -> String {
    let text = crate::dbt::command::plain(text);
    let text = text.trim();
    text.strip_prefix("[error]").unwrap_or(text).trim().to_owned()
}

/// The project's files that `text` names, each with its line: `models/a.sql:3:7`, or `(models/a.sql)` and `line 3` further on.
fn places(text: &str, home: &Path) -> Vec<(PathBuf, u32)> {
    let mut out: Vec<(PathBuf, u32)> = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '"' | '\'' | ',')) {
        let mut parts = word.trim_end_matches(['.', ':']).split(':');
        let Some(path) = parts.next().filter(|p| [".sql", ".yml", ".yaml", ".py", ".csv"].iter().any(|e| p.ends_with(e))) else { continue };
        let line = parts.next().and_then(|l| l.parse::<u32>().ok());
        let path = home.join(path);
        if out.iter().any(|(p, _)| *p == path) || !path.starts_with(home) || !path.is_file() { continue; }
        // A warehouse counts the lines of the SQL it was given; dbt those of the file.
        let later = || text.lines().find_map(|l| l.trim().strip_prefix("line ")?.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u32>().ok());
        out.push((path, line.or_else(later).unwrap_or(1).max(1)));
    }
    out
}

/// The SQL that a warehouse complains of: `LINE 3: select nope`. Its number counts what dbt put around the model too.
fn quoted(text: &str) -> Option<&str> {
    text.lines().find_map(|l| l.trim().strip_prefix("LINE ")?.split_once(':')).map(|(_, sql)| sql.trim().trim_start_matches("...").trim_end_matches("...").trim()).filter(|sql| sql.len() >= 4)
}

/// The line of the file at `path` that has `sql`.
fn line_of(path: &Path, sql: &str) -> Option<u32> {
    let mut text = String::new();
    File::open(path).ok()?.take(RESULTS).read_to_string(&mut text).ok()?;
    text.lines().position(|l| l.contains(sql)).map(|i| i as u32 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{run_config::javascript::fixture::put, test_report::{Event, Example, Reader, Status}};

    /// The project that both logs beside this file are of.
    pub(crate) fn shop() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for (file, text) in [
            ("dbt_project.yml", "name: shop\nprofile: shop\n"),
            ("models/stg_orders.sql", "select * from {{ ref('raw_orders') }}\n"), ("models/orders.sql", "select sum(amount) as total from {{ ref('stg_orders') }}\n"),
            ("models/schema.yml", "version: 2\nmodels:\n  - name: stg_orders\n    columns:\n      - name: id\n        data_tests: [unique, not_null]\n"),
            ("models/bad/holes.sql", "select 1 as id union all select null\n"), ("models/bad/broken.sql", "select nope from {{ ref('holes') }}\n"), ("models/bad/after.sql", "select * from {{ ref('broken') }}\n"),
            ("models/bad/bad.yml", "models:\n  - name: holes\n    columns:\n      - name: id\n        data_tests:\n          - not_null\n          - accepted_values:\n              arguments: {values: [2]}\n              config: {severity: warn}\nunit_tests:\n  - name: adds_up\n    model: orders\n"),
            ("seeds/raw_orders.csv", "id,amount\n1,10\n"),
        ] { put(d.path(), file, text) }
        d
    }

    /// Reads `log` as a run writes it, in two parts, and what the report has of it.
    fn read(home: &Path, log: &str) -> (Vec<Event>, Vec<Example>) {
        let tap = DbtTap { file: home.join("run.jsonl"), log: home.join("logs/dbt.log"), home: home.to_owned(), target: home.join("target") };
        let mut text = DbtText::new(&tap).unwrap();
        assert!(!text.look().unwrap(), "no log yet");
        assert_eq!(text.due(), None, "nothing was printed");
        text.printed();
        assert!(text.due().is_some());
        let half = log.len() / 2;
        put(home, "logs/dbt.log", log.get(..half).unwrap());
        text.look().unwrap();
        put(home, "logs/dbt.log", log);
        text.end().unwrap();
        let mut reader = Reader::new(tap.file);
        let events = reader.poll().unwrap();
        assert_eq!(reader.malformed(), 0);
        let last = events.iter().filter_map(|e| match e { Event::Example(e) => Some(e.clone()), _ => None }).fold(Vec::<Example>::new(), |mut all, e| {
            match all.iter_mut().find(|o| o.name == e.name && o.file == e.file) { Some(old) => { assert!(e.again); *old = e } None => { assert!(!e.again); all.push(e) } }
            all
        });
        (events, last)
    }

    #[test]
    fn both_versions_logs_say_how_each_model_and_test_ended() {
        // Version 2 says of what it skips that it starts too.
        for (log, begun) in [(include_str!("dbt_v1.jsonl"), 8), (include_str!("dbt_v2.jsonl"), 11)] {
            let d = shop();
            put(d.path(), "target/compiled/shop/generic_tests/not_null_holes_id.sql", "select 1\n");
            put(d.path(), "target/compiled/shop/models/bad/bad.yml/not_null_holes_id.sql", "select 1\n");
            let (events, all) = read(d.path(), log);
            let mut shown: Vec<_> = all.iter().map(|e| (e.file.strip_prefix(d.path()).unwrap().to_str().unwrap(), e.line, e.name.as_str(), e.status)).collect();
            shown.sort_by_key(|e| (e.0, e.1, e.2));
            assert_eq!(shown, [
                ("models/bad/after.sql", 1, "after", Status::Skipped), ("models/bad/bad.yml", 6, "holes › not_null_holes_id", Status::Failed), ("models/bad/bad.yml", 7, "holes › accepted_values_holes_id__2", Status::Passed),
                ("models/bad/bad.yml", 11, "orders › adds_up", Status::Error), ("models/bad/broken.sql", 1, "broken", Status::Skipped), ("models/bad/holes.sql", 1, "holes", Status::Passed),
                ("models/orders.sql", 1, "orders", Status::Skipped), ("models/schema.yml", 6, "stg_orders › not_null_stg_orders_id", Status::Passed), ("models/schema.yml", 6, "stg_orders › unique_stg_orders_id", Status::Passed),
                ("models/stg_orders.sql", 1, "stg_orders", Status::Passed), ("seeds/raw_orders.csv", 1, "raw_orders", Status::Passed),
            ]);
            let of = |name: &str| all.iter().find(|e| e.name.ends_with(name)).unwrap();
            assert!(of("not_null_holes_id").message.as_ref().unwrap().starts_with("1 row did not pass"));
            assert_eq!(of("not_null_holes_id").backtrace.last().map(|f| (f.label.as_str(), f.file.ends_with("not_null_holes_id.sql"))), Some(("compiled SQL", true)));
            assert!(of("accepted_values_holes_id__2").message.as_ref().unwrap().starts_with("Warned: 1 row"));
            let unit = of("adds_up").message.as_ref().unwrap();
            assert!(unit.contains("Invalid column name") && !unit.contains("[error]"), "{unit}");
            assert!(of("holes").duration > 0.0);
            assert_eq!(events.last(), Some(&Event::Finish { examples: 11, failures: 2 }));
            assert_eq!(events.iter().filter(|e| matches!(e, Event::Begin { .. })).count(), begun);
        }
    }

    #[test]
    fn a_project_that_does_not_parse_says_where() {
        let v1 = r#"{"info":{"name":"MainEncounteredError","level":"error","msg":"[31m"},"data":{"exc":"Compilation Error in model orders (models/orders.sql)\n  unexpected '}', expected ')'\n    line 1\n      select {{ nope( }}"}}"#;
        let v2 = r#"{"info":{"name":"MacroSyntaxInvalid","level":"error","msg":"[error] [MacroSyntaxInvalid (dbt1502)]: Failed to render SQL\n(in models/orders.sql:1:17)\n  --> models/orders.sql:1:17"},"data":{}}"#;
        for (log, says) in [(v1, "Compilation Error in model orders"), (v2, "[MacroSyntaxInvalid (dbt1502)]: Failed")] {
            let d = shop();
            let (_, all) = read(d.path(), log);
            let [one] = all.as_slice() else { panic!("{all:?}") };
            assert_eq!((one.file.clone(), one.line, one.status, one.extent), (d.path().join("models/orders.sql"), 1, Status::Error, crate::test_results::Extent::Package));
            assert!(one.message.as_ref().unwrap().starts_with(says), "{one:?}");
        }
        let d = shop();
        let (_, all) = read(d.path(), r#"{"info":{"name":"MainEncounteredError","level":"error","msg":""},"data":{"exc":"Database Error\n  cannot connect"}}"#);
        assert_eq!(all.first().map(|e| e.file.clone()), Some(d.path().join("dbt_project.yml")));
    }

    #[test]
    fn what_a_warehouse_quotes_is_found_in_the_model_and_its_sql() {
        let d = shop();
        put(d.path(), "target/compiled/shop/models/bad/broken.sql", "\n\nselect nope\n");
        put(d.path(), "models/bad/broken.sql", "{{ config(x=1) }}\nselect nope\n");
        let node = r#""node_info":{"unique_id":"model.shop.broken","node_path":"bad/broken.sql","node_status":"error"}"#;
        let log = format!(r#"{{"info":{{"name":"LogModelResult","level":"error"}},"data":{{"execution_time":0.5,{node}}}}}
{{"info":{{"name":"RunResultError","level":"error"}},"data":{{"msg":"Database Error in model broken (models/bad/broken.sql)\n  column nope does not exist\n  LINE 3: select nope\n","node_info":{{"unique_id":"model.shop.broken"}}}}}}"#);
        let (_, all) = read(d.path(), &log);
        let frames: Vec<_> = all.first().unwrap().backtrace.iter().map(|f| (f.file.strip_prefix(d.path()).unwrap().to_str().unwrap().to_owned(), f.line)).collect();
        assert_eq!(frames, [("models/bad/broken.sql".to_owned(), 2), ("target/compiled/shop/models/bad/broken.sql".to_owned(), 3)]);
    }

    #[test]
    fn what_the_files_do_not_say_is_shown_where_dbt_has_it() {
        let d = shop();
        let result = |id: &str, more: &str| format!(r#"{{"info":{{"name":"LogTestResult","level":"info"}},"data":{{{more}"node_info":{{"unique_id":"{id}","node_status":"pass"}}}}}}"#) + "\n";
        let log = [result("test.shop.made_by_a_macro_x.0123456789", r#""attached_node":"model.shop.stg_orders","#), result("model.gone.x", ""), result("operation.shop.hook", ""), result("test.shop.not_null_stg_orders_id.8cf5724805", "")].concat();
        let (_, all) = read(d.path(), &log);
        let shown: Vec<_> = all.iter().map(|e| (e.file.strip_prefix(d.path()).unwrap().to_str().unwrap(), e.name.as_str())).collect();
        assert_eq!(shown, [("models/schema.yml", "stg_orders › made_by_a_macro_x"), ("dbt_project.yml", "x"), ("models/schema.yml", "stg_orders › not_null_stg_orders_id")]);
    }
}
