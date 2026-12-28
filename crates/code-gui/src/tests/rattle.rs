//! A Rattle project in the window: its tests' controls, their results, and its configurations' forms.
use super::*;
use code_core::session::{DialogButton, DialogCommand};
use std::os::unix::fs::PermissionsExt;

#[gpui::test]
fn gui_rattle_tests_are_run_and_its_forms_are_offered(cx: &mut TestAppContext) {
    let f = fixture(cx, None);
    let root = f.dir.path().join("shop");
    std::fs::create_dir_all(root.join("tools")).unwrap();
    std::fs::create_dir_all(root.join(".lenz")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    let told = "==================== Test output for //:shop_test:\nok      shop::adds\nFAILED  shop::fails: panicked\n1 passed, 1 failed\n================================================================================\n//:shop_test  FAILED in 0.1s\n";
    let run = format!("[[configuration]]\nname = \"Tests\"\nkind = \"rattle-test\"\nenv = {{ PATH = \"{}/tools:/usr/bin:/bin\" }}\n", root.display());
    let build = "rattle_binary(name = \"shop\")\nrattle_test(name = \"shop_test\", crate = \":shop\")\n";
    for (file, text) in [("MODULE.bazel", ""), ("BUILD.bazel", build), (".gitignore", "tools\n"), (".lenz/run.toml", &run), ("told", told), ("tools/bazel", "#!/bin/sh\ncat told\n"),
        ("src/main.rt", "fn main() {}\n\n#[test]\nfn adds() {}\n#[test]\nfn fails()\n    panics_only_if { ⊤ }\n{\n    panic!()\n}\n")] { std::fs::write(root.join(file), text).unwrap() }
    std::fs::set_permissions(root.join("tools/bazel"), std::fs::Permissions::from_mode(0o755)).unwrap();
    f.view.update(cx, |v, cx| v.open_root(root.clone(), cx));
    settle(cx, &f, scanned);
    f.view.update(cx, |v, cx| v.open(root.join("src/main.rt"), cx));
    settle(cx, &f, |v| active_is("main.rt")(v) && v.session().state().highlights().is_some());
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(900.0)));
    draw(&mut v);
    let glyphs = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.run_controls().iter().map(|&(_, line, glyph, _)| (line, glyph)).collect::<Vec<_>>());
    assert_eq!(glyphs(&mut v), [(3, '▶'), (5, '▶')]);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Launch { name: "Tests".into(), debug: false }, cx));
    settle(cx, &f, |r| !r.session().state().test_results().running() && r.session().state().test_results().failures().next().is_some());
    let mut v = visual(cx, &f);
    draw(&mut v);
    assert_eq!(glyphs(&mut v), [(3, '✓'), (5, '✗')]);

    // Each of its forms opens from the menu by its name, and says what it needs.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(DialogCommand::Open(None)), cx));
    draw(&mut v);
    let layout = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.run_dialog_layout().expect("drawn"));
    for label in ["Rattle", "Rattle tests"] {
        v.simulate_keystrokes("ctrl-n");
        draw(&mut v);
        // The first of that name is this project's own.
        for _ in 0..80 {
            let menu = layout(&mut v).menu.unwrap();
            if menu.rows.iter().any(|(b, _, c)| c.kind.label == label && menu.bounds.contains(&b.center())) { break }
            v.simulate_keystrokes("down");
            draw(&mut v);
        }
        let row = layout(&mut v).menu.unwrap().rows.iter().find(|(.., c)| c.kind.label == label).unwrap().0.center();
        v.simulate_click(row, Modifiers::default());
        draw(&mut v);
        type_text(&mut v, &format!("My {label}"));
        if label == "Rattle" {
            assert!(f.view.read_with(&v, |r, _| r.session().state().run_dialog().unwrap().disabled(DialogButton::Ok).is_some()), "a program needs its target");
            f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(DialogCommand::SetField("target", "//:shop".into())), cx));
        }
        assert!(f.view.read_with(&v, |r, _| r.session().state().run_dialog().unwrap().disabled(DialogButton::Ok).is_none()), "{label}");
    }
    let button = layout(&mut v).buttons.iter().find(|(_, b, _)| *b == DialogButton::Ok).unwrap().0.center();
    v.simulate_click(button, Modifiers::default());
    assert_eq!(code_core::run_config::read(&root).unwrap().configurations.iter().map(|c| c.detail()).collect::<Vec<_>>(), ["bazel test //...", "bazel run //:shop", "bazel test //..."]);
}
