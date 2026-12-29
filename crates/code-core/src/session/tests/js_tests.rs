//! JavaScript's and TypeScript's tests run from the editor: which runner each button starts, where, and what of it the marks
//! show.

use super::*;
use super::test_runs::tests_ended;

const CART_TEST: &str = "import { describe, expect, test } from 'vitest';

describe('Cart', () => {
  test('adds (both) prices', () => {});
  test.each([1, 2])('price %i', (n) => {});
});
test('empty', () => {});
";

/// Stand-ins for the tools: each notes its folder, its name and its arguments in `ran`, without Lenz's own, and writes what
/// the file `out` holds as the run's report.
pub(super) fn tool(root: &Path, path: &str) {
    use std::os::unix::fs::PermissionsExt;
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, format!("#!/bin/sh\necho \"${{PWD##*/}}\" >> '{0}/ran'\necho \"${{0##*/}}\" >> '{0}/ran'\nfor a in \"$@\"; do case \"$a\" in *eporter*|*ocation*) ;; *) echo \"$a\" >> '{0}/ran';; esac; done\n[ ! -e '{0}/out' ] || cat '{0}/out' > \"$LENZ_TEST_REPORT\"\n", root.display())).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Four packages, each with its own runner, whose first one's tests are open.
pub(super) fn js_project(root: &Path) -> Session {
    for path in ["web/node_modules/.bin/vitest", "api/node_modules/.bin/jest", "tools/node", "tools/bun"] { tool(root, path) }
    let files = [
        ("x.rs", "fn x() {}\n"), (".gitignore", "node_modules\ntools\n"),
        ("web/package.json", "{\"devDependencies\": {\"vitest\": \"5\"}}"), ("web/src/cart.ts", "export class Cart {}\n"), ("web/src/cart.test.ts", CART_TEST), ("web/src/tax.test.ts", "test('rate', () => {});\n"),
        ("api/package.json", "{\"devDependencies\": {\"jest\": \"30\"}}"), ("api/orders.test.js", "it('orders', () => {});\n"),
        ("jobs/package.json", "{}"), ("jobs/bun.lock", ""), ("jobs/run.test.ts", "import { test } from 'bun:test';\ntest('runs', () => {});\n"),
        ("lib/package.json", "{\"scripts\": {\"test\": \"node --test\"}}"), ("lib/sum.test.js", "import { test } from 'node:test';\ntest('sums', (t) => {\n  t.test('two', () => {});\n});\n"),
        ("e2e/package.json", "{\"devDependencies\": {\"@playwright/test\": \"1\"}}"), ("e2e/shop.spec.ts", "import { test } from '@playwright/test';\ntest('opens', () => {});\n"),
    ];
    let mut s = project_with(root, &files, "x.rs");
    test_runs::provider_env(&mut s, root, "typescript-language-server", serde_json::json!({"PATH": format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default())}));
    open(&mut s, &root.join("web/src/cart.test.ts"));
    s
}

pub(super) fn open(s: &mut Session, path: &Path) {
    s.dispatch(Command::Open(path.to_owned()));
    settle(s, |s| s.state().current_source().is_some_and(|d| d.source() == path) && s.state.active().is_some_and(|t| t.highlights.is_some()));
}

/// The folder, program and arguments of what `command` started.
fn ran(s: &mut Session, root: &Path, command: Command) -> Vec<String> {
    let _ = std::fs::remove_file(root.join("ran"));
    s.dispatch(command);
    settle(s, tests_ended);
    std::fs::read_to_string(root.join("ran")).unwrap_or_default().lines().map(str::to_owned).collect()
}

fn marks(s: &Session) -> Vec<(usize, char)> {
    let tab = s.state().active().unwrap().id();
    s.state().test_controls(tab, 0..100).iter().map(|c| (c.line, c.mark.glyph())).collect()
}

#[test]
fn the_buttons_run_javascript_tests() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = js_project(&root);
    let run = |s: &mut Session, scope| ran(s, &root, Command::RunTests(scope));
    assert_eq!(marks(&s), [(2, '▶'), (3, '▶'), (4, '▶'), (6, '▶')]);
    assert_eq!(run(&mut s, RunScope::Line(3)), ["web", "vitest", "run", "src/cart.test.ts", "-t", "^ ?Cart(?: > | › | )adds \\(both\\) prices$"]);
    assert_eq!(run(&mut s, RunScope::Line(4)), ["web", "vitest", "run", "src/cart.test.ts", "-t", "^ ?Cart(?: > | › | )price .*?$"]);
    assert_eq!(run(&mut s, RunScope::Line(2)), ["web", "vitest", "run", "src/cart.test.ts", "-t", "^ ?Cart(?:$| > | › | )"]);
    assert_eq!(run(&mut s, RunScope::File), ["web", "vitest", "run", "src/cart.test.ts"]);
    // A source file runs its tests.
    open(&mut s, &root.join("web/src/cart.ts"));
    assert_eq!(run(&mut s, RunScope::File), ["web", "vitest", "run", "src/cart.test.ts"]);
    open(&mut s, &root.join("api/orders.test.js"));
    assert_eq!(run(&mut s, RunScope::Line(0)), ["api", "jest", "--runTestsByPath", "orders.test.js", "-t", "^ ?orders$"]);
    open(&mut s, &root.join("jobs/run.test.ts"));
    assert_eq!(run(&mut s, RunScope::Line(1)), ["jobs", "bun", "test", "./run.test.ts", "-t", "^ ?runs$"]);
    // A test that holds others is chosen with them.
    open(&mut s, &root.join("lib/sum.test.js"));
    assert_eq!(run(&mut s, RunScope::Line(1)), ["lib", "node", "--test", "--test-name-pattern=^ ?sums(?:$| > | › | )", "./sum.test.js"]);
    open(&mut s, &root.join("e2e/shop.spec.ts"));
    assert_eq!(run(&mut s, RunScope::File), Vec::<String>::new());
    assert!(s.state().messages.last().unwrap().ends_with("Lenz cannot run Playwright's tests yet"), "{:?}", s.state().messages);
}

#[test]
fn a_folder_runs_each_packages_tests_with_its_runner() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = js_project(&root);
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("".into()), top: None }));
    let lines = ran(&mut s, &root, Command::RunTests(RunScope::Explorer));
    let mut started: Vec<String> = lines.windows(2).filter(|w| ["vitest", "jest", "node", "bun"].contains(&w[1].as_str())).map(|w| w.join(" ")).collect();
    started.sort();
    assert_eq!(started, ["api jest", "jobs bun", "lib node", "web vitest"]);
    let mut labels: Vec<String> = s.state().terminal().view(crate::terminal::Panel::Run).tabs().map(|t| t.label().to_owned()).collect();
    labels.sort();
    assert_eq!(labels, ["Bun tests: jobs (1 file)", "Jest: api (1 file)", "Node tests: lib (1 file)", "Vitest: web (2 files)"]);
}

#[test]
fn javascript_results_mark_their_tests_and_lead_to_the_failure() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = js_project(&root);
    let file = root.join("web/src/cart.test.ts");
    let line = |event: &str, line: u32, name: &str, more: &str| format!("{{\"event\":\"{event}\",\"file\":\"{}\",\"line\":{line},\"name\":\"{name}\"{more}}}\n", file.display());
    let failed = format!(",\"status\":\"failed\",\"message\":\"no\",\"kind\":\"json\",\"expected\":\"[\\n  1\\n]\",\"actual\":\"[\\n  2\\n]\",\"backtrace\":[{{\"file\":\"{}\",\"line\":5,\"label\":\"\"}}]", file.display());
    let out = [line("begin", 4, "Cart › adds (both) prices", ""), line("example", 4, "Cart › adds (both) prices", ",\"status\":\"passed\""), line("begin", 5, "Cart › price 1", ""), line("example", 5, "Cart › price 1", ",\"status\":\"passed\""), line("example", 5, "Cart › price 2", &failed)];
    std::fs::write(root.join("out"), out.concat()).unwrap();
    ran(&mut s, &root, Command::RunTests(RunScope::File));
    assert_eq!(marks(&s), [(2, '✗'), (3, '✓'), (4, '✗'), (6, '▶')]);
    assert!(s.state().messages.iter().any(|m| m == "Vitest: src/cart.test.ts: 2 passed, 1 failed"), "{:?}", s.state().messages);
    s.dispatch(Command::StepTestFailure { forward: true });
    assert_eq!(s.caret_line(s.state().active().unwrap()), Some(4));
    assert_eq!(s.disabled(CommandId::ShowTestDifference), None);
    // The row that failed runs again, and no other.
    assert_eq!(ran(&mut s, &root, Command::RerunTests { failed: true }).last().unwrap(), "^ ?Cart(?: > | › | )price 2$");
    // What began and never ended did not finish; a group that ends without a result did.
    std::fs::write(root.join("out"), [line("begin", 3, "Cart", ""), line("begin", 4, "Cart › adds (both) prices", ""), line("end", 3, "Cart", "")].concat()).unwrap();
    ran(&mut s, &root, Command::RunTests(RunScope::File));
    let shown: Vec<_> = s.state().test_results().failures().map(|(_, e)| (e.name.clone(), e.message.clone())).collect();
    assert_eq!(shown, [("Cart › adds (both) prices".to_owned(), Some("It did not finish".to_owned()))]);
}

/// A runner knows a file by its real path, also where the project was opened by a link.
#[test]
fn results_in_a_linked_project_are_its_files_own() {
    let d = tempfile::tempdir().unwrap();
    let real = d.path().canonicalize().unwrap().join("real");
    let root = real.with_file_name("link");
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &root).unwrap();
    let mut s = js_project(&root);
    let file = real.join("web/src/cart.test.ts");
    std::fs::write(root.join("out"), format!("{}\n", serde_json::json!({"event": "example", "file": file, "line": 7, "name": "empty", "status": "failed", "message": "no", "backtrace": [{"file": file, "line": 7, "label": ""}]}))).unwrap();
    ran(&mut s, &root, Command::RunTests(RunScope::File));
    assert_eq!(marks(&s), [(2, '▶'), (3, '▶'), (4, '▶'), (6, '✗')]);
    let entry = s.state().test_results().entries(&root.join("web/src/cart.test.ts"))[0].clone();
    assert_eq!(entry.frames[0].file, root.join("web/src/cart.test.ts"));
}

/// One `vitest.config.ts` for several packages: they run from its folder, but a package's choices are its own.
#[test]
fn a_package_that_runs_from_the_folder_above_keeps_its_choices() {
    let d = tempfile::tempdir().unwrap();
    let home = d.path().canonicalize().unwrap();
    let (root, node) = (home.join("shop"), run_debug::fake_node(&home, "v24.2.0"));
    for path in ["node_modules/.bin/vitest", "tools/pnpm"] { tool(&root, path) }
    let (package, test) = ("{\"devDependencies\": {\"vitest\": \"5\"}}", "import { test } from 'vitest';\ntest('adds', () => {});\n");
    let files = [("x.rs", "fn x() {}\n"), (".gitignore", "node_modules\ntools\n"), ("package.json", package), ("vitest.config.ts", "export default {}\n"),
        ("packages/a/package.json", package), ("packages/a/a.test.ts", test), ("packages/b/package.json", package), ("packages/b/b.test.ts", test),
        (crate::run_config::FILE, "[[configuration]]\nname = \"a\"\nkind = \"vitest\"\npath = \"packages/a/a.test.ts\"\n")];
    let mut s = project_with(&root, &files, "x.rs");
    test_runs::provider_env(&mut s, &root, "typescript-language-server", serde_json::json!({"PATH": format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default())}));
    // The command, and whether the first message names the version.
    let run = |s: &mut Session, file: &str, command: Command| {
        open(s, &root.join(file));
        s.state.messages.clear();
        (ran(s, &root, command).get(1).cloned().unwrap_or_default(), s.state().messages.iter().any(|m| m.ends_with("(Node: 24.2.0 (nvm))")))
    };
    let all = || [Command::RunTests(RunScope::File), Command::RunTests(RunScope::Directory), Command::Launch { name: "a".into(), debug: false }];
    run_debug::choose_tools(&mut s, &root.join("packages/a"), "javascript", |tools| tools.environment = Some(crate::semantics::provider::Chosen::At(node)));
    for command in all() { assert_eq!(run(&mut s, "packages/a/a.test.ts", command.clone()), ("vitest".into(), true), "{command:?} {:?}", s.state().messages) }
    run_debug::choose_tools(&mut s, &root.join("packages/a"), "javascript", |tools| { tools.starts_with.insert("vitest".into(), "pnpm vitest".into()); });
    for command in all() { assert_eq!(run(&mut s, "packages/a/a.test.ts", command.clone()).0, "pnpm", "{command:?}") }
    assert_eq!(run(&mut s, "packages/b/b.test.ts", Command::RunTests(RunScope::File)), ("vitest".into(), false));
    // Both at once go by what is said for the folder that holds them.
    super::python_tests::explorer(&mut s, "packages");
    s.state.messages.clear();
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Explorer)).get(1).map(String::as_str), Some("vitest"));
}

/// A runner for `root` and what is in it.
fn choose_runner(s: &mut Session, folder: &Path, id: &str) {
    run_debug::choose_tools(s, folder, "javascript", |tools| tools.runner = Some(id.into()));
}

#[test]
fn the_chosen_runner_runs_what_several_can() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = js_project(&root);
    tool(&root, "web/node_modules/.bin/jest");
    choose_runner(&mut s, &root.join("web"), "jest");
    // `cart.test.ts` imports Vitest, `tax.test.ts` nothing.
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Line(6)))[..2], ["web", "vitest"]);
    open(&mut s, &root.join("web/src/tax.test.ts"));
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Line(0))), ["web", "jest", "--runTestsByPath", "src/tax.test.ts", "-t", "^ ?rate$"]);
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::File)), ["web", "jest", "--runTestsByPath", "src/tax.test.ts"]);
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("web".into()), top: None }));
    let lines = ran(&mut s, &root, Command::RunTests(RunScope::Explorer));
    assert_eq!(lines, ["web", "vitest", "run", "src/cart.test.ts", "web", "jest", "--runTestsByPath", "src/tax.test.ts"]);
    // One whose package is gone is named: no other takes its place.
    std::fs::remove_file(root.join("web/node_modules/.bin/jest")).unwrap();
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::File)), Vec::<String>::new());
    assert!(s.state().messages.last().unwrap().ends_with("Jest is not in node_modules. Install the project's packages first (npm install)"), "{:?}", s.state().messages);
}

#[test]
fn a_saved_configuration_keeps_its_framework() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".lenz")).unwrap();
    std::fs::write(root.join(crate::run_config::FILE), "[[configuration]]\nname = \"Web\"\nkind = \"vitest\"\ncwd = \"web\"\npath = \"src/tax.test.ts\"\n").unwrap();
    let mut s = js_project(&root);
    choose_runner(&mut s, &root, "jest");
    assert_eq!(ran(&mut s, &root, Command::Launch { name: "Web".into(), debug: false }), ["web", "vitest", "run", "src/tax.test.ts"]);
}
