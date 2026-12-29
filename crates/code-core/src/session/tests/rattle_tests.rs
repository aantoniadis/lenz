//! Rattle's programs and tests. In the first tests a stand-in plays Bazel; the last one runs the `bazel` on the `PATH` with the
//! rules and compiler in `LENZ_RATTLE_TESTS`, and does nothing without it.

use super::*;
use super::test_runs::tests_ended;
use super::{java_debug::{slow, tab_text}, js_tests::open, run_debug::{lines, said, wait}, rust_debug::tool};

const MAIN: &str = "mod total;

#[unconfined]
fn main() {
    println!(\"{}\", total::sum(1, 2));
}
";

const TOTAL: &str = "pub fn sum(a: u8, b: u8) -> u8
    requires { a + b < 256 }
    ensures { result ≡ a + b }
{
    a + b
}

#[cfg(test)]
mod tests {
    #[test]
    fn adds() { assert!(super::sum(1, 2) == 3); }

    #[test]
    fn is_wrong()
        panics_only_if { ⊤ }
    {
        assert!(super::sum(1, 2) == 4);
    }

    #[test]
    #[ignore]
    fn waits() {}
}
";

/// The crate `cart`, with a `bazel` in `tools` that notes its folder and arguments in `ran` and prints what the file `out` holds.
pub(super) fn rattle_project(root: &Path) -> Session {
    std::fs::create_dir_all(root.join("tools")).unwrap();
    let at = root.display();
    tool(root, "bazel", &format!("echo \"${{PWD##*/}}\" > '{at}/ran'; for a in \"$@\"; do echo \"$a\" >> '{at}/ran'; done; [ ! -e '{at}/out' ] || cat '{at}/out'; [ \"$1\" = run ]"));
    let env = format!("env = {{ PATH = \"{at}/tools:/usr/bin:/bin\" }}\n");
    let run = format!("[[configuration]]\nname = \"Cart\"\nkind = \"rattle\"\ncwd = \"cart\"\ntarget = \"//cart:cart\"\nargs = [\"a b\"]\nbazel_args = [\"--jobs=2\"]\n{env}
[[configuration]]\nname = \"Tests\"\nkind = \"rattle-test\"\ncwd = \"cart\"\ntarget = \"//cart:cart_test\"\n{env}");
    let build = "load(\"@rattle//bazel:rules.bzl\", \"rattle_binary\", \"rattle_test\")\n\nrattle_binary(\n    name = \"cart\",\n)\n\nrattle_test(\n    name = \"cart_test\",\n    crate = \":cart\",\n)\n";
    let mut s = project_with(root, &[("x.rs", "fn x() {}\n"), (".gitignore", "tools\n"), (crate::run_config::FILE, &run), ("MODULE.bazel", ""), ("cart/BUILD.bazel", build),
        ("cart/src/main.rt", MAIN), ("cart/src/total.rt", TOTAL), ("cart/README.md", "# Cart\n")], "x.rs");
    open(&mut s, &root.join("cart/src/total.rt"));
    s
}

#[test]
fn a_rattle_target_runs_and_its_tests_are_marked() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = rattle_project(&root);
    let marks = |s: &Session| { let tab = s.state().active().unwrap().id(); s.state().test_controls(tab, 0..100).iter().map(|c| (c.line, c.mark.glyph())).collect::<Vec<_>>() };
    assert_eq!(marks(&s), [(8, '▶'), (10, '▶'), (13, '▶'), (21, '▶')]);
    std::fs::write(root.join("out"), "==================== Test output for //cart:cart_test:\nok      cart::total::tests::adds\nFAILED  cart::total::tests::is_wrong: panicked\nignored cart::total::tests::waits\n1 passed, 1 failed\n================================================================================\n//cart:cart_test  FAILED in 0.1s\n").unwrap();
    s.dispatch(Command::Launch { name: "Tests".into(), debug: false });
    settle(&mut s, tests_ended);
    assert_eq!(lines(&root.join("ran")), ["cart", "test", "--test_output=all", "//cart:cart_test"]);
    assert_eq!(marks(&s), [(8, '✗'), (10, '✓'), (13, '✗'), (21, '○')]);
    assert!(s.state().messages.iter().any(|m| m == "Tests: 1 passed, 1 failed, 1 skipped"), "{:?}", s.state().messages);
    assert_eq!(s.state().test_results().failures().map(|(f, e)| (f.to_path_buf(), e.name.clone(), e.message.clone())).collect::<Vec<_>>(), [(root.join("cart/src/total.rt"), "tests::is_wrong".to_owned(), Some("panicked".to_owned()))]);
    std::fs::remove_file(root.join("out")).unwrap();
    s.dispatch(Command::Launch { name: "Cart".into(), debug: false });
    wait(&mut s, "its end", |s| s.state().messages.iter().any(|m| m.starts_with("Cart ended")));
    assert_eq!(lines(&root.join("ran")), ["cart", "run", "--jobs=2", "//cart:cart", "--", "a b"]);
    // The other found ones, and why none is debugged.
    for name in ["cart", "cart: Rattle tests"] { assert!(s.state().runs.has(name), "{name}") }
    for command in [Command::Launch { name: "Cart".into(), debug: true }, Command::Launch { name: "Tests".into(), debug: true }] {
        s.dispatch(command);
        assert!(said(&s).contains("Rattle writes no line numbers into its programs"), "{:?}", s.state().messages);
    }
}

/// `LENZ_RATTLE_TESTS` names the `rattle` folder of Rattle's sources, with its compiler in `build/rattle`.
#[test]
fn the_installed_rattle_runs_and_tests() {
    let Some(rules) = std::env::var_os("LENZ_RATTLE_TESTS").map(PathBuf::from) else { return };
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let module = format!("bazel_dep(name = \"rattle\")\nlocal_path_override(\n    module_name = \"rattle\",\n    path = \"{}\",\n)\n", rules.display());
    let build = "load(\"@rattle//bazel:rules.bzl\", \"rattle_binary\", \"rattle_test\")\n\nrattle_binary(\n    name = \"cart\",\n    deps = [\"@rattle//library/std\"],\n)\n\nrattle_test(\n    name = \"cart_test\",\n    crate = \":cart\",\n)\n";
    let mut s = project_with(&root, &[("x.rs", "fn x() {}\n"), ("MODULE.bazel", &module), (".bazelrc", "build --define checked=take\n"), (".bazelversion", &std::fs::read_to_string(rules.join(".bazelversion")).unwrap()),
        ("cart/BUILD.bazel", build), ("cart/src/main.rt", MAIN), ("cart/src/total.rt", TOTAL), ("cart/proofs/Lib.antt", "pub from Rattle.core.specs.Lemmas.Auto use auto as default_tactic\n")], "x.rs");
    wait(&mut s, "what is found", |s| s.state().runs.has("cart"));
    s.dispatch(Command::Launch { name: "cart".into(), debug: false });
    slow(&mut s, "its end", |s| s.state().messages.iter().any(|m| m.starts_with("cart ended")));
    assert!(tab_text(&s).split_whitespace().any(|w| w == "3"), "{}", tab_text(&s));

    let total = root.join("cart/src/total.rt");
    open(&mut s, &total);
    let marks = |s: &Session| { let tab = s.state().active().unwrap().id(); s.state().test_controls(tab, 0..100).iter().map(|c| (c.line, c.mark.glyph())).collect::<Vec<_>>() };
    let failures = |s: &Session| s.state().test_results().failures().map(|(f, e)| (f.strip_prefix(&root).unwrap().display().to_string(), e.name.clone(), e.message.clone().unwrap_or_default())).collect::<Vec<_>>();
    s.dispatch(Command::RunTests(RunScope::File));
    slow(&mut s, "the results", |s| !s.state().test_results().running());
    assert_eq!(marks(&s), [(8, '✗'), (10, '✓'), (13, '✗'), (21, '○')], "{}", tab_text(&s));
    let [(file, name, message)] = &failures(&s)[..] else { panic!("{:?}", failures(&s)) };
    assert_eq!((file.as_str(), name.as_str()), ("cart/src/total.rt", "tests::is_wrong"));
    assert!(message.starts_with("panicked"), "{message}");

    // A proof that does not hold: nothing ran, and the rule says so.
    std::fs::write(root.join("cart/src/total.rt"), TOTAL.replace("result ≡ a + b", "result ≡ a + b + 1")).unwrap();
    s.dispatch(Command::Launch { name: "cart: Rattle tests".into(), debug: false });
    slow(&mut s, "the results", |s| !s.state().test_results().running());
    assert_eq!(failures(&s).iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["cart/BUILD.bazel"], "{:?}\n{}", failures(&s), tab_text(&s));
}

#[test]
fn debugging_a_rattle_test_is_greyed_with_its_reason() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = rattle_project(&root);
    let at = TOTAL.find("fn adds()").unwrap();
    s.dispatch(Command::Select(Selection { anchor: at, head: at }));
    assert_eq!(s.disabled(CommandId::RunTestAtCaret), None);
    assert_eq!(s.disabled(CommandId::DebugTestAtCaret), Some(crate::run_config::rattle::UNDEBUGGED));
    assert!(s.caret_test_tooltip().is_some_and(|t| t.starts_with("Run “") && !t.contains("right-click")), "{:?}", s.caret_test_tooltip());
}
