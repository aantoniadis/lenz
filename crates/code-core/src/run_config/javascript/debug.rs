//! JavaScript's and TypeScript's two debuggers. Node's is Microsoft's js-debug, which the user installs: it gives each process
//! and worker thread of a program a session of its own, and a script of Lenz's (`js/lenz-js-debug.cjs`) makes one debugger of
//! them, with a thread for each. Bun's is its own debug adapter, which Lenz ships (`js/lenz-bun-debug.js`). Both ask for the
//! program's tab, and all they open is in a folder only the user can open.

use std::{ffi::OsString, path::{Path, PathBuf}};

use lenz_content::highlight::Language;
use serde_json::json;

use super::program_on;
use crate::{run_config::{Aid, Begin, Debugger, Way, debuggers::{Names, plain_names}}, test_run::Plan};

const LANGUAGES: &[Language] = &[Language::JavaScript, Language::TypeScript, Language::Tsx];
const JS_SCRIPT: (&str, &str) = ("lenz-js-debug.cjs", include_str!("../../../js/lenz-js-debug.cjs"));
const BUN_SCRIPT: (&str, &str) = ("lenz-bun-debug.js", include_str!("../../../js/lenz-bun-debug.js"));

/// The folder's two paths, for the script: the runtime knows a file by its real one.
fn folders(paths: &debug_core::Paths) -> serde_json::Value {
    if paths.opened == paths.real { json!({}) } else { json!({"opened": paths.opened.to_string_lossy(), "real": paths.real.to_string_lossy()}) }
}

pub static JS_DEBUG: Debugger = Debugger {
    adapter: debug_core::Adapter {
        id: "js-debug",
        begin: "launch",
        launch: |paths| {
            let mut args = folders(paths);
            // Steps go past Node's own code.
            args["skipFiles"] = json!(["<node_internals>/**"]);
            args["autoAttachChildProcesses"] = json!(true);
            // It looks there for what a compiler made, before the program runs: a breakpoint in the source is known by its map.
            args["__workspaceFolder"] = json!(paths.real.to_string_lossy());
            args
        },
        // Lenz lists no running programs of Node to attach to.
        attach: || json!({}),
        lingers: false,
        name: "js-debug",
        update: "update it with Install Debugger…",
        threads: "it is running",
        terminal: true,
        no_errors: None, one_thread: true, exit_code: false, settle: None, exceptions: None, library: None, old_threads: false, evaluates: None, context: "repl", names: true, quiet: &[], written: None,
    },
    languages: LANGUAGES,
    templates: &[],
    exceptions: Ok(&["uncaught"]),
    always: &[],
    scripts: false,
    any_command: true,
    names: NAMES,
    asked: |_| false,
    fence: "typescript",
    // js-debug says it.
    expression: |_, _| None,
    tidy: false,
    library,
    hint: " (`x = 1` changes a variable)",
    // It kills the first process it knows, without a word, and none that never answered it.
    way: Way::Adapter { begin: node, missing, ends: false },
};

pub static BUN_DEBUG: Debugger = Debugger {
    adapter: debug_core::Adapter {
        id: "bun",
        begin: "launch",
        launch: folders,
        // Nor of Bun.
        attach: || json!({}),
        lingers: false,
        name: "Bun's debugger",
        update: "update Bun (bun upgrade)",
        threads: "it is running",
        terminal: true,
        no_errors: None, one_thread: false, exit_code: false, settle: None, exceptions: None, library: None, old_threads: false, evaluates: None, context: "repl", names: true, quiet: &[], written: None,
    },
    languages: LANGUAGES,
    templates: &[],
    exceptions: Ok(&["uncaught"]),
    // Bun passes a `debugger;` by without it.
    always: &["debugger"],
    scripts: false,
    any_command: true,
    names: NAMES,
    asked: |_| false,
    fence: "typescript",
    // Bun's adapter says it.
    expression: |_, _| None,
    tidy: false,
    library,
    // It changes none.
    hint: "",
    way: Way::Adapter { begin: bun, missing, ends: false },
};

/// Not `el` of `$el`, which is another name, nor the key in `{ id: 1 }`, which is not the variable `id`.
const NAMES: Names = |line| plain_names(line, "//", "\"'`").into_iter().filter(|(at, _)| {
    let (before, after) = (line.get(..at.start).unwrap_or_default(), line.get(at.end..).unwrap_or_default());
    !before.ends_with('$') && !after.starts_with('$') && !(after.starts_with(':') && begins_a_key(before))
}).collect();

/// Whether a name with a colon after it is a key where `before` stands before it on its line: after `{` or a comma, or first,
/// and not a parameter with its type (`(count: number`).
fn begins_a_key(before: &str) -> bool {
    let mut open = Vec::new();
    for c in before.chars() {
        match c { '(' | '[' | '{' => open.push(c), ')' | ']' | '}' => { open.pop(); } _ => {} }
    }
    before.trim_end().chars().next_back().is_none_or(|c| c == '{' || c == ',') && open.last() != Some(&'(')
}

/// A package's name: `vitest`, `@scope/name`.
fn library(path: &str) -> Option<String> {
    let mut parts = path.rsplit_once("/node_modules/")?.1.split('/');
    let first = parts.next()?;
    Some(match parts.next() { Some(name) if first.starts_with('@') => format!("{first}/{name}"), _ => first.to_owned() })
}

/// The runtime `name` that `plan` has, or finds.
fn runtime(name: &str, plan: &Plan) -> Result<PathBuf, String> {
    if runs(name, plan) { return Ok(PathBuf::from(&plan.program)) }
    program_on(name, plan.env.iter().find(|(k, _)| k == "PATH").map(|(_, v)| v.as_os_str()))
}

fn runs(name: &str, plan: &Plan) -> bool { Path::new(&plan.program).file_name().is_some_and(|n| n == name) }

fn script(which: (&str, &str), aid: &Aid) -> Result<OsString, String> {
    crate::test_report::install(aid.cache, which, |_| false).map(Into::into).map_err(|e| format!("Lenz cannot keep its script for the debugger: {e}"))
}

fn text(a: &OsString) -> String { a.to_string_lossy().into_owned() }

pub(in crate::run_config) fn server(settings: &crate::semantics::provider::Settings) -> Result<PathBuf, String> {
    crate::semantics::installer::js_debug(settings).ok_or_else(|| "Debugging JavaScript needs js-debug".into())
}

/// js-debug, told of `plan`'s command. Of the variables it is told Node's options, beside which it lays its own; they are for
/// the program, not for the script that runs js-debug.
fn node(plan: &Plan, aid: &Aid) -> Result<Begin, String> {
    let server = server(aid.settings)?;
    let node = runtime("node", plan)?;
    let mut launch = json!({"runtimeExecutable": text(&plan.program), "runtimeArgs": plan.args.iter().map(text).collect::<Vec<_>>(), "cwd": plan.cwd.to_string_lossy()});
    let options = plan.env.iter().find(|(k, _)| k == NODE_OPTIONS).map(|(_, v)| v.clone()).or_else(|| std::env::var_os(NODE_OPTIONS));
    if let Some(options) = options { launch["env"] = json!({NODE_OPTIONS: text(&options)}) }
    Ok(Begin { program: Some(node.into()), args: vec![script(JS_SCRIPT, aid)?, server.into(), aid.folder.into()], without: &[NODE_OPTIONS], launch })
}

const NODE_OPTIONS: &str = "NODE_OPTIONS";

/// Bun's adapter, told of `plan`'s command. A script of `package.json` takes the debugger by a variable alone.
fn bun(plan: &Plan, aid: &Aid) -> Result<Begin, String> {
    let bun = runtime("bun", plan)?;
    let own = runs("bun", plan) && plan.args.first().is_none_or(|a| a != "run");
    let args: Vec<String> = std::iter::once(&plan.program).chain(&plan.args).map(text).collect();
    let launch = json!({"args": args, "cwd": plan.cwd.to_string_lossy(), "script": !own});
    // In a folder of its own: the project's `preload` and `.env` are for the program.
    let mut at = OsString::from("--cwd=");
    at.push(aid.folder);
    Ok(Begin { program: Some(bun.into()), args: vec![at, script(BUN_SCRIPT, aid)?, aid.folder.into()], without: &["BUN_OPTIONS", "BUN_INSPECT"], launch })
}

/// Which version it needs, as Lenz's script says it; else the error, which Node says before where it was and its version.
fn missing(_: &Plan, said: &str) -> Option<String> {
    let line = |is: &dyn Fn(&str) -> bool| said.lines().map(str::trim).find(|l| is(l));
    line(&|l| l.contains(" or newer, and this is ")).map(str::to_owned)
        .or_else(|| line(&|l| l.split_once(": ").is_some_and(|(name, _)| name.ends_with("Error"))).map(|l| format!("The debugger did not start: {l}")))
}

/// The debugger of a script whose command is `command`: what runs there is Node, unless the command itself starts Bun.
pub(super) fn of_script(command: &str) -> &'static Debugger {
    let first = command.split_whitespace().find(|word| !word.split_once('=').is_some_and(|(name, _)| name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')));
    if first == Some("bun") { &BUN_DEBUG } else { &JS_DEBUG }
}

#[cfg(test)]
mod unit {
    use super::*;
    use crate::run_config::{Configuration, Env, Value, for_file, for_kind, javascript::{BUN, BUN_TEST, NODE, SCRIPT, VITEST, fixture::{programs, put}}, plan, unused, Found};
    use crate::semantics::provider::{ProviderSettings, Settings};

    /// What `plan` begins with, with js-debug installed and `folder` its own.
    fn begun(plan: &Plan, cache: &Path) -> Result<Begin, String> {
        let server = cache.join("dapDebugServer.js");
        std::fs::write(&server, "").unwrap();
        let settings = Settings { providers: [("typescript-language-server".to_owned(), ProviderSettings { debugger: Some(server), ..Default::default() })].into(), ..Default::default() };
        let Way::Adapter { begin, .. } = &plan.under.unwrap_or(&JS_DEBUG).way else { panic!("an adapter") };
        begin(plan, &Aid { folder: Path::new("/private"), cache, settings: &settings })
    }

    #[test]
    fn a_plan_begins_under_the_debugger_of_its_runtime() {
        let d = tempfile::tempdir().unwrap();
        let (root, cache) = (d.path().join("shop"), tempfile::tempdir().unwrap());
        for (file, text) in [("package.json", r#"{"scripts": {"dev": "vite --open", "serve": "PORT=1 A_B=\"x\" bun server.ts", "bunx": "bunx vite"}}"#), ("main.js", ""), ("a.test.js", ""), ("node_modules/.bin/vitest", "")] { put(&root, file, text) }
        let bin = programs(&["node", "bun", "npm"]);
        let on = |name: &str| bin.path().join(name).display().to_string();
        let given = |c: Configuration, vars: &[(&str, &str)]| {
            let env = Env { vars: vec![("PATH".into(), bin.path().display().to_string())], own: None, ..Env::default() };
            let c = Configuration { env: vars.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(), ..c };
            let plan = plan(&c, &root, &env, Path::new("/none")).unwrap();
            let begin = begun(&plan, cache.path()).unwrap();
            let args: Vec<String> = begin.args.iter().map(|a| Path::new(a).strip_prefix(cache.path()).ok().and_then(Path::file_name).map_or(a.to_string_lossy(), |n| n.to_string_lossy()).into_owned()).collect();
            (begin.program.unwrap().into_string().unwrap(), args, begin.without, begin.launch)
        };
        let of = |kind, key: &'static str, value: &str| Configuration::new("X", kind).with(key, Value::Text(value.into()));
        // Without its own, a program has the one that the tests run with, as it would from a shell.
        let inherited = std::env::var(NODE_OPTIONS).ok();
        let js = |mut launch: serde_json::Value| {
            if let (None, Some(options)) = (launch.get("env"), &inherited) { launch["env"] = json!({NODE_OPTIONS: options}) }
            (on("node"), ["lenz-js-debug.cjs", "dapDebugServer.js", "/private"].map(str::to_owned).to_vec(), &["NODE_OPTIONS"][..], launch)
        };
        let bun = |launch: serde_json::Value| (on("bun"), ["--cwd=/private", "lenz-bun-debug.js", "/private"].map(str::to_owned).to_vec(), &["BUN_OPTIONS", "BUN_INSPECT"][..], launch);
        assert_eq!(given(of(&NODE, "file", "main.js"), &[("NODE_OPTIONS", "--title=mine"), ("SECRET", "x")]), js(json!({"runtimeExecutable": on("node"), "runtimeArgs": ["main.js"], "cwd": root, "env": {"NODE_OPTIONS": "--title=mine"}})));
        assert_eq!(given(of(&SCRIPT, "script", "dev"), &[]), js(json!({"runtimeExecutable": on("npm"), "runtimeArgs": ["run", "dev"], "cwd": root})));
        assert_eq!(given(of(&SCRIPT, "script", "bunx"), &[]).1[0], "lenz-js-debug.cjs", "bunx runs a package's program with Node");
        assert_eq!(given(of(&VITEST, "path", "a.test.js"), &[]), js(json!({"runtimeExecutable": root.join("node_modules/.bin/vitest"), "runtimeArgs": ["run", "a.test.js"], "cwd": root})));
        assert_eq!(given(of(&SCRIPT, "script", "serve"), &[]), bun(json!({"args": [on("npm"), "run", "serve"], "cwd": root, "script": true})));
        assert_eq!(given(of(&BUN, "file", "main.js"), &[]), bun(json!({"args": [on("bun"), "main.js"], "cwd": root, "script": false})));
        assert_eq!(given(of(&BUN_TEST, "path", "a.test.js"), &[]), bun(json!({"args": [on("bun"), "test", "./a.test.js"], "cwd": root, "script": false})));
        put(&root, "bun.lock", "");
        assert_eq!(given(of(&SCRIPT, "script", "serve"), &[]).3, json!({"args": [on("bun"), "run", "serve"], "cwd": root, "script": true}));
        // The scripts are kept beside what else Lenz ships, by their content.
        assert_eq!(std::fs::read_dir(cache.path()).unwrap().count(), 3);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_of_any_name_is_debugged() {
        use std::os::unix::ffi::OsStrExt;
        let (d, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let root = d.path().join(std::ffi::OsStr::from_bytes(b"caf\xe9"));
        for file in ["package.json", "main.js"] { put(&root, file, "{}") }
        let bin = programs(&["node", "bun"]);
        let env = Env { vars: vec![("PATH".into(), bin.path().display().to_string())], own: None, ..Env::default() };
        for kind in [&NODE, &BUN] {
            let plan = plan(&Configuration::new("X", kind).with("file", Value::Text("main.js".into())), &root, &env, Path::new("/none")).unwrap();
            assert_eq!(begun(&plan, cache.path()).unwrap().launch["cwd"], json!(root.to_string_lossy()));
        }
        let paths = debug_core::Paths { opened: root.clone(), real: d.path().to_owned() };
        for with in [&JS_DEBUG, &BUN_DEBUG, &crate::run_config::go::DLV, &crate::run_config::python::DEBUGPY] { assert!((with.adapter.launch)(&paths).to_string().contains("caf"), "{}", with.adapter.id) }
    }

    #[test]
    fn what_a_debugger_needs_is_said() {
        let (d, bin) = (tempfile::tempdir().unwrap(), programs(&["npm"]));
        put(d.path(), "package.json", r#"{"scripts": {"dev": "vite"}}"#);
        let env = Env { vars: vec![("PATH".into(), bin.path().display().to_string())], own: None, ..Env::default() };
        let plan = plan(&Configuration::new("X", &SCRIPT).with("script", Value::Text("dev".into())), d.path(), &env, Path::new("/none")).unwrap();
        let Way::Adapter { begin, missing, .. } = &JS_DEBUG.way else { panic!("an adapter") };
        let none = Aid { folder: Path::new("/private"), cache: Path::new("/none"), settings: &Settings::default() };
        assert_eq!(begin(&plan, &none).err().unwrap(), "Debugging JavaScript needs js-debug");
        let cache = tempfile::tempdir().unwrap();
        assert_eq!(begun(&plan, cache.path()).err().unwrap(), "node is not on PATH. Install Node.js, or set PATH in the configuration");
        for said in ["js-debug needs Node 20 or newer, and this is Node 18.20.8", "Debugging needs Bun 1.3.14 or newer, and this is Bun 1.3.5"] { assert_eq!(missing(&plan, &format!("warning\n{said}\n")).as_deref(), Some(said)) }
        assert_eq!(missing(&plan, "/x.cjs:3\nrequire(x)\n\nError: Cannot find module 'x'\n    at f (y)\n\nNode.js v26.14.0\n").as_deref(), Some("The debugger did not start: Error: Cannot find module 'x'"));
        assert_eq!(missing(&plan, "Killed"), None);
        assert!(JS_SCRIPT.1.contains("`js-debug needs Node 20 or newer, and this is Node ${") && include_str!("../../../js/lenz-bun-debug.ts").contains("`Debugging needs Bun 1.3.14 or newer, and this is Bun ${"));
    }

    #[test]
    fn a_javascript_lines_names_are_found() {
        let names = |line: &str| (JS_DEBUG.names)(line).into_iter().map(|(at, name)| { assert_eq!(&line[at], name); name.to_owned() }).collect::<Vec<_>>();
        assert_eq!(names("const total = price(item.name, `x ${y}`) // sum"), ["const", "total", "price", "item"]);
        assert_eq!(names("$el.show(data$, a$b, ok, it's)"), ["ok", "it"]);
        for comment in ["/** Adds total to the cart. */", "   * @param total the sum", "  /* total"] { assert!(names(comment).is_empty(), "{comment}") }
        assert_eq!(names("price /* each */ * count"), ["price", "count"]);
        assert_eq!(names("  *total() {"), ["total"]);
        // A key is not the variable of its name; a parameter with its type is.
        assert_eq!(names("const all = [{ id: 1, name: title }, { ...one, id }];"), ["const", "all", "title", "one", "id"]);
        assert_eq!(names("  price: cost,"), ["cost"]);
        assert_eq!(names("function add(count: number, { id, at: place }: Item) {"), ["function", "add", "count", "number", "id", "place", "Item"]);
        assert_eq!(names("const sum: number = a ? b : c; case kind:"), ["const", "sum", "number", "a", "b", "c", "case", "kind"]);
    }

    #[test]
    fn a_dependencys_file_names_its_package() {
        for (path, package) in [("/w/node_modules/vitest/dist/index.js", Some("vitest")), ("/w/node_modules/@vitest/runner/dist/index.js", Some("@vitest/runner")),
            ("/w/node_modules/.pnpm/vite@7/node_modules/vite/index.js", Some("vite")), ("/w/src/a.js", None)] { assert_eq!((JS_DEBUG.library)(path).as_deref(), package, "{path}") }
    }

    #[test]
    fn both_take_the_breakpoints_of_javascript_and_typescript() {
        for path in ["a.js", "a.mjs", "a.cjs", "a.jsx", "a.ts", "a.mts", "a.cts", "a.tsx"] {
            let path = Path::new(path);
            assert!(JS_DEBUG.takes(path) && BUN_DEBUG.takes(path) && unused(path).is_none(), "{path:?}");
            assert_eq!(for_file(path, None), Ok(&JS_DEBUG));
        }
        assert!(!JS_DEBUG.takes(Path::new("package.json")) && !BUN_DEBUG.takes(Path::new("bin/worker")));
        for kind in super::super::GROUP.frameworks { assert_eq!(for_kind(kind, &Found::default()), Ok(&JS_DEBUG)) }
    }

    /// Bun's adapter as Lenz ships it names the source it was built from: a changed source needs `js/build.sh`.
    #[test]
    fn the_bundle_is_of_its_source() {
        let mut lines = BUN_SCRIPT.1.lines();
        assert_eq!(lines.next(), Some("// @bun"), "Bun runs it as it is");
        let note = lines.next().unwrap();
        let sources = concat!(include_str!("../../../js/lenz-bun-debug.ts"), include_str!("../../../js/bun-adapter.patch"));
        assert!(note.ends_with(&format!("SHA-256 of both {}", crate::index_cache::digest(sources.as_bytes()))), "run js/build.sh: {note}");
        assert!(note.contains("see LICENSE-BUN"));
    }
}
