//! The test that Create Test writes for a JavaScript or TypeScript file: where the project's others are, and in the way of the
//! file it is for.

use std::path::Path;

use super::{ending, package::MANIFEST, tests::{self, test_file}};
use crate::{run_config::{NewTests, Source, head, runner}, test_scaffold::NewTest};

pub(super) static NEW_TESTS: NewTests = NewTests { named: test_file, refusal: "A test's name ends in .test.ts, .spec.js or the like, or it is in __tests__", propose: new_test, placed: Some(placed) };

/// Where a project's tests are.
#[derive(Clone, Copy, PartialEq, Eq)]
enum At<'a> {
    Beside,
    /// In `__tests__` beside the source.
    Below,
    /// In this folder of the project, which repeats those of the sources.
    Apart(&'a str),
}

fn new_test(source: &Source) -> Option<NewTest> {
    let end = ending(source.rel)?;
    let stem = source.rel.strip_suffix(end)?.strip_suffix('.')?;
    // Types alone, or a tool's settings.
    if stem.ends_with(".d") || stem.ends_with(".config") || tests::test_path(source.rel) { return None }
    let project = Path::new(source.rel).ancestors().skip(1).filter_map(Path::to_str).map(|dir| if dir.is_empty() { String::new() } else { format!("{dir}/") })
        .find(|dir| source.files.iter().any(|f| f.strip_prefix(dir.as_str()) == Some(MANIFEST))).unwrap_or_default();
    let style = Style::of(source.text);
    let exports = Exports::of(source.text);
    if exports.passed && exports.names.is_empty() && exports.default.is_none() { return None }

    let own = |f: &&str| test_file(f) && !f.split('/').any(|dir| dir == "e2e");
    let others = || source.files.iter().filter_map(|f| f.strip_prefix(project.as_str())).filter(own);
    let inner = stem.strip_prefix(project.as_str())?;
    let (folder, name) = inner.rsplit_once('/').map_or(("", inner), |(dir, name)| (inner.get(..=dir.len()).unwrap_or_default(), name));
    let mut at: Vec<(At, usize)> = vec![(At::Beside, 0), (At::Below, 0), (At::Apart("test"), 0), (At::Apart("tests"), 0)];
    let mut spec = 0i64;
    for f in others() {
        let place = match f.split_once('/') {
            Some(("test", _)) => At::Apart("test"),
            Some(("tests", _)) => At::Apart("tests"),
            _ if f.split('/').any(|dir| dir == "__tests__") => At::Below,
            _ => At::Beside,
        };
        if let Some((_, count)) = at.iter_mut().find(|(a, _)| *a == place) { *count += 1 }
        spec += if f.contains(".spec.") { 1 } else { -1 };
    }
    // Of equal ones the first.
    let place = at.iter().rev().max_by_key(|(_, count)| *count).map_or(At::Beside, |(place, _)| *place);
    let dir = match place {
        At::Beside => folder.to_owned(),
        At::Below => format!("{folder}__tests__/"),
        At::Apart(tests) => {
            let repeated = format!("{tests}/{}", folder.strip_prefix("src/").unwrap_or(folder));
            let flat = others().filter_map(|f| f.strip_prefix(tests)?.strip_prefix('/')).any(|f| !f.contains('/'));
            if flat && !others().any(|f| f.starts_with(&repeated)) { format!("{tests}/") } else { repeated }
        }
    };
    let path = format!("{project}{dir}{name}.{}.{end}", if spec > 0 { "spec" } else { "test" });

    // Node's runner needs nothing installed.
    let kind = runner(&tests::NODE_TEST, &source.root.join(&path), Some(source.root), None, source.settings).unwrap_or(&tests::NODE_TEST);
    let texts = || others().take(8).filter_map(|f| head(&source.root.join(format!("{project}{f}")), 16 << 10));
    // Vitest cannot be required, and reads a file that requires as one that imports.
    let required = (exports.required || end == "cjs") && kind.id != "vitest";
    let import = |what: &str, from: &str| {
        let Style { quote: q, end, .. } = style;
        if required { format!("const {} = require({q}{from}{q}){end}\n", what.replace(" as ", ": ")) } else { format!("import {what} from {q}{from}{q}{end}\n") }
    };
    let runner = match kind.id {
        "vitest" => import("{ describe, expect, test }", "vitest"),
        "bun-test" => import("{ describe, expect, test }", "bun:test"),
        "node-test" => import("{ describe, test }", "node:test") + &import("assert", "node:assert/strict"),
        _ if texts().any(|t| t.contains("@jest/globals")) => import("{ describe, expect, test }", "@jest/globals"),
        _ => String::new(),
    };
    let word: String = Path::new(if name == "index" { folder.trim_end_matches('/') } else { name }).file_name().map_or(name.into(), |n| n.to_string_lossy().into_owned());
    let what = match (exports.names.get(..exports.names.len().min(3)), &exports.default) {
        (Some(names @ [_, ..]), _) => Some(format!("{{ {} }}", names.join(", "))),
        (_, Some(name)) => Some(if name.is_empty() { identifier(&word) } else { name.clone() }),
        _ => None,
    };
    let subject = what.map(|what| {
        let written = extension(source.text).or_else(|| texts().find_map(|t| extension(&t)));
        let end = match (end, written) {
            ("mts", _) => ".mjs".to_owned(),
            ("cts", _) => ".cjs".to_owned(),
            ("mjs" | "cjs", _) => format!(".{end}"),
            // As the project's other imports have it; without any, Node alone needs one.
            (_, Some("")) => String::new(),
            (_, Some("js")) => ".js".to_owned(),
            (_, None) if kind.id != "node-test" => String::new(),
            _ => format!(".{end}"),
        };
        import(&what, &format!("{}{end}", relative(&path, stem)))
    });

    let Style { quote: q, end, indent, .. } = &style;
    let plain = word.replace(['-', '_', '.'], "");
    let own = exports.names.iter().chain(&exports.default).find(|n| n.eq_ignore_ascii_case(&plain));
    let subject_name = own.or(match exports.names.as_slice() { [one] => Some(one), _ => None }).cloned().unwrap_or(word);
    let imports = format!("{runner}{}", subject.unwrap_or_default());
    let before = format!("{imports}{}describe({q}{subject_name}{q}, () => {{\n{indent}test({q}", if imports.is_empty() { "" } else { "\n" });
    Some(NewTest { path, caret: before.len(), text: format!("{before}{q}, () => {{\n{indent}}}){end}\n}}){end}\n") })
}

/// The proposed test at another place than `was`: what it imports of the project is as far from there.
fn placed(new: NewTest, was: &str) -> NewTest {
    let Some(at) = ["'.", "\"."].iter().filter_map(|q| new.text.find(q)).min().map(|at| at + 1) else { return new };
    let (Some(before), Some(rest)) = (new.text.get(..at), new.text.get(at..)) else { return new };
    let Some((from, after)) = rest.find(['\'', '"']).and_then(|end| rest.split_at_checked(end)) else { return new };
    let folder = was.rsplit_once('/').map_or("", |(dir, _)| dir);
    let mut target: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    for part in from.split('/') {
        match part { "." => {} ".." => { target.pop(); } part => target.push(part) }
    }
    let now = relative(&new.path, &target.join("/"));
    NewTest { caret: new.caret + now.len() - from.len(), text: format!("{before}{now}{after}"), path: new.path }
}

/// The way from the file at `path` to `target`, both from one folder, as an import has it.
fn relative(path: &str, target: &str) -> String {
    let from: Vec<&str> = path.split('/').collect();
    let to: Vec<&str> = target.split('/').collect();
    let folders = from.len().saturating_sub(1);
    let shared = from.iter().take(folders).zip(&to).take_while(|(a, b)| a == b).count();
    let up = if folders == shared { "./".to_owned() } else { "../".repeat(folders - shared) };
    up + &to.get(shared..).unwrap_or_default().join("/")
}

/// How a file is written.
struct Style {
    quote: char,
    end: &'static str,
    indent: String,
}

impl Style {
    fn of(text: &str) -> Self {
        // Its imports say it; else what it has most of.
        let count = |of: &dyn Fn(&&str) -> bool| text.lines().filter(of).fold((0, 0), |(a, b), l| (a + l.matches('\'').count(), b + l.matches('"').count()));
        let (single, double) = match count(&|l| l.starts_with("import ") || l.contains("require(")) { (0, 0) => count(&|_| true), found => found };
        let lines = || text.lines().map(str::trim_end).filter(|l| !l.is_empty());
        let ends = lines().filter(|l| l.ends_with(';')).count();
        let bare = lines().filter(|l| l.ends_with([')', '\'', '"'])).count();
        let blanks = |l: &str| l.len() - l.trim_start_matches(' ').len();
        let indent = if lines().any(|l| l.starts_with('\t')) { "\t".to_owned() } else {
            " ".repeat(lines().filter(|l| !l.trim_start().starts_with('*')).map(blanks).filter(|n| *n > 1).min().unwrap_or(2).min(8))
        };
        Self { quote: if double > single { '"' } else { '\'' }, end: if ends == 0 && bare > 0 { "" } else { ";" }, indent }
    }
}

/// The ending with which `text` imports files of its project: none it is where it writes none.
fn extension(text: &str) -> Option<&'static str> {
    text.lines().filter(|l| l.starts_with("import ") || l.starts_with("} from ") || l.starts_with("export ") || l.contains("require(")).find_map(|l| {
        let (_, from) = l.split_once("'.").or_else(|| l.split_once("\"."))?;
        let from = from.split(['\'', '"']).next()?;
        let name = from.rsplit('/').next()?;
        // `./styles.css` says nothing.
        ending(name).or(if name.contains('.') { None } else { Some("") })
    })
}

/// What a file gives to others, by the lines that begin with it.
#[derive(Default)]
struct Exports {
    names: Vec<String>,
    /// Its default one; empty when it has no name.
    default: Option<String>,
    /// It passes on another file's.
    passed: bool,
    /// It has them in the way of `require`.
    required: bool,
}

impl Exports {
    fn of(text: &str) -> Self {
        let mut found = Self::default();
        let word = |text: &str| text.trim_start().split(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '$')).next().unwrap_or_default().to_owned();
        let modern = text.lines().any(|l| l.starts_with("import ") || l.starts_with("export "));
        found.required = !modern && ["require(", "module.exports", "exports."].iter().any(|w| text.contains(w));
        let mut offset = 0;
        for line in text.split_inclusive('\n') {
            let rest = text.get(offset..).unwrap_or_default();
            offset += line.len();
            // What stands in braces, on one line or several.
            let list = |after: &str| -> Option<(Vec<String>, String)> {
                let (inside, behind) = after.trim_start().strip_prefix('{')?.split_once('}')?;
                let names = inside.split(',').map(str::trim).filter(|n| !n.is_empty() && !n.starts_with("type ") && !n.starts_with("//") && !n.starts_with("...")).map(|n| word(n.rsplit(" as ").next().unwrap_or(n)));
                Some((names.filter(|n| !n.is_empty()).collect(), behind.to_owned()))
            };
            if let Some(after) = line.strip_prefix("export ") {
                let mut words = after.split_whitespace().skip_while(|w| ["async", "abstract", "declare"].contains(w));
                match words.next().unwrap_or_default() {
                    "default" => {
                        let mut rest = after.trim_start().strip_prefix("default").unwrap_or_default().trim_start();
                        for skipped in ["async ", "abstract ", "function*", "function", "class"] { rest = rest.strip_prefix(skipped).unwrap_or(rest).trim_start() }
                        let name = word(rest);
                        found.default = Some(if ["extends", "new", "async"].contains(&name.as_str()) || name.starts_with(|c: char| c.is_numeric()) { String::new() } else { name });
                    }
                    "class" | "function" | "function*" | "const" | "let" | "var" | "enum" => {
                        let name = after.split_whitespace().find(|w| !["async", "abstract", "declare", "class", "function", "function*", "const", "let", "var", "enum"].contains(w)).unwrap_or_default();
                        found.names.push(word(name.trim_start_matches('*')));
                    }
                    w if w.starts_with('*') => found.passed = true,
                    w if w.starts_with('{') => if let Some((names, behind)) = rest.strip_prefix("export ").and_then(list) {
                        if behind.trim_start().starts_with("from") { found.passed = true } else { found.names.extend(names) }
                    },
                    _ => {}
                }
            } else if found.required && let Some(after) = line.strip_prefix("module.exports =") {
                match rest.strip_prefix("module.exports =").and_then(list) {
                    Some((names, _)) => found.names.extend(names),
                    None => {
                        let mut rest = after.trim_start();
                        for skipped in ["async ", "function*", "function", "class"] { rest = rest.strip_prefix(skipped).unwrap_or(rest).trim_start() }
                        found.default = Some(word(rest)).map(|n| if n == "new" || n == "require" || n == "extends" { String::new() } else { n });
                    }
                }
            } else if found.required && let Some((name, _)) = line.strip_prefix("module.exports.").or_else(|| line.strip_prefix("exports.")).and_then(|l| l.split_once('=')) {
                found.names.push(word(name));
            }
        }
        found.names.retain(|n| !n.is_empty() && n != "default");
        let mut seen = std::collections::HashSet::new();
        found.names.retain(|n| seen.insert(n.clone()));
        found
    }
}

/// `word` as a name in the language: `price-list` is `priceList`.
fn identifier(word: &str) -> String {
    let mut parts = word.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|p| !p.is_empty());
    let mut name = parts.next().unwrap_or("subject").to_owned();
    for part in parts {
        let mut chars = part.chars();
        name.extend(chars.next().into_iter().flat_map(char::to_uppercase).chain(chars));
    }
    const TAKEN: [&str; 8] = ["test", "describe", "expect", "assert", "default", "delete", "import", "new"];
    if name.starts_with(|c: char| c.is_numeric()) || TAKEN.contains(&name.as_str()) { format!("_{name}") } else { name }
}

#[cfg(test)]
mod unit {
    use super::*;
    use crate::semantics::provider::Settings;
    use super::super::fixture::put;

    /// The test proposed for the first of `files`, whose texts are on disk.
    fn proposed(files: &[(&str, &str)]) -> Option<NewTest> {
        let d = tempfile::tempdir().unwrap();
        for (file, text) in files { put(d.path(), file, text) }
        let all: Vec<std::sync::Arc<str>> = files.iter().map(|(f, _)| (*f).into()).collect();
        let (rel, text) = files[0];
        new_test(&Source { root: d.path(), rel, text, files: &all, settings: &Settings::default() })
    }

    #[test]
    fn a_javascript_test_is_written_for_the_chosen_runner() {
        let d = tempfile::tempdir().unwrap();
        for (file, text) in [VITEST, ("src/cart.ts", CART)] { put(d.path(), file, text) }
        let mut settings = Settings::default();
        settings.tools[std::fs::canonicalize(d.path()).unwrap().to_str().unwrap()]["javascript"]["runner"] = "node-test".into();
        let new = new_test(&Source { root: d.path(), rel: "src/cart.ts", text: CART, files: &["src/cart.ts".into()], settings: &settings }).unwrap();
        assert!(new.text.starts_with("import { describe, test } from 'node:test';\nimport assert from 'node:assert/strict';\n"), "{}", new.text);
    }

    const VITEST: (&str, &str) = ("package.json", r#"{"devDependencies": {"vitest": "5"}}"#);
    const CART: &str = "import { tax } from './tax';\n\nexport class Cart {\n  total() {\n    return tax(1);\n  }\n}\n";

    #[test]
    fn a_javascript_test_goes_where_the_others_are() {
        let path = |source: &str, others: &[&str]| {
            let mut files = vec![(source, CART), VITEST];
            files.extend(others.iter().map(|o| (*o, "")));
            proposed(&files).map(|new| new.path)
        };
        for (source, others, expected) in [
            ("src/shop/cart.ts", &[][..], "src/shop/cart.test.ts"),
            ("src/shop/cart.ts", &["src/a.test.ts", "src/__tests__/b.test.ts"], "src/shop/cart.test.ts"),
            ("src/shop/cart.ts", &["src/a.spec.ts", "src/b.test.ts", "src/c.spec.ts", "e2e/d.test.ts", "e2e/e.test.ts"], "src/shop/cart.spec.ts"),
            ("src/shop/cart.ts", &["src/a.test.ts", "src/__tests__/b.test.ts", "src/x/__tests__/b.test.ts"], "src/shop/__tests__/cart.test.ts"),
            ("src/shop/cart.ts", &["test/x/a.test.ts", "test/shop/b.test.ts"], "test/shop/cart.test.ts"),
            ("src/shop/cart.ts", &["tests/a.test.ts"], "tests/cart.test.ts"),
            ("src/shop/cart.ts", &["tests/a.test.ts", "tests/shop/b.test.ts"], "tests/shop/cart.test.ts"),
            ("src/view.tsx", &[], "src/view.test.tsx"),
            ("lib/cart.mjs", &[], "lib/cart.test.mjs"),
            ("cart.js", &[], "cart.test.js"),
        ] { assert_eq!(path(source, others).as_deref(), Some(expected), "{source} {others:?}") }
        // A package of its own, whose neighbour's tests are elsewhere.
        assert_eq!(path("packages/a/src/cart.ts", &["packages/a/package.json", "packages/a/test/x.test.ts", "packages/b/src/y.spec.ts", "packages/b/src/z.spec.ts"]).as_deref(), Some("packages/a/test/cart.test.ts"));
        for source in ["src/cart.d.ts", "vitest.config.ts", "src/cart.test.ts", "test/helper.ts", "x.css"] { assert_eq!(path(source, &[]), None, "{source}") }
        assert_eq!(proposed(&[("src/index.ts", "export * from './cart';\nexport { tax } from './tax';\n"), VITEST]), None);
    }

    /// `text` with the caret as `|`.
    fn written(files: &[(&str, &str)]) -> String {
        let new = proposed(files).unwrap();
        let (before, after) = new.text.split_at(new.caret);
        format!("{before}|{after}")
    }

    /// The end of every test proposed for `cart`.
    fn body(subject: &str) -> String { format!("\ndescribe('{subject}', () => {{\n  test('|', () => {{\n  }});\n}});\n") }

    #[test]
    fn a_new_javascript_test_is_written_for_its_runner() {
        let package = |text: &'static str| ("package.json", text);
        let cart = ("src/cart.ts", CART);
        assert_eq!(written(&[cart, VITEST]), "import { describe, expect, test } from 'vitest';\nimport { Cart } from './cart';\n".to_owned() + &body("Cart"));
        assert_eq!(written(&[cart, package("{}"), ("bun.lock", "")]), "import { describe, expect, test } from 'bun:test';\nimport { Cart } from './cart';\n".to_owned() + &body("Cart"));
        let node = "import { describe, test } from 'node:test';\nimport assert from 'node:assert/strict';\nimport { Cart } from './cart.ts';\n".to_owned() + &body("Cart");
        let alone = ("src/cart.ts", "export class Cart {}\n");
        assert_eq!(written(&[alone, package(r#"{"scripts": {"test": "node --test"}}"#)]), node);
        assert_eq!(written(&[alone]), node, "without a runner, the one that needs nothing installed");
        let jest = package(r#"{"devDependencies": {"jest": "30"}}"#);
        assert_eq!(written(&[cart, jest]), "import { Cart } from './cart';\n".to_owned() + &body("Cart"));
        assert_eq!(written(&[cart, jest, ("src/a.test.ts", "import { test } from '@jest/globals';\n")]), "import { describe, expect, test } from '@jest/globals';\nimport { Cart } from './cart';\n".to_owned() + &body("Cart"));
        // In the way of `require`, which Vitest has not.
        let old = ("lib/cart.js", "const { tax } = require('./tax');\n\nclass Cart {}\n\nmodule.exports = { Cart, tax };\n");
        assert_eq!(written(&[old, jest]), "const { Cart, tax } = require('./cart');\n".to_owned() + &body("Cart"));
        assert_eq!(written(&[old, package(r#"{"scripts": {"test": "node --test"}}"#)]), "const { describe, test } = require('node:test');\nconst assert = require('node:assert/strict');\nconst { Cart, tax } = require('./cart');\n".to_owned() + &body("Cart"));
        assert!(written(&[old, VITEST]).starts_with("import { describe, expect, test } from 'vitest';\nimport { Cart, tax } from './cart';\n"));
        assert!(written(&[("cart.js", "function Cart() {}\nmodule.exports = Cart;\n"), jest]).starts_with("const Cart = require('./cart');\n"));
        // Its quotes, its indentation, and no semicolons.
        assert_eq!(written(&[("src/cart.ts", "import { tax } from \"./tax\"\n\nexport function total(prices: number[]) {\n\treturn tax(prices)\n}\nexport const none = 0\n"), VITEST]),
            "import { describe, expect, test } from \"vitest\"\nimport { total, none } from \"./cart\"\n\ndescribe(\"cart\", () => {\n\ttest(\"|\", () => {\n\t})\n})\n");
        // A default export, with a name and without, and nothing exported.
        assert!(written(&[("src/cart.ts", "export default class Cart {}\n"), VITEST]).contains("import Cart from './cart';\n\ndescribe('Cart'"));
        assert!(written(&[("src/price-list.ts", "export default { a: 1 };\n"), VITEST]).contains("import priceList from './price-list';\n\ndescribe('price-list'"));
        assert_eq!(written(&[("src/main.ts", "console.log(1);\n"), jest]), body("main").trim_start());
        // The ending as the project's imports have it.
        assert!(written(&[("src/cart.ts", "import { tax } from './tax.js';\nexport const a = tax;\n"), VITEST]).contains("import { a } from './cart.js';"));
        assert!(written(&[("src/cart.ts", "export const a = 1;\n"), VITEST, ("test/x.test.ts", "import { b } from '../src/b.ts';\n")]).contains("import { a } from '../src/cart.ts';"));
        assert!(written(&[("src/cart.mts", "export const a = 1;\n"), VITEST]).contains("import { a } from './cart.mjs';"));
        assert!(written(&[("src/shop/index.ts", "export type T = 1;\nexport { a,\n  b as c, type T };\nexport async function* d() {}\nexport const e = 1;\n"), VITEST]).contains("import { a, c, d } from './index';\n\ndescribe('shop'"));
    }

    #[test]
    fn a_test_put_elsewhere_still_finds_its_source() {
        let new = proposed(&[("web/src/shop/cart.ts", CART), ("web/package.json", VITEST.1)]).unwrap();
        for (path, from) in [("web/src/shop/__tests__/cart.test.ts", "../cart"), ("web/test/cart.test.ts", "../src/shop/cart"), ("web/src/shop/other.test.ts", "./cart"), ("cart.test.ts", "./web/src/shop/cart")] {
            let moved = placed(NewTest { path: path.into(), ..new.clone() }, &new.path);
            assert!(moved.text.contains(&format!("import {{ Cart }} from '{from}';")), "{path} {}", moved.text);
            assert_eq!(moved.text.get(..moved.caret).map(|t| t.ends_with("test('")), Some(true));
        }
    }

    #[test]
    fn it_runs_as_written() {
        if std::env::var_os("LENZ_JS_TESTS").is_none() { return }
        let modules = std::env::var("LENZ_JS_MODULES").unwrap();
        let old = ("lib/cart.js", "class Cart {}\n\nmodule.exports = { Cart };\n");
        for (kind, package) in [("vitest", VITEST.1), ("jest", r#"{"devDependencies": {"jest": "30"}}"#), ("node", r#"{"scripts": {"test": "node --test"}}"#), ("bun", r#"{"scripts": {"test": "bun test"}}"#)] {
            for (rel, text) in [("src/cart.ts", CART), ("src/cart.mjs", CART), old, ("lib/cart.cjs", old.1)] {
                // Jest reads these only with what a project adds to it.
                if kind == "jest" && text == CART { continue }
                let d = tempfile::tempdir().unwrap();
                let root = d.path().canonicalize().unwrap();
                let text = text.replace("import { tax } from './tax';", "const tax = (n) => n;");
                put(&root, rel, &text);
                put(&root, "package.json", package);
                std::os::unix::fs::symlink(&modules, root.join("node_modules")).unwrap();
                let new = new_test(&Source { root: &root, rel, text: &text, files: &[rel.into(), "package.json".into()], settings: &Settings::default() }).unwrap();
                put(&root, &new.path, &new.text);
                let file = root.join(&new.path);
                let kind = runner(&tests::VITEST, &file, Some(&root), None, &Settings::default()).unwrap();
                let env = crate::run_config::Env { vars: vec![("PATH".into(), std::env::var("PATH").unwrap())], own: None, ..Default::default() };
                let plan = (kind.tests.unwrap().plan)(&[crate::test_run::Target::whole(file, kind)], &root, &env).unwrap();
                let out = std::process::Command::new(&plan.program).args(&plan.args).current_dir(&root).env("NO_COLOR", "1").stdin(std::process::Stdio::null()).output().unwrap();
                assert!(out.status.success(), "{} {rel}\n{}\n{}{}", kind.id, new.text, String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            }
        }
    }
}
