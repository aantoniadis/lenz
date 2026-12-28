//! A Rattle project in the terminal: its tests' controls, their results, and its configurations' forms.
use super::*;
use code_core::session::{DialogButton, DialogCommand};
use std::os::unix::fs::PermissionsExt;

#[test]
fn rattle_tests_are_run_and_its_forms_are_offered() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for folder in ["tools", ".lenz", "src"] { std::fs::create_dir_all(root.join(folder)).unwrap() }
    let told = "==================== Test output for //:shop_test:\nok      shop::adds\nFAILED  shop::fails: panicked\n1 passed, 1 failed\n================================================================================\n//:shop_test  FAILED in 0.1s\n";
    let run = format!("[[configuration]]\nname = \"Tests\"\nkind = \"rattle-test\"\nenv = {{ PATH = \"{}/tools:/usr/bin:/bin\" }}\n", root.display());
    let build = "rattle_binary(name = \"shop\")\nrattle_test(name = \"shop_test\", crate = \":shop\")\n";
    for (file, text) in [("MODULE.bazel", ""), ("BUILD.bazel", build), (".gitignore", "tools\n"), (".lenz/run.toml", &run), ("told", told), ("tools/bazel", "#!/bin/sh\ncat told\n"),
        ("src/main.rt", "fn main() {}\n\n#[test]\nfn adds() {}\n#[test]\nfn fails()\n    panics_only_if { ⊤ }\n{\n    panic!()\n}\n")] { std::fs::write(root.join(file), text).unwrap() }
    std::fs::set_permissions(root.join("tools/bazel"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut a = app(root);
    a.dispatch(Command::OpenRetained(root.join("src/main.rt")));
    let drawn = |a: &mut App| {
        let screen = draw_screen(a, 100, 30);
        ["fn adds", "fn fails"].map(|text| screen.split(text).next().and_then(|before| before.chars().rev().find(|c| "▶✓✗".contains(*c))))
    };
    settle(&mut a, |a| a.session.state().active().is_some_and(|t| !a.session.state().test_controls(t.id(), 0..100).is_empty()));
    assert_eq!(drawn(&mut a), [Some('▶'), Some('▶')]);
    a.dispatch(Command::Launch { name: "Tests".into(), debug: false });
    settle(&mut a, |a| !a.session.state().test_results().running() && a.session.state().test_results().failures().next().is_some());
    assert_eq!(drawn(&mut a), [Some('✓'), Some('✗')]);

    // Each of its forms opens from the menu by its name, and says what it needs.
    a.run(CommandId::EditRunConfigurations);
    let choices = a.session.state().run_dialog().unwrap().choices();
    for label in ["Rattle", "Rattle tests"] {
        let at = choices.iter().position(|c| c.kind.label == label).unwrap();
        key(&mut a, KeyCode::Insert, KeyModifiers::NONE);
        for _ in 0..at { key(&mut a, KeyCode::Down, KeyModifiers::NONE); }
        let screen = draw_screen(&mut a, 60, 20);
        assert!(screen.contains(label), "in view in a narrow terminal: {screen}");
        key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        a.handle(Event::Paste(format!("My {label}")));
        if label == "Rattle" {
            assert!(a.session.state().run_dialog().unwrap().disabled(DialogButton::Ok).is_some(), "a program needs its target");
            a.dispatch(Command::RunDialog(DialogCommand::SetField("target", "//:shop".into())));
        }
        assert!(a.session.state().run_dialog().unwrap().disabled(DialogButton::Ok).is_none(), "{label}");
    }
    a.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Ok)));
    assert_eq!(code_core::run_config::read(root).unwrap().configurations.iter().map(|c| c.detail()).collect::<Vec<_>>(), ["bazel test //...", "bazel run //:shop", "bazel test //..."]);
}
