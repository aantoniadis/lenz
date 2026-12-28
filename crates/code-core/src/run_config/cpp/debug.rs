//! The debugger of C and C++: LLDB, by the adapter that Rust's programs have too. A script of Lenz's builds and starts the
//! program ([`super::BUILD`]).

use std::path::Path;

use lenz_content::highlight::Language;
use serde_json::json;

use super::CTEST;
use crate::{run_config::{Debugger, Way, debuggers::plain_names, rust::debug::{LLDB_QUIET, lldb_begin, lldb_launch, parts}}, session::{PaneRow, VarSource}, test_run::Plan};

pub(in crate::run_config) const NONE: &str = "No program was started";

pub static LLDB: Debugger = Debugger {
    adapter: debug_core::Adapter {
        id: "lldb-c",
        begin: "launch",
        launch: lldb_launch,
        attach: || json!({}),
        lingers: false,
        name: "LLDB",
        update: "update it",
        threads: "it is running",
        terminal: true,
        no_errors: None, one_thread: false, exit_code: false,
        settle: Some("`lenz_once"),
        exceptions: None,
        library: Some(|path| library(path).is_some()),
        old_threads: true,
        evaluates: None,
        context: "watch",
        names: false,
        quiet: LLDB_QUIET,
        written: Some(written),
    },
    languages: &[Language::C, Language::Cpp],
    templates: &[],
    exceptions: Ok(&["cpp_throw"]),
    always: &[],
    scripts: false,
    any_command: true,
    names: |line| plain_names(line, "//", "\"'"),
    asked: |_| false,
    fence: "cpp",
    expression,
    tidy: false,
    library,
    hint: " (values can be changed: `x = 1`)",
    way: Way::Held { hold, begin: |plan, aid| { begins(plan)?; lldb_begin(plan, aid, ["cpp", "C and C++"], &[]) }, none: NONE },
};

/// The script starts the program by `script`.
pub(in crate::run_config) fn hold(plan: &mut Plan, script: &Path) -> Result<(), String> {
    plan.env.extend([("LENZ_RUNNER".into(), script.into()), ("LENZ_RUNNER_NAMES".into(), "LENZ_RUNNER".into())]);
    Ok(())
}

/// Refuses what starts its programs itself.
pub(in crate::run_config) fn begins(plan: &Plan) -> Result<(), String> {
    if plan.args.get(3).is_some_and(|mode| mode == "ctest") { return Err(format!("{} starts the programs itself: debug a C++ Tests or CMake configuration", CTEST.label)) }
    Ok(())
}

/// What a file that is not the project's belongs to: `fmt` of `/usr/include/fmt/core.h`, `C++` for the language's own.
pub(in crate::run_config) fn library(path: &str) -> Option<String> {
    if path.contains("/c++/") || path.contains("/bits/") || path.contains("/libstdc++") || path.contains("/libc++") { return Some("C++".into()) }
    if ["/sysdeps/", "/glibc", "/csu/"].iter().any(|own| path.contains(own)) { return Some("C".into()) }
    let (_, rest) = path.rsplit_once("/include/").filter(|_| path.starts_with("/usr/") || path.starts_with("/opt/"))?;
    let (first, _) = rest.split_once('/').unwrap_or(("C", ""));
    Some(first.to_owned())
}

/// A value without the address before a string, and its type.
pub(in crate::run_config) fn written(_: &str, value: &str, kind: &str) -> Option<(String, String)> {
    let value = value.split_once(' ').filter(|(address, rest)| address.starts_with("0x") && rest.starts_with(['"', '\''])).map_or(value, |(_, rest)| rest);
    Some((value.to_owned(), type_name(kind)))
}

/// A type without the words that the standard library adds: `std::vector<Item, std::allocator<Item> >` is
/// `std::vector<Item>`.
fn type_name(kind: &str) -> String {
    const NOT_SAID: [&str; 6] = ["std::allocator<", "std::less<", "std::hash<", "std::equal_to<", "std::char_traits<", "std::default_delete<"];
    let kind = kind.trim().replace("std::__cxx11::", "std::").replace("std::__1::", "std::");
    // A type nested this deep is a template's own.
    let Some((name, rest)) = kind.split_once('<').filter(|_| kind.len() <= 2000) else { return kind };
    let mut depth = 1;
    let Some((at, _)) = rest.char_indices().find(|(_, c)| { depth += match c { '<' => 1, '>' => -1, _ => 0 }; depth == 0 }) else { return kind };
    let (list, after) = (rest.get(..at).unwrap_or_default(), rest.get(at + 1..).unwrap_or_default());
    let all: Vec<String> = parts(list).enumerate().filter(|(i, p)| *i == 0 || !NOT_SAID.iter().any(|n| p.starts_with(n))).map(|(_, p)| type_name(p)).collect();
    let after = type_name(after);
    let space = if after.starts_with(['*', '&', ':', '>']) || after.is_empty() { "" } else { " " };
    if let ("std::basic_string" | "const std::basic_string", [only]) = (name, all.as_slice()) && only == "char" { return format!("{}string{space}{after}", name.trim_end_matches("basic_string")) }
    format!("{name}<{}>{space}{after}", all.join(", "))
}

/// The path of names, fields and items to the row at `at`: `cart.items[0].price`, `next->name`.
pub(in crate::run_config) fn expression(rows: &[PaneRow], at: usize) -> Option<String> {
    let PaneRow::Variable { depth, name, source, .. } = rows.get(at)? else { return None };
    let base = u16::from(matches!(source, VarSource::Scope));
    if *depth == base { return Some(name.clone()) }
    let above = rows.get(..at)?.iter().rposition(|r| matches!(r, PaneRow::Variable { depth: d, .. } if d + 1 == *depth)).filter(|_| *depth > base)?;
    let PaneRow::Variable { kind, .. } = rows.get(above)? else { return None };
    let kind = kind.as_deref().unwrap_or_default().trim_end_matches("const").trim_end();
    let parent = expression(rows, above)?;
    let index = name.strip_prefix('[').and_then(|n| n.strip_suffix(']')).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    // Not a map's or a list's: those have no items by number.
    if index { return ["std::vector<", "std::array<", "std::deque<"].iter().any(|l| kind.trim_start_matches("const ").starts_with(l)).then_some(()).or_else(|| kind.ends_with(']').then_some(())).map(|()| format!("{parent}{name}")) }
    let plain = name.starts_with(|c: char| c.is_alphabetic() || c == '_') && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    // The parts of the standard library's own types have names of the debugger's.
    if !plain || kind.trim_start_matches("const ").starts_with("std::") { return None }
    Some(if kind.ends_with('*') { format!("{parent}->{name}") } else { format!("{parent}.{name}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_are_as_the_code_writes_them() {
        for (kind, own) in [("int", "int"), ("std::__cxx11::basic_string<char, std::char_traits<char>, std::allocator<char> >", "std::string"), ("const std::__cxx11::basic_string<char, std::char_traits<char>, std::allocator<char> > &", "const std::string &"),
            ("std::vector<Item, std::allocator<Item> >", "std::vector<Item>"), ("std::map<std::__cxx11::basic_string<char, std::char_traits<char>, std::allocator<char> >, int, std::less<std::__cxx11::basic_string<char> >, std::allocator<std::pair<int const, int> > >", "std::map<std::string, int>"),
            ("std::allocator<Item>", "std::allocator<Item>"), ("std::vector<std::vector<int> >::iterator", "std::vector<std::vector<int>>::iterator"), ("std::unique_ptr<Item> *", "std::unique_ptr<Item>*"), ("a<b", "a<b"), ("Item [3]", "Item [3]")] { assert_eq!(type_name(kind).replace(" *", "*").replace(" &", "&"), own.replace(" *", "*").replace(" &", "&"), "{kind}") }
        assert_eq!(written("a", "0x0000555 \"tea\"", "const char *").unwrap().0, "\"tea\"");
        assert_eq!(written("a", "0x0000555", "Item *").unwrap().0, "0x0000555");
    }

    #[test]
    fn a_file_belongs_to_a_library() {
        for (path, name) in [("/usr/include/c++/16/bits/stl_vector.h", Some("C++")), ("/usr/include/fmt/core.h", Some("fmt")), ("/usr/include/stdio.h", Some("C")), ("/usr/src/debug/glibc/glibc/nptl/x.c", Some("C")), ("/shop/include/cart.hpp", None), ("/shop/src/bits.cpp", None)] {
            assert_eq!(library(path).as_deref(), name, "{path}");
        }
    }

    #[test]
    fn a_value_is_read_by_its_path() {
        let row = |(depth, name, kind): (u16, &str, &str)| PaneRow::Variable { depth, name: name.into(), value: "x".into(), kind: Some(kind.into()), fold: debug_core::Fold::Leaf, key: vec![], source: VarSource::Scope, expression: None, tidy: false };
        let rows: Vec<PaneRow> = [(1, "cart", "Cart"), (2, "items", "std::vector<Item>"), (3, "[0]", "Item"), (4, "name", "std::string"), (1, "next", "Node *"), (2, "value", "int"), (1, "many", "int [3]"), (2, "[1]", "int"), (1, "stock", "std::map<int, int>"), (2, "[0]", "int"), (1, "shared", "std::shared_ptr<int>"), (2, "get", "int *"), (1, "d", "Derived"), (2, "<Base>", "Base")].into_iter().map(row).collect();
        let all: Vec<Option<String>> = (0..rows.len()).map(|at| expression(&rows, at)).collect();
        assert_eq!(all.iter().map(|e| e.as_deref()).collect::<Vec<_>>(), [Some("cart"), Some("cart.items"), Some("cart.items[0]"), Some("cart.items[0].name"), Some("next"), Some("next->value"), Some("many"), Some("many[1]"), Some("stock"), None, Some("shared"), None, Some("d"), None]);
    }
}
