//! Blood's debugger: LLDB, by its own adapter `lldb-dap`, which the user installs. The tab builds the program with its symbols
//! and holds it.

use std::{ffi::OsString, path::Path};

use lenz_content::highlight::Language;
use serde_json::json;

use super::{entries, text};
use crate::{run_config::{debuggers::plain_names, quote_arg, rust::debug::{LLDB_QUIET, lldb_begin, lldb_launch}, Aid, Begin, Debugger, Way}, session::{PaneRow, VarSource}, test_run::Plan};

/// What LLDB is told beside [`lldb_begin`]'s own: Step Into passes by the standard library, and the two bytes are numbers.
const COMMANDS: &[&str] = &[r"settings set target.process.thread.step-avoid-regexp ^std\.", "type format add -f \"unsigned decimal\" \"unsigned char\"", "type format add -f decimal char \"signed char\""];

pub static LLDB: Debugger = Debugger {
    adapter: debug_core::Adapter {
        id: "lldb-dap-blood",
        begin: "launch",
        launch: lldb_launch,
        attach: || json!({}),
        lingers: false,
        name: "LLDB",
        update: "update it",
        threads: "it is running",
        terminal: true,
        // The build is the tab's.
        no_errors: None, one_thread: false, exit_code: false,
        settle: Some("`lenz_once"),
        exceptions: Some(debug_core::Caught {
            set: "`breakpoint set -N lenz_traps -r ^__blood_trap_",
            remove: "`breakpoint delete lenz_traps",
            name: "trap",
        }),
        library: Some(|path| library(path).is_some()),
        old_threads: true,
        // The compiler's words, which are about C++.
        evaluates: Some(["<user expression", "No calls, and no items in a calculation: in Blood LLDB reads items[0].price and total * 2"]),
        context: "watch",
        names: false,
        quiet: LLDB_QUIET,
        written: Some(|_, value, kind| Some((if value == kind && unread(kind) { UNREAD } else { value }.to_owned(), type_name(kind)))),
    },
    languages: &[Language::Blood],
    templates: &[],
    exceptions: Ok(&["trap"]),
    always: &[],
    scripts: false,
    any_command: true,
    names: |line| plain_names(line, "//", "\""),
    asked: |_| false,
    fence: "blood",
    expression,
    tidy: false,
    library,
    hint: "",
    way: Way::Held { hold, begin, none: "Blood built no program that Lenz can debug" },
};

/// Has the tab build the program of `plan`, `blood run …`, with its symbols, and start it by `script`, which holds it.
fn hold(plan: &mut Plan, script: &Path) -> Result<(), String> {
    let asked: Vec<String> = plan.args.iter().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let (own, args) = asked.iter().position(|a| a == "--").and_then(|at| Some((asked.get(..at)?, asked.get(at + 1..)?))).unwrap_or((&asked, &[]));
    // A program built for release has little left to step through.
    let mut build: Vec<String> = own.iter().filter(|a| !["--dev", "--release", "--symbols"].contains(&a.as_str())).cloned().collect();
    // `blood build` takes a program's name, not its file.
    if let Some(file) = build.iter_mut().find(|a| a.ends_with(".blood")) {
        if !plan.cwd.ancestors().any(super::holds) { return Err("Blood builds a program for a debugger only in a package: this file is in none".into()) }
        *file = entries(&text(&plan.cwd.join(&*file))).into_iter().next().ok_or_else(|| format!("{file} has no pub fn main"))?;
    }
    let folder = script.parent().unwrap_or(script);
    // Its file's name is what the debugger calls its thread.
    let program = folder.join(plan.cwd.file_name().unwrap_or("program".as_ref()));
    let words = |all: &[String]| all.iter().map(|a| format!(" {}", quote_arg(a))).collect::<String>();
    let (blood, program) = (quote_arg(&plan.program.to_string_lossy()), quote_arg(&program.to_string_lossy()));
    let run = format!("{blood} build --dev --symbols{} -o {program} && exec /bin/sh {} {program}{}", words(&build), quote_arg(&script.to_string_lossy()), words(args));
    plan.program = "/bin/sh".into();
    plan.args = vec!["-c".into(), OsString::from(run)];
    Ok(())
}

/// `lldb-dap`, told of all but the program: that is not built yet.
fn begin(plan: &Plan, aid: &Aid) -> Result<Begin, String> {
    // Only a command of tests has a beginning.
    if plan.start.is_some() { return Err("Lenz does not debug Blood's tests: Blood builds and starts their program itself. `blood test --trace NAME` prints the last steps of one".into()) }
    lldb_begin(plan, aid, ["blood", "Blood"], COMMANDS)
}

/// Blood names the files of its standard library as if they were in the project (`std/core.blood`), where they are not.
fn library(path: &str) -> Option<String> {
    (path.contains("/std/") && path.ends_with(".blood") && !Path::new(path).exists()).then(|| "std".to_owned())
}

/// What stands for a value that Blood does not describe to a debugger.
const UNREAD: &str = "(unknown to LLDB)";

fn unread(kind: &str) -> bool {
    kind == "str" || ["Option_", "Result_"].iter().any(|k| kind.starts_with(k))
}

/// LLDB has the number types of C.
fn type_name(kind: &str) -> String {
    match kind.trim() {
        "char" | "signed char" => "i8", "short" => "i16", "int" => "i32", "long" | "long long" => "i64", "__int128" => "i128",
        "unsigned char" => "u8", "unsigned short" => "u16", "unsigned int" => "u32", "unsigned long" | "unsigned long long" => "u64", "unsigned __int128" => "u128",
        "float" => "f32", "double" => "f64", other => return other.to_owned(),
    }.to_owned()
}

/// The path of names, fields and indexes to the row at `at`: `cart.items[0].price`.
fn expression(rows: &[PaneRow], at: usize) -> Option<String> {
    let PaneRow::Variable { depth, name, source, .. } = rows.get(at)? else { return None };
    let base = u16::from(matches!(source, VarSource::Scope));
    if *depth == base { return Some(name.clone()) }
    let above = rows.get(..at)?.iter().rposition(|r| matches!(r, PaneRow::Variable { depth: d, .. } if d + 1 == *depth)).filter(|_| *depth > base)?;
    let parent = expression(rows, above)?;
    if name.starts_with('[') { return Some(format!("{parent}{name}")) }
    (!name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')).then(|| format!("{parent}.{name}"))
}

#[cfg(test)]
mod unit {
    use super::*;
    use crate::run_config::{Configuration, Env, Value, blood::{BLOOD, BLOOD_TEST}, javascript::fixture::{programs, put}, plan};

    #[test]
    fn a_program_is_built_with_its_symbols_and_held() {
        let (d, tools) = (tempfile::tempdir().unwrap(), programs(&["blood"]));
        put(d.path(), "shop/package.blood", "");
        put(d.path(), "shop/a.blood", "namespace shop.a\npub fn main() {}\n");
        put(d.path(), "alone.blood", "namespace alone\npub fn main() {}\n");
        let env = Env { vars: vec![("PATH".into(), tools.path().to_string_lossy().into_owned())], ..Env::default() };
        let list = |words: &[&str]| Value::List(words.iter().map(|w| (*w).to_owned()).collect());
        let held = |entry: &str, cwd: &str| {
            let c = Configuration { cwd: Some(cwd.into()), ..Configuration::new("x", &BLOOD).with("entry", Value::Text(entry.into())).with("blood_args", list(&["--release", "--guard"])) };
            let mut plan = plan(&Configuration { args: vec!["a b".into()], ..c }, d.path(), &env, Path::new("")).unwrap();
            hold(&mut plan, Path::new("/run/x y/hold.sh")).map(|()| (plan.program.into_string().unwrap(), plan.args[1].to_string_lossy().replace(&tools.path().display().to_string(), "PATH")))
        };
        let is = |entry: &str| Ok(("/bin/sh".to_owned(), format!("PATH/blood build --dev --symbols --guard {entry} -o '/run/x y/shop' && exec /bin/sh '/run/x y/hold.sh' '/run/x y/shop' 'a b'")));
        assert_eq!(held("shop.a.main", "shop"), is("shop.a.main"));
        assert_eq!(held("a.blood", "shop"), is("shop.a.main"));
        assert_eq!(held("none.blood", "shop"), Err("none.blood has no pub fn main".into()));
        assert_eq!(held("alone.blood", "."), Err("Blood builds a program for a debugger only in a package: this file is in none".into()));
        let tests = plan(&Configuration::new("x", &BLOOD_TEST), d.path(), &env, Path::new("")).unwrap();
        assert!(begin(&tests, &Aid { folder: d.path(), cache: d.path(), settings: &Default::default() }).is_err_and(|why| why.starts_with("Lenz does not debug Blood's tests")));
    }

    #[test]
    fn the_standard_library_is_not_the_projects() {
        assert_eq!(library("/work/shop/std/core.blood").as_deref(), Some("std"));
        assert_eq!(library("/work/shop/core.blood"), None);
    }
}
