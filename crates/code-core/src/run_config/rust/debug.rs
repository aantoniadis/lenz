//! Rust's debugger: LLDB, by its own adapter `lldb-dap`, which the user installs. Cargo builds and starts the program.

use std::{ffi::{OsStr, OsString}, path::{Path, PathBuf}};

use lenz_content::highlight::Language;
use serde_json::json;

use super::tests::tested;
use crate::{run_config::{debuggers::plain_names, Aid, Begin, Debugger, Way}, session::{PaneRow, VarSource}, test_run::Plan};

/// What Lenz teaches LLDB: Rust's formatters, one stop for each line, steps that pass by the standard library.
pub(in crate::run_config) const SCRIPT: (&str, &str) = ("lenz_lldb.py", include_str!("../../../lldb/lenz_lldb.py"));

pub(in crate::run_config) const LLDB_QUIET: &[&str] = &["To get started with the debug console", "For more information visit https://lldb", "Running initCommands", "Running preRunCommands", "(lldb) ", "Executable binary set to", "Attached to process", "-- Thread ",
    "warning: this version of LLDB has no plugin for the language \"rust\""];

pub(in crate::run_config) const NONE: &str = "Cargo started no program of this computer's own: is the project built for another target?";

pub static LLDB: Debugger = Debugger {
    adapter: debug_core::Adapter {
        id: "lldb-dap",
        begin: "launch",
        launch: lldb_launch,
        // Lenz lists no running programs to attach to.
        attach: || json!({}),
        lingers: false,
        name: "LLDB",
        update: "update it",
        threads: "it is running",
        terminal: true,
        // Cargo's own code is the tab's.
        no_errors: None, one_thread: false, exit_code: false,
        settle: Some("`lenz_once"),
        exceptions: Some(debug_core::Caught {
            set: "`breakpoint set -N lenz_panics -r (^|::)rust_panic$",
            remove: "`breakpoint delete lenz_panics",
            name: "panic",
        }),
        library: Some(|path| library(path).is_some()),
        old_threads: true,
        // The compiler's words, which are about C++.
        evaluates: Some(["<user expression", "No calls, and no items in a calculation: in Rust LLDB reads cart.items[0].price and total * 2.0"]),
        // In `repl` a name that is also a command of LLDB's runs that.
        context: "watch",
        names: false,
        quiet: LLDB_QUIET,
        written: Some(written),
    },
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
    library,
    hint: " (numbers can be changed: `x = 1`)",
    way: Way::Held { hold, begin, none: NONE },
};

pub(in crate::run_config) fn lldb_launch(paths: &debug_core::Paths) -> serde_json::Value {
    let mut launch = json!({"runInTerminal": true, "console": "integratedTerminal"});
    // The compiler writes real paths into a program. `sourceMap` would take the place of the script's own.
    if paths.real != paths.opened { launch["preRunCommands"] = json!([format!("settings append target.source-map {} {}", quoted(&paths.real), quoted(&paths.opened))]) }
    launch
}

/// The variables that name Cargo's runner for programs of this computer's own: they win over every setting of a project, and
/// cause no new build.
pub(crate) fn runners() -> Vec<String> {
    let own = std::env::consts::ARCH;
    let targets = if cfg!(target_os = "macos") { ["aarch64-apple-darwin".to_owned(), "x86_64-apple-darwin".to_owned()] } else { [format!("{own}-unknown-linux-gnu"), format!("{own}-unknown-linux-musl")] };
    targets.map(|target| format!("CARGO_TARGET_{}_RUNNER", target.to_uppercase().replace('-', "_"))).to_vec()
}

/// Cargo starts the programs of `plan` by `script`.
pub(in crate::run_config) fn hold(plan: &mut Plan, script: &Path) -> Result<(), String> {
    let Some(script) = script.to_str().filter(|s| !s.contains(char::is_whitespace)) else {
        // Cargo splits a runner at its blanks.
        return Err("Debug needs a temporary folder without blanks in its path, and TMPDIR has one".into());
    };
    let names = runners();
    plan.env.retain(|(name, _)| !names.iter().any(|n| name == n.as_str()));
    plan.env.push(("LENZ_RUNNER_NAMES".into(), names.join(" ").into()));
    plan.env.extend(names.into_iter().map(|name| (name.into(), format!("/bin/sh {script}").into())));
    Ok(())
}

/// `lldb-dap`, told of all but the program: that is not built yet.
fn begin(plan: &Plan, aid: &Aid) -> Result<Begin, String> {
    one_program(plan)?;
    lldb_begin(plan, aid, ["rust-analyzer", "Rust"], &["lenz_rust"])
}

/// `lldb-dap` for programs of the language of `[its server, its name]`, with Lenz's script and `more` commands after it.
pub(in crate::run_config) fn lldb_begin(plan: &Plan, aid: &Aid, of: [&str; 2], more: &[&str]) -> Result<Begin, String> {
    let lldb = lldb(&plan.env, aid.settings, of)?;
    let script = crate::test_report::install(aid.cache, SCRIPT, |_| false).map_err(|e| format!("Lenz cannot keep its script for the debugger: {e}"))?;
    let commands: Vec<String> = std::iter::once(format!("command script import {}", quoted(&script))).chain(more.iter().map(|&c| c.to_owned())).collect();
    let launch = json!({"cwd": plan.cwd.to_string_lossy(), "initCommands": commands});
    Ok(Begin { program: Some(lldb.into()), args: Vec::new(), without: &[], launch })
}

/// `path` as one word of a command of LLDB's.
fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\""))
}

/// Refuses tests of several programs: LLDB holds one.
pub(in crate::run_config) fn one_program(plan: &Plan) -> Result<(), String> {
    // Only a command of tests has a beginning.
    if plan.start.is_none() { return Ok(()) }
    if plan.args.iter().take_while(|a| *a != "--").any(|a| a == "--doc") { return Err("Lenz does not debug the tests in documentation".into()) }
    match tested(plan) {
        Some((_, programs, named)) if programs.len() > 1 => Err(if named { "Debug runs one test program: choose tests of one" } else { "Several test programs would run: choose one as Target to debug it" }.into()),
        _ => Ok(()),
    }
}

/// The `lldb-dap` that the settings name, else the one on the `PATH` of `env`, or of those with a version in their name the
/// newest; on macOS also where Apple's tools and Homebrew keep it.
pub(in crate::run_config) fn lldb(env: &[(OsString, OsString)], settings: &crate::semantics::provider::Settings, [server, language]: [&str; 2]) -> Result<PathBuf, String> {
    if let Some(own) = settings.providers.get(server).and_then(|p| p.debugger.as_ref()) {
        return if own.is_file() { Ok(own.clone()) } else { Err(format!("The debugger of {server} in providers.json is not there: {}", own.display())) };
    }
    let path = env.iter().rev().find(|(name, _)| name == "PATH").map(|(_, v)| v.clone()).or_else(|| std::env::var_os("PATH")).unwrap_or_default();
    let elsewhere: &[&str] = if cfg!(target_os = "macos") { &["/Library/Developer/CommandLineTools/usr/bin", "/Applications/Xcode.app/Contents/Developer/usr/bin", "/opt/homebrew/opt/llvm/bin", "/usr/local/opt/llvm/bin"] } else { &[] };
    newest(&path).or_else(|| elsewhere.iter().map(|dir| Path::new(dir).join("lldb-dap")).find(|p| p.is_file()))
        .ok_or_else(|| format!("Debugging {language} needs LLDB 18 or newer: install the package lldb (on macOS, Xcode's command line tools), or set the path of lldb-dap as debugger of {server} in providers.json"))
}

/// `lldb-dap` of the folders of `path`, else the newest `lldb-dap-<version>` there.
fn newest(path: &OsStr) -> Option<PathBuf> {
    let folders: Vec<PathBuf> = std::env::split_paths(path).filter(|p| p.is_absolute()).collect();
    if let Some(plain) = folders.iter().map(|dir| dir.join("lldb-dap")).find(|p| p.is_file()) { return Some(plain) }
    folders.iter().filter_map(|dir| std::fs::read_dir(dir).ok()).flatten().flatten()
        .filter_map(|e| Some((e.file_name().to_str()?.strip_prefix("lldb-dap-")?.parse::<u32>().ok().filter(|v| *v >= 18)?, e.path())))
        .filter(|(_, p)| p.is_file()).max_by_key(|(v, _)| *v).map(|(_, p)| p)
}

/// The crate of a file that is not the project's: one of the standard library's, or one that Cargo downloaded.
pub(in crate::run_config) fn library(path: &str) -> Option<String> {
    let first = |rest: &str| rest.split('/').next().filter(|name| !name.is_empty()).map(str::to_owned);
    if let Some((_, rest)) = path.split_once("/rustlib/src/rust/library/") { return first(rest) }
    if path.starts_with("/rustc/") && let Some((_, rest)) = path.split_once("/library/") { return first(rest) }
    if let Some((_, rest)) = path.split_once("/git/checkouts/") { return first(rest).map(|name| name.rsplit_once('-').map_or(name.clone(), |(name, _)| name.to_owned())) }
    // `serde_json-1.0.140`, below the name of its registry.
    let (_, rest) = path.split_once("/registry/src/").and_then(|(_, rest)| rest.split_once('/')).or_else(|| path.split_once("/rust/deps/"))?;
    let name = first(rest)?;
    let version = |rest: &str| rest.split_once('.').is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let end = name.match_indices('-').find(|(at, _)| name.get(at + 1..).is_some_and(version)).map_or(name.len(), |(at, _)| at);
    name.get(..end).map(str::to_owned)
}

/// A value and its type in Rust's words, of LLDB's, which are C++'s. An `async fn` has variables that only the compiler knows.
pub(in crate::run_config) fn written(name: &str, value: &str, kind: &str) -> Option<(String, String)> {
    if ["(anonymous)", "_task_context", "__arg", "__awaitee"].iter().any(|own| name.starts_with(own)) { return None }
    let value = match value.split_once(' ') {
        // The address before what a reference leads to, and the number of a `char`.
        Some((address, rest)) if kind.ends_with('*') && address.starts_with("0x") => rest,
        Some((_, rest)) if kind == "char32_t" => rest.trim_start_matches('U'),
        _ => value,
    };
    Some((value.to_owned(), type_name(kind)))
}

/// `alloc::vec::Vec<shop::Item *, alloc::alloc::Global>` is `Vec<&Item>`. LLDB has one name for `usize` and `u64`, and for a
/// reference and a pointer.
fn type_name(kind: &str) -> String {
    const NOT_SAID: [&str; 3] = ["alloc::alloc::Global", "std::hash::random::RandomState", "std::collections::hash::map::RandomState"];
    let kind = kind.trim();
    let number = match kind {
        "char" | "signed char" => "i8", "short" => "i16", "int" => "i32", "long" | "long long" => "i64", "__int128" => "i128",
        "unsigned char" => "u8", "unsigned short" => "u16", "unsigned int" => "u32", "unsigned long" | "unsigned long long" => "u64", "unsigned __int128" => "u128",
        "float" => "f32", "double" => "f64", "char32_t" => "char", "void" => "()",
        _ => "",
    };
    // A type nested this deep is a compiler's own.
    if !number.is_empty() || kind.len() > 2000 { return if number.is_empty() { kind } else { number }.to_owned() }
    if let Some(to) = kind.strip_suffix('*') { return format!("&{}", type_name(to)) }
    // As GDB writes them.
    for before in ["*mut ", "*const "] { if let Some(to) = kind.strip_prefix(before) { return format!("&{}", type_name(to)) } }
    for before in ["&", "dyn "] { if let Some(rest) = kind.strip_prefix(before) { return format!("{before}{}", type_name(rest)) } }
    // Some names LLDB takes whole from Rust, and there `char` is Rust's.
    let all = |list: &str| parts(list).filter(|p| !NOT_SAID.contains(p)).map(|p| if p == "char" { p.to_owned() } else { type_name(p) }).collect::<Vec<_>>().join(", ");
    for (open, close) in [('(', ')'), ('[', ']')] {
        if let Some(list) = kind.strip_prefix(open).and_then(|k| k.strip_suffix(close)) { return format!("{open}{}{close}", all(list)) }
    }
    // C writes the outer length first: `int[3][2]` is `[[i32; 2]; 3]`.
    let of = kind.trim_end_matches(|c: char| c.is_ascii_digit() || c == '[' || c == ']');
    if let Some((more, lengths)) = kind.strip_prefix(of).and_then(|l| l.strip_suffix(']')).and_then(|l| l.split_once('[')) {
        return lengths.rsplit("][").fold(type_name(&format!("{of}{more}")), |name, length| format!("[{name}; {length}]"));
    }
    let path = kind.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':')).next().unwrap_or_default();
    let (name, rest) = (path.rsplit("::").next().unwrap_or(path), kind.strip_prefix(path).unwrap_or_default());
    match rest.strip_prefix('<').and_then(|r| r.strip_suffix('>')) {
        Some(list) => format!("{name}<{}>", all(list)),
        None => format!("{name}{rest}"),
    }
}

/// What stands between the commas of `list` itself.
pub(in crate::run_config) fn parts(list: &str) -> impl Iterator<Item = &str> {
    let (mut depth, mut before) = (0i32, ' ');
    list.split(move |c| {
        match c { '<' | '(' | '[' => depth += 1, ')' | ']' => depth -= 1, '>' if before != '-' => depth -= 1, _ => {} }
        before = c;
        c == ',' && depth == 0
    }).map(str::trim)
}

/// The path of names, fields and indexes to the row at `at`: `cart.items[0].price`. LLDB reads none below a tuple, an enum's
/// variant or in a raw value.
fn expression(rows: &[PaneRow], at: usize) -> Option<String> {
    let PaneRow::Variable { depth, name, source, .. } = rows.get(at)? else { return None };
    let base = u16::from(matches!(source, VarSource::Scope));
    let plain = |name: &str| !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    if *depth == base { return Some(name.clone()) }
    let above = rows.get(..at)?.iter().rposition(|r| matches!(r, PaneRow::Variable { depth: d, .. } if d + 1 == *depth)).filter(|_| *depth > base)?;
    let PaneRow::Variable { value, .. } = rows.get(above)? else { return None };
    let parent = expression(rows, above)?;
    let index = name.strip_prefix('[').and_then(|n| n.strip_suffix(']')).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if index { return Some(format!("{parent}{name}")) }
    // Not `(…)`, nor `Some(…)` or `Sized{…}`: the variant's own name stands before the brackets.
    (plain(name) && value.starts_with('{')).then(|| format!("{parent}.{name}"))
}

#[cfg(test)]
mod unit {
    use super::*;
    use super::super::super::{Configuration, Env, Value, javascript::fixture::{programs, put}, plan};
    use super::super::{CARGO, CARGO_TEST};
    use crate::semantics::provider::Settings;
    use debug_core::Fold;

    fn configured(root: &Path, tools: &Path, kind: crate::run_config::Kind, more: &[(&'static str, Value)]) -> Plan {
        let c = more.iter().fold(Configuration::new("x", kind), |c, (k, v)| c.with(k, v.clone()));
        plan(&c, root, &Env { vars: vec![("PATH".into(), tools.to_string_lossy().into_owned())], own: None, ..Env::default() }, Path::new("")).unwrap()
    }

    fn start(plan: &Plan, settings: &Settings) -> Result<Begin, String> {
        let cache = tempfile::tempdir().unwrap();
        begin(plan, &Aid { folder: Path::new("/run/lenz/debug-1.d"), cache: &cache.path().join("a \"b"), settings })
    }

    #[test]
    fn cargo_starts_a_program_by_lenzs_script() {
        let (d, tools) = (tempfile::tempdir().unwrap(), programs(&["cargo", "lldb-dap"]));
        put(d.path(), "Cargo.toml", "[package]\nname = \"shop\"\n");
        let mut plan = configured(d.path(), tools.path(), &CARGO, &[("bin", Value::Text("shop".into()))]);
        plan.env.extend([(runners()[0].clone().into(), "valgrind".into()), ("TOKEN".into(), "secret".into())]);
        let begun = start(&plan, &Settings::default()).unwrap();
        assert_eq!((begun.program, begun.args.len()), (Some(tools.path().join("lldb-dap").into()), 0));
        assert!(begun.launch["cwd"] == json!(d.path()) && begun.launch["program"].is_null() && !begun.launch.to_string().contains("secret"));
        let import = begun.launch["initCommands"][0].as_str().unwrap();
        assert!(import.starts_with("command script import \"/") && import.contains("/a \\\"b/lenz-reporter-") && import.ends_with("/lenz_lldb.py\""), "{import}");
        hold(&mut plan, Path::new("/run/lenz/debug-1.d/run")).unwrap();
        let of = |name: &str| plan.env.iter().filter(|(k, _)| k == name).map(|(_, v)| v.to_str().unwrap()).collect::<Vec<_>>();
        for name in runners() { assert_eq!(of(&name), ["/bin/sh /run/lenz/debug-1.d/run"], "{name}") }
        assert_eq!((of("LENZ_RUNNER_NAMES"), of("TOKEN")), (vec![runners().join(" ").as_str()], vec!["secret"]));
        if cfg!(all(target_os = "linux", target_arch = "x86_64")) { assert_eq!(runners(), ["CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER", "CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUNNER"]) }
        for folder in ["/tmp/my files/run", "/tmp/a\tb/run"] { assert_eq!(hold(&mut plan, Path::new(folder)).unwrap_err(), "Debug needs a temporary folder without blanks in its path, and TMPDIR has one") }
    }

    #[test]
    fn a_project_behind_a_link_is_mapped() {
        let launch = |opened: &str| (LLDB.adapter.launch)(&debug_core::Paths { opened: opened.into(), real: "/it's a \"shop\"".into() });
        assert_eq!(launch("/link")["preRunCommands"], json!([r#"settings append target.source-map "/it's a \"shop\"" "/link""#]));
        assert!(launch("/it's a \"shop\"").get("preRunCommands").is_none());
    }

    #[test]
    fn values_and_types_are_as_rust_writes_them() {
        for (kind, own) in [("int", "i32"), ("unsigned int", "u32"), ("unsigned char", "u8"), ("char", "i8"), ("char32_t", "char"), ("long", "i64"), ("unsigned long", "u64"), ("unsigned __int128", "u128"), ("double", "f64"), ("void", "()"), ("bool", "bool"),
            ("alloc::string::String", "String"), ("&str", "&str"), ("&[t::Item]", "&[Item]"), ("&dyn core::fmt::Debug", "&dyn Debug"), ("int[2]", "[i32; 2]"), ("unsigned char[3][2]", "[[u8; 2]; 3]"),
            ("shop_core::Cart *", "&Cart"), ("*mut alloc::string::String", "&String"), ("alloc::vec::Vec<t::Item, alloc::alloc::Global> **", "&&Vec<Item>"), ("alloc::vec::Vec<t::Item *, alloc::alloc::Global>", "Vec<&Item>"),
            ("core::option::Option<u64>", "Option<u64>"), ("core::option::Option<char>", "Option<char>"), ("(alloc::string::String, u32)", "(String, u32)"), ("(i32, &str, f64)", "(i32, &str, f64)"), ("t::Life<2>", "Life<2>"),
            ("std::collections::hash::map::HashMap<alloc::string::String, alloc::vec::Vec<unsigned int, alloc::alloc::Global>, std::hash::random::RandomState, alloc::alloc::Global>", "HashMap<String, Vec<u32>>"),
            ("alloc::boxed::Box<dyn core::ops::function::Fn(i32) -> i32, alloc::alloc::Global>", "Box<dyn Fn(i32) -> i32>"), ("t::deep::Global", "Global"), ("t::main::{closure_env#0}", "{closure_env#0}"), ("", ""), ("a<b", "a<b"), ("a>", "a>"), ("(", "("), ("*", "&"), ("x[", "x[")] {
            assert_eq!(written("", "v", kind).unwrap().1, own, "{kind}");
        }
        for (value, kind, own) in [("0x00007ffc45da3248 {items:size=0}", "t::Cart *", "{items:size=0}"), ("0x00005555555c7cf0", "t::Item *", "0x00005555555c7cf0"), ("U+0078 U'x'", "char32_t", "'x'"), ("U+0x00000078 U'x'", "char32_t", "'x'"),
            ("0x1 is no address", "alloc::string::String", "0x1 is no address"), ("size=1", "alloc::vec::Vec<int, alloc::alloc::Global>", "size=1")] {
            assert_eq!(written("item", value, kind).unwrap().0, own, "{value}");
        }
        for (name, own) in [("(anonymous) @ main.rs:5", false), ("(anonymous)", false), ("_task_context", false), ("__arg0 @ main.rs:1", false), ("__awaitee", false), ("__self", true), ("_task", true), ("args", true), ("[0]", true), ("0", true)] {
            assert_eq!(written(name, "1", "int").is_some(), own, "{name}");
        }
    }

    #[test]
    fn the_newest_lldb_is_taken() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "Cargo.toml", "[package]\nname = \"shop\"\n");
        let with = |tools: &tempfile::TempDir, settings: &Settings| start(&configured(d.path(), tools.path(), &CARGO, &[]), settings).map(|b| PathBuf::from(b.program.unwrap()));
        let none = Settings::default();
        let old = programs(&["cargo", "lldb-dap-9", "lldb-dap-17", "lldb-dap-x"]);
        assert_eq!(with(&old, &none).unwrap_err(), "Debugging Rust needs LLDB 18 or newer: install the package lldb (on macOS, Xcode's command line tools), or set the path of lldb-dap as debugger of rust-analyzer in providers.json");
        let several = programs(&["cargo", "lldb-dap-9", "lldb-dap-18", "lldb-dap-23"]);
        assert_eq!(with(&several, &none), Ok(several.path().join("lldb-dap-23")));
        let plain = programs(&["cargo", "lldb-dap-23", "lldb-dap"]);
        assert_eq!(with(&plain, &none), Ok(plain.path().join("lldb-dap")));
        // The user's own word counts, also when it is wrong.
        let own = |path: PathBuf| { let mut s = Settings::default(); s.providers.entry("rust-analyzer".into()).or_default().debugger = Some(path); s };
        assert_eq!(with(&plain, &own(several.path().join("lldb-dap-18"))), Ok(several.path().join("lldb-dap-18")));
        assert_eq!(with(&plain, &own("/none/lldb-dap".into())).unwrap_err(), "The debugger of rust-analyzer in providers.json is not there: /none/lldb-dap");
    }

    #[test]
    fn one_test_program_is_debugged() {
        let (d, tools) = (tempfile::tempdir().unwrap(), programs(&["cargo", "lldb-dap"]));
        put(d.path(), "Cargo.toml", "[workspace]\nmembers = [\"*\"]\n");
        for (file, text) in [("a/Cargo.toml", "[package]\nname = \"a\"\n"), ("a/src/lib.rs", ""), ("a/tests/api.rs", ""), ("b/Cargo.toml", "[package]\nname = \"b\"\n"), ("b/src/lib.rs", "")] { put(d.path(), file, text) }
        let text = |t: &str| Value::Text(t.into());
        let list = |l: &[&str]| Value::List(l.iter().map(|&a| a.to_owned()).collect());
        let of = |more: &[(&'static str, Value)]| start(&configured(d.path(), tools.path(), &CARGO_TEST, more), &Settings::default()).map(|_| ());
        let several = Err("Several test programs would run: choose one as Target to debug it".to_owned());
        assert_eq!(of(&[]), several);
        assert_eq!(of(&[("package", text("a"))]), several);
        assert_eq!(of(&[("package", text("b"))]), Ok(()), "it has one");
        for target in ["lib", "test api"] { assert_eq!(of(&[("package", text("a")), ("target", text(target))]), Ok(()), "{target}") }
        assert_eq!(of(&[("package", text("a")), ("target", text("lib")), ("cargo_args", list(&["--test", "api"]))]), Err("Debug runs one test program: choose tests of one".into()));
        assert_eq!(of(&[("cargo_args", list(&["--doc"]))]), Err("Lenz does not debug the tests in documentation".into()));
        // In a member's folder Cargo takes that member alone.
        let member = |dir: &str, more: &[(&'static str, Value)]| start(&configured(&d.path().join(dir), tools.path(), &CARGO_TEST, more), &Settings::default()).map(|_| ());
        assert_eq!((member("b", &[]), member("a", &[]), member("a", &[("target", text("lib"))])), (Ok(()), several.clone(), Ok(())));
        assert_eq!(member("b", &[("cargo_args", list(&["--workspace"]))]), several);
    }

    #[test]
    fn a_rust_line_reads_these_names() {
        let names = |line| (LLDB.names)(line).into_iter().map(|(_, name)| name).collect::<Vec<_>>();
        assert_eq!(names("let total = price(&item, \"x\"); // sum"), ["let", "total", "price", "item"]);
        assert_eq!(names("fn first<'a>(list: &'a [Item]) -> &'a Item {"), ["fn", "first", "a", "list", "a", "Item", "a", "Item"]);
    }

    #[test]
    fn a_value_is_read_by_its_path() {
        let row = |depth: u16, name: &str, value: &str, source: VarSource| PaneRow::Variable { depth, name: name.into(), value: value.into(), kind: None, fold: Fold::Leaf, key: vec![], source, expression: None, tidy: false };
        let rows: Vec<PaneRow> = [(1, "cart", "{items:size=1}"), (2, "items", "size=1"), (3, "[0]", "{name:\"tea\", price:3.5}"), (4, "name", "\"tea\""), (5, "[0]", "'t'"), (4, "price", "3.5"), (4, "kind", "Sized{width:2}"), (5, "width", "2"),
            (1, "pair", "(1, 2)"), (2, "0", "1"), (1, "maybe", "Some(7)"), (2, "0", "7"), (1, "shared", "strong=1, weak=0"), (2, "data", "{x:1}"), (1, "[raw]", "x"), (2, "items", "{x:1}")]
            .into_iter().map(|(depth, name, value)| row(depth, name, value, VarSource::Scope)).collect();
        let of = |at: usize| expression(&rows, at);
        for (at, path) in [(0, "cart"), (1, "cart.items"), (2, "cart.items[0]"), (3, "cart.items[0].name"), (4, "cart.items[0].name[0]"), (5, "cart.items[0].price"), (6, "cart.items[0].kind"), (8, "pair"), (10, "maybe")] { assert_eq!(of(at).as_deref(), Some(path)) }
        for at in [7, 9, 11, 13, 15] { assert_eq!(of(at), None, "{at}") }
        let answer = [row(0, "cart.items", "size=1", VarSource::Watch("cart.items".into())), row(1, "[0]", "3", VarSource::Watch("cart.items".into()))];
        assert_eq!(expression(&answer, 1).as_deref(), Some("cart.items[0]"));
    }

    #[test]
    fn a_file_is_of_a_crate() {
        for (path, name) in [("/rustc/abc123/library/std/src/io/mod.rs", Some("std")), ("/home/me/.rustup/toolchains/stable/lib/rustlib/src/rust/library/core/src/ops/function.rs", Some("core")),
            ("/home/me/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/serde_json-1.0.140/src/de.rs", Some("serde_json")), ("/x/registry/src/i/tokio-util-0.7.13/src/lib.rs", Some("tokio-util")),
            ("/x/registry/src/i/md-5-0.10.6/src/lib.rs", Some("md-5")), ("/home/me/.cargo/git/checkouts/gpui-1a2b3c/77de/src/lib.rs", Some("gpui")), ("/rust/deps/hashbrown-0.15.2/src/raw/mod.rs", Some("hashbrown")),
            ("/work/library/std/src/x.rs", None), ("/work/shop/src/main.rs", None)] { assert_eq!(library(path).as_deref(), name, "{path}") }
    }
}
