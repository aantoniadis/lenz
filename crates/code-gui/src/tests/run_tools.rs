//! The *Tools* of the Run/Debug Configurations dialog, through real clicks and keys.
use super::*;
use crate::run_dialog::{RunDialogLayout, RunFocus};
use code_core::session::{DEBUGGER, DialogButton, DialogCommand, ENVIRONMENT, FieldId, RUNNER};
use std::os::unix::fs::PermissionsExt;

const JS: &str = "shop · JavaScript, TypeScript";
const FILES: [(&str, &str); 4] = [("package.json", "{}"), ("web.js", "1\n"), ("web/package.json", "{}"), (".lenz/run.toml", "[[configuration]]\nname = \"Web\"\nkind = \"node\"\nfile = \"web.js\"\n")];

struct Shop { f: Fixture, root: PathBuf, home: PathBuf, _bin: tempfile::TempDir }

fn program(path: &Path, answer: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\necho '{answer}'\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A trusted project `shop` with one inside it, in a home folder where nvm has two versions of Node; the `PATH` has a third.
fn shop(cx: &mut TestAppContext) -> (Shop, VisualTestContext) {
    let bin = tempfile::tempdir().unwrap();
    program(&bin.path().join("node"), "v20.1.0");
    let f = fixture_providers(cx, None, &[("typescript-language-server", Path::new("/nonexistent/server"), bin.path().to_str(), None)]);
    let home = std::fs::canonicalize(f.dir.path()).unwrap();
    for version in ["v24.2.0", "v22.9.0"] { program(&home.join(".nvm/versions/node").join(version).join("bin/node"), version); }
    let root = home.join("shop");
    for (file, text) in FILES {
        std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        std::fs::write(root.join(file), text).unwrap();
    }
    f.view.update(cx, |r, cx| { r.session_mut_for_tests().set_home_for_test(home.clone()); r.open_root(root.clone(), cx) });
    settle(cx, &f, scanned);
    f.view.update(cx, |r, cx| r.open(root.join("web.js"), cx));
    settle(cx, &f, active_is("web.js"));
    // The project's own folder is looked at first, then those inside it.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !f.view.update(cx, |r, cx| {
        r.poll(cx);
        r.dispatch(Command::RunDialog(DialogCommand::Open(None)), cx);
        let done = r.session().state().run_dialog().unwrap().tree().iter().any(|r| r.open.is_some());
        r.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Cancel)), cx);
        done
    }) {
        assert!(std::time::Instant::now() < deadline);
        cx.run_until_parked();
    }
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(700.0)));
    draw(&mut v);
    (Shop { f, root, home, _bin: bin }, v)
}

impl Shop {
    fn open(&self, v: &mut VisualTestContext) { self.f.view.update_in(v, |r, w, cx| r.run(CommandId::ChooseTools, w, cx)); draw(v); }

    fn layout(&self, v: &VisualTestContext) -> RunDialogLayout { self.f.view.read_with(v, |r, _| r.run_dialog_layout().expect("drawn")) }

    fn open_list(&self, v: &VisualTestContext) -> bool { self.f.view.read_with(v, |r, _| r.session().state().run_dialog().unwrap().picker.is_some()) }

    /// Waits until the versions are listed.
    fn looked(&self, cx: &mut TestAppContext, v: &mut VisualTestContext) {
        settle(cx, &self.f, |r| r.session().state().run_dialog().unwrap().picker.as_ref().is_some_and(|p| !p.waiting));
        draw(v);
    }

    fn click(&self, v: &mut VisualTestContext, at: Bounds<Pixels>) { v.simulate_click(at.center(), Modifiers::default()); draw(v); }

    fn field(&self, v: &VisualTestContext) -> (String, Option<String>) {
        self.f.view.read_with(v, |r, _| { let f = r.session().state().run_dialog().unwrap().fields().remove(0); assert_eq!(f.id, ENVIRONMENT); (f.value, f.note) })
    }

    /// The rows drawn, and the one in use.
    fn tree(&self, v: &VisualTestContext) -> (Vec<String>, Option<String>) {
        let l = self.layout(v);
        (l.tree.iter().map(|(_, r, _)| r.label.clone()).collect(), l.tree.iter().find(|(.., on)| *on).map(|(_, r, _)| r.label.clone()))
    }

    /// The labels and texts of the fields drawn.
    fn fields(&self, v: &VisualTestContext) -> Vec<(&'static str, String)> {
        self.layout(v).fields.into_iter().map(|f| (f.view.label, f.view.value)).collect()
    }

    fn focus(&self, v: &VisualTestContext) -> RunFocus {
        self.f.view.read_with(v, |r, _| match &r.modal { Some(Modal::RunDialog { focus, .. }) => *focus, _ => panic!("the dialog is closed") })
    }

    /// The labels of the open list, and the field it is under.
    fn list(&self, v: &VisualTestContext) -> (FieldId, Vec<String>) {
        let labels = self.layout(v).picker.expect("the list").rows.into_iter().map(|(.., o)| o.label).collect();
        (self.f.view.read_with(v, |r, _| r.session().state().run_dialog().unwrap().picker.as_ref().unwrap().field), labels)
    }

    fn press(&self, v: &mut VisualTestContext, button: DialogButton) {
        let at = self.layout(v).buttons.iter().find(|(_, b, _)| *b == button).unwrap().0;
        self.click(v, at);
    }

    /// The *Tools* of the project, which now runs Vitest.
    fn open_with_vitest(&self, v: &mut VisualTestContext) {
        std::fs::write(self.root.join("package.json"), r#"{"devDependencies": {"vitest": "5"}}"#).unwrap();
        self.open(v);
    }

    fn tools(&self) -> serde_json::Value {
        let settings: serde_json::Value = serde_json::from_slice(&std::fs::read(self.f.dir.path().join("config/lenz-code/providers.json")).unwrap()).unwrap();
        settings["tools"].clone()
    }
}

#[gpui::test]
fn gui_the_tools_of_a_project_are_chosen_and_applied(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    let v = &mut v;
    shop.f.view.update(v, |r, cx| r.dispatch(Command::RunDialog(DialogCommand::Open(None)), cx));
    draw(v);
    let l = shop.layout(v);
    assert_eq!(shop.tree(v), ((["Node", "Web", "Tools", JS].map(str::to_owned)).to_vec(), Some("Web".into())));
    shop.click(v, l.tree.last().unwrap().0);
    let l = shop.layout(v);
    assert_eq!((shop.tree(v).1.as_deref(), l.fields.len(), l.fields[0].view.label), (Some(JS), 2, "Node"));
    // A click on its text opens the list; it says that Lenz still looks, below what is known.
    shop.click(v, l.fields[0].field);
    let list = shop.layout(v).picker.unwrap();
    let waiting = list.waiting.expect("still looking");
    assert!(waiting.top() >= list.rows.last().unwrap().0.bottom() && waiting.bottom() <= list.bounds.bottom());
    shop.looked(cx, v);
    let list = shop.layout(v).picker.unwrap();
    assert!(list.waiting.is_none());
    assert_eq!(list.rows.iter().map(|(.., o)| (o.label.as_str(), o.note.as_str())).collect::<Vec<_>>()[1..], [("24.2.0", "nvm"), ("22.9.0", "nvm"), ("Choose a program…", "")]);
    shop.click(v, list.rows[1].0);
    assert_eq!((shop.field(v).0.as_str(), shop.open_list(v)), ("24.2.0 · nvm", false));
    assert!(shop.layout(v).tree.last().unwrap().1.changed && shop.tools().is_null());
    let ok = shop.layout(v).buttons.iter().find(|(_, b, _)| *b == DialogButton::Ok).unwrap().0;
    shop.click(v, ok);
    assert!(shop.f.view.read_with(v, |r, _| r.modal.is_none()));
    assert_eq!(shop.tools(), serde_json::json!({ shop.root.to_str().unwrap(): { "javascript": { "environment": shop.home.join(".nvm/versions/node/v24.2.0") } } }));
}

#[gpui::test]
fn gui_a_project_without_configurations_says_how_to_add_one_beside_its_tools(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    let v = &mut v;
    shop.f.view.update(v, |r, cx| r.dispatch(Command::RunDialog(DialogCommand::Open(None)), cx));
    draw(v);
    let l = shop.layout(v);
    assert!(l.none.is_none());
    shop.click(v, l.tools[1].0);
    let l = shop.layout(v);
    assert_eq!(shop.tree(v).0, ["Tools", JS]);
    let last = l.tree.last().unwrap().0;
    assert!(l.none.is_some_and(|at| at.top() >= last.bottom() && at.left() == last.left()));
}

#[gpui::test]
fn gui_inner_projects_unfold_by_click_and_by_key(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    let v = &mut v;
    shop.f.view.update(v, |r, cx| r.dispatch(Command::RunDialog(DialogCommand::Open(None)), cx));
    draw(v);
    let chevron = |v: &VisualTestContext| { let l = shop.layout(v); assert_eq!(l.chevrons.len(), 1); l.chevrons[0].0 };
    // The chevron folds, whatever is in use.
    let at = chevron(v);
    shop.click(v, at);
    assert_eq!(shop.tree(v), ((["Node", "Web", "Tools", JS, "web"].map(str::to_owned)).to_vec(), Some("Web".into())));
    let l = shop.layout(v);
    let icon = |i: usize| l.tree[i].0.left() + px(RunDialogLayout::icon_x(&l.tree[i].1));
    assert!(l.chevrons[0].0.right() <= icon(3) && icon(3) < icon(4), "an inner project stands further in");
    let at = chevron(v);
    shop.click(v, at);
    assert_eq!(shop.tree(v).0.len(), 4);
    // The arrows, through both parts of the tree.
    let web = shop.layout(v).tree[1].0;
    shop.click(v, web);
    for (key, on, rows) in [("right", "Web", 4), ("down", JS, 4), ("right", JS, 5), ("down", "web", 5), ("down", "web", 5), ("right", "web", 5), ("left", JS, 5), ("left", JS, 4), ("down", JS, 4), ("up", "Web", 4)] {
        v.simulate_keystrokes(key);
        draw(v);
        let (all, selected) = shop.tree(v);
        assert_eq!((selected.as_deref(), all.len()), (Some(on), rows), "after {key}");
    }
    // Nothing of a project is removed.
    v.simulate_keystrokes("down delete");
    draw(v);
    assert_eq!(shop.tree(v).0.len(), 4);
}

#[gpui::test]
fn gui_a_listed_field_opens_by_click_enter_space_and_alt_down_and_takes_no_text(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    let v = &mut v;
    shop.open(v);
    assert_eq!(shop.f.view.read_with(v, |r, _| r.modal.as_ref().and_then(|m| match m { Modal::RunDialog { focus, .. } => Some(*focus), _ => None })), Some(RunFocus::Field(ENVIRONMENT)));
    let before = shop.field(v);
    for key in ["enter", "space", "alt-down"] {
        v.simulate_keystrokes(key);
        draw(v);
        assert!(shop.open_list(v), "{key} opens it");
        v.simulate_keystrokes("escape");
        draw(v);
        assert!(!shop.open_list(v), "Escape closes the list and not the dialog");
    }
    v.simulate_input("x");
    v.simulate_keystrokes("backspace delete ctrl-a ctrl-x");
    assert_eq!((shop.field(v), shop.open_list(v)), (before, false));
    assert!(shop.f.view.read_with(v, |r, _| r.popup_field().is_none()), "no caret");
    // Its ▾ and its text; a second click closes it.
    let slot = shop.layout(v).fields.remove(0);
    for at in [slot.choice.unwrap(), slot.field] {
        shop.click(v, at);
        assert!(shop.open_list(v));
        shop.click(v, at);
        assert!(!shop.open_list(v));
    }
    // Enter is OK from the tree.
    v.simulate_keystrokes("shift-tab enter");
    draw(v);
    assert!(shop.f.view.read_with(v, |r, _| r.modal.is_none()));
}

#[gpui::test]
fn gui_a_program_is_typed_into_the_list(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    let v = &mut v;
    let node = shop.home.join("opt/node24");
    program(&node.join("bin/node"), "v24.9.0");
    shop.open(v);
    v.simulate_keystrokes("enter");
    shop.looked(cx, v);
    v.simulate_keystrokes("pagedown enter");
    draw(v);
    let labels = |v: &VisualTestContext| shop.layout(v).picker.unwrap().rows.into_iter().map(|(.., o)| o.label).collect::<Vec<_>>();
    assert_eq!(labels(v), ["Type the path of node or of its folder"]);
    v.simulate_keystrokes("enter");
    assert!(shop.open_list(v), "there is no program yet");
    v.simulate_input(node.to_str().unwrap().trim_start_matches('/'));
    draw(v);
    assert_eq!(labels(v), [format!("Use {}", node.display())]);
    v.simulate_keystrokes("enter");
    draw(v);
    assert!(!shop.open_list(v) && shop.field(v).0.contains("opt/node24"), "{:?}", shop.field(v));
}

#[gpui::test]
fn gui_the_tools_fit_a_narrow_window(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    let v = &mut v;
    shop.open(v);
    v.simulate_keystrokes("enter");
    shop.looked(cx, v);
    v.simulate_keystrokes("down enter");
    std::fs::remove_dir_all(shop.home.join(".nvm")).unwrap();
    // A choice whose version was removed since says so.
    let ok = shop.layout(v).buttons.iter().find(|(_, b, _)| *b == DialogButton::Ok).unwrap().0;
    shop.click(v, ok);
    shop.open(v);
    assert_eq!(shop.field(v), ("24.2.0 · nvm".to_owned(), Some("Node 24.2.0 (nvm) is gone".to_owned())));
    let rests = |v: &VisualTestContext| {
        let l = shop.layout(v);
        let slot = &l.fields[0];
        let (at, lines) = slot.note.clone().expect("the note");
        assert!(at.top() >= slot.field.bottom() && at.left() >= l.bounds.left() && at.right() <= l.bounds.right(), "{at:?} under {:?} in {:?}", slot.field, l.bounds);
        assert!(l.buttons.iter().all(|(b, ..)| at.bottom() <= b.top()));
        assert!(l.tree.iter().all(|(b, ..)| b.right() <= at.left()));
        lines
    };
    assert_eq!(rests(v), ["Node 24.2.0 (nvm) is gone"]);
    for (width, several) in [(300.0, true), (420.0, false)] {
        v.simulate_resize(size(px(width), px(500.0)));
        draw(v);
        let lines = rests(v);
        assert_eq!((lines.concat().as_str(), lines.len() > 1), ("Node 24.2.0 (nvm) is gone", several));
    }
    v.simulate_keystrokes("enter");
    draw(v);
    let l = shop.layout(v);
    assert!(l.picker.is_some_and(|p| l.bounds.contains(&p.bounds.origin) && p.bounds.right() <= l.bounds.right()));
    for (w, h) in [(420.0, 200.0), (160.0, 120.0), (1.0, 1.0)] {
        v.simulate_resize(size(px(w), px(h)));
        draw(v);
    }
}

#[gpui::test]
fn gui_the_run_menu_and_the_command_list_open_the_tools(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    let v = &mut v;
    v.simulate_keystrokes("ctrl-shift-a");
    type_text(v, "Choose Tools");
    settle(cx, &shop.f, |r| r.session().state().navigation().is_some_and(|n| !n.pending && n.rows.first().and_then(|row| row.action()) == Some(CommandId::ChooseTools)));
    v.simulate_keystrokes("enter");
    draw(v);
    assert_eq!(shop.tree(v).1.as_deref(), Some(JS));
    v.simulate_keystrokes("escape");
    v.simulate_resize(size(px(1100.0), px(1400.0)));
    draw(v);
    let menu = shop.f.view.read_with(v, |r, _| r.app_menu_button());
    shop.click(v, menu);
    for label in ["Run", "Choose Tools for This Project"] {
        draw(v);
        let at = shop.f.view.read_with(v, |r, _| {
            let l = r.modal_layout().unwrap();
            let n = l.lines.iter().position(|(_, text, _)| text.starts_with(label)).unwrap_or_else(|| panic!("no {label}"));
            assert!((l.first..l.first + l.visible).contains(&n));
            point(l.bounds.origin.x + px(16.0), l.bounds.origin.y + px(l.body_top + ((n - l.first) as f32 + 0.5) * l.row_h))
        });
        v.simulate_click(at, Modifiers::default());
    }
    draw(v);
    assert_eq!(shop.tree(v).1.as_deref(), Some(JS));
}

#[gpui::test]
fn gui_a_runner_is_chosen_and_its_beginning_typed(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    let v = &mut v;
    shop.open_with_vitest(v);
    let l = shop.layout(v);
    assert_eq!(shop.fields(v)[1..], [("Test runner", "Automatic · Vitest".to_owned()), ("Vitest starts with", String::new())]);
    assert_eq!((l.fields[2].view.placeholder.as_ref(), l.fields[2].choice), ("vitest", None));
    // A runner by the mouse.
    shop.click(v, l.fields[1].field);
    assert_eq!(shop.list(v), (RUNNER, ["Automatic", "Vitest", "Jest", "Node tests", "Bun tests"].map(str::to_owned).to_vec()));
    let jest = shop.layout(v).picker.unwrap().rows[2].0;
    shop.click(v, jest);
    assert_eq!(shop.fields(v)[1..], [("Test runner", "Jest".to_owned()), ("Jest starts with", String::new())]);
    // Its beginning by the keys, and round the form.
    for on in [RunFocus::Field("jest"), RunFocus::Tree, RunFocus::Field(ENVIRONMENT), RunFocus::Field(RUNNER), RunFocus::Field("jest")] {
        v.simulate_keystrokes("tab");
        draw(v);
        assert_eq!(shop.focus(v), on);
    }
    v.simulate_input("pnpm jest ");
    draw(v);
    assert_eq!(shop.fields(v)[2], ("Jest starts with", "pnpm jest ".to_owned()));
    shop.press(v, DialogButton::Apply);
    assert_eq!(shop.tools(), serde_json::json!({ shop.root.to_str().unwrap(): { "javascript": { "runner": "jest", "starts_with": { "jest": "pnpm jest" } } } }));
    // The keys are still there, after what is left of the text.
    v.simulate_input("!");
    draw(v);
    assert_eq!((shop.focus(v), shop.fields(v).remove(2).1.as_str()), (RunFocus::Field("jest"), "pnpm jest!"));
    // The text can be clicked into.
    let at = shop.layout(v).fields[2].field;
    shop.click(v, shop.layout(v).fields[1].choice.unwrap());
    v.simulate_keystrokes("escape");
    v.simulate_click(point(at.left() + px(12.0), at.center().y), Modifiers::default());
    v.simulate_input("x");
    draw(v);
    assert_eq!((shop.focus(v), shop.fields(v).remove(2).1.as_str()), (RunFocus::Field("jest"), "xpnpm jest!"));
}

#[gpui::test]
fn gui_enter_and_space_open_the_list_of_the_field_in_use(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    let v = &mut v;
    shop.open_with_vitest(v);
    for id in [ENVIRONMENT, RUNNER] {
        for key in ["enter", "space", "alt-down"] {
            v.simulate_keystrokes(key);
            draw(v);
            assert_eq!(shop.list(v).0, id, "{key}");
            v.simulate_keystrokes("escape");
            draw(v);
        }
        v.simulate_keystrokes("tab");
    }
    // The beginning has no list: Space is a blank, Enter is OK.
    v.simulate_keystrokes("alt-down space");
    v.simulate_input(" x");
    v.simulate_keystrokes("enter");
    draw(v);
    assert!(shop.f.view.read_with(v, |r, _| r.modal.is_none()));
}

#[gpui::test]
fn gui_a_beginning_takes_blanks_quotes_undo_and_paste(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    let v = &mut v;
    shop.open_with_vitest(v);
    let text = |v: &mut VisualTestContext| { draw(v); let f = shop.layout(v).fields.remove(2).view; (f.value, f.error) };
    v.simulate_keystrokes("tab tab");
    v.simulate_input("npx 'my vitest");
    assert_eq!(text(v), ("npx 'my vitest".to_owned(), Some("A quote is not closed")));
    // It is not saved so, and says why.
    shop.press(v, DialogButton::Apply);
    assert_eq!((shop.f.view.read_with(v, |r, _| r.session().state().run_dialog().unwrap().error.clone()).as_deref(), shop.tools()), (Some("“shop · JavaScript, TypeScript”: A quote is not closed"), serde_json::Value::Null));
    v.simulate_input("'");
    assert_eq!(text(v), ("npx 'my vitest'".to_owned(), None));
    v.simulate_keystrokes("backspace ctrl-a");
    v.write_to_clipboard(ClipboardItem::new_string("pnpm vitest\nsecond line".into()));
    v.simulate_keystrokes("ctrl-v");
    assert_eq!(text(v).0, "pnpm vitest", "one line");
    v.simulate_keystrokes("ctrl-a ctrl-x");
    assert_eq!((text(v).0.as_str(), v.read_from_clipboard().and_then(|c| c.text()).as_deref()), ("", Some("pnpm vitest")));
}

#[gpui::test]
fn gui_three_fields_fit_a_narrow_window(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    let v = &mut v;
    shop.open_with_vitest(v);
    for width in [1100.0, 420.0] {
        v.simulate_resize(size(px(width), px(500.0)));
        draw(v);
        let l = shop.layout(v);
        assert_eq!((l.fields.len(), l.hidden), (3, (0, 0)));
        for (above, below) in l.fields.iter().zip(&l.fields[1..]) { assert!(above.field.bottom() <= below.field.top()); }
        for f in &l.fields { assert!(f.field.size.width > px(60.0) && f.field.right() <= l.bounds.right() && l.tree.iter().all(|(b, ..)| b.right() <= f.field.left())); }
        assert!(l.buttons.iter().all(|(b, ..)| l.fields[2].field.bottom() <= b.top()));
    }
    // Where not all fit, the one in use does.
    for height in [260.0, 200.0, 120.0] {
        v.simulate_resize(size(px(420.0), px(height)));
        for id in [ENVIRONMENT, RUNNER, "vitest"] {
            v.simulate_keystrokes("tab");
            if shop.focus(v) == RunFocus::Tree { v.simulate_keystrokes("tab") }
            draw(v);
            let RunFocus::Field(on) = shop.focus(v) else { panic!() };
            assert!(shop.layout(v).fields.iter().any(|f| f.view.id == on), "{height}: {id}");
        }
    }
    v.simulate_resize(size(px(1.0), px(1.0)));
    draw(v);
}

/// C has no version to choose, and on Linux a debugger.
#[cfg(target_os = "linux")]
#[gpui::test]
fn gui_the_debugger_of_a_language_is_chosen(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    let v = &mut v;
    std::fs::write(shop.root.join("tool.c"), "int main(void) { return 0; }\n").unwrap();
    shop.f.view.update(v, |r, cx| r.open(shop.root.join("tool.c"), cx));
    settle(v, &shop.f, active_is("tool.c"));
    shop.open(v);
    assert_eq!(shop.tree(v).1.as_deref(), Some("shop · C, C++"));
    assert_eq!(shop.fields(v), [("Debugger", "Automatic · LLDB".to_owned())]);
    let l = shop.layout(v);
    shop.click(v, l.fields[0].field);
    assert_eq!(shop.list(v), (DEBUGGER, ["Automatic", "LLDB", "GDB"].map(str::to_owned).to_vec()));
    let gdb = shop.layout(v).picker.unwrap().rows[2].0;
    shop.click(v, gdb);
    shop.press(v, DialogButton::Apply);
    assert_eq!(shop.fields(v), [("Debugger", "GDB".to_owned())]);
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(shop.f.dir.path().join("config/lenz-code/providers.json")).unwrap()).unwrap();
    assert_eq!(saved["providers"]["cpp"], serde_json::json!({ "debugger_name": "gdb" }));
}
