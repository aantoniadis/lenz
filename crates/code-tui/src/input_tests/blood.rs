//! A Blood project in the terminal: its tests' controls, their results, and its configurations' forms.
use super::*;
use code_core::session::{DialogButton, DialogCommand};
use std::os::unix::fs::PermissionsExt;

#[test]
fn blood_tests_are_run_and_its_forms_are_offered() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for folder in ["tools", ".lenz"] { std::fs::create_dir_all(root.join(folder)).unwrap() }
    let told = r#"{"choices":[{"name":"shop.adds","refusal":"","observation":{"stop":"Complete","detail":""}},{"name":"shop.fails","refusal":"","observation":{"stop":"Failed","detail":"blood failure: assert failed in shop:shop.fails (cart.blood:7)\n1 != 2\n"}}]}"#;
    let run = format!("[[configuration]]\nname = \"Tests\"\nkind = \"blood-test\"\nenv = {{ PATH = \"{}/tools:/usr/bin:/bin\" }}\n", root.display());
    let blood = format!("#!/bin/sh\ncase \"$*\" in *--json) cat <<'END'\n{told}\nEND\n;; esac\n");
    for (file, text) in [("package.blood", "Package {\n  name: \"shop\"\n}\n"), (".gitignore", "tools\n"), (".lenz/run.toml", &run), ("tools/blood", &blood),
        ("cart.blood", "namespace shop\n\npub fn main() {}\n\ntest \"adds\" { assert 1 == 1 }\ntest \"fails\" {\n  assert 1 == 2\n}\n")] { std::fs::write(root.join(file), text).unwrap() }
    std::fs::set_permissions(root.join("tools/blood"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut a = app(root);
    a.dispatch(Command::OpenRetained(root.join("cart.blood")));
    let drawn = |a: &mut App| {
        let screen = draw_screen(a, 100, 30);
        ["test \"adds\"", "test \"fails\""].map(|text| screen.split(text).next().and_then(|before| before.chars().rev().find(|c| "▶✓✗".contains(*c))))
    };
    settle(&mut a, |a| a.session.state().active().is_some_and(|t| !a.session.state().test_controls(t.id(), 0..100).is_empty()));
    assert_eq!(drawn(&mut a), [Some('▶'), Some('▶')]);
    a.dispatch(Command::Launch { name: "Tests".into(), debug: false });
    settle(&mut a, |a| !a.session.state().test_results().running() && a.session.state().test_results().failures().next().is_some());
    assert_eq!(drawn(&mut a), [Some('✓'), Some('✗')]);

    // Each of its forms opens from the menu by its name, and is complete as it is.
    a.run(CommandId::EditRunConfigurations);
    let choices = a.session.state().run_dialog().unwrap().choices();
    for label in ["Blood", "blood test"] {
        let at = choices.iter().position(|c| c.kind.label == label).unwrap();
        key(&mut a, KeyCode::Insert, KeyModifiers::NONE);
        for _ in 0..at { key(&mut a, KeyCode::Down, KeyModifiers::NONE); }
        let screen = draw_screen(&mut a, 60, 20);
        assert!(screen.contains(label), "in view in a narrow terminal: {screen}");
        key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        a.handle(Event::Paste(format!("My {label}")));
        assert!(a.session.state().run_dialog().unwrap().disabled(DialogButton::Ok).is_none(), "{label}");
    }
    a.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Ok)));
    assert_eq!(code_core::run_config::read(root).unwrap().configurations.iter().map(|c| c.detail()).collect::<Vec<_>>(), ["blood test", "blood run", "blood test"]);
}
