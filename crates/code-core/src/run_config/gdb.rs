//! GDB, by the adapter it has itself: the user's other choice for programs in C, C++ and Rust. It starts the program itself, on
//! the terminal of the tab where the program waits for it.

use std::{ffi::OsString, path::{Path, PathBuf}};

use lenz_content::highlight::Language;
use serde_json::json;

use super::{Aid, Begin, Debugger, Way, cpp, debuggers::plain_names, rust};
use crate::{semantics::provider::{Settings, find_executable}, session::{PaneRow, VarSource}, test_run::Plan};

const SCRIPT: &str = include_str!("../../lldb/lenz-gdb.sh");

/// The lines of its own that tell the user nothing.
const QUIET: &[&str] = &["\u{274c}\u{fe0f} No s", "No source file named", "No symbol table is loaded", "Breakpoint 1", "Breakpoint 2", "Breakpoint 3", "Breakpoint 4", "Breakpoint 5", "Breakpoint 6", "Breakpoint 7", "Breakpoint 8", "Breakpoint 9",
    "[New Thread ", "[Thread ", "[New LWP ", "[LWP ", "[Inferior ", "[Switching to ", "[Detaching after ", "[Attaching after ", "Using host libthread_db", "Function \""];

/// What both have. The rest is the language's.
const fn adapter(id: &'static str, exceptions: Option<debug_core::Caught>, library: fn(&str) -> bool, evaluates: Option<[&'static str; 2]>, written: debug_core::Written) -> debug_core::Adapter {
    debug_core::Adapter {
        id,
        begin: "launch",
        launch: |_| json!({}),
        attach: || json!({}),
        lingers: false,
        name: "GDB",
        update: "update it",
        threads: "it is running",
        terminal: true,
        no_errors: None, one_thread: false, exit_code: true,
        settle: None,
        exceptions,
        library: Some(library),
        old_threads: false,
        evaluates,
        // In `repl` it runs GDB's commands.
        context: "watch",
        names: false,
        quiet: QUIET,
        written: Some(written),
    }
}

pub static C: Debugger = Debugger {
    adapter: adapter("gdb-c", None, |path| cpp::debug::library(path).is_some(), None, |name, value, kind| cpp::debug::written(name, shown(value), kind)),
    languages: &[Language::C, Language::Cpp],
    templates: &[],
    exceptions: Ok(&["throw"]),
    always: &[],
    scripts: false,
    any_command: true,
    names: |line| plain_names(line, "//", "\"'"),
    asked: |_| false,
    fence: "cpp",
    expression: cpp::debug::expression,
    tidy: false,
    library: cpp::debug::library,
    hint: " (values can be changed: `x = 1`)",
    way: Way::Held { hold: |plan, script| { cpp::debug::hold(plan, script)?; whole(plan) }, begin: |plan, aid| { cpp::debug::begins(plan)?; begin(plan, aid, "cpp", "c") }, none: cpp::debug::NONE },
};

pub static RUST: Debugger = Debugger {
    adapter: adapter("gdb-rust", Some(debug_core::Caught { set: "lenz_panics", remove: "lenz_no_panics", name: "panic" }), |path| rust::debug::library(path).is_some(),
        Some(["Cannot subscript non-array type", "In Rust GDB reads fields and variables, and no item of a list by its index"]), |name, value, kind| rust::debug::written(name, shown(value), kind)),
    languages: &[Language::Rust],
    templates: &[],
    exceptions: Ok(&["panic"]),
    always: &[],
    scripts: false,
    any_command: true,
    names: |line| plain_names(line, "//", "\""),
    asked: |_| false,
    fence: "rust",
    expression,
    tidy: false,
    library: rust::debug::library,
    hint: " (numbers can be changed: `x = 1`)",
    way: Way::Held { hold: |plan, script| { rust::debug::hold(plan, script)?; whole(plan) }, begin: |plan, aid| { rust::debug::one_program(plan)?; begin(plan, aid, "rust-analyzer", "rust") }, none: rust::debug::NONE },
};

/// It gives a value that has parts no text of its own.
fn shown(value: &str) -> &str { if value.is_empty() { "{…}" } else { value } }

/// The script that holds the program tells all of it.
fn whole(plan: &mut Plan) -> Result<(), String> {
    plan.env.push(("LENZ_RUNNER_WHOLE".into(), "1".into()));
    Ok(())
}

/// The `gdb` that the settings name, else the one on the `PATH` of `env`.
pub(super) fn gdb(env: &[(OsString, OsString)], settings: &Settings, server: &str) -> Result<PathBuf, String> {
    match settings.providers.get(server).and_then(|p| p.debugger.as_ref()) {
        Some(own) if own.is_file() => Ok(own.clone()),
        Some(own) => Err(format!("The debugger of {server} in providers.json is not there: {}", own.display())),
        None => {
            let path = env.iter().rev().find(|(name, _)| name == "PATH").map(|(_, v)| v.clone()).or_else(|| std::env::var_os("PATH"));
            find_executable(Path::new("gdb"), path.as_deref()).ok_or_else(|| "GDB is not on PATH: install GDB 14 or newer, or choose LLDB as Debugger under Tools".into())
        }
    }
}

/// GDB for a program that is not built yet: a script waits for nothing, as Lenz starts it once the program is there.
fn begin(plan: &Plan, aid: &Aid, server: &str, language: &str) -> Result<Begin, String> {
    let gdb = gdb(&plan.env, aid.settings, server)?;
    let args = vec!["-c".into(), SCRIPT.into(), "lenz-gdb".into(), gdb.into(), aid.folder.into(), language.into()];
    Ok(Begin { program: Some("/bin/sh".into()), args, without: &[], launch: json!({"cwd": plan.cwd.to_string_lossy()}) })
}

/// A field of a field: `cart.owner.name`. GDB reads no item, nor a variant's value, by the name it gives it.
fn expression(rows: &[PaneRow], at: usize) -> Option<String> {
    let PaneRow::Variable { depth, name, source, .. } = rows.get(at)? else { return None };
    let base = u16::from(matches!(source, VarSource::Scope));
    if !name.starts_with(|c: char| c.is_lowercase() || c == '_') || !name.chars().all(|c| c.is_alphanumeric() || c == '_') { return None }
    if *depth == base { return Some(name.clone()) }
    let above = rows.get(..at)?.iter().rposition(|r| matches!(r, PaneRow::Variable { depth: d, .. } if d + 1 == *depth)).filter(|_| *depth > base)?;
    // What a pointer leads to is a row `value`; its lists, maps and strings say what they are.
    let PaneRow::Variable { value, .. } = rows.get(above)? else { return None };
    if value != "{…}" { return None }
    Some(format!("{}.{name}", expression(rows, above)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Configuration, Env, Value, chosen, for_kind, Found, javascript::fixture::programs};
    use crate::semantics::provider::ProviderSettings;

    fn settings(entry: &str, name: &str, debugger: Option<PathBuf>) -> Settings {
        let mut s = Settings::default();
        s.providers.insert(entry.into(), ProviderSettings { debugger_name: Some(name.into()), debugger, ..ProviderSettings::default() });
        s
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn gdb_is_taken_only_when_it_is_chosen() {
        let of = |kind, settings: &Settings| chosen(for_kind(kind, &Found::default()).unwrap(), settings).adapter.id;
        for (entry, name, ids) in [("cpp", "gdb", ["gdb-c", "lldb-dap"]), ("rust-analyzer", "gdb", ["lldb-c", "gdb-rust"]), ("cpp", "lldb", ["lldb-c", "lldb-dap"]), ("gopls", "gdb", ["lldb-c", "lldb-dap"])] {
            assert_eq!([&cpp::CMAKE, &rust::CARGO].map(|kind| of(kind, &settings(entry, name, None))), ids, "{entry} {name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn gdb_is_the_one_that_the_settings_name_or_that_of_the_path() {
        let (d, tools) = (tempfile::tempdir().unwrap(), programs(&["gdb", "cmake", "mine"]));
        let plan = |path: &Path| { let mut plan = super::super::plan(&Configuration::new("x", &cpp::C_PROGRAM).with("program", Value::Text("a".into())), d.path(), &Env::default(), Path::new("")).unwrap(); plan.env = vec![("PATH".into(), path.into())]; plan };
        let of = |path: &Path, settings: &Settings| begin(&plan(path), &Aid { folder: Path::new("/run/d"), cache: Path::new("/c"), settings }, "cpp", "c").map(|b| (PathBuf::from(&b.args[3]), b.args[4..].to_vec(), b.launch));
        assert_eq!(of(tools.path(), &Settings::default()), Ok((tools.path().join("gdb"), vec!["/run/d".into(), "c".into()], json!({"cwd": d.path()}))));
        assert_eq!(of(tools.path(), &settings("cpp", "gdb", Some(tools.path().join("mine")))).unwrap().0, tools.path().join("mine"));
        assert_eq!(of(tools.path(), &settings("cpp", "gdb", Some("/none/gdb".into()))).unwrap_err(), "The debugger of cpp in providers.json is not there: /none/gdb");
        assert_eq!(of(Path::new("/none"), &Settings::default()).unwrap_err(), "GDB is not on PATH: install GDB 14 or newer, or choose LLDB as Debugger under Tools");
    }
}
