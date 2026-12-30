//! dbt run behind the editor, for the SQL it writes and the rows it reads. It is stopped as from a terminal, so that it
//! cancels what it asked the warehouse for.
use std::{io::Read, path::{Path, PathBuf}, process::{Child, Command, Stdio}, time::{Duration, Instant}};

use crate::test_run::Plan;

/// The most kept of what it prints.
const OUTPUT: u64 = 32 << 20;
/// How long it may take to cancel its queries.
const PATIENCE: Duration = Duration::from_secs(10);
/// The most said of a failure.
const SAID: usize = 2000;

/// Runs `plan` and returns what it printed; `Err`: why it failed, in dbt's words. `None`: `current` said to stop it.
pub(crate) fn run(plan: &Plan, current: &dyn Fn() -> bool) -> Option<Result<String, String>> {
    let mut command = Command::new(&plan.program);
    command.args(&plan.args).envs(plan.env.iter().map(|(k, v)| (k, v))).current_dir(&plan.cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    if !current() { return None; }
    let mut child = match command.spawn() { Ok(child) => child, Err(e) => return Some(Err(format!("{} does not start: {e}", Path::new(&plan.program).display()))) };
    let (out, err) = (capture(child.stdout.take()), capture(child.stderr.take()));
    let status = loop {
        if !current() { stop(&mut child); return None; }
        match child.try_wait() { Ok(Some(status)) => break status, Ok(None) => std::thread::sleep(Duration::from_millis(20)), Err(e) => { stop(&mut child); return Some(Err(e.to_string())) } }
    };
    let text = |r: std::sync::mpsc::Receiver<Vec<u8>>| r.recv_timeout(Duration::from_secs(2)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let (out, err) = (text(out), text(err));
    Some(if status.success() { Ok(out) } else { Err(said(&format!("{out}\n{err}"), &status.to_string())) })
}

fn capture(pipe: Option<impl Read + Send + 'static>) -> std::sync::mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.by_ref().take(OUTPUT).read_to_end(&mut bytes);
            // What is beyond that is read too, or it would wait to be.
            let _ = std::io::copy(&mut pipe, &mut std::io::sink());
        }
        let _ = tx.send(bytes);
    });
    rx
}

fn stop(child: &mut Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill").args(["-INT", "--", &format!("-{}", child.id())]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        let until = Instant::now() + PATIENCE;
        while Instant::now() < until { if let Ok(Some(_)) = child.try_wait() { break; } std::thread::sleep(Duration::from_millis(20)); }
    }
    crate::semantics::kill_group(child);
    let _ = child.wait();
}

/// dbt's words for a failure, without its colours, clock and headings.
fn said(text: &str, status: &str) -> String {
    let clock = |l: &str| l.get(..8).is_some_and(|c| c.bytes().enumerate().all(|(i, b)| if i == 2 || i == 5 { b == b':' } else { b.is_ascii_digit() }));
    let lines: Vec<String> = plain(text).lines().map(|l| if clock(l) { l.get(8..).unwrap_or_default() } else { l }.trim_end().to_owned())
        .filter(|l| !l.trim().is_empty() && !l.contains("Encountered an error:") && !l.starts_with("=====")).map(|l| l.strip_prefix("[error] ").unwrap_or(&l).to_owned()).collect();
    let text = lines.join("\n");
    let text = text.trim();
    if text.is_empty() { return format!("dbt ended with {status}"); }
    let cut = text.get(..text.floor_char_boundary(SAID)).unwrap_or_default();
    if cut.len() < text.len() { format!("{cut}…") } else { cut.to_owned() }
}

/// `text` without its colours.
pub(crate) fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' { out.push(c); continue; }
        if chars.clone().next() == Some('[') { chars.next(); for c in chars.by_ref() { if c.is_ascii_alphabetic() { break; } } }
    }
    out
}

/// The rows that `dbt show --output json` prints, as a table of comma-separated values, and how many: version 1 gives them
/// with their node's name, version 2 alone.
pub(crate) fn rows(text: &str) -> Result<(String, usize), String> {
    let start = text.lines().scan(0, |at, l| { let from = *at; *at += l.len() + 1; Some((from, l)) }).find(|(_, l)| l.starts_with('{') || l.starts_with('[')).map(|(at, _)| at).ok_or("dbt printed no rows")?;
    let mut read = serde_json::Deserializer::from_str(text.get(start..).unwrap_or_default()).into_iter::<Ordered>();
    let all = match read.next() { Some(Ok(all)) => all, _ => return Err("dbt printed rows that cannot be read".into()) };
    let rows = match all {
        Ordered::List(rows) => rows,
        Ordered::Map(entries) => match entries.into_iter().find(|(k, _)| k == "show") { Some((_, Ordered::List(rows))) => rows, _ => return Err("dbt printed no rows".into()) },
        Ordered::Value(_) => return Err("dbt printed no rows".into()),
    };
    let names: Vec<String> = match rows.first() { Some(Ordered::Map(row)) => row.iter().map(|(k, _)| k.clone()).collect(), _ => return Ok((String::new(), 0)) };
    let mut out = line(names.iter().cloned());
    for row in &rows {
        let Ordered::Map(row) = row else { continue };
        out += &line(names.iter().map(|n| row.iter().find(|(k, _)| k == n).map(|(_, v)| v.text()).unwrap_or_default()));
    }
    Ok((out, rows.len()))
}

fn line(cells: impl Iterator<Item = String>) -> String {
    let cells: Vec<String> = cells.map(|c| if c.is_empty() || c.contains([',', '"', '\n', '\r']) { format!("\"{}\"", c.replace('"', "\"\"")) } else { c }).collect();
    cells.join(",") + "\n"
}

/// JSON that keeps the order of its names: a table's columns.
enum Ordered { Map(Vec<(String, Ordered)>), List(Vec<Ordered>), Value(serde_json::Value) }

impl Ordered {
    fn text(&self) -> String {
        match self {
            Self::Value(serde_json::Value::Null) => "NULL".into(),
            Self::Value(serde_json::Value::String(s)) => s.clone(),
            Self::Value(v) => v.to_string(),
            Self::List(all) => format!("[{}]", all.iter().map(Self::text).collect::<Vec<_>>().join(", ")),
            Self::Map(all) => format!("{{{}}}", all.iter().map(|(k, v)| format!("{k}: {}", v.text())).collect::<Vec<_>>().join(", ")),
        }
    }
}

impl<'de> serde::Deserialize<'de> for Ordered {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Read;
        impl<'de> serde::de::Visitor<'de> for Read {
            type Value = Ordered;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("JSON") }
            fn visit_unit<E>(self) -> Result<Ordered, E> { Ok(Ordered::Value(serde_json::Value::Null)) }
            fn visit_bool<E>(self, v: bool) -> Result<Ordered, E> { Ok(Ordered::Value(v.into())) }
            fn visit_i64<E>(self, v: i64) -> Result<Ordered, E> { Ok(Ordered::Value(v.into())) }
            fn visit_u64<E>(self, v: u64) -> Result<Ordered, E> { Ok(Ordered::Value(v.into())) }
            fn visit_f64<E>(self, v: f64) -> Result<Ordered, E> { Ok(Ordered::Value(v.into())) }
            fn visit_str<E>(self, v: &str) -> Result<Ordered, E> { Ok(Ordered::Value(v.into())) }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut all: A) -> Result<Ordered, A::Error> {
                let mut out = Vec::new();
                while let Some(one) = all.next_element()? { out.push(one); }
                Ok(Ordered::List(out))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut all: A) -> Result<Ordered, A::Error> {
                let mut out = Vec::new();
                while let Some(one) = all.next_entry()? { out.push(one); }
                Ok(Ordered::Map(out))
            }
        }
        from.deserialize_any(Read)
    }
}

/// The dbt project in the folder `root` as the commit `rev` has it, in the new folder `to`: its files, and links to the
/// packages that dbt installed in `installed`. The repository's index and files stay as they are.
pub(crate) fn export(root: &Path, rev: &str, to: &Path, installed: &Path) -> Result<(), String> {
    use lenz_content::git;
    let top = git::run(root, &["rev-parse", "--show-toplevel"])?;
    let top = PathBuf::from(git::path_text(&top)?.trim_end_matches('\n'));
    let index = to.with_extension("index");
    let _ = std::fs::remove_dir_all(to);
    let _ = std::fs::remove_file(&index);
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    let step = |cwd: &Path, args: &[&str]| -> Result<(), String> {
        let out = git::command(cwd)?.args(args).env("GIT_INDEX_FILE", &index).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
        if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim_end().to_owned()) }
    };
    let short = rev.get(..12).unwrap_or(rev);
    step(root, &["read-tree", &format!("{rev}:./")]).map_err(|_| format!("{short} has no such dbt project"))?;
    step(&top, &["checkout-index", "-a", &format!("--prefix={}/", to.display())])?;
    let _ = std::fs::remove_file(&index);
    #[cfg(unix)]
    {
        let link = |from: &Path, at: PathBuf| { if from.exists() && !at.exists() { let _ = std::os::unix::fs::symlink(from, at); } };
        if let Ok(inside) = installed.strip_prefix(root) { link(installed, to.join(inside)); }
        // A profile names a DuckDB file from the project's folder.
        for file in std::fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path()) {
            if let Some(name) = file.file_name().filter(|_| file.extension().is_some_and(|e| e == "duckdb" || e == "db")) { link(&file, to.join(name)); }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_of_both_versions_become_one_table() {
        let v1 = "\u{1b}[0m16:36:29  Running with dbt=1.12.8\n{\n  \"node\": \"orders\",\n  \"show\": [\n    {\n      \"z\": 1,\n      \"b\": null,\n      \"c\": \"x,\\\"y\",\n      \"d\": 1.5\n    }\n  ]\n}\n";
        let v2 = "[{\"z\":1,\"b\":null,\"c\":\"x,\\\"y\",\"d\":1.5}]\n Succeeded\n";
        for text in [v1, v2] { assert_eq!(rows(text), Ok(("z,b,c,d\n1,NULL,\"x,\"\"y\",1.5\n".into(), 1))); }
        assert_eq!(rows("[{\"a\":\"\",\"g\":[1,2],\"t\":true}]"), Ok(("a,g,t\n\"\",\"[1, 2]\",true\n".into(), 1)));
        assert_eq!(rows("[]"), Ok((String::new(), 0)));
        assert!(rows("nothing").is_err() && rows("{\"node\": 1}").is_err());
    }

    #[test]
    fn a_failure_is_dbts_words_without_its_dress() {
        let v1 = "\u{1b}[0m16:49:36  [\u{1b}[31mERROR\u{1b}[0m]: Encountered an error:\nRuntime Error\n  Binder Error: nope\n    \n    LINE 4: select nope\n";
        assert_eq!(said(v1, "exit status: 2"), "Runtime Error\n  Binder Error: nope\n    LINE 4: select nope");
        assert_eq!(said("\n=================== Errors and Warnings ====================\n[error] [X (dbt1)]: no\n", ""), "[X (dbt1)]: no");
        assert_eq!(said("", "exit status: 2"), "dbt ended with exit status: 2");
        assert!(said(&"é".repeat(5000), "").ends_with("é…"));
    }

    #[cfg(unix)]
    fn shell(script: &str) -> Plan {
        let c = crate::run_config::Configuration::new("x", &crate::run_config::COMMAND).with("program", crate::run_config::Value::Text("/bin/sh".into()));
        let mut plan = crate::run_config::plan(&c, Path::new("/"), &Default::default(), Path::new("/")).unwrap();
        plan.args = vec!["-c".into(), script.into()];
        plan
    }

    #[cfg(unix)]
    #[test]
    fn a_stopped_run_may_cancel_its_queries_first() {
        assert_eq!(run(&shell("echo out; echo err >&2"), &|| true), Some(Ok("out\n".into())));
        assert_eq!(run(&shell("echo why; exit 2"), &|| true), Some(Err("why".into())));
        let d = tempfile::tempdir().unwrap();
        let (ready, asked) = (d.path().join("ready"), d.path().join("cancelled"));
        let script = format!("trap 'echo > {}; exit 1' INT; echo > {}; while :; do sleep 0.05; done", asked.display(), ready.display());
        assert_eq!(run(&shell(&script), &|| !ready.exists()), None);
        assert!(asked.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_commits_project_is_put_beside_without_touching_the_repository() {
        use lenz_content::git::testing::{commit_all, git, repo, write};
        let r = repo();
        for (file, text) in [("wh/dbt_project.yml", "name: shop\n"), ("wh/models/a.sql", "select 1\n"), ("other.txt", "x"), (".gitignore", "dbt_packages/\n*.duckdb\n")] { write(r.path(), file, text); }
        commit_all(r.path(), "one");
        for (file, text) in [("wh/models/a.sql", "select 2\n"), ("wh/models/new.sql", "select 3\n"), ("wh/dbt_packages/u/dbt_project.yml", "name: u\n"), ("wh/shop.duckdb", "")] { write(r.path(), file, text); }
        let before = git(r.path(), &["status", "--porcelain"]);
        let out = tempfile::tempdir().unwrap();
        let (root, to) = (r.path().join("wh"), out.path().join("tree"));
        for _ in 0..2 {
            export(&root, "HEAD", &to, &root.join("dbt_packages")).unwrap();
            assert_eq!(std::fs::read_to_string(to.join("models/a.sql")).unwrap(), "select 1\n");
            assert!(!to.join("models/new.sql").exists() && !to.join("other.txt").exists() && to.join("dbt_packages/u/dbt_project.yml").is_file() && to.join("shop.duckdb").exists());
        }
        assert_eq!(git(r.path(), &["status", "--porcelain"]), before);
        assert!(export(&r.path().join("wh/dbt_packages"), "HEAD", &to, &root.join("dbt_packages")).unwrap_err().contains("has no such dbt project"));
    }
}
