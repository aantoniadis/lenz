//! The *Tools* of the Run/Debug Configurations dialog, through the real mouse and keys.
use super::*;
use crate::run_dialog::RunFocus;
use code_core::session::{DEBUGGER, DialogButton, DialogCommand, ENVIRONMENT, FieldId, RUNNER};
use ratatui::layout::Rect;
use std::os::unix::fs::PermissionsExt;

pub(crate) const JS: &str = "shop · JavaScript, TypeScript";

fn program(path: &Path, answer: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\necho '{answer}'\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Writes a project `shop` with one inside it into the home folder `home`, where nvm has two versions of Node and `bin` has
/// a third one, and settings that find it. The project's folder.
pub(crate) fn shop(home: &Path, providers: &Path) -> PathBuf {
    for (at, version) in [("bin", "v20.1.0"), (".nvm/versions/node/v24.2.0/bin", "v24.2.0"), (".nvm/versions/node/v22.9.0/bin", "v22.9.0")] { program(&home.join(at).join("node"), version); }
    let root = home.join("shop");
    for (file, text) in [("package.json", "{}"), ("web.js", "1\n"), ("web/package.json", "{}"), (".lenz/run.toml", "[[configuration]]\nname = \"Web\"\nkind = \"node\"\nfile = \"web.js\"\n")] {
        std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        std::fs::write(root.join(file), text).unwrap();
    }
    std::fs::create_dir_all(providers.parent().unwrap()).unwrap();
    let server = serde_json::json!({ "executable": "/nonexistent/server", "env": { "PATH": home.join("bin") } });
    std::fs::write(providers, serde_json::json!({ "trusted": [&root], "providers": { "typescript-language-server": server } }).to_string()).unwrap();
    root
}

struct Shop { dir: tempfile::TempDir, home: PathBuf, root: PathBuf }

fn opened() -> (Shop, App) {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let root = shop(&home, &config(dir.path()).providers);
    let mut a = App::with_text_input(config(dir.path()), Some(root.clone()), false);
    a.session.set_home_for_test(home.clone());
    a.dispatch(Command::OpenRetained(root.join("web.js")));
    settle(&mut a, |a| a.session.state().current_source().is_some_and(|d| d.source().ends_with("web.js")));
    // The project's own folder is looked at first, then those inside it.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        a.dispatch(Command::RunDialog(DialogCommand::Open(None)));
        let done = a.session.state().run_dialog().unwrap().tree().iter().any(|r| r.open.is_some());
        a.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Cancel)));
        if done { break }
        assert!(Instant::now() < deadline);
        if let Ok(c) = a.session.completions().try_recv() { a.apply(c); }
    }
    (Shop { dir, home, root }, a)
}

fn press(a: &mut App, code: KeyCode) { key(a, code, KeyModifiers::NONE); }

fn listed(a: &App) -> bool { a.session.state().run_dialog().unwrap().picker.is_some() }

fn looked(a: &mut App) { settle(a, |a| a.session.state().run_dialog().unwrap().picker.as_ref().is_some_and(|p| !p.waiting)); }

fn field(a: &App) -> (String, Option<String>) {
    let f = a.session.state().run_dialog().unwrap().fields().remove(0);
    assert_eq!(f.id, ENVIRONMENT);
    (f.value, f.note)
}

/// The rows of the tree, and the one in use.
fn tree(a: &App) -> (Vec<String>, Option<String>) {
    let d = a.session.state().run_dialog().unwrap();
    let on = d.tree().into_iter().find(|r| r.entry.is_some() && r.entry == d.selected() || r.tool.is_some() && r.tool == d.tool());
    (d.tree().into_iter().map(|r| r.label).collect(), on.map(|r| r.label))
}

/// What is drawn, line by line.
fn lines(a: &mut App, width: u16, height: u16) -> Vec<String> {
    draw_screen(a, width, height).chars().collect::<Vec<_>>().chunks(usize::from(width)).map(|l| l.iter().collect()).collect()
}

/// A click in the middle of `at`.
fn click_in(a: &mut App, at: Rect) { click(a, at.x + at.width / 2, at.y); }

#[test]
fn the_terminal_chooses_the_tools_of_a_project_and_applies_them() {
    let (shop, mut a) = opened();
    let a = &mut a;
    a.run(CommandId::EditRunConfigurations);
    let screen = draw_screen(a, 120, 30);
    assert!(screen.contains(" Tools ") && screen.contains(&format!("▸ {JS}")), "{screen}");
    let row = a.layout.run_dialog.tree.last().unwrap().0;
    click(a, row.x + 8, row.y);
    let screen = draw_screen(a, 120, 30);
    assert!(screen.contains("Node  ") && screen.contains(&format!("Automatic · {}", shop.home.join("bin/node").display())) || screen.contains("Automatic · ~/bin/node"), "{screen}");
    assert_eq!(tree(a).1.as_deref(), Some(JS));
    // A click on its text opens the list; it says that Lenz still looks.
    let at = a.layout.run_dialog.fields[0].0;
    click_in(a, at);
    let screen = draw_screen(a, 120, 30);
    assert!(listed(a) && screen.contains("Looking for installed versions…"), "{screen}");
    looked(a);
    let screen = lines(a, 120, 30);
    assert!(!screen.concat().contains("Looking for") && screen.concat().contains("Choose a program…"), "{screen:#?}");
    let line = screen.iter().find(|l| l.contains("22.9.0")).unwrap().trim_end_matches(['│', ' ']);
    assert!(line.ends_with("nvm"), "where it comes from, at the right: {line}");
    let row = a.layout.run_dialog.picker_rows[1].0;
    click_in(a, row);
    assert_eq!((field(a).0.as_str(), listed(a)), ("24.2.0 · nvm", false));
    let screen = draw_screen(a, 120, 30);
    assert!(screen.contains("shop · JavaScript, TypeScri… •"), "the mark stays: {screen}");
    let ok = a.layout.run_dialog.buttons.iter().find(|(_, b)| *b == DialogButton::Ok).unwrap().0;
    click_in(a, ok);
    assert!(a.modal.is_none());
    let settings: serde_json::Value = serde_json::from_slice(&std::fs::read(config(shop.dir.path()).providers).unwrap()).unwrap();
    assert_eq!(settings["tools"], serde_json::json!({ shop.root.to_str().unwrap(): { "javascript": { "environment": shop.home.join(".nvm/versions/node/v24.2.0") } } }));
}

#[test]
fn the_terminal_unfolds_inner_projects_of_the_tools_by_click_and_by_key() {
    let (_shop, mut a) = opened();
    let a = &mut a;
    a.run(CommandId::EditRunConfigurations);
    for (rows, mark) in [(5, "▾"), (4, "▸")] {
        draw(a, 120, 30);
        let g = &a.layout.run_dialog;
        assert_eq!(g.chevrons.len(), 1);
        let at = g.chevrons[0].0;
        click_in(a, at);
        let screen = lines(a, 120, 30);
        assert_eq!((tree(a).0.len(), tree(a).1.as_deref()), (rows, Some("Web")), "whatever is in use");
        assert!(screen.concat().contains(&format!("{mark} {JS}")), "{screen:#?}");
        let at = |text: &str| screen.iter().find_map(|l| l.find(text).map(|at| l[..at].chars().count()));
        assert_eq!(at(" web ").map(|at| at + 1), at("shop · J").filter(|_| rows == 5).map(|at| at + 2), "an inner project stands two columns further in");
    }
    for (code, on, rows) in [(KeyCode::Right, "Web", 4), (KeyCode::Down, JS, 4), (KeyCode::Right, JS, 5), (KeyCode::Down, "web", 5), (KeyCode::Down, "web", 5), (KeyCode::Left, JS, 5), (KeyCode::Left, JS, 4), (KeyCode::Delete, JS, 4), (KeyCode::Up, "Web", 4)] {
        press(a, code);
        assert_eq!((tree(a).1.as_deref(), tree(a).0.len()), (Some(on), rows), "after {code:?}");
    }
}

#[test]
fn a_listed_field_of_the_tools_opens_by_click_and_keys_and_takes_no_text() {
    let (_shop, mut a) = opened();
    let a = &mut a;
    a.run(CommandId::ChooseTools);
    let before = field(a);
    for (code, modifiers) in [(KeyCode::Enter, KeyModifiers::NONE), (KeyCode::Char(' '), KeyModifiers::NONE), (KeyCode::Down, KeyModifiers::ALT), (KeyCode::F(4), KeyModifiers::NONE)] {
        key(a, code, modifiers);
        assert!(listed(a), "{code:?} opens it");
        press(a, KeyCode::Esc);
        assert!(!listed(a) && a.modal.is_some(), "Escape closes the list and not the dialog");
    }
    a.handle(Event::Paste("x".into()));
    for code in [KeyCode::Char('x'), KeyCode::Backspace, KeyCode::Delete] { press(a, code); }
    assert_eq!((field(a), listed(a)), (before, false));
    draw(a, 120, 30);
    let (text, _, choice) = a.layout.run_dialog.fields[0];
    for at in [choice.unwrap(), text] {
        for open in [true, false] {
            click_in(a, at);
            assert_eq!(listed(a), open);
            draw(a, 120, 30);
        }
    }
    // Enter is OK from the tree.
    key(a, KeyCode::BackTab, KeyModifiers::SHIFT);
    press(a, KeyCode::Enter);
    assert!(a.modal.is_none());
}

#[test]
fn a_program_is_typed_into_the_list_of_the_tools() {
    let (shop, mut a) = opened();
    let a = &mut a;
    let node = shop.home.join("opt/node24");
    program(&node.join("bin/node"), "v24.9.0");
    a.run(CommandId::ChooseTools);
    press(a, KeyCode::Enter);
    looked(a);
    for code in [KeyCode::PageDown, KeyCode::Enter] { press(a, code); }
    let screen = draw_screen(a, 120, 30);
    assert!(screen.contains("Type the path of node or of its folder"), "{screen}");
    press(a, KeyCode::Enter);
    assert!(listed(a), "there is no program yet");
    a.handle(Event::Paste(node.to_str().unwrap().trim_start_matches('/').into()));
    press(a, KeyCode::Enter);
    assert!(!listed(a) && field(a).0.contains("opt/node24"), "{:?}", field(a));
}

#[test]
fn the_tools_fit_a_narrow_and_a_low_terminal() {
    let (shop, mut a) = opened();
    let a = &mut a;
    a.run(CommandId::ChooseTools);
    press(a, KeyCode::Enter);
    looked(a);
    for code in [KeyCode::Down, KeyCode::Enter] { press(a, code); }
    std::fs::remove_dir_all(shop.home.join(".nvm")).unwrap();
    key(a, KeyCode::Char('a'), KeyModifiers::ALT);
    press(a, KeyCode::Esc);
    a.run(CommandId::ChooseTools);
    // A choice whose version was removed since says so, below its field.
    let why = "Node 24.2.0 (nvm) is gone";
    assert_eq!(field(a).1.as_deref(), Some(why));
    for (width, height) in [(120, 30), (60, 24), (40, 24), (120, 10)] {
        let screen = lines(a, width, height);
        let field = a.layout.run_dialog.fields[0].0;
        let below: String = screen.iter().skip(usize::from(field.y) + 1).take(3).map(|l| l.chars().skip(usize::from(field.x)).collect::<String>().replace('│', " ")).collect();
        assert!(below.split_whitespace().collect::<Vec<_>>().join(" ").starts_with(why), "{width}×{height}: {below:?}\n{screen:#?}");
        press(a, KeyCode::Enter);
        let screen = draw_screen(a, width, height);
        assert!(listed(a) && a.layout.run_dialog.picker.is_some_and(|r| r.right() <= width && r.bottom() <= height) && screen.contains("Automatic"), "{screen}");
        assert!(!a.layout.run_dialog.picker_rows.is_empty(), "{screen}");
        press(a, KeyCode::Esc);
    }
    for (width, height) in [(20, 6), (8, 3), (1, 1)] { draw(a, width, height); }
}

#[test]
fn a_project_without_configurations_says_how_to_add_one_beside_its_tools() {
    let (_shop, mut a) = opened();
    let a = &mut a;
    a.dispatch(Command::RunDialog(DialogCommand::Open(None)));
    assert!(!draw_screen(a, 120, 30).contains("No configurations yet"));
    let web = a.layout.run_dialog.tree[1].0;
    click_in(a, web);
    press(a, KeyCode::Delete);
    assert_eq!(tree(a).0, ["Tools", JS]);
    let screen = lines(a, 120, 30);
    let at = |text: &str| screen.iter().position(|l| l.contains(text)).unwrap_or_else(|| panic!("no {text}: {screen:#?}"));
    assert_eq!(at("No configurations yet: Insert"), at(JS) + 2);
    for (width, height) in [(120, 9), (30, 8), (1, 1)] { draw(a, width, height); }
}

#[test]
fn the_run_menu_and_the_command_list_open_the_tools() {
    let (_shop, mut a) = opened();
    let a = &mut a;
    press(a, KeyCode::F(10));
    let at = crate::app::tests::action_at(a, CommandId::ChooseTools).expect("in the menu");
    for _ in 0..at { press(a, KeyCode::Down); }
    press(a, KeyCode::Enter);
    assert_eq!(tree(a).1.as_deref(), Some(JS));
    let screen = draw_screen(a, 120, 30);
    assert!(screen.contains("Automatic · "), "{screen}");
    press(a, KeyCode::Esc);
    a.dispatch(Command::RunDialog(DialogCommand::Open(None)));
    assert_eq!(tree(a).1.as_deref(), Some("Web"));
}

/// Opens the *Tools* of the project, which now runs Vitest.
fn open_with_vitest(shop: &Shop, a: &mut App) {
    std::fs::write(shop.root.join("package.json"), r#"{"devDependencies": {"vitest": "5"}}"#).unwrap();
    a.run(CommandId::ChooseTools);
}

fn focus(a: &App) -> RunFocus {
    match a.modal.as_ref().map(|m| &m.kind) { Some(Prompt::RunDialog { focus, .. }) => *focus, _ => panic!("the dialog is closed") }
}

/// The labels and texts of the fields.
fn fields(a: &App) -> Vec<(&'static str, String)> {
    a.session.state().run_dialog().unwrap().fields().into_iter().map(|f| (f.label, f.value)).collect()
}

/// The field whose list is open, and its labels.
fn list(a: &App) -> (FieldId, Vec<String>) {
    let p = a.session.state().run_dialog().unwrap().picker.as_ref().expect("the list");
    (p.field, p.shown().into_iter().map(|o| o.label).collect())
}

fn write(a: &mut App, text: &str) { for c in text.chars() { press(a, KeyCode::Char(c)); } }

fn tools(shop: &Shop) -> serde_json::Value {
    serde_json::from_slice::<serde_json::Value>(&std::fs::read(config(shop.dir.path()).providers).unwrap()).unwrap()["tools"].clone()
}

#[test]
fn the_terminal_chooses_a_runner_and_types_its_beginning() {
    let (shop, mut a) = opened();
    let a = &mut a;
    open_with_vitest(&shop, a);
    let screen = lines(a, 120, 30);
    let row = |text: &str| screen.iter().find(|l| l.contains(text)).unwrap_or_else(|| panic!("no {text}: {screen:#?}")).clone();
    assert!(row("Test runner").contains("Automatic · Vitest"), "{screen:#?}");
    assert!(row("Vitest starts with").replace("Vitest starts with", "").contains("vitest"), "greyed: {screen:#?}");
    // A runner by the mouse.
    let at = a.layout.run_dialog.fields[1].0;
    click_in(a, at);
    draw(a, 120, 30);
    assert_eq!(list(a), (RUNNER, ["Automatic", "Vitest", "Jest", "Node tests", "Bun tests"].map(str::to_owned).to_vec()));
    let jest = a.layout.run_dialog.picker_rows[2].0;
    click_in(a, jest);
    assert_eq!(fields(a)[1..], [("Test runner", "Jest".to_owned()), ("Jest starts with", String::new())]);
    // Its beginning by the keys, and round the form.
    for on in [RunFocus::Field("jest"), RunFocus::Tree, RunFocus::Field(ENVIRONMENT), RunFocus::Field(RUNNER), RunFocus::Field("jest")] {
        press(a, KeyCode::Tab);
        assert_eq!(focus(a), on);
    }
    write(a, "pnpm jest ");
    assert_eq!(fields(a)[2], ("Jest starts with", "pnpm jest ".to_owned()));
    key(a, KeyCode::Char('a'), KeyModifiers::ALT);
    assert_eq!(tools(&shop), serde_json::json!({ shop.root.to_str().unwrap(): { "javascript": { "runner": "jest", "starts_with": { "jest": "pnpm jest" } } } }));
    // The keys are still there, after what is left of the text.
    write(a, "!");
    let screen = lines(a, 120, 30);
    assert!(focus(a) == RunFocus::Field("jest") && screen.iter().any(|l| l.contains("pnpm jest! ")), "{screen:#?}");
    // The text can be clicked into.
    press(a, KeyCode::BackTab);
    let at = a.layout.run_dialog.fields[2].0;
    click(a, at.x, at.y);
    write(a, "x");
    assert_eq!((focus(a), fields(a).remove(2).1.as_str()), (RunFocus::Field("jest"), "xpnpm jest!"));
}

#[test]
fn enter_and_space_open_the_list_of_the_field_in_use() {
    let (shop, mut a) = opened();
    let a = &mut a;
    open_with_vitest(&shop, a);
    for id in [ENVIRONMENT, RUNNER] {
        for (code, modifiers) in [(KeyCode::Enter, KeyModifiers::NONE), (KeyCode::Char(' '), KeyModifiers::NONE), (KeyCode::Down, KeyModifiers::ALT), (KeyCode::F(4), KeyModifiers::NONE)] {
            key(a, code, modifiers);
            assert_eq!(list(a).0, id, "{code:?}");
            press(a, KeyCode::Esc);
        }
        press(a, KeyCode::Tab);
    }
    // The beginning has no list: Space is a blank, Enter is OK.
    press(a, KeyCode::F(4));
    write(a, " x");
    assert_eq!((listed(a), fields(a).remove(2).1.as_str()), (false, " x"));
    press(a, KeyCode::Enter);
    assert!(a.modal.is_none());
}

#[test]
fn a_beginning_takes_blanks_quotes_and_paste_in_the_terminal() {
    let (shop, mut a) = opened();
    let a = &mut a;
    open_with_vitest(&shop, a);
    for _ in 0..2 { press(a, KeyCode::Tab); }
    write(a, "npx 'my vitest");
    // It is not saved so, and says why.
    key(a, KeyCode::Char('a'), KeyModifiers::ALT);
    let screen = draw_screen(a, 120, 30);
    assert!(screen.contains("A quote is not closed") && tools(&shop).is_null(), "{screen}");
    write(a, "'");
    assert_eq!(fields(a)[2].1, "npx 'my vitest'");
    key(a, KeyCode::Char('a'), KeyModifiers::CONTROL);
    a.handle(Event::Paste("pnpm vitest\nsecond line".into()));
    assert_eq!(fields(a)[2].1, "pnpm vitest", "one line");
    key(a, KeyCode::Char('a'), KeyModifiers::CONTROL);
    press(a, KeyCode::Backspace);
    assert_eq!(fields(a)[2].1, "");
}

#[test]
fn three_fields_fit_a_narrow_and_a_low_terminal() {
    let (shop, mut a) = opened();
    let a = &mut a;
    // The version chosen is gone, which its field says on rows of its own.
    choose(&shop, a);
    open_with_vitest(&shop, a);
    assert_eq!(field(a).1.as_deref(), Some("Node 24.2.0 (nvm) is gone"));
    for (width, height) in [(120, 30), (60, 24), (40, 24)] {
        let screen = lines(a, width, height);
        let at = |text: &str| screen.iter().position(|l| l.contains(text)).unwrap_or_else(|| panic!("no {text} in {width}×{height}: {screen:#?}"));
        assert!(at("24.2.0 · nvm") < at("is gone") && at("is gone") < at("Automatic · "), "{screen:#?}");
        let rows: Vec<u16> = a.layout.run_dialog.fields.iter().map(|(r, ..)| r.y).collect();
        assert!(rows.len() == 3 && rows.is_sorted() && rows[1] > at("is gone") as u16 && rows[2] == rows[1] + 1, "{rows:?}: {screen:#?}");
        assert!(a.layout.run_dialog.fields.iter().all(|(r, ..)| r.width >= 12 && r.right() <= width), "{screen:#?}");
    }
    // Where not all fit, the one in use does.
    for (width, height) in [(120, 10), (60, 10), (40, 10)] {
        for _ in 0..4 {
            press(a, KeyCode::Tab);
            let screen = draw_screen(a, width, height);
            if let RunFocus::Field(id) = focus(a) { assert!(a.layout.run_dialog.fields.iter().any(|(_, f, _)| *f == id), "{id} in {width}×{height}: {screen}"); }
        }
    }
    for (width, height) in [(20, 6), (8, 3), (1, 1)] { draw(a, width, height); }
}

/// Chooses a version of Node that is gone afterwards.
fn choose(shop: &Shop, a: &mut App) {
    a.run(CommandId::ChooseTools);
    press(a, KeyCode::Enter);
    looked(a);
    for code in [KeyCode::Down, KeyCode::Enter] { press(a, code); }
    std::fs::remove_dir_all(shop.home.join(".nvm")).unwrap();
    key(a, KeyCode::Char('a'), KeyModifiers::ALT);
    press(a, KeyCode::Esc);
}

/// C has no version to choose, and on Linux a debugger.
#[cfg(target_os = "linux")]
#[test]
fn the_terminal_chooses_the_debugger_of_a_language() {
    let (shop, mut a) = opened();
    let a = &mut a;
    std::fs::write(shop.root.join("tool.c"), "int main(void) { return 0; }\n").unwrap();
    a.dispatch(Command::OpenRetained(shop.root.join("tool.c")));
    settle(a, |a| a.session.state().current_source().is_some_and(|d| d.source().ends_with("tool.c")));
    a.run(CommandId::ChooseTools);
    let screen = lines(a, 120, 30);
    assert!(screen.iter().any(|l| l.contains("Debugger") && l.contains("Automatic · LLDB")), "{screen:#?}");
    assert_eq!(fields(a), [("Debugger", "Automatic · LLDB".to_owned())]);
    press(a, KeyCode::F(4));
    assert_eq!(list(a), (DEBUGGER, ["Automatic", "LLDB", "GDB"].map(str::to_owned).to_vec()));
    for _ in 0..2 { press(a, KeyCode::Down); }
    press(a, KeyCode::Enter);
    key(a, KeyCode::Char('a'), KeyModifiers::ALT);
    assert_eq!(fields(a), [("Debugger", "GDB".to_owned())]);
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(config(shop.dir.path()).providers).unwrap()).unwrap();
    assert_eq!(saved["providers"]["cpp"], serde_json::json!({ "debugger_name": "gdb" }));
}
