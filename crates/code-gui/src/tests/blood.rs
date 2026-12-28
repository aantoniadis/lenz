//! A Blood project in the window: its tests' controls, their results, and its configurations' forms.
use super::*;
use code_core::session::{DialogButton, DialogCommand};
use std::os::unix::fs::PermissionsExt;

#[gpui::test]
fn gui_blood_tests_are_run_and_its_forms_are_offered(cx: &mut TestAppContext) {
    let f = fixture(cx, None);
    let root = f.dir.path().join("shop");
    std::fs::create_dir_all(root.join("tools")).unwrap();
    std::fs::create_dir_all(root.join(".lenz")).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    let told = r#"{"choices":[{"name":"shop.adds","refusal":"","observation":{"stop":"Complete","detail":""}},{"name":"shop.fails","refusal":"","observation":{"stop":"Failed","detail":"blood failure: assert failed in shop:shop.fails (cart.blood:7)\n1 != 2\n"}}]}"#;
    let run = format!("[[configuration]]\nname = \"Tests\"\nkind = \"blood-test\"\nenv = {{ PATH = \"{}/tools:/usr/bin:/bin\" }}\n", root.display());
    let blood = format!("#!/bin/sh\ncase \"$*\" in *--json) cat <<'END'\n{told}\nEND\n;; esac\n");
    for (file, text) in [("package.blood", "Package {\n  name: \"shop\"\n}\n"), (".gitignore", "tools\n"), (".lenz/run.toml", &run), ("tools/blood", &blood),
        ("cart.blood", "namespace shop\n\npub fn main() {}\n\ntest \"adds\" { assert 1 == 1 }\ntest \"fails\" {\n  assert 1 == 2\n}\n")] { std::fs::write(root.join(file), text).unwrap() }
    std::fs::set_permissions(root.join("tools/blood"), std::fs::Permissions::from_mode(0o755)).unwrap();
    f.view.update(cx, |v, cx| v.open_root(root.clone(), cx));
    settle(cx, &f, scanned);
    f.view.update(cx, |v, cx| v.open(root.join("cart.blood"), cx));
    settle(cx, &f, |v| active_is("cart.blood")(v) && v.session().state().highlights().is_some());
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(900.0)));
    draw(&mut v);
    let glyphs = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.run_controls().iter().map(|&(_, line, glyph, _)| (line, glyph)).collect::<Vec<_>>());
    assert_eq!(glyphs(&mut v), [(4, '▶'), (5, '▶')]);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Launch { name: "Tests".into(), debug: false }, cx));
    settle(cx, &f, |r| !r.session().state().test_results().running() && r.session().state().test_results().failures().next().is_some());
    let mut v = visual(cx, &f);
    draw(&mut v);
    assert_eq!(glyphs(&mut v), [(4, '✓'), (5, '✗')]);

    // Each of its forms opens from the menu by its name, and is complete as it is.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(DialogCommand::Open(None)), cx));
    draw(&mut v);
    let layout = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.run_dialog_layout().expect("drawn"));
    for label in ["Blood", "blood test"] {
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
        assert!(f.view.read_with(&v, |r, _| r.session().state().run_dialog().unwrap().disabled(DialogButton::Ok).is_none()), "{label}");
    }
    let button = layout(&mut v).buttons.iter().find(|(_, b, _)| *b == DialogButton::Ok).unwrap().0.center();
    v.simulate_click(button, Modifiers::default());
    assert_eq!(code_core::run_config::read(&root).unwrap().configurations.iter().map(|c| c.detail()).collect::<Vec<_>>(), ["blood test", "blood run", "blood test"]);
}
