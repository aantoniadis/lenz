//! JavaScript's and TypeScript's programs and tests under their two debuggers. In the first tests a stand-in plays the
//! adapter; the others, with `LENZ_JS_TESTS=1`, run the installed Node, Bun and js-debug.

use super::*;
use super::{js_tests::{js_project, open}, python_debug::{Debugpy, all_go, debug, holds, left, over, stands_in}, run_debug::{at, lines, run_tabs, said, wait, wait_for}, test_runs::provider};
use super::java_debug::{console, evaluate, go, mark, slow, stopped, tab_text, test_marks, value};
use crate::session::{DebugCommand, On, RunScope};
use serde_json::json;
use std::os::unix::fs::PermissionsExt;

/// The JavaScript project, whose Node and Bun stand in for the adapters and for the programs, with js-debug installed.
pub(super) fn debug_project(root: &Path) -> Session {
    let mut s = js_project(root);
    for tool in ["tools/node", "tools/bun"] { stands_in(root, &root.join(tool), "--cwd=*|*/lenz-*-debug.*js", "*") }
    std::fs::write(root.join("dapDebugServer.js"), "").unwrap();
    js_debug_set(&mut s, root, json!(root.join("dapDebugServer.js")));
    std::fs::write(root.join("web/main.ts"), "const total = 1;\nconsole.log(total);\n").unwrap();
    let run = root.join(crate::run_config::FILE);
    std::fs::create_dir_all(run.parent().unwrap()).unwrap();
    std::fs::write(run, "[[configuration]]\nname = \"main\"\nkind = \"node\"\nfile = \"main.ts\"\ncwd = \"web\"\nenv = { TOKEN = \"secret\", NODE_OPTIONS = \"--title=mine\", GONE = \"1\", BUN_OPTIONS = \"--smol\" }\n
[[configuration]]\nname = \"bun\"\nkind = \"bun\"\nfile = \"main.ts\"\ncwd = \"web\"\nenv = { BUN_OPTIONS = \"--smol\" }\n").unwrap();
    open(&mut s, &root.join("web/main.ts"));
    s
}

/// What is installed in the project is not the project's own: named by its package, and dimmed.
#[test]
fn a_frame_of_a_package_names_it() {
    let root = Some(Path::new("/work/shop"));
    for (path, place) in [("/work/shop/src/cart.ts", "cart.ts:12"), ("/work/shop/node_modules/router/lib/layer.js", "router · layer.js:12"), ("/work/shop/node_modules/.pnpm/vite@8/node_modules/@vitejs/x/a.js", "@vitejs/x · a.js:12")] {
        assert_eq!(crate::session::run_debug::frame_place(Some(Path::new(path)), 12, root, crate::run_config::javascript::JS_DEBUG.library), place);
    }
}

/// Sets which js-debug the user has.
pub(super) fn js_debug_set(s: &mut Session, root: &Path, path: serde_json::Value) { provider(s, root, "typescript-language-server", "debugger", path) }

/// The folder given to the adapter started last.
fn folder(root: &Path) -> PathBuf { lines(&root.join("adapter-args")).pop().unwrap().into() }

#[test]
fn an_adapter_has_a_private_folder() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root);
    let mut folders = Vec::new();
    for _ in 0..2 {
        let adapter = debug(&mut s, &root, "main");
        folders.push(folder(&root));
        let made = std::fs::metadata(folders.last().unwrap()).unwrap();
        assert!(made.is_dir() && made.permissions().mode() & 0o777 == 0o700, "{made:?}");
        adapter.exits(0);
        wait(&mut s, "its end", over);
        all_go(&mut s, &root);
    }
    assert_ne!(folders[0], folders[1]);
    assert!(folders.iter().all(|f| !f.exists()), "they go with their sessions");
    // Nor is one left of an adapter that never begins, or ends at once.
    let all = folders[0].parent().unwrap().to_owned();
    std::fs::write(root.join("broken"), "a warning\njs-debug needs Node 20 or newer, and this is Node 18.20.8\n").unwrap();
    s.dispatch(Command::Launch { name: "main".into(), debug: true });
    wait(&mut s, "its end", over);
    assert_eq!(said(&s), "js-debug needs Node 20 or newer, and this is Node 18.20.8");
    std::fs::remove_file(root.join("dapDebugServer.js")).unwrap();
    s.dispatch(Command::Launch { name: "main".into(), debug: true });
    assert!(said(&s).contains("Install js-debug first: Install Debugger… on a JavaScript or TypeScript file"), "{}", said(&s));
    assert_eq!(std::fs::read_dir(all).unwrap().count(), 0);
}

#[test]
fn an_adapter_sets_and_removes_variables() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root);
    let adapter = debug(&mut s, &root, "main");
    wait(&mut s, "its variables", |_| holds(&root, "tab-env", "TOKEN=secret"));
    assert!(holds(&root, "tab-env", "NODE_OPTIONS=--title=mine --require=its-own") && !holds(&root, "tab-env", "NODE_OPTIONS=--title=mine"));
    assert!(!holds(&root, "tab-env", "GONE=1"));
    assert_eq!(lines(&root.join("tab")), ["main.ts"]);
    // The adapter is told Node's options and no more; as a program of Node it has none.
    let launch = &adapter.asked("launch")[0];
    assert_eq!((launch["env"].clone(), launch.to_string().contains("secret")), (json!({"NODE_OPTIONS": "--title=mine"}), false));
    assert!(!lines(&root.join("adapter-env")).iter().any(|l| l.starts_with("NODE_OPTIONS")));
    adapter.exits(3);
    wait(&mut s, "its end", over);
    assert_eq!(said(&s), "Debug main ended: Exited with status 3");
}

#[test]
fn a_plan_may_choose_its_debugger() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root);
    s.dispatch(Command::ToggleBreakpoint { line: Some(0) });
    for (name, script, id) in [("main", "lenz-js-debug.cjs", "js-debug"), ("bun", "lenz-bun-debug.js", "bun")] {
        let _ = std::fs::remove_file(root.join("adapter-args"));
        let adapter = debug(&mut s, &root, name);
        assert!(lines(&root.join("adapter-args")).iter().any(|a| Path::new(a).file_name().unwrap() == script));
        assert_eq!(s.state().debug().unwrap().with.adapter.id, id);
        // A breakpoint in a TypeScript file goes to either.
        assert_eq!(adapter.asked("setBreakpoints")[0]["source"]["path"], json!(root.join("web/main.ts")));
        adapter.event("stopped", json!({"reason": "breakpoint", "threadId": 1}));
        wait(&mut s, "the stop", |s| at(s, &root.join("web/main.ts"), 1));
        assert!(!lines(&root.join("adapter-env")).iter().any(|l| l.starts_with("BUN_OPTIONS")) || id == "js-debug");
        s.dispatch(Command::StopLaunch(On::Focus));
        wait(&mut s, "its end", over);
        all_go(&mut s, &root);
    }
    // Tests choose theirs too: Bun's in a project of Bun.
    let debugs = |s: &mut Session, file: &str, id: &str| {
        open(s, &root.join(file));
        let adapter = Debugpy::serve(&root);
        s.dispatch(Command::DebugTests(RunScope::File));
        assert_eq!(s.state().debug().unwrap().with.adapter.id, id, "{file}");
        wait(s, "the tab", |s| run_tabs(s).iter().any(|t| t.2));
        s.dispatch(Command::StopLaunch(On::Focus));
        wait(s, "its end", over);
        all_go(s, &root);
        adapter.asked("launch").remove(0)
    };
    let launch = debugs(&mut s, "jobs/run.test.ts", "bun");
    assert_eq!((launch["script"].clone(), launch["args"][0].clone(), launch["args"][1].clone()), (json!(false), json!(root.join("tools/bun")), json!("test")));
    let launch = debugs(&mut s, "lib/sum.test.js", "js-debug");
    assert_eq!((launch["runtimeExecutable"].clone(), launch["runtimeArgs"][0].clone()), (json!(root.join("tools/node")), json!("--test")));
    assert!(!left(&root));
}

/// A project of `files` on the installed tools and js-debug, opened by its folder's other name (a link), with `shown` open;
/// `None` without `LENZ_JS_TESTS=1`. `LENZ_JS_MODULES` holds Vitest, Jest and tsx, which it has if they are its `runners`, and
/// `LENZ_JS_DEBUG` is `dapDebugServer.js`.
fn installed(dir: &Path, files: &[(&str, &str)], shown: &str, runners: bool) -> Option<(Session, PathBuf)> {
    std::env::var_os("LENZ_JS_TESTS")?;
    let (real, root) = (dir.canonicalize().unwrap().join("real"), dir.canonicalize().unwrap().join("link"));
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &root).unwrap();
    if runners { std::os::unix::fs::symlink(std::env::var("LENZ_JS_MODULES").expect("node_modules with the runners"), real.join("node_modules")).unwrap() }
    let mut s = project_with(&root, &[files, &[(".gitignore", "node_modules\n")]].concat(), shown);
    js_debug_set(&mut s, &root, json!(std::env::var("LENZ_JS_DEBUG").expect("js-debug's server")));
    Some((s, root))
}

/// The commands of the programs that run in the project or have something of it in their command.
pub(super) fn programs(root: &Path) -> Vec<String> {
    let real = root.canonicalize().unwrap();
    let own = std::process::id().to_string();
    std::fs::read_dir("/proc").unwrap().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n != &*own))
        .filter(|p| std::fs::read_link(p.join("cwd")).is_ok_and(|cwd| cwd.starts_with(&real)))
        .filter_map(|p| Some(String::from_utf8_lossy(&std::fs::read(p.join("cmdline")).ok()?).replace('\0', " "))).filter(|c| !c.is_empty()).collect()
}

/// Everything ended: no program, and nothing in the folder of Lenz's sockets.
pub(super) fn all_gone(s: &mut Session, root: &Path) {
    slow(s, "nothing left", |s| over(s) && programs(root).is_empty());
    let sockets: Vec<_> = s.launches.dir.iter().flat_map(|d| std::fs::read_dir(&d.0).unwrap().flatten()).map(|e| e.path()).collect();
    assert!(sockets.is_empty(), "{sockets:?}");
}

fn title(s: &Session) -> String { s.state().debug_headline().map(|(title, _)| title.to_string()).unwrap_or_default() }

fn step(s: &mut Session, step: debug_core::Step) { go(s, DebugCommand::Step(step)) }

const CART: &str = "export function price(count: number, each: number): number {
  const sum: number = count * each;
  return sum;
}
";
const MAIN: &str = "import { price } from './cart.ts';

const cart = { name: 'tea', list: [1, 2] };
let total = 0;
for (let i = 1; i <= 5; i++) {
  total += price(i, 2);
}
function end(room: string) {
  console.log(`total ${total} ${room} ${process.env.TOKEN}`);
  throw new Error('no ' + room);
}
setTimeout(() => end('room'), 10);
";

/// The steps of either debugger through `MAIN`, started as `name`.
fn through_main(s: &mut Session, root: &Path, name: &str, changes: bool) {
    let (cart, main) = (root.join("cart.ts"), root.join("main.ts"));
    mark(s, &cart, 2, |b| b.condition = Some("count == 3".into()));
    mark(s, &main, 9, |_| {});
    s.set_stop_on_exceptions(true);
    s.dispatch(Command::Launch { name: name.into(), debug: true });
    stopped(s, &cart, 2);
    assert_eq!((value(s, "count").as_deref(), value(s, "each").as_deref()), (Some("3"), Some("2")));
    assert_eq!(evaluate(s, "count * 10 + 1"), "31");
    assert!(evaluate(s, "nothing.here").contains("nothing is not defined") || !changes, "js-debug says why");
    if changes { evaluate(s, "each = 4"); }
    step(s, debug_core::Step::Over);
    stopped(s, &cart, 3);
    assert_eq!(value(s, "sum").as_deref(), Some(if changes { "12" } else { "6" }));
    step(s, debug_core::Step::Out);
    // JavaScript's next place is the loop's `i++`.
    slow(s, "the caller", |s| at(s, &main, 5) || at(s, &main, 6));
    go(s, DebugCommand::Resume);
    stopped(s, &main, 9);
    assert_eq!(value(s, "room").map(|v| v.trim_matches(['\'', '"']).to_owned()).as_deref(), Some("room"));
    go(s, DebugCommand::Resume);
    slow(s, "the error", |s| title(s).starts_with("Paused on an exception: ") && title(s).ends_with("no room"));
    slow(s, "its line", |s| at(s, &main, 10));
    go(s, DebugCommand::Resume);
    slow(s, "its end", over);
    let text = tab_text(s);
    assert!(text.contains(if changes { "total 36 room secret" } else { "total 30 room secret" }) && text.contains("no room"), "{text}");
    assert_eq!(said(s), format!("Debug {name} ended: Exited with status 1"));
    s.set_stop_on_exceptions(false);
    s.clear_breakpoints();
    all_gone(s, root);
}

/// Stop while `name` runs, while it is paused, and before it came.
fn stops_at_any_time(s: &mut Session, root: &Path, name: &str, (file, line): (&Path, usize)) {
    for when in ["before", "running", "paused"] {
        if when == "paused" { mark(s, file, line, |_| {}) }
        s.dispatch(Command::Launch { name: name.into(), debug: true });
        match when {
            "before" => {}
            "running" => slow(s, "the program", |s| tab_text(s).contains("busy")),
            _ => stopped(s, file, line),
        }
        s.dispatch(Command::StopLaunch(On::Focus));
        slow(s, &format!("its end, stopped {when}"), over);
        all_gone(s, root);
    }
    s.clear_breakpoints();
}

const BUSY: &str = "console.log('busy');
let turn = 0;
const until = Date.now() + 60_000;
while (Date.now() < until) {
  turn = (turn + 1) % 1000;
}
";

fn configured(all: &[(&str, &str, &str)]) -> String {
    all.iter().map(|(name, kind, rest)| format!("[[configuration]]\nname = \"{name}\"\nkind = \"{kind}\"\n{rest}\n\n")).collect()
}

#[test]
fn the_installed_js_debug_debugs_programs() {
    let d = tempfile::tempdir().unwrap();
    let run = configured(&[("main", "node", "file = \"main.ts\"\nenv = { TOKEN = \"secret\" }"), ("busy", "node", "file = \"busy.ts\""), ("log", "node", "file = \"log.js\"")]);
    let log = "const sum = (a, b) => {\n  return a + b;\n};\nfor (let i = 0; i < 6; i++) sum(i, 1);\nconst text = 'tea'\n  .toUpperCase();\nconsole.log(text);\n";
    let Some((mut s, root)) = installed(d.path(), &[(crate::run_config::FILE, &run), ("cart.ts", CART), ("main.ts", MAIN), ("busy.ts", BUSY), ("log.js", log), ("package.json", "{\"type\": \"module\"}")], "main.ts", false) else { return };
    through_main(&mut s, &root, "main", true);
    // A log point and a hit count.
    let log = root.join("log.js");
    mark(&mut s, &log, 2, |b| b.log_message = Some("a {a}".into()));
    mark(&mut s, &log, 4, |b| b.hit_condition = None);
    s.dispatch(Command::Launch { name: "log".into(), debug: true });
    stopped(&mut s, &log, 4);
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", over);
    // The program itself prints it, so it is in its tab.
    assert!(tab_text(&s).contains("a 5"), "{} {:?}", tab_text(&s), console(&s));
    s.clear_breakpoints();
    mark(&mut s, &log, 2, |b| b.hit_condition = Some("4".into()));
    s.dispatch(Command::Launch { name: "log".into(), debug: true });
    stopped(&mut s, &log, 2);
    assert_eq!(value(&s, "a").as_deref(), Some("3"));
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", over);
    s.clear_breakpoints();
    // Pause, in a loop that never waits.
    let busy = root.join("busy.ts");
    s.dispatch(Command::Launch { name: "busy".into(), debug: true });
    slow(&mut s, "the program", |s| tab_text(s).contains("busy") && s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Running));
    go(&mut s, DebugCommand::Pause);
    slow(&mut s, "Pause", |s| s.state().active().is_some_and(|t| t.source == busy) && title(s).starts_with("Paused"));
    s.dispatch(Command::StopLaunch(On::Focus));
    all_gone(&mut s, &root);
    stops_at_any_time(&mut s, &root, "busy", (&busy, 5));
}

const STATEMENT: &str = "let n = 1;
debugger;
n += 1;
debugger;
console.log(`n is ${n}`);
";

/// Stops at both `debugger;` of `STATEMENT`, with no breakpoint and exceptions left alone.
fn stops_at_its_statements(s: &mut Session, root: &Path, name: &str) {
    s.dispatch(Command::Launch { name: name.into(), debug: true });
    for (line, n) in [(2, "1"), (4, "2")] {
        stopped(s, &root.join("statement.js"), line);
        assert_eq!(evaluate(s, "n"), n);
        go(s, DebugCommand::Resume);
    }
    slow(s, "its end", over);
    assert!(tab_text(s).contains("n is 2"), "{}", tab_text(s));
    all_gone(s, root);
}

#[test]
fn the_installed_js_debug_stops_where_the_code_says() {
    let d = tempfile::tempdir().unwrap();
    let run = configured(&[("statement", "node", "file = \"statement.js\""), ("built", "node", "file = \"api/dist/app.js\""), ("busy", "node", "file = \"server.js\"")]);
    // What a compiler makes of it, line for line.
    let source = "function price(count: number) {\n  const sum = count * 2;\n  return sum;\n}\nconst total: number = price(3);\nconsole.log(`total ${total}`);\n";
    let built = source.replace(": number", "") + "//# sourceMappingURL=app.js.map\n";
    let map = r#"{"version":3,"file":"app.js","sourceRoot":"","sources":["../src/app.ts"],"names":[],"mappings":"AAAA;AACA;AACA;AACA;AACA;AACA"}"#;
    let files = [(crate::run_config::FILE, &*run), ("package.json", "{\"type\": \"module\"}"), ("statement.js", STATEMENT), ("server.js", SERVER), ("api/src/app.ts", source), ("api/dist/app.js", &built), ("api/dist/app.js.map", map)];
    let Some((mut s, root)) = installed(d.path(), &files, "statement.js", false) else { return };
    stops_at_its_statements(&mut s, &root, "statement");
    // Code built beforehand, at once when it starts.
    let source = root.join("api/src/app.ts");
    for line in [5, 2] { mark(&mut s, &source, line, |_| {}) }
    s.dispatch(Command::Launch { name: "built".into(), debug: true });
    for line in [5, 2] { stopped(&mut s, &source, line); go(&mut s, DebugCommand::Resume); }
    slow(&mut s, "its end", over);
    assert!(tab_text(&s).contains("total 6"), "{}", tab_text(&s));
    s.clear_breakpoints();
    all_gone(&mut s, &root);
    // A program that runs says a value too.
    s.dispatch(Command::Launch { name: "busy".into(), debug: true });
    slow(&mut s, "the program", |s| tab_text(s).contains("busy"));
    assert_eq!(evaluate(&mut s, "process.argv.length"), "2");
    s.dispatch(Command::StopLaunch(On::Focus));
    all_gone(&mut s, &root);
}

/// Goes on, `times` times, from where it stops; gives what `name` was at each stop.
fn each_stop(s: &mut Session, file: &Path, line: usize, name: &str, times: usize) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for _ in 0..times {
        slow(s, &format!("stop {} at {}:{line}, after {seen:?}", seen.len() + 1, file.display()), |s| at(s, file, line) && title(s).starts_with("Paused") && value(s, name).is_some_and(|v| !seen.contains(&v)));
        seen.push(value(s, name).unwrap());
        go(s, DebugCommand::Resume);
    }
    seen.sort();
    seen
}

const SERVER: &str = "import { writeFileSync } from 'node:fs';
import inspector from 'node:inspector';
let turn = 0;
function tick() {
  turn += 1;
  if (turn === 1) console.log('busy');
}
for (const signal of ['SIGTERM', 'SIGHUP', 'SIGINT']) process.on(signal, () => { writeFileSync('closed', signal); process.exit(); });
setInterval(tick, 20);
if (inspector.url()) fetch(inspector.url().replace('ws:', 'http:').replace(/[^/]*$/, 'json/list')).then(r => console.log(`list ${r.status}`), e => console.log(`list ${e}`));
";
const WORKERS: &str = "const { Worker, isMainThread, workerData } = require('node:worker_threads');
if (isMainThread) for (const name of ['a', 'b']) new Worker(__filename, { workerData: name });
else {
  const who = workerData;
  console.log(who);
}
";

#[test]
fn the_installed_js_debug_follows_every_process() {
    let d = tempfile::tempdir().unwrap();
    let run = configured(&[("dev", "package-script", "script = \"dev\""), ("workers", "node", "file = \"workers.cjs\""), ("watch", "node", "file = \"again.js\"\nnode_args = [\"--watch\"]"), ("tsx", "node", "file = \"main.ts\"\nenv = { TOKEN = \"secret\" }")]);
    let again = "const n = 1;\nconsole.log(n);\n";
    let files = [(crate::run_config::FILE, &*run), ("package.json", "{\"type\": \"module\", \"scripts\": {\"dev\": \"node server.js\"}}"), ("server.js", SERVER), ("workers.cjs", WORKERS), ("again.js", again), ("cart.ts", CART), ("main.ts", MAIN)];
    let Some((mut s, root)) = installed(d.path(), &files, "server.js", true) else { return };
    // npm starts Node: Stop ends both, and the server has its say.
    let server = root.join("server.js");
    s.dispatch(Command::Launch { name: "dev".into(), debug: true });
    slow(&mut s, "the server", |s| tab_text(s).contains("list "));
    let text = tab_text(&s);
    assert!(!text.contains("list 200"), "who asks the program's port learns how to reach it: {text}");
    mark(&mut s, &server, 5, |_| {});
    stopped(&mut s, &server, 5);
    assert_eq!(s.state().debug().unwrap().debugger.selected_frame().unwrap().name, "Timeout.tick");
    s.clear_breakpoints();
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "it to run on", |s| title(s) == "Running");
    s.dispatch(Command::StopLaunch(On::Focus));
    all_gone(&mut s, &root);
    assert!(root.join("closed").exists());
    stops_at_any_time(&mut s, &root, "dev", (&server, 5));
    // Two threads at one place.
    let workers = root.join("workers.cjs");
    mark(&mut s, &workers, 5, |_| {});
    s.dispatch(Command::Launch { name: "workers".into(), debug: true });
    let who = each_stop(&mut s, &workers, 5, "who", 2);
    assert!(who[0].contains('a') && who[1].contains('b'), "{who:?}");
    slow(&mut s, "its end", over);
    assert_eq!(said(&s), "Debug workers ended: Exited with status 0");
    s.clear_breakpoints();
    // Each start of `--watch` has the breakpoint.
    let file = root.join("again.js");
    mark(&mut s, &file, 2, |_| {});
    s.dispatch(Command::Launch { name: "watch".into(), debug: true });
    for n in 1..=3 {
        slow(&mut s, &format!("start {n}"), |s| at(s, &file, 2) && value(s, "n").as_deref() == Some(&*n.to_string()));
        go(&mut s, DebugCommand::Resume);
        slow(&mut s, "it to run on", |s| title(s) == "Running");
        std::fs::write(&file, again.replace('1', &(n + 1).to_string())).unwrap();
    }
    // Also one that comes while the program is stopped, which ends the process Lenz shows.
    slow(&mut s, "start 4", |s| at(s, &file, 2) && value(s, "n").as_deref() == Some("4"));
    std::fs::write(&file, again.replace('1', "5")).unwrap();
    slow(&mut s, "start 5", |s| at(s, &file, 2) && value(s, "n").as_deref() == Some("5"));
    s.dispatch(Command::StopLaunch(On::Focus));
    all_gone(&mut s, &root);
    s.clear_breakpoints();
    // tsx, which the project has, puts the code on one line.
    let cart = root.join("cart.ts");
    mark(&mut s, &cart, 2, |b| b.condition = Some("count == 3".into()));
    s.dispatch(Command::Launch { name: "tsx".into(), debug: true });
    stopped(&mut s, &cart, 2);
    assert_eq!(value(&s, "count").as_deref(), Some("3"));
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", over);
    all_gone(&mut s, &root);
}

/// A test of `runner` that passes and one that fails.
fn a_test(runner: &str, name: &str) -> String {
    let import = match runner { "jest" => "", "node" => "import { test } from 'node:test';\nimport assert from 'node:assert';\n", "bun" => "import { expect, test } from 'bun:test';\n", _ => "import { expect, test } from 'vitest';\n" };
    let is = |n: u8| if runner == "node" { format!("assert.equal(six, {n})") } else { format!("expect(six).toBe({n})") };
    format!("{import}\ntest('{name} right', () => {{\n  const six = '{name}'.length;\n  {};\n}});\ntest('{name} wrong', () => {{\n  const six = 6;\n  {};\n}});\n", is(name.len() as u8), is(7))
}

/// Debugs the tests of `file` with a breakpoint in the first one, waits there for `held` seconds, and sees both results.
fn debugs_tests(s: &mut Session, root: &Path, file: &str, label: &str, held: u64) {
    let path = root.join(file);
    let line = std::fs::read_to_string(&path).unwrap().lines().position(|l| l.contains("const six")).unwrap() + 2;
    mark(s, &path, line, |_| {});
    s.dispatch(Command::DebugTests(RunScope::File));
    stopped(s, &path, line);
    assert!(value(s, "six").is_some());
    let until = std::time::Instant::now() + Duration::from_secs(held);
    wait_for(s, held + 5, "the time to pass", |_| std::time::Instant::now() > until);
    go(s, DebugCommand::Resume);
    slow(s, "the results", |s| over(s) && !s.state().test_results().running());
    assert!(said(s).starts_with(&format!("Debug {label}: ")) && said(s).ends_with(": 1 passed, 1 failed"), "{}", said(s));
    let glyphs: Vec<char> = test_marks(s).iter().map(|m| m.1).collect();
    assert_eq!(glyphs, ['✓', '✗'], "{file}");
    s.clear_breakpoints();
    all_gone(s, root);
}

#[test]
fn the_installed_js_debug_debugs_tests() {
    let d = tempfile::tempdir().unwrap();
    let run = configured(&[("forks", "vitest", "cwd = \"web\"\nargs = [\"--pool=forks\"]"), ("threads", "vitest", "cwd = \"web\"\nargs = [\"--pool=threads\"]")]);
    let (one, two, jest, node) = (a_test("vitest", "one"), a_test("vitest", "other"), a_test("jest", "jest"), a_test("node", "node"));
    let files = [(crate::run_config::FILE, &*run), ("package.json", "{}"), ("web/package.json", "{\"type\": \"module\", \"devDependencies\": {\"vitest\": \"5\"}}"), ("web/one.test.ts", &one), ("web/other.test.ts", &two),
        ("api/package.json", "{\"devDependencies\": {\"jest\": \"30\"}}"), ("api/a.test.js", &jest), ("lib/package.json", "{\"type\": \"module\"}"), ("lib/a.test.js", &node)];
    let Some((mut s, root)) = installed(d.path(), &files, "web/one.test.ts", true) else { return };
    // Six seconds: more than any runner gives a test.
    debugs_tests(&mut s, &root, "web/one.test.ts", "Vitest", 6);
    debugs_tests(&mut s, &root, "api/a.test.js", "Jest", 6);
    debugs_tests(&mut s, &root, "lib/a.test.js", "Node tests", 0);
    // Two processes, or two threads, each with a file of its own: one is shown after the other.
    let (one, other) = (root.join("web/one.test.ts"), root.join("web/other.test.ts"));
    for name in ["forks", "threads"] {
        for file in [&one, &other] { mark(&mut s, file, 5, |_| {}) }
        s.dispatch(Command::Launch { name: name.into(), debug: true });
        let mut seen = Vec::new();
        for _ in 0..2 {
            slow(&mut s, &format!("another stop than {seen:?}"), |s| title(s).starts_with("Paused") && value(s, "six").is_some_and(|v| !seen.contains(&v)));
            let six = value(&s, "six").unwrap();
            assert!(at(&s, if six == "3" { &one } else { &other }, 5), "each has its own frames");
            seen.push(six);
            go(&mut s, DebugCommand::Resume);
        }
        slow(&mut s, "the results", |s| over(s) && !s.state().test_results().running());
        assert!(said(&s).ends_with("2 passed, 2 failed"), "{}", said(&s));
        s.clear_breakpoints();
        all_gone(&mut s, &root);
    }
}

#[test]
fn the_installed_bun_debugs_programs_and_tests() {
    let d = tempfile::tempdir().unwrap();
    let run = configured(&[("main", "bun", "file = \"main.ts\"\nenv = { TOKEN = \"secret\" }"), ("busy", "bun", "file = \"turns.ts\""), ("script", "package-script", "script = \"dev\""), ("another", "bun", "file = \"another.ts\"")]);
    let turns = "let turn = 0;\nfunction tick() {\n  turn += 1;\n  if (turn === 1) console.log('busy');\n}\nsetInterval(tick, 20);\n";
    let another = "const all = Bun.spawnSync(['bun', 'child.ts']).stdout.toString();\nconsole.log(`it said ${all}`);\n";
    let test = a_test("bun", "bun");
    let files = [(crate::run_config::FILE, &*run), ("package.json", "{\"scripts\": {\"dev\": \"PORT=1 bun turns.ts\"}}"), ("bun.lock", ""), ("cart.ts", CART), ("main.ts", MAIN), ("turns.ts", turns), ("another.ts", another), ("child.ts", "console.log('child');\n"), ("a.test.ts", &test)];
    let Some((mut s, root)) = installed(d.path(), &files, "main.ts", false) else { return };
    through_main(&mut s, &root, "main", false);
    let turns = root.join("turns.ts");
    stops_at_any_time(&mut s, &root, "busy", (&turns, 3));
    stops_at_any_time(&mut s, &root, "script", (&turns, 3));
    // One that starts another Bun, which runs on its own.
    mark(&mut s, &root.join("another.ts"), 2, |_| {});
    s.dispatch(Command::Launch { name: "another".into(), debug: true });
    stopped(&mut s, &root.join("another.ts"), 2);
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", over);
    assert!(tab_text(&s).contains("it said child"), "{}", tab_text(&s));
    s.clear_breakpoints();
    debugs_tests(&mut s, &root, "a.test.ts", "Bun tests", 6);
}

/// The first place of a file is where Bun's own adapter keeps its place until the file comes.
#[test]
fn the_installed_bun_stops_at_what_runs_first() {
    let d = tempfile::tempdir().unwrap();
    let run = configured(&[("statement", "bun", "file = \"statement.js\""), ("first", "bun", "file = \"first.ts\""), ("late", "bun", "file = \"late.ts\"")]);
    let add = "export function add(a: number, b: number) {\n  const sum = a + b;\n  return sum;\n}\n";
    let first = format!("{}const total = add(1, 2);\nconsole.log(`total ${{total}}`);\n", add.replace("export ", ""));
    let late = "const other = 1;\nconst { add } = await import('./add.ts');\nfor (const n of [1, 2, 3]) add(n, 1);\n";
    let files = [(crate::run_config::FILE, &*run), ("package.json", "{}"), ("bun.lock", ""), ("statement.js", STATEMENT), ("first.ts", &first), ("late.ts", late), ("add.ts", add),
        ("bunfig.toml", "preload = [\"./before.ts\"]\n"), ("before.ts", "import { appendFileSync } from 'node:fs';\nappendFileSync('before', 'once ');\n")];
    let Some((mut s, root)) = installed(d.path(), &files, "first.ts", false) else { return };
    stops_at_its_statements(&mut s, &root, "statement");
    assert_eq!(std::fs::read_to_string(root.join("before")).unwrap(), "once ", "what the project has run first runs in the program alone");
    std::fs::write(root.join("bunfig.toml"), "").unwrap();
    // The first line of a program, the first of its first function, and a line above the one that calls it.
    let runs = |s: &mut Session, file: &str, lines: &[usize]| {
        s.dispatch(Command::Launch { name: file.strip_suffix(".ts").unwrap().into(), debug: true });
        for &line in lines { stopped(s, &root.join(file), line); go(s, DebugCommand::Resume); }
        slow(s, "its end", over);
        s.clear_breakpoints();
        all_gone(s, &root);
    };
    mark(&mut s, &root.join("statement.js"), 1, |_| {});
    s.dispatch(Command::Launch { name: "statement".into(), debug: true });
    stopped(&mut s, &root.join("statement.js"), 1);
    s.dispatch(Command::StopLaunch(On::Focus));
    s.clear_breakpoints();
    all_gone(&mut s, &root);
    let file = root.join("first.ts");
    for line in [2, 5] { mark(&mut s, &file, line, |_| {}) }
    runs(&mut s, "first.ts", &[5, 2]);
    // One whose condition is false there, and one that only prints.
    mark(&mut s, &file, 2, |b| b.condition = Some("a == 5".into()));
    mark(&mut s, &file, 5, |b| b.log_message = Some("at {typeof add}".into()));
    runs(&mut s, "first.ts", &[]);
    assert_eq!(tab_text(&s).matches("at function").count(), 1, "{}", tab_text(&s));
    // A file that comes later, whose breakpoints change before it does.
    let (late, add) = (root.join("late.ts"), root.join("add.ts"));
    mark(&mut s, &late, 1, |_| {});
    mark(&mut s, &add, 3, |_| {});
    s.dispatch(Command::Launch { name: "late".into(), debug: true });
    stopped(&mut s, &late, 1);
    mark(&mut s, &add, 3, |_| {});
    mark(&mut s, &add, 2, |_| {});
    go(&mut s, DebugCommand::Resume);
    assert_eq!(each_stop(&mut s, &add, 2, "a", 3), ["1", "2", "3"]);
    slow(&mut s, "its end", over);
    s.clear_breakpoints();
    all_gone(&mut s, &root);
}

#[test]
fn vitest_is_debugged_behind_its_beginning() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    super::js_tests::tool(&root, "tools/pnpm");
    let mut s = debug_project(&root);
    super::run_tools::begins(&mut s, &root, "javascript", "vitest", "pnpm exec vitest");
    open(&mut s, &root.join("web/src/cart.test.ts"));
    let adapter = Debugpy::serve(&root);
    s.dispatch(Command::DebugTests(RunScope::File));
    wait(&mut s, "the tab", |s| run_tabs(s).iter().any(|t| t.2));
    let launch = adapter.asked("launch").remove(0);
    let args: Vec<&str> = launch["runtimeArgs"].as_array().unwrap().iter().filter_map(|a| a.as_str()).filter(|a| !a.contains("eporter")).collect();
    assert_eq!((launch["runtimeExecutable"].clone(), args), (json!(root.join("tools/pnpm")), vec!["exec", "vitest", "run", "src/cart.test.ts", "--includeTaskLocation", "--testTimeout=0", "--hookTimeout=0"]));
    s.dispatch(Command::StopLaunch(On::Focus));
    wait(&mut s, "its end", over);
    all_go(&mut s, &root);
}

/// Behind another program, which starts Vitest.
#[test]
fn the_installed_js_debug_stops_behind_npx() {
    let d = tempfile::tempdir().unwrap();
    let test = a_test("vitest", "one");
    let files = [("package.json", "{\"type\": \"module\", \"devDependencies\": {\"vitest\": \"5\"}}"), ("one.test.ts", &*test)];
    let Some((mut s, root)) = installed(d.path(), &files, "one.test.ts", true) else { return };
    super::run_tools::begins(&mut s, &root, "javascript", "vitest", "npx vitest");
    debugs_tests(&mut s, &root, "one.test.ts", "Vitest", 0);
    assert!(s.state().messages.iter().any(|m| m == "Running Debug Vitest: one.test.ts (npx vitest)" || m == "Running Vitest: one.test.ts (npx vitest)"), "{:?}", s.state().messages);
}
