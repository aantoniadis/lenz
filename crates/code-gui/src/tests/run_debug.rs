//! Breakpoints in the gutter, the debug view after a stop, and the Run and Debug choosers, through real clicks and
//! keys.
use super::*;

const SCRIPT: &str = "a = 1\nb = 2\nc = a + b\nputs c\n";

/// A trusted project with a Ruby file open, and a Run Configuration file.
fn ruby_project(cx: &mut TestAppContext) -> (Fixture, PathBuf) {
    let f = fixture(cx, None);
    let root = f.dir.path().join("proj");
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::create_dir_all(root.join(".lenz")).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    std::fs::write(root.join("app/x.rb"), SCRIPT).unwrap();
    std::fs::write(root.join("notes.txt"), "x\n").unwrap();
    std::fs::write(root.join(".lenz/run.toml"), "[[configuration]]\nname = \"Seed\"\nkind = \"rake\"\ntask = \"db:seed\"\n").unwrap();
    f.view.update(cx, |v, cx| v.open_root(root.clone(), cx));
    settle(cx, &f, scanned);
    f.view.update(cx, |v, cx| v.open(root.join("app/x.rb"), cx));
    settle(cx, &f, active_is("app/x.rb"));
    settle(cx, &f, |r| r.session().state().has_ruby());
    (f, root)
}

fn painted(v: &mut VisualTestContext, f: &Fixture) -> Vec<(u8, usize, char)> {
    f.view.read_with(v, |r, _| r.debug_marks_painted().iter().map(|&(pane, line, glyph, _)| (pane, line, glyph)).collect())
}

/// A click on a line's number, where its breakpoint is.
fn click_column(v: &mut VisualTestContext, f: &Fixture, row: usize) {
    let (x, y) = f.view.read_with(v, |r, _| r.line_number_point(0, row)).expect("a line number");
    v.simulate_click(point(px(x), px(y)), Modifiers::default());
}

#[gpui::test]
fn gui_a_click_in_the_breakpoint_column_adds_and_removes_a_breakpoint(cx: &mut TestAppContext) {
    let (f, root) = ruby_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(900.0), px(500.0)));
    draw(&mut v);
    let g = f.view.read_with(&v, |r, _| r.panes[0]);
    assert_eq!((g.dbg, g.run), (true, 0.0), "a Ruby file's line numbers take breakpoints; no tests, no run column");
    assert!(painted(&mut v, &f).is_empty());
    click_column(&mut v, &f, 2);
    draw(&mut v);
    assert_eq!(painted(&mut v, &f), [(0, 2, '●')]);
    let (color, error) = f.view.read_with(&v, |r, _| (r.debug_marks_painted()[0].3, r.session().state().palette().error));
    assert_eq!(color, error);
    assert!(f.view.read_with(&v, |r, _| r.session().state().breakpoints().at(&root.join("app/x.rb"), 2).is_some()));
    click_column(&mut v, &f, 2);
    draw(&mut v);
    assert!(painted(&mut v, &f).is_empty());
    // As RubyMine's: the pointer on a line number shows where a click adds one, and the click adds it there; again
    // removes it.
    let (x, y) = f.view.read_with(&v, |r, _| r.line_number_point(0, 1)).unwrap();
    v.simulate_mouse_move(point(px(x), px(y)), None, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.breakpoint_hovered()), Some((0, 1)));
    v.simulate_click(point(px(x), px(y)), Modifiers::default());
    draw(&mut v);
    assert_eq!(painted(&mut v, &f), [(0, 1, '●')]);
    v.simulate_click(point(px(x), px(y)), Modifiers::default());
    draw(&mut v);
    assert!(painted(&mut v, &f).is_empty());
    assert!(f.view.read_with(&v, |r, _| r.session().state().breakpoints().is_empty()));
    // The text is not under it: no faint breakpoint there.
    let (x, y) = f.view.read_with(&v, |r, _| r.source_point(0, 1, 2)).unwrap();
    v.simulate_mouse_move(point(px(x), px(y)), None, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.breakpoint_hovered()), None);
    // A text file's line numbers take none.
    f.view.update(&mut v, |r, cx| r.open(root.join("notes.txt"), cx));
    settle(cx, &f, active_is("notes.txt"));
    let mut v = visual(cx, &f);
    draw(&mut v);
    assert!(!f.view.read_with(&v, |r, _| r.panes[0].dbg));
}

#[gpui::test]
fn gui_the_marks_paint_at_any_window_size(cx: &mut TestAppContext) {
    let (f, root) = ruby_project(cx);
    let mut v = visual(cx, &f);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::ToggleBreakpoint { line: Some(1) }, cx));
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_stop_for_tests(&root.join("app/x.rb"), 2); cx.notify(); });
    for (w, h) in [(900.0, 700.0), (120.0, 200.0), (60.0, 80.0), (1.0, 1.0)] {
        v.simulate_resize(size(px(w), px(h)));
        draw(&mut v);
        if w == 900.0 { assert_eq!(painted(&mut v, &f).len(), 1, "the execution point on its breakpoint is one mark"); }
    }
}

#[gpui::test]
fn gui_a_go_project_says_nothing_of_ruby(cx: &mut TestAppContext) {
    let f = fixture(cx, None);
    let root = f.dir.path().join("shop");
    std::fs::create_dir_all(root.join("cmd/shop")).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    std::fs::write(root.join("go.mod"), "module example.com/shop\n").unwrap();
    let main = root.join("cmd/shop/main.go");
    std::fs::write(&main, "package main\n\nfunc main() {\n}\n").unwrap();
    f.view.update(cx, |v, cx| v.open_root(root.clone(), cx));
    settle(cx, &f, |r| r.session().state().run_selected().is_some());
    f.view.update(cx, |v, cx| v.open(main.clone(), cx));
    settle(cx, &f, active_is("cmd/shop/main.go"));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(700.0)));
    // A click beside a line sets its breakpoint; the bug starts the file.
    click_column(&mut v, &f, 2);
    draw(&mut v);
    assert_eq!(painted(&mut v, &f), [(0, 2, '●')]);
    assert_eq!(f.view.read_with(&v, |r, _| r.session().disabled(CommandId::DebugCurrentFile)), None);
    // The form of what is found here, and the menu's first group.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(code_core::session::DialogCommand::Open(None)), cx));
    v.simulate_keystrokes("ctrl-n");
    draw(&mut v);
    let menu = f.view.read_with(&v, |r, _| r.run_dialog_layout().unwrap().menu.unwrap());
    let next = f32::from(menu.headings[1].0.origin.y);
    let mut said: Vec<String> = menu.rows.iter().filter(|(b, ..)| f32::from(b.origin.y) < next).map(|(.., c)| c.label()).collect();
    assert_eq!(said, ["Go program", "go test"]);
    v.simulate_keystrokes("enter");
    draw(&mut v);
    let l = f.view.read_with(&v, |r, _| r.run_dialog_layout().unwrap());
    assert!(l.links.iter().all(|(_, link)| *link != crate::run_dialog::Link::Import));
    said.extend(l.fields.iter().flat_map(|s| [s.view.label, &*s.view.placeholder]).map(str::to_owned));
    f.view.update(&mut v, |r, cx| { r.dispatch(Command::RunDialog(code_core::session::DialogCommand::Press(code_core::session::DialogButton::Cancel)), cx); r.dispatch(Command::Debug(code_core::session::DebugCommand::Show), cx) });
    draw(&mut v);
    said.extend(f.view.update(&mut v, |r, _| r.panel_contents(30, 0).0.into_iter().map(|r| r.label).collect::<Vec<_>>()));
    said.extend(f.view.read_with(&v, |r, _| r.debug_pane_drawn.iter().flat_map(|p| &p.rows).map(|(_, _, row, _)| format!("{row:?}")).collect::<Vec<_>>()));
    for text in &said { for word in ["Ruby", "Rails", "RSpec", "Minitest", "gem", "rdbg"] { assert!(!text.contains(word), "{word}: {text}") } }
    assert!(said.len() > 8, "{said:?}");
}

#[gpui::test]
fn gui_a_go_stop_shows_values_and_goroutines_as_go_writes_them(cx: &mut TestAppContext) {
    let (f, root) = ruby_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1400.0), px(700.0)));
    let path = root.join("main.go");
    std::fs::write(&path, "package main\n\nfunc main() {\n\tprintln(v.name, err) // level\n}\n").unwrap();
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_stop_for_tests(&path, 4); cx.notify(); });
    settle(&mut v, &f, |r| r.session().state().current_source().is_some_and(|d| d.source() == path));
    draw(&mut v);
    let inline = f.view.read_with(&v, |r, _| r.inline_problem_labels());
    assert!(inline.iter().any(|(line, text, _)| *line == 3 && text == "v = *main.visitor {name: \"Ada  L\"}  err = error nil"), "{inline:?}");
    let labels = f.view.update(&mut v, |r, _| r.panel_contents(30, 0).0.into_iter().map(|r| r.label).collect::<Vec<_>>());
    assert_eq!(labels[0], "Thread Go 1 main.main");
    let rows = f.view.read_with(&v, |r, _| r.debug_pane_drawn.clone().expect("the second column").rows);
    let err = rows.iter().find_map(|(_, _, row, _)| match row { code_core::session::PaneRow::Variable { name, kind, tidy, .. } if name == "err" => Some((kind.clone(), *tidy)), _ => None });
    assert_eq!(err, Some((Some("error".into()), false)), "a nil error is a value, not a failure, and is shown as sent");
}

/// A project whose Python answers nothing: a debugger's adapter that never asks for the program's tab.
#[cfg(target_os = "linux")]
fn python_project(cx: &mut TestAppContext) -> (Fixture, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture(cx, None);
    let root = f.dir.path().join("shop");
    for dir in [".lenz", ".venv/bin", ".venv/lib/python3.14/site-packages"] { std::fs::create_dir_all(root.join(dir)).unwrap() }
    let root = std::fs::canonicalize(&root).unwrap();
    for (file, text) in [("seed.py", "def main():\n    size = 2\n    print(size, items)  # both\n\nmain()\n"), (".gitignore", ".venv\n"), (".venv/pyvenv.cfg", "version = 3.14.0\n"), (".venv/bin/python", "#!/bin/sh\nexec cat > /dev/null\n"),
        (".lenz/run.toml", "[[configuration]]\nname = \"Seed\"\nkind = \"python\"\nscript = \"seed.py\"\n")] { std::fs::write(root.join(file), text).unwrap() }
    std::fs::set_permissions(root.join(".venv/bin/python"), std::fs::Permissions::from_mode(0o755)).unwrap();
    f.view.update(cx, |v, cx| v.open_root(root.clone(), cx));
    settle(cx, &f, |r| r.session().state().run_selected() == Some("Seed"));
    f.view.update(cx, |v, cx| v.open(root.join("seed.py"), cx));
    settle(cx, &f, active_is("seed.py"));
    (f, root)
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn gui_a_python_stop_shows_values_as_python_writes_them(cx: &mut TestAppContext) {
    let (f, root) = python_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1400.0), px(700.0)));
    click_column(&mut v, &f, 1);
    draw(&mut v);
    assert_eq!(painted(&mut v, &f), [(0, 1, '●')]);
    let path = root.join("seed.py");
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_stop_for_tests(&path, 3); cx.notify(); });
    draw(&mut v);
    let inline = f.view.read_with(&v, |r, _| r.inline_problem_labels());
    assert!(inline.iter().any(|(line, text, _)| *line == 2 && text == "size = 2  items = ['tea  x']"), "{inline:?}");
    let rows = f.view.read_with(&v, |r, _| r.debug_pane_drawn.clone().expect("the second column").rows);
    let types: Vec<_> = rows.iter().filter_map(|(_, _, row, _)| match row {
        code_core::session::PaneRow::Variable { name, kind: Some(kind), value, .. } => Some((name.clone(), code_core::session::debug_text::shown_type(Some(kind), value).map(|t| t.into_owned()))),
        _ => None,
    }).collect();
    assert_eq!(types, [("items".into(), None), ("cart".into(), None), ("size".into(), Some("Size".into()))]);
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn gui_the_python_form_is_filled_by_mouse_and_by_keys(cx: &mut TestAppContext) {
    use code_core::session::{DialogButton, DialogCommand};
    let (f, root) = python_project(cx);
    std::fs::create_dir_all(root.join("shop")).unwrap();
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(700.0)));
    f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(DialogCommand::Open(None)), cx));
    draw(&mut v);
    v.simulate_keystrokes("ctrl-n");
    draw(&mut v);
    let layout = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.run_dialog_layout().expect("drawn"));
    let program = layout(&mut v).menu.unwrap().rows.iter().find(|(.., c)| c.label() == "Python script or module").unwrap().0.center();
    v.simulate_click(program, Modifiers::default());
    draw(&mut v);
    // By keys: the name, then the script; by the mouse: the module, which it cannot have too.
    type_text(&mut v, "Shop");
    v.simulate_keystrokes("tab");
    type_text(&mut v, "seed.py");
    draw(&mut v);
    let fields = layout(&mut v).fields;
    let labels: Vec<&str> = fields.iter().map(|s| s.view.label).collect();
    assert_eq!(labels.iter().take(3).copied().collect::<Vec<_>>(), ["Name", "Script", "Module"], "{labels:?}");
    v.simulate_click(fields[2].field.center(), Modifiers::default());
    type_text(&mut v, "shop");
    draw(&mut v);
    let error = |v: &mut VisualTestContext| layout(v).fields.iter().find_map(|s| s.view.error);
    let why = error(&mut v).expect("one of the two");
    assert!(why.contains("script") && why.contains("module"), "{why}");
    let ok = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.session().state().run_dialog().unwrap().disabled(DialogButton::Ok).map(|w| w.to_string()));
    assert!(ok(&mut v).is_some());
    // The narrowest window still shows it, and the keys mend it.
    v.simulate_resize(size(px(400.0), px(260.0)));
    draw(&mut v);
    v.simulate_keystrokes("shift-tab ctrl-a backspace");
    draw(&mut v);
    assert_eq!((error(&mut v), ok(&mut v)), (None, None));
    v.simulate_resize(size(px(1100.0), px(700.0)));
    draw(&mut v);
    let button = layout(&mut v).buttons.iter().find(|(_, b, _)| *b == DialogButton::Ok).unwrap().0.center();
    v.simulate_click(button, Modifiers::default());
    let list = code_core::run_config::read(&root).unwrap().configurations;
    assert_eq!(list.iter().map(|c| (c.name.as_str(), c.text("script"), c.text("module"))).collect::<Vec<_>>(), [("Seed", Some("seed.py"), None), ("Shop", None, Some("shop"))]);
}

/// A Maven project with a file of its own, open.
fn java_project(cx: &mut TestAppContext) -> (Fixture, PathBuf) {
    let f = fixture(cx, None);
    let root = f.dir.path().join("shop");
    std::fs::create_dir_all(root.join("src/main/java/shop")).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    std::fs::write(root.join("src/main/java/shop/Main.java"), "package shop;\n\nclass Main {\n    int serve(int count) {\n        return items.get(count); // size\n    }\n}\n").unwrap();
    f.view.update(cx, |v, cx| v.open_root(root.clone(), cx));
    settle(cx, &f, scanned);
    f.view.update(cx, |v, cx| v.open(root.join("src/main/java/shop/Main.java"), cx));
    settle(cx, &f, active_is("Main.java"));
    (f, root)
}

#[gpui::test]
fn gui_waiting_threads_are_seen_and_chosen(cx: &mut TestAppContext) {
    use code_core::session::DebugTool;
    let (f, root) = java_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1400.0), px(700.0)));
    let path = root.join("src/main/java/shop/Main.java");
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_stop_for_tests(&path, 5); cx.notify(); });
    draw(&mut v);
    let inline = f.view.read_with(&v, |r, _| r.inline_problem_labels());
    assert!(inline.iter().any(|(line, text, _)| *line == 4 && text == "items = ArrayList@63 size=1  count = 2"), "{inline:?}");
    let rows = f.view.read_with(&v, |r, _| r.debug_pane_drawn.clone().expect("the second column").rows);
    let types: Vec<_> = rows.iter().filter_map(|(_, _, row, _)| match row {
        code_core::session::PaneRow::Variable { name, kind: Some(kind), value, .. } => Some((name.clone(), code_core::session::debug_text::shown_type(Some(kind), value).map(|t| t.into_owned()))),
        _ => None,
    }).collect();
    assert_eq!(types, [("count".into(), None), ("items".into(), None), ("size".into(), Some("long".into()))]);
    let resume = f.view.read_with(&v, |r, _| r.results_buttons().into_iter().find(|(_, id, _)| *id == DebugTool::Resume.command()).unwrap().0.center());
    v.simulate_mouse_move(resume, None, Modifiers::default());
    let tip = f.view.read_with(&v, |r, _| r.button_tip(resume)).unwrap();
    assert!(tip.starts_with("Resume Program") && tip.ends_with(" · 1 more thread is stopped"), "{tip}");
    // A click opens the list; each thread the program is stopped in says so, and a click shows its frames.
    let labels = |v: &mut VisualTestContext| f.view.update(v, |r, _| r.panel_contents(30, 0).0.into_iter().map(|r| r.label).collect::<Vec<_>>());
    assert_eq!(labels(&mut v)[0], "Thread http-1   ▸ 1 more stopped · 3 threads: choose another");
    let row = |v: &mut VisualTestContext, i: usize| f.view.read_with(v, |r, _| point(px(60.0), px(r.panel_list_y + (i as f32 + 0.5) * r.panel_row_h())));
    let first = row(&mut v, 0);
    v.simulate_click(first, Modifiers::default());
    draw(&mut v);
    assert_eq!(labels(&mut v)[..3], ["Thread http-1   ▾ 1 more stopped · 3 threads", "    http-2   stopped here", "    Cleaner"]);
    let second = row(&mut v, 1);
    v.simulate_click(second, Modifiers::default());
    draw(&mut v);
    assert_eq!(labels(&mut v)[0], "Thread http-2   ▸ 1 more stopped · 3 threads: choose another");
    for (w, h) in [(300.0, 200.0), (120.0, 90.0)] { v.simulate_resize(size(px(w), px(h))); draw(&mut v); }
}

#[gpui::test]
fn gui_the_java_forms_are_filled_by_mouse_and_by_keys(cx: &mut TestAppContext) {
    use code_core::session::{DialogButton, DialogCommand};
    let (f, root) = java_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(900.0)));
    f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(DialogCommand::Open(None)), cx));
    draw(&mut v);
    let layout = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.run_dialog_layout().expect("drawn"));
    let error = |v: &mut VisualTestContext| layout(v).fields.iter().find_map(|s| s.view.error);
    let ok = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.session().state().run_dialog().unwrap().disabled(DialogButton::Ok).map(|w| w.to_string()));
    // The five are under one heading; each asks for what it needs, and says why it cannot be used without.
    let choices = f.view.read_with(&v, |r, _| r.session().state().run_dialog().unwrap().choices());
    let java = choices.iter().position(|c| c.heading == Some("Java, Kotlin")).expect("its heading");
    assert_eq!(choices[java..].iter().take(5).map(|c| c.label()).collect::<Vec<_>>(), ["Java application", "Kotlin application", "Maven", "Gradle", "JUnit"]);
    assert!(choices.get(java + 5).is_none_or(|c| c.heading.is_some()));
    for (i, (name, what, value)) in [("Shop", "main_class", "shop.Main"), ("Till", "main_class", "shop.TillKt"), ("Web", "goals", "spring-boot:run"), ("Jobs", "tasks", "run"), ("Cart", "test", "shop.CartTest")].into_iter().enumerate() {
        v.simulate_keystrokes("ctrl-n");
        draw(&mut v);
        let label = choices[java + i].label();
        for _ in 0..40 {
            if layout(&mut v).menu.unwrap().rows.iter().any(|(b, _, c)| c.label() == label && layout(&mut v).menu.unwrap().bounds.contains(&b.center())) { break }
            v.simulate_keystrokes("down");
            draw(&mut v);
        }
        let row = layout(&mut v).menu.unwrap().rows.iter().find(|(.., c)| c.label() == label).unwrap().0.center();
        v.simulate_click(row, Modifiers::default());
        draw(&mut v);
        type_text(&mut v, name);
        let needed = what != "test";
        assert_eq!((error(&mut v).is_some(), ok(&mut v).is_some()), (needed, needed), "{label}: {:?}", error(&mut v));
        // The narrowest window still shows the field, by keys and by the mouse.
        v.simulate_resize(size(px(400.0), px(300.0)));
        draw(&mut v);
        v.simulate_keystrokes("tab");
        v.simulate_resize(size(px(1100.0), px(900.0)));
        draw(&mut v);
        let field = layout(&mut v).fields.iter().find(|s| s.view.id == what).unwrap().field.center();
        v.simulate_click(field, Modifiers::default());
        type_text(&mut v, value);
        draw(&mut v);
        assert_eq!((error(&mut v), ok(&mut v)), (None, None), "{label}");
    }
    let button = layout(&mut v).buttons.iter().find(|(_, b, _)| *b == DialogButton::Ok).unwrap().0.center();
    v.simulate_click(button, Modifiers::default());
    let list = code_core::run_config::read(&root).unwrap().configurations;
    assert_eq!(list.iter().map(|c| (c.name.as_str(), c.text("main_class").or(c.text("test")).map(str::to_owned).unwrap_or_else(|| [c.list("tasks"), c.list("goals")].concat().join(" ")))).collect::<Vec<_>>(),
        [("Shop", "shop.Main".to_owned()), ("Till", "shop.TillKt".into()), ("Web", "spring-boot:run".into()), ("Jobs", "run".into()), ("Cart", "shop.CartTest".into())]);
}

/// A Cargo workspace whose program `Shop` Cargo builds until the file `built` is there, open. Its debugger says nothing.
#[cfg(target_os = "linux")]
fn rust_project(cx: &mut TestAppContext) -> (Fixture, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture(cx, None);
    let root = f.dir.path().join("shop");
    for dir in [".lenz", "tools", "shop/src/bin", "shop/tests", "store/src"] { std::fs::create_dir_all(root.join(dir)).unwrap() }
    let root = std::fs::canonicalize(&root).unwrap();
    let at = root.display();
    let run = format!("[[configuration]]\nname = \"Shop\"\nkind = \"cargo\"\npackage = \"shop\"\nenv = {{ PATH = \"{at}/tools:/usr/bin:/bin\" }}\n");
    let cargo = format!("#!/bin/sh\necho '   Compiling shop v0.1.0'\nuntil [ -e '{at}/built' ]; do sleep 0.02; done\n");
    for (file, text) in [("Cargo.toml", "[workspace]\nmembers = [\"shop\", \"store\"]\n"), ("shop/Cargo.toml", "[package]\nname = \"shop\"\n"), ("store/Cargo.toml", "[package]\nname = \"store\"\n"), ("shop/src/main.rs", "fn main() {\n    let (cart, total) = load();\n    println!(\"{cart:?} {total}\"); // both\n}\n"),
        ("shop/src/bin/seed.rs", "fn main() {}\n"), ("shop/tests/api.rs", "#[test]\nfn lists() {}\n"), ("store/src/lib.rs", ""), (".gitignore", "tools\nbuilt\n"), (".lenz/run.toml", &run), ("tools/cargo", &cargo), ("tools/lldb-dap", "#!/bin/sh\nexec cat > /dev/null\n")] { std::fs::write(root.join(file), text).unwrap() }
    for tool in ["cargo", "lldb-dap"] { std::fs::set_permissions(root.join("tools").join(tool), std::fs::Permissions::from_mode(0o755)).unwrap() }
    f.view.update(cx, |v, cx| v.open_root(root.clone(), cx));
    settle(cx, &f, |r| r.session().state().run_selected() == Some("Shop"));
    f.view.update(cx, |v, cx| v.open(root.join("shop/src/main.rs"), cx));
    settle(cx, &f, active_is("main.rs"));
    (f, root)
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn gui_a_build_under_debug_is_seen(cx: &mut TestAppContext) {
    use code_core::terminal::Panel;
    let (f, root) = rust_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(700.0)));
    draw(&mut v);
    let at = |v: &mut VisualTestContext, id: CommandId| f.view.read_with(v, |r, _| r.nav_buttons().iter().find(|b| b.2 == id).map(|b| point(px((b.0 + b.1) / 2.0), px(crate::frame::toolbar_h() / 2.0))));
    let headline = |r: &ReaderView| r.session().state().debug_headline().map(|h| h.0.to_string()).unwrap_or_default();
    let debug = at(&mut v, CommandId::DebugSelectedConfiguration).unwrap();
    v.simulate_click(debug, Modifiers::default());
    settle(&mut v, &f, |r| headline(r) == "Waiting for the build" && r.session().state().terminal().view(Panel::Run).tabs().count() == 1);
    draw(&mut v);
    assert!(at(&mut v, CommandId::StopLaunch).is_some(), "Stop is on");
    for step in [CommandId::StepOver, CommandId::StepInto, CommandId::StepOut, CommandId::Resume, CommandId::Pause] { assert!(f.view.read_with(&v, |r, _| r.session().disabled(step).is_some()), "{step:?}") }
    for (w, h) in [(300.0, 200.0), (120.0, 90.0), (1200.0, 700.0)] { v.simulate_resize(size(px(w), px(h))); draw(&mut v); }
    let stop = at(&mut v, CommandId::StopLaunch).unwrap();
    v.simulate_click(stop, Modifiers::default());
    settle(&mut v, &f, |r| headline(r) == "Ended" && !runs(r, "Shop"));
    // The stop after a build shows Rust's own words beside its line and in its rows.
    let path = root.join("shop/src/main.rs");
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_stop_for_tests(&path, 3); cx.notify(); });
    draw(&mut v);
    let inline = f.view.read_with(&v, |r, _| r.inline_problem_labels());
    assert!(inline.iter().any(|(line, text, _)| *line == 1 && text == "cart = {items:size=1}  total = 2"), "{inline:?}");
    let rows = f.view.read_with(&v, |r, _| r.debug_pane_drawn.clone().expect("the second column").rows);
    let types: Vec<_> = rows.iter().filter_map(|(_, _, row, _)| match row {
        code_core::session::PaneRow::Variable { name, kind: Some(kind), value, .. } => Some((name.clone(), code_core::session::debug_text::shown_type(Some(kind), value).map(|t| t.into_owned()))),
        _ => None,
    }).collect();
    assert_eq!(types, [("cart".into(), Some("&Cart".into())), ("stock".into(), Some("HashMap<String, u32>".into())), ("total".into(), None)]);
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn gui_the_rust_forms_are_filled_by_mouse_and_by_keys(cx: &mut TestAppContext) {
    use code_core::session::{DialogButton, DialogCommand};
    let (f, root) = rust_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(900.0)));
    f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(DialogCommand::Open(None)), cx));
    draw(&mut v);
    let layout = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.run_dialog_layout().expect("drawn"));
    let error = |v: &mut VisualTestContext| layout(v).fields.iter().find_map(|s| s.view.error);
    let ok = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.session().state().run_dialog().unwrap().disabled(DialogButton::Ok).map(|w| w.to_string()));
    let choices = f.view.read_with(&v, |r, _| r.session().state().run_dialog().unwrap().choices());
    let rust = choices.iter().position(|c| c.heading == Some("Rust")).expect("its heading");
    assert_eq!(choices[rust..].iter().take(2).map(|c| c.label()).collect::<Vec<_>>(), ["Cargo", "cargo test"]);
    assert!(choices.get(rust + 2).is_none_or(|c| c.heading.is_some()));
    // Each field's own names are there to choose from; what does not go together says so.
    let pickers: [&[(&str, &[&str], &str)]; 2] = [&[("bin", &["shop", "seed"], "seed"), ("package", &["shop", "store"], "shop")], &[("package", &["shop", "store"], "shop"), ("target", &["lib", "bin shop", "bin seed", "test api"], "test api")]];
    for (i, name) in ["Seed", "Api"].into_iter().enumerate() {
        v.simulate_keystrokes("ctrl-n");
        draw(&mut v);
        let label = choices[rust + i].label();
        for _ in 0..40 {
            if layout(&mut v).menu.unwrap().rows.iter().any(|(b, _, c)| c.label() == label && layout(&mut v).menu.unwrap().bounds.contains(&b.center())) { break }
            v.simulate_keystrokes("down");
            draw(&mut v);
        }
        let row = layout(&mut v).menu.unwrap().rows.iter().find(|(.., c)| c.label() == label).unwrap().0.center();
        v.simulate_click(row, Modifiers::default());
        draw(&mut v);
        type_text(&mut v, name);
        assert_eq!((error(&mut v), ok(&mut v)), (None, None), "{label}: nothing is needed");
        v.simulate_resize(size(px(400.0), px(300.0)));
        draw(&mut v);
        v.simulate_keystrokes("tab");
        v.simulate_resize(size(px(1100.0), px(900.0)));
        draw(&mut v);
        for (field, names, choose) in pickers[i] {
            f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(DialogCommand::OpenPicker(field)), cx));
            draw(&mut v);
            let shown: Vec<String> = f.view.read_with(&v, |r, _| r.session().state().run_dialog().unwrap().picker.iter().flat_map(|p| p.shown()).map(|o| o.label).collect());
            assert_eq!(shown, *names, "{label} {field}");
            type_text(&mut v, choose);
            v.simulate_keystrokes("enter");
            draw(&mut v);
            assert_eq!((error(&mut v), ok(&mut v)), (None, None), "{label} {field}");
        }
    }
    let button = layout(&mut v).buttons.iter().find(|(_, b, _)| *b == DialogButton::Ok).unwrap().0.center();
    v.simulate_click(button, Modifiers::default());
    let list = code_core::run_config::read(&root).unwrap().configurations;
    assert_eq!(list.iter().map(|c| c.detail()).collect::<Vec<_>>(), ["cargo run -p shop", "cargo run -p shop --bin seed", "cargo test -p shop --test api"]);
}

/// A project with two scripts and a server of its own, open.
fn js_project(cx: &mut TestAppContext) -> (Fixture, PathBuf) {
    let f = fixture(cx, None);
    let root = f.dir.path().join("shop");
    std::fs::create_dir_all(&root).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    std::fs::write(root.join("package.json"), "{\"scripts\": {\"dev\": \"vite\", \"build\": \"vite build\"}}").unwrap();
    std::fs::write(root.join("server.ts"), "const user = find(id);\n\nfunction serve(items: string[], total: number) {\n    // the basket\n    return items.slice(0, total);\n}\n").unwrap();
    f.view.update(cx, |v, cx| v.open_root(root.clone(), cx));
    settle(cx, &f, scanned);
    f.view.update(cx, |v, cx| v.open(root.join("server.ts"), cx));
    settle(cx, &f, active_is("server.ts"));
    (f, root)
}

#[gpui::test]
fn gui_processes_are_seen_and_chosen(cx: &mut TestAppContext) {
    let (f, root) = js_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1400.0), px(700.0)));
    let path = root.join("server.ts");
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_stop_for_tests(&path, 5); cx.notify(); });
    draw(&mut v);
    let inline = f.view.read_with(&v, |r, _| r.inline_problem_labels());
    assert!(inline.iter().any(|(line, text, _)| *line == 4 && text == "items = (2) ['tea', 'milk']  total = 2"), "{inline:?}");
    let rows = f.view.read_with(&v, |r, _| r.debug_pane_drawn.clone().expect("the second column").rows);
    let types: Vec<_> = rows.iter().filter_map(|(_, _, row, _)| match row {
        code_core::session::PaneRow::Variable { name, kind: Some(kind), value, .. } => Some((name.clone(), code_core::session::debug_text::shown_type(Some(kind), value).map(|t| t.into_owned()))),
        _ => None,
    }).collect();
    assert_eq!(types, [("total".into(), None), ("items".into(), None), ("user".into(), Some("User".into()))]);
    // A click opens the list; a process and a worker each have a row, and a click on a stopped one shows its frames.
    let labels = |v: &mut VisualTestContext| f.view.update(v, |r, _| r.panel_contents(40, 0).0.into_iter().map(|r| r.label).collect::<Vec<_>>());
    assert_eq!(labels(&mut v)[0], "Thread server.ts [34]   ▸ 1 more stopped · 3 threads: choose another");
    let row = |v: &mut VisualTestContext, i: usize| f.view.read_with(v, |r, _| point(px(60.0), px(r.panel_list_y + (i as f32 + 0.5) * r.panel_row_h())));
    let first = row(&mut v, 0);
    v.simulate_click(first, Modifiers::default());
    draw(&mut v);
    assert_eq!(labels(&mut v)[..3], ["Thread server.ts [34]   ▾ 1 more stopped · 3 threads", "    worker 1 WorkerThread   stopped here", "    npm-cli.js [12]"]);
    let second = row(&mut v, 1);
    v.simulate_click(second, Modifiers::default());
    draw(&mut v);
    assert_eq!(labels(&mut v)[0], "Thread worker 1 WorkerThread   ▸ 1 more stopped · 3 threads: choose another");
    // One that has ended has no row; the other stopped one is shown again.
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_thread_ends_for_tests(2); cx.notify(); });
    draw(&mut v);
    let left = labels(&mut v);
    assert!(left[0].starts_with("Thread server.ts [34]   ▸") && !left.iter().any(|l| l.contains("worker 1")), "{left:?}");
    for (w, h) in [(300.0, 200.0), (120.0, 90.0)] { v.simulate_resize(size(px(w), px(h))); draw(&mut v); }
}

#[gpui::test]
fn gui_the_javascript_forms_are_filled_by_mouse_and_by_keys(cx: &mut TestAppContext) {
    use code_core::session::{DialogButton, DialogCommand};
    let (f, root) = js_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(900.0)));
    f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(DialogCommand::Open(None)), cx));
    draw(&mut v);
    let layout = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.run_dialog_layout().expect("drawn"));
    let error = |v: &mut VisualTestContext| layout(v).fields.iter().find_map(|s| s.view.error);
    let ok = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.session().state().run_dialog().unwrap().disabled(DialogButton::Ok).map(|w| w.to_string()));
    // The seven are under one heading; what needs a value says so.
    let choices = f.view.read_with(&v, |r, _| r.session().state().run_dialog().unwrap().choices());
    let js = choices.iter().position(|c| c.heading == Some("JavaScript, TypeScript")).expect("its heading");
    assert_eq!(choices[js..].iter().take(7).map(|c| c.label()).collect::<Vec<_>>(), ["Package script", "Node file", "Vitest", "Jest", "Node tests", "Bun file", "Bun tests"]);
    assert!(choices.get(js + 7).is_none_or(|c| c.heading.is_some()));
    for (i, (name, what, value)) in [("Web", "script", "dev"), ("Server", "file", "server.ts"), ("Cart", "path", "cart.test.ts"), ("Old", "path", "old.test.js"), ("Unit", "path", "sum.test.mjs"), ("Quick", "file", "server.ts"), ("Fast", "path", "fast.test.ts")].into_iter().enumerate() {
        v.simulate_keystrokes("ctrl-n");
        draw(&mut v);
        let label = choices[js + i].label();
        for _ in 0..40 {
            if layout(&mut v).menu.unwrap().rows.iter().any(|(b, _, c)| c.label() == label && layout(&mut v).menu.unwrap().bounds.contains(&b.center())) { break }
            v.simulate_keystrokes("down");
            draw(&mut v);
        }
        let row = layout(&mut v).menu.unwrap().rows.iter().find(|(.., c)| c.label() == label).unwrap().0.center();
        v.simulate_click(row, Modifiers::default());
        draw(&mut v);
        type_text(&mut v, name);
        let needed = what != "path";
        assert_eq!((error(&mut v).is_some(), ok(&mut v).is_some()), (needed, needed), "{label}: {:?}", error(&mut v));
        // The narrowest window still shows the field, by keys and by the mouse.
        v.simulate_resize(size(px(400.0), px(300.0)));
        draw(&mut v);
        v.simulate_keystrokes("tab");
        v.simulate_resize(size(px(1100.0), px(900.0)));
        draw(&mut v);
        let field = layout(&mut v).fields.iter().find(|s| s.view.id == what).unwrap().field.center();
        v.simulate_click(field, Modifiers::default());
        type_text(&mut v, value);
        draw(&mut v);
        assert_eq!((error(&mut v), ok(&mut v)), (None, None), "{label}");
        if i > 0 { continue }
        // The project's own scripts are there to choose from.
        f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(DialogCommand::OpenPicker("script")), cx));
        draw(&mut v);
        let shown: Vec<String> = f.view.read_with(&v, |r, _| r.session().state().run_dialog().unwrap().picker.iter().flat_map(|p| p.shown()).map(|o| o.label).collect());
        assert_eq!(shown, ["dev", "build"]);
        v.simulate_keystrokes("enter");
        draw(&mut v);
    }
    let button = layout(&mut v).buttons.iter().find(|(_, b, _)| *b == DialogButton::Ok).unwrap().0.center();
    v.simulate_click(button, Modifiers::default());
    let list = code_core::run_config::read(&root).unwrap().configurations;
    assert_eq!(list.iter().map(|c| (c.name.as_str(), ["script", "file", "path"].iter().find_map(|k| c.text(k)).unwrap_or_default())).collect::<Vec<_>>(),
        [("Web", "dev"), ("Server", "server.ts"), ("Cart", "cart.test.ts"), ("Old", "old.test.js"), ("Unit", "sum.test.mjs"), ("Quick", "server.ts"), ("Fast", "fast.test.ts")]);
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn gui_a_debugged_program_shows_as_starting_before_its_tab_is_there(cx: &mut TestAppContext) {
    use code_core::terminal::Panel;
    let (f, _root) = python_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(700.0)));
    draw(&mut v);
    let at = |v: &mut VisualTestContext, id: CommandId| f.view.read_with(v, |r, _| r.nav_buttons().iter().find(|b| b.2 == id).map(|b| point(px((b.0 + b.1) / 2.0), px(crate::frame::toolbar_h() / 2.0))));
    let headline = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.session().state().debug_headline().unwrap().0);
    let debug = at(&mut v, CommandId::DebugSelectedConfiguration).unwrap();
    v.simulate_click(debug, Modifiers::default());
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.session().state().debug_window_shown() && r.session().state().terminal().view(Panel::Run).tabs().next().is_none()));
    assert_eq!(headline(&mut v), "Starting…");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().disabled(CommandId::ShowRunWindow)), Some("The program is starting"));
    let stop = at(&mut v, CommandId::StopLaunch).expect("a Stop at once");
    v.simulate_click(stop, Modifiers::default());
    draw(&mut v);
    assert_eq!(headline(&mut v), "Ended");
    assert!(at(&mut v, CommandId::StopLaunch).is_none() && f.view.read_with(&v, |r, _| !runs(r, "Seed")));
}

#[gpui::test]
fn gui_a_stop_shows_the_execution_point_and_the_debug_view(cx: &mut TestAppContext) {
    let (f, root) = ruby_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1000.0), px(700.0)));
    let path = root.join("app/x.rb");
    f.view.update(&mut v, |r, cx| r.dispatch(Command::ToggleBreakpoint { line: Some(1) }, cx));
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_stop_for_tests(&path, 2); cx.notify(); });
    draw(&mut v);
    assert_eq!(painted(&mut v, &f), [(0, 1, '➤')], "the execution point over the breakpoint on its line");
    let inline = f.view.read_with(&v, |r, _| r.inline_problem_labels());
    assert!(inline.iter().any(|(line, text, _)| *line == 0 && text == "a = 1"), "the line naming `a` shows its value: {inline:?}");
    let labels = f.view.update(&mut v, |r, _| r.panel_contents(30, 0).0.into_iter().map(|r| r.label).collect::<Vec<_>>());
    assert!(labels.iter().any(|l| l == "➤ <main>   x.rb:2"), "a frame shows its method, then its place: {labels:?}");
    assert_eq!(labels[0], "Thread #1 main", "the thread first, then its stack: {labels:?}");
    // The second column: its tabs, the evaluate line, the variables.
    draw(&mut v);
    let pane = f.view.read_with(&v, |r, _| r.debug_pane_drawn.clone().expect("the second column"));
    assert_eq!(pane.tabs.iter().map(|(_, t, on)| (t.label(), *on)).collect::<Vec<_>>(), [("Threads & Variables", true), ("Console", false), ("Breakpoints", false)]);
    let eval = pane.evaluate.expect("the evaluate line");
    assert!(pane.rows.iter().any(|(_, _, row, _)| matches!(row, code_core::session::PaneRow::Variable { name, value, .. } if name == "a" && value == "1")));
    // A click on the evaluate line gives it the keys; typing and Enter evaluate into the first row.
    v.simulate_click(eval.center(), Modifiers::default());
    v.simulate_input("a + 1");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().debug().unwrap().evaluate.clone()), "a + 1");
    v.simulate_keystrokes("enter");
    let first = f.view.read_with(&v, |r, _| r.session().state().debug_pane().into_iter().next());
    assert!(matches!(&first, Some(code_core::session::PaneRow::Variable { name, source: code_core::session::VarSource::Evaluated, .. }) if name == "a + 1"), "{first:?}");
    // The wheel scrolls the variables (a trackpad's pixels add up to rows), and the selected row stays put.
    let pane_first = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.debug_pane_drawn.as_ref().unwrap().first);
    let over = f.view.read_with(&v, |r, _| r.debug_pane_drawn.as_ref().unwrap().area.center());
    v.simulate_event(gpui::ScrollEvent { position: over, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, -1.0)), ..Default::default() });
    draw(&mut v);
    assert_eq!(pane_first(&mut v), 3, "three rows a notch");
    v.simulate_event(gpui::ScrollEvent { position: over, delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-line_h() * 0.6))), ..Default::default() });
    draw(&mut v);
    assert_eq!(pane_first(&mut v), 3, "part of a row waits");
    v.simulate_event(gpui::ScrollEvent { position: over, delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-line_h() * 0.6))), ..Default::default() });
    draw(&mut v);
    assert_eq!(pane_first(&mut v), 4);
    v.simulate_event(gpui::ScrollEvent { position: over, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, 20.0)), ..Default::default() });
    draw(&mut v);
    assert_eq!(pane_first(&mut v), 0);
    // Tab to the variables; Down selects; Alt+2 shows the console, Alt+3 the breakpoints.
    v.simulate_keystrokes("tab down");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().debug().unwrap().pane_at), Some(1));
    v.simulate_keystrokes("alt-3");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().debug().unwrap().tab), code_core::session::DebugTab::Breakpoints);
    draw(&mut v);
    let pane = f.view.read_with(&v, |r, _| r.debug_pane_drawn.clone().unwrap());
    assert!(pane.evaluate.is_none() && matches!(&pane.rows[0].2, code_core::session::PaneRow::Breakpoint { place, code, .. } if place == "app/x.rb:2" && code == "b = 2"));
    // Show Debugger gives the evaluate line the keys, on the variables.
    f.view.update(&mut v, |r, _| r.debug_focus = crate::debug_panel::DebugFocus::List);
    f.view.update_in(&mut v, |r, w, cx| r.run(CommandId::ShowDebugger, w, cx));
    assert_eq!(f.view.read_with(&v, |r, _| (r.debug_focus, r.session().state().debug().unwrap().tab)), (crate::debug_panel::DebugFocus::Evaluate, code_core::session::DebugTab::Variables));
    v.simulate_keystrokes("escape");
    v.simulate_keystrokes("alt-1");
    // Alt+F8: the Evaluate window, with the name at the caret; Shift+Enter a new line, Enter evaluates, Esc closes.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Select(Selection { anchor: 0, head: 0 }), cx));
    v.simulate_keystrokes("alt-f8");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| matches!(r.modal, Some(Modal::Evaluate { .. }))));
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().evaluate_window().unwrap().text.clone()), "a");
    v.simulate_input("x = a");
    v.simulate_keystrokes("shift-enter");
    v.simulate_input("x + 1");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().evaluate_window().unwrap().text.clone()), "x = a\nx + 1");
    v.simulate_keystrokes("up home");
    v.simulate_input("y = 0; ");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().evaluate_window().unwrap().text.clone()), "y = 0; x = a\nx + 1", "Up and Home move by line");
    v.simulate_keystrokes("enter");
    draw(&mut v);
    let rows = f.view.read_with(&v, |r, _| r.evaluate_layout().unwrap().rows.iter().map(|(_, _, row, _)| row.clone()).collect::<Vec<_>>());
    assert!(matches!(&rows[0], code_core::session::PaneRow::Variable { name, .. } if name == "y = 0; x = a …"), "{rows:?}");
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().state().evaluate_window().is_none()));
    // Narrow: one column, Frames a tab of its own.
    v.simulate_resize(size(px(480.0), px(700.0)));
    draw(&mut v);
    let pane = f.view.read_with(&v, |r, _| r.debug_pane_drawn.clone().unwrap());
    assert_eq!(pane.tabs[0].1, code_core::session::DebugTab::Frames);
    v.simulate_resize(size(px(1000.0), px(700.0)));
    draw(&mut v);
    // Enter on the frame row opens its line; a dialog keeps a click in the column.
    v.simulate_keystrokes("ctrl-shift-a");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.modal.is_some()));
    click_column(&mut v, &f, 3);
    assert!(f.view.read_with(&v, |r, _| r.session().state().breakpoints().at(&path, 3).is_none()), "the dialog took the click");
}

#[gpui::test]
fn gui_run_and_debug_choose_from_their_own_lists(cx: &mut TestAppContext) {
    let (f, _) = ruby_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(900.0), px(500.0)));
    v.simulate_keystrokes("alt-shift-f9");
    settle(cx, &f, |r| r.session().state().navigation().is_some_and(|n| !n.pending && !n.rows.is_empty()));
    let rows = f.view.read_with(&v, |r, _| r.navigation_rows());
    assert_eq!(rows[0].0, "Debug");
    assert!(rows.iter().any(|(l, _)| l == "Seed — rake db:seed"), "{rows:?}");
    assert!(rows.iter().any(|(l, _)| l == "Ruby: app/x.rb — ruby app/x.rb"), "{rows:?}");
    assert!(rows[2].0.contains("Enter debugs"), "{rows:?}");
    let kinds = f.view.read_with(&v, |r, _| r.session().state().navigation().unwrap().rows.iter().map(|row| row.run).collect::<Vec<_>>());
    assert_eq!(kinds, [Some(code_core::run_config::Icon::Task), Some(code_core::run_config::Icon::File)], "each row knows its icon");
    // Tab stays in the chooser; Escape closes it.
    v.simulate_keystrokes("tab");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().navigation().map(|n| n.scope)), Some(code_core::navigation::Scope::Debug));
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none()));
    v.simulate_keystrokes("alt-shift-f10");
    settle(cx, &f, |r| r.session().state().navigation().is_some_and(|n| n.scope == code_core::navigation::Scope::Run && !n.pending));
    assert!(f.view.read_with(&v, |r, _| r.navigation_rows())[2].0.contains("Enter runs"));
}

#[gpui::test]
fn gui_the_breakpoint_condition_chooser_sets_the_caret_lines_condition(cx: &mut TestAppContext) {
    let (f, root) = ruby_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(900.0), px(500.0)));
    draw(&mut v);
    v.simulate_keystrokes("ctrl-shift-f8");
    v.simulate_input("b > 1");
    settle(cx, &f, |r| r.session().state().navigation().is_some_and(|n| !n.pending && !n.rows.is_empty()));
    let rows = f.view.read_with(&v, |r, _| r.navigation_rows());
    assert_eq!(rows[0].0, "Breakpoint Condition");
    v.simulate_keystrokes("enter");
    draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().breakpoints().at(&root.join("app/x.rb"), 0).and_then(|b| b.condition.clone())).as_deref(), Some("b > 1"));
    assert_eq!(painted(&mut v, &f), [(0, 0, '◆')]);
}

#[gpui::test]
fn gui_while_stopped_the_pointer_on_a_variable_shows_its_value_and_inline_values_can_be_hidden(cx: &mut TestAppContext) {
    let (f, root) = ruby_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1000.0), px(700.0)));
    let path = root.join("app/x.rb");
    // Documentation on hover off: resting on a name asks nothing until the program stops.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::SetDocumentationOnHover(false), cx));
    draw(&mut v);
    let shown = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.session().state().documentation().map(|d| (d.debug, d.preview.doc.source.to_string())));
    let over_a = f.view.read_with(&v, |r, _| r.source_point(0, 2, 4)).expect("line 3's `a`");
    v.simulate_mouse_move(point(px(over_a.0), px(over_a.1)), None, Modifiers::default());
    cx.executor().advance_clock(DOC_REST);
    drain(cx, &f, 100);
    assert_eq!(shown(&mut v), None);
    v.simulate_mouse_move(point(px(5.0), px(5.0)), None, Modifiers::default());
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_stop_for_tests(&path, 3); cx.notify(); });
    draw(&mut v);
    let before = std::fs::read(&path).unwrap();
    v.simulate_mouse_move(point(px(over_a.0), px(over_a.1)), None, Modifiers::default());
    cx.executor().advance_clock(DOC_REST);
    settle(cx, &f, |r| r.session().state().documentation().is_some());
    let (debug, text) = shown(&mut v).unwrap();
    assert!(debug && text.contains("`a`") && text.contains("Integer") && text.contains('1'), "{text}");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.doc_popup_bounds()).is_some(), "a popup is drawn");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    // Moving away closes it.
    v.simulate_mouse_move(point(px(5.0), px(5.0)), None, Modifiers::default());
    cx.executor().advance_clock(DOC_GRACE);
    drain(cx, &f, 100);
    assert_eq!(shown(&mut v), None);
    // Ctrl+Q with the caret on `a` (line 3 is `c = a + b`): its value, though no language server runs.
    let at = f.view.read_with(&v, |r, _| r.session().state().current_source().unwrap().line_range(2).unwrap().start + 4);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Select(Selection { anchor: at, head: at }), cx));
    v.simulate_keystrokes("ctrl-q");
    settle(cx, &f, |r| r.session().state().documentation().is_some());
    assert_eq!(shown(&mut v).map(|(debug, _)| debug), Some(true));
    v.simulate_keystrokes("escape");
    assert_eq!(shown(&mut v), None);
    // Show Values Inline, from the command menu, hides the values beside the lines; again shows them.
    let inline = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.inline_problem_labels()).into_iter().filter(|(_, t, _)| t.contains(" = ")).count();
    assert!(inline(&mut v) > 0);
    for (on, expect) in [(false, 0), (true, 1)] {
        v.simulate_keystrokes("ctrl-shift-a");
        type_text(&mut v, "Show Values Inline");
        settle(cx, &f, |r| r.session().state().navigation().is_some_and(|n| !n.pending && n.rows.iter().any(|row| row.action() == Some(CommandId::InlineValues))));
        let row = f.view.read_with(&v, |r, _| r.session().state().navigation().unwrap().rows.iter().position(|row| row.action() == Some(CommandId::InlineValues))).unwrap();
        for _ in 0..row { v.simulate_keystrokes("down"); }
        v.simulate_keystrokes("enter");
        draw(&mut v);
        assert_eq!(f.view.read_with(&v, |r, _| r.session().state().inline_values()), on);
        assert_eq!(inline(&mut v).min(1), expect);
    }
}

#[gpui::test]
fn gui_the_run_configurations_dialog_edits_fields_adds_by_kind_and_applies_on_ok(cx: &mut TestAppContext) {
    use code_core::session::DialogButton;
    let (f, root) = ruby_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(700.0)));
    draw(&mut v);
    let file = root.join(".lenz/run.toml");
    let before = std::fs::read_to_string(&file).unwrap();
    // From the command menu.
    v.simulate_keystrokes("ctrl-shift-a");
    type_text(&mut v, "Edit Run Configurations");
    settle(cx, &f, |r| r.session().state().navigation().is_some_and(|n| !n.pending && n.rows.first().and_then(|row| row.action()) == Some(CommandId::EditRunConfigurations)));
    v.simulate_keystrokes("enter");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| matches!(r.modal, Some(Modal::RunDialog { .. }))));
    let layout = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.run_dialog_layout().expect("drawn"));
    let l = layout(&mut v);
    assert_eq!(l.tree.iter().map(|(_, row, _)| row.label.as_str()).collect::<Vec<_>>(), ["Rake", "Seed", "Tools", "proj · Ruby"]);
    assert_eq!(l.fields.iter().map(|s| s.view.label).collect::<Vec<_>>(), ["Name", "Task", "Task arguments", "Environment", "Environment variables", "Ruby arguments", "Working directory"]);
    let value = |v: &mut VisualTestContext, id| f.view.read_with(v, |r, _| r.session().state().run_dialog().unwrap().fields().into_iter().find(|x| x.id == id).unwrap().value);
    // The Name field has the keys, its text selected: typing replaces it; Tab goes on to the task.
    v.simulate_input("Seed all");
    assert_eq!(value(&mut v, "name"), "Seed all");
    v.simulate_keystrokes("tab");
    v.simulate_keystrokes("end");
    type_text(&mut v, "[1]");
    assert_eq!(value(&mut v, "task"), "db:seed[1]");
    // Environment: Alt+Down chooses.
    // Environment: Alt+Down opens its list, Enter takes the first.
    v.simulate_keystrokes("tab tab alt-down enter");
    assert_eq!(value(&mut v, "environment"), "development");
    draw(&mut v);
    // + opens the kinds; a click adds an RSpec one, a click on its field types there.
    let add = layout(&mut v).tools[0].0.center();
    v.simulate_click(add, Modifiers::default());
    draw(&mut v);
    let rspec = layout(&mut v).menu.unwrap().rows.iter().find(|(.., c)| c.kind == &code_core::run_config::ruby::RSPEC).unwrap().0.center();
    v.simulate_click(rspec, Modifiers::default());
    draw(&mut v);
    type_text(&mut v, "Models");
    let l = layout(&mut v);
    assert_eq!(l.tree.iter().map(|(_, row, _)| row.label.as_str()).collect::<Vec<_>>(), ["Rake", "Seed all", "RSpec", "Models", "Tools", "proj · Ruby"]);
    let target = l.fields.iter().find(|s| s.view.id == "path").unwrap().field.center();
    v.simulate_click(target, Modifiers::default());
    type_text(&mut v, "spec/models");
    assert_eq!(value(&mut v, "path"), "spec/models");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before, "nothing written before OK");
    draw(&mut v);
    let ok = layout(&mut v).buttons.iter().find(|(_, b, _)| *b == DialogButton::Ok).unwrap().0.center();
    v.simulate_click(ok, Modifiers::default());
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().state().run_dialog().is_none()));
    let list = code_core::run_config::read(&root).unwrap().configurations;
    assert_eq!(list.iter().map(|c| (c.name.as_str(), c.text("task").or(c.text("path")), c.text("environment"))).collect::<Vec<_>>(),
        [("Seed all", Some("db:seed[1]"), Some("development")), ("Models", Some("spec/models"), None)]);
    // Escape cancels: nothing written.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(code_core::session::DialogCommand::Open(None)), cx));
    type_text(&mut v, "Gone");
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().state().run_dialog().is_none()));
    assert!(!std::fs::read_to_string(&file).unwrap().contains("Gone"));
    // Small windows: drawn without panics, fields scrolled.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(code_core::session::DialogCommand::Open(None)), cx));
    for (w, h) in [(400.0, 260.0), (160.0, 120.0), (1.0, 1.0)] {
        v.simulate_resize(size(px(w), px(h)));
        draw(&mut v);
        v.simulate_keystrokes("tab");
    }
    v.simulate_keystrokes("escape");
}

#[gpui::test]
fn gui_the_dialog_says_why_lenz_cannot_use_an_entry_and_leaves_it_as_written(cx: &mut TestAppContext) {
    let (f, root) = ruby_project(cx);
    let file = root.join(".lenz/run.toml");
    std::fs::write(&file, "[[configuration]]\nname = \"API\"\nkind = \"zig\"\npackage = \"./cmd/api\"\n").unwrap();
    let before = std::fs::read_to_string(&file).unwrap();
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(700.0)));
    f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(code_core::session::DialogCommand::Open(None)), cx));
    draw(&mut v);
    let l = f.view.read_with(&v, |r, _| r.run_dialog_layout().unwrap());
    assert_eq!(l.tree.iter().map(|(_, row, _)| row.label.as_str()).collect::<Vec<_>>(), ["Not understood", "API", "Tools", "proj · Ruby"]);
    let (_, name, why) = l.broken.as_ref().expect("the reason is drawn");
    assert_eq!((name.as_str(), why.concat().as_str()), ("API", "Lenz does not know the kind “zig”"));
    assert!(l.fields.is_empty() && l.links.iter().filter(|(_, link)| *link == crate::run_dialog::Link::OpenFile).count() == 2, "the file opens from beside the reason");
    assert_eq!(l.tools.iter().map(|(_, _, on)| *on).collect::<Vec<_>>(), [true, true, false], "it can be removed, not copied");
    v.simulate_input("Mine");
    v.simulate_keystrokes("enter");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none()));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
}

#[gpui::test]
fn gui_the_add_menu_scrolls_in_a_low_window_and_clicks_take_the_row_they_are_on(cx: &mut TestAppContext) {
    let (f, _) = ruby_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(640.0), px(260.0)));
    f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(code_core::session::DialogCommand::Open(None)), cx));
    draw(&mut v);
    let layout = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.run_dialog_layout().expect("drawn"));
    let kind = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.session().state().run_dialog().unwrap().kind());
    let choices = f.view.read_with(&v, |r, _| r.session().state().run_dialog().unwrap().choices());
    v.simulate_keystrokes("ctrl-n");
    for _ in 0..choices.len() + 3 { v.simulate_keystrokes("down") }
    draw(&mut v);
    let l = layout(&mut v);
    let (dialog, menu) = (l.bounds, l.menu.unwrap());
    let (last, ..) = menu.rows.last().unwrap();
    assert_eq!((menu.at, menu.rows.last().unwrap().1), (choices.len() - 1, choices.len() - 1));
    assert!(menu.rows.len() < choices.len(), "the window is too low for all of them");
    assert!(menu.bounds.contains(&last.center()) && last.bottom() <= menu.bounds.bottom() && menu.bounds.bottom() <= dialog.bottom(), "{last:?} in {:?} in {dialog:?}", menu.bounds);
    // A heading takes no click and no key.
    if let Some((heading, _)) = menu.headings.first() {
        v.simulate_click(heading.center(), Modifiers::default());
        assert!(f.view.read_with(&v, |r, _| matches!(r.modal, Some(Modal::RunDialog { adding: Some(_), .. }))), "the menu stays open");
    }
    let (first, _, choice) = menu.rows.first().unwrap();
    v.simulate_click(first.center(), Modifiers::default());
    draw(&mut v);
    assert_eq!(kind(&mut v), Some(choice.kind));
    v.simulate_keystrokes("ctrl-n end enter");
    assert_eq!(kind(&mut v), Some(choices.last().unwrap().kind));
    v.simulate_keystrokes("ctrl-n end home enter");
    assert_eq!(kind(&mut v), Some(choices[0].kind));
}

#[gpui::test]
fn gui_the_wheel_scrolls_the_add_menu_and_a_fields_choices(cx: &mut TestAppContext) {
    let (f, root) = ruby_project(cx);
    std::fs::create_dir_all(root.join("config/environments")).unwrap();
    for i in 0..20 { std::fs::write(root.join(format!("config/environments/e{i:02}.rb")), "").unwrap() }
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(640.0), px(300.0)));
    f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(code_core::session::DialogCommand::Open(None)), cx));
    draw(&mut v);
    let layout = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.run_dialog_layout().expect("drawn"));
    let turn = |v: &mut VisualTestContext, at: Bounds<Pixels>, rows: f32| { v.simulate_event(gpui::ScrollEvent { position: at.center(), delta: gpui::ScrollDelta::Lines(gpui::point(0.0, rows)), ..Default::default() }); draw(v) };
    // A field's choices: the highlighted one stays where it is, and the list goes no further than its end.
    v.simulate_keystrokes("tab tab tab alt-down");
    draw(&mut v);
    let list = |v: &mut VisualTestContext| { let l = layout(v); let p = l.picker.unwrap(); assert!(p.bounds.bottom() <= l.bounds.bottom() + px(0.5), "{:?} in {:?}", p.bounds, l.bounds); p };
    let p = list(&mut v);
    let all = f.view.read_with(&v, |r, _| r.session().state().run_dialog().unwrap().picker.as_ref().unwrap().shown().len());
    assert!(p.rows.len() < all && p.rows[0].1 == 0);
    turn(&mut v, p.bounds, -1.0);
    let p = list(&mut v);
    assert_eq!((p.at, p.rows[0].1), (0, 3));
    turn(&mut v, p.bounds, -100.0);
    let p = list(&mut v);
    assert_eq!((p.at, p.rows.last().unwrap().1), (0, all - 1));
    // A key goes on from the highlighted one, which comes into view.
    v.simulate_keystrokes("down");
    draw(&mut v);
    let p = list(&mut v);
    assert_eq!((p.at, p.rows[0].1), (1, 0));
    turn(&mut v, p.bounds, -1.0);
    let (row, _, option) = list(&mut v).rows[1].clone();
    v.simulate_click(row.center(), Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().run_dialog().unwrap().value("environment").to_owned()), option.value);
    // The menu of +.
    v.simulate_keystrokes("ctrl-n");
    draw(&mut v);
    let choices = f.view.read_with(&v, |r, _| r.session().state().run_dialog().unwrap().choices());
    let menu = layout(&mut v).menu.unwrap();
    assert!(menu.rows.len() < choices.len() && menu.rows[0].1 == 0);
    turn(&mut v, menu.bounds, -100.0);
    let menu = layout(&mut v).menu.unwrap();
    assert_eq!((menu.at, menu.rows.last().unwrap().1), (0, choices.len() - 1));
    let (row, _, choice) = menu.rows.last().unwrap().clone();
    v.simulate_click(row.center(), Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().run_dialog().unwrap().kind()), Some(choice.kind));
    // Opened again, it starts at its top.
    v.simulate_keystrokes("ctrl-n");
    draw(&mut v);
    assert_eq!(layout(&mut v).menu.unwrap().rows[0].1, 0);
}

#[gpui::test]
fn gui_the_dialog_imports_from_rubymine_only_with_ruby_in_the_project(cx: &mut TestAppContext) {
    let (f, root) = ruby_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(700.0)));
    let imports = |v: &mut VisualTestContext| {
        f.view.update(v, |r, cx| r.dispatch(Command::RunDialog(code_core::session::DialogCommand::Open(None)), cx));
        draw(v);
        f.view.read_with(v, |r, _| r.run_dialog_layout().unwrap().links.iter().any(|(_, l)| *l == crate::run_dialog::Link::Import))
    };
    assert!(imports(&mut v));
    let other = root.join("other");
    std::fs::create_dir_all(&other).unwrap();
    f.view.update(&mut v, |r, cx| { r.dispatch(Command::RunDialog(code_core::session::DialogCommand::Press(code_core::session::DialogButton::Cancel)), cx); r.dispatch(Command::OpenRoot(other), cx) });
    assert!(!imports(&mut v));
}

/// A click at `at`, clicked `n` times in a row (a double-click is the second of two).
fn clicks(v: &mut VisualTestContext, at: gpui::Point<Pixels>, n: usize) {
    for count in 1..=n {
        v.simulate_event(gpui::MouseDownEvent { position: at, button: gpui::MouseButton::Left, modifiers: Modifiers::default(), click_count: count, first_mouse: false });
        v.simulate_event(gpui::MouseUpEvent { position: at, button: gpui::MouseButton::Left, modifiers: Modifiers::default(), click_count: count });
    }
}

#[gpui::test]
fn gui_the_debuggers_text_fields_select_by_clicks_and_take_the_edit_shortcuts(cx: &mut TestAppContext) {
    let (f, root) = ruby_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(700.0)));
    draw(&mut v);
    let selected = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.field_source().and_then(|(_, t, c)| c.selection(t).map(|s| t[s].to_owned())));
    // The dialog's fields: a double-click takes the word, a triple-click all; Cmd+A and Cmd+V (Ctrl on Linux) replace.
    f.view.update_in(&mut v, |r, w, cx| r.run(CommandId::EditRunConfigurations, w, cx));
    draw(&mut v);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(code_core::session::DialogCommand::SetField("name", "Seed all".into())), cx));
    draw(&mut v);
    let name = f.view.read_with(&v, |r, _| r.run_dialog_layout().unwrap()).fields.iter().find(|s| s.view.id == "name").unwrap().field;
    let on_seed = gpui::point(name.origin.x + px(24.0), name.center().y);
    clicks(&mut v, on_seed, 2);
    assert_eq!(selected(&mut v).as_deref(), Some("Seed"), "a double-click takes the word");
    clicks(&mut v, on_seed, 3);
    assert_eq!(selected(&mut v).as_deref(), Some("Seed all"), "a triple-click takes it all");
    let value = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.session().state().run_dialog().unwrap().value("name").to_owned());
    for (mac, m) in [(false, "ctrl"), (true, "cmd")] {
        f.view.update(&mut v, |r, _| r.set_mac_keys_for_test(mac));
        v.write_to_clipboard(ClipboardItem::new_string(format!("pasted {m}")));
        v.simulate_keystrokes(&format!("{m}-a {m}-v"));
        assert_eq!(value(&mut v), format!("pasted {m}"));
    }
    v.simulate_keystrokes("escape");
    draw(&mut v);
    // The evaluate line and the Evaluate window, the same.
    let path = root.join("app/x.rb");
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_stop_for_tests(&path, 2); cx.notify(); });
    draw(&mut v);
    f.view.update_in(&mut v, |r, w, cx| r.run(CommandId::ShowDebugger, w, cx));
    v.simulate_input("a.size + b");
    draw(&mut v);
    let line = f.view.read_with(&v, |r, _| r.debug_pane_drawn.as_ref().unwrap().evaluate.unwrap());
    let x = f.view.read_with(&v, |r, _| r.char_w);
    clicks(&mut v, gpui::point(line.origin.x + px(30.0 * crate::frame::ui_scale(1.0) + 3.5 * x), line.center().y), 2);
    assert_eq!(selected(&mut v).as_deref(), Some("size"), "the evaluate line: a double-click takes the word");
    for (mac, m) in [(false, "ctrl"), (true, "cmd")] {
        f.view.update(&mut v, |r, _| r.set_mac_keys_for_test(mac));
        v.write_to_clipboard(ClipboardItem::new_string("Post.first".into()));
        v.simulate_keystrokes(&format!("{m}-a {m}-v"));
        assert_eq!(f.view.read_with(&v, |r, _| r.session().state().debug().unwrap().evaluate.clone()), "Post.first");
    }
    v.simulate_keystrokes("escape alt-f8");
    draw(&mut v);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Debug(code_core::session::DebugCommand::SetWindowText("x = 1\ntwice(x)".into())), cx));
    draw(&mut v);
    let code = f.view.read_with(&v, |r, _| r.evaluate_layout().unwrap().code);
    clicks(&mut v, gpui::point(code.origin.x + px(10.0 * crate::frame::ui_scale(1.0) + 2.5 * x), code.origin.y + px(6.0 * crate::frame::ui_scale(1.0)) + px(crate::line_h() * 1.5)), 2);
    assert_eq!(selected(&mut v).as_deref(), Some("twice"), "the Evaluate window: a double-click takes the word on its line");
    v.write_to_clipboard(ClipboardItem::new_string("a + 1".into()));
    v.simulate_keystrokes("ctrl-a ctrl-v");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().evaluate_window().unwrap().text.clone()), "a + 1");
}

#[gpui::test]
fn gui_a_stop_brings_the_window_forward_unless_turned_off(cx: &mut TestAppContext) {
    let (f, root) = ruby_project(cx);
    let mut v = visual(cx, &f);
    let path = root.join("app/x.rb");
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_stop_for_tests(&path, 2); cx.notify(); });
    draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| r.raised_for_test), 1, "a stop raises the window once");
    draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| r.raised_for_test), 1, "and only once");
    assert!(f.view.read_with(&v, |r, _| r.session().state().focus_on_breakpoint()), "on by default");
    f.view.update_in(&mut v, |r, w, cx| r.run(CommandId::FocusOnBreakpoint, w, cx));
    assert!(!f.view.read_with(&v, |r, _| r.session().state().focus_on_breakpoint()));
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_stop_for_tests(&path, 3); cx.notify(); });
    draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| r.raised_for_test), 1, "turned off, a stop leaves the window where it is");
}

#[gpui::test]
fn gui_the_top_bar_runs_the_chosen_configuration_and_chooses_another(cx: &mut TestAppContext) {
    let (f, _root) = ruby_project(cx);
    settle(cx, &f, |r| r.session().state().run_selected().is_some());
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(700.0)));
    draw(&mut v);
    let bar = f.view.read_with(&v, |r, _| r.nav_buttons());
    let at = |id: CommandId| bar.iter().find(|b| b.2 == id).map(|b| point(px((b.0 + b.1) / 2.0), px(crate::frame::toolbar_h() / 2.0)));
    let chooser = bar.iter().find(|b| b.2 == CommandId::ChooseRunConfiguration).expect("the configuration's button");
    assert_eq!(chooser.4, "Seed", "it names the chosen configuration");
    assert!(at(CommandId::RunSelectedConfiguration).is_some() && at(CommandId::DebugSelectedConfiguration).is_some());
    assert!(at(CommandId::StopLaunch).is_none(), "Stop only while something runs");
    // Its list: the configurations, then Edit Run Configurations….
    v.simulate_click(at(CommandId::ChooseRunConfiguration).unwrap(), Modifiers::default());
    settle(cx, &f, |r| r.session().state().navigation().is_some_and(|n| n.scope == code_core::navigation::Scope::Configurations && !n.pending));
    v.simulate_keystrokes("escape");
    // Run starts it (here the program is refused, and says why, as from the menu).
    let before = f.view.read_with(&v, |r, _| r.session().status_message());
    v.simulate_click(at(CommandId::RunSelectedConfiguration).unwrap(), Modifiers::default());
    let ran = f.view.read_with(&v, |r, _| r.session().state().terminal().active().is_some_and(|t| t.label() == "Seed") || r.session().status_message() != before);
    assert!(ran, "the click ran the chosen configuration");
    // A narrow window leaves the widget out before the search field.
    v.simulate_resize(size(px(600.0), px(500.0)));
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.nav_buttons().iter().all(|b| b.2 != CommandId::ChooseRunConfiguration)));
}

/// A project whose configurations each run until they are stopped.
#[cfg(target_os = "linux")]
fn programs_project(cx: &mut TestAppContext, names: &[&str]) -> (Fixture, PathBuf) {
    let (f, root) = ruby_project(cx);
    let runs: String = names.iter().map(|n| format!("[[configuration]]\nname = \"{n}\"\nkind = \"command\"\nprogram = \"sleep\"\nargs = [\"30\"]\n")).collect();
    std::fs::write(root.join(".lenz/run.toml"), runs).unwrap();
    f.view.update(cx, |r, cx| r.dispatch(Command::SelectRunConfiguration(names[0].into()), cx));
    settle(cx, &f, |r| r.session().state().run_selected() == Some(names[0]));
    (f, root)
}

#[cfg(target_os = "linux")]
fn runs(r: &ReaderView, name: &str) -> bool { r.session().running(name).is_some() }

/// Starts `name` and waits until its program runs, so a Stop reaches the program.
#[cfg(target_os = "linux")]
fn start_program(cx: &mut TestAppContext, f: &Fixture, name: &str) {
    f.view.update(cx, |r, cx| r.dispatch(Command::Launch { name: name.into(), debug: false }, cx));
    settle(cx, f, |r| r.session().state().terminal().view(code_core::terminal::Panel::Run).tabs().any(|t| t.label() == name && t.running()));
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn gui_the_run_widget_follows_its_program_and_its_list_stops_another(cx: &mut TestAppContext) {
    use code_core::terminal::Panel;
    let (f, _root) = programs_project(cx, &["web", "api", "job"]);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(700.0)));
    draw(&mut v);
    let bar = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.nav_buttons());
    let ids = |v: &mut VisualTestContext| bar(v).iter().rev().map(|b| b.2).filter(|id| matches!(id, CommandId::RunSelectedConfiguration | CommandId::Relaunch | CommandId::DebugSelectedConfiguration | CommandId::StopLaunch)).collect::<Vec<_>>();
    let at = |v: &mut VisualTestContext, id: CommandId| bar(v).iter().find(|b| b.2 == id).map(|b| point(px((b.0 + b.1) / 2.0), px(crate::frame::toolbar_h() / 2.0))).expect("its button");
    // Another program does not give the widget a Stop.
    start_program(cx, &f, "api");
    f.view.update(cx, |r, cx| r.dispatch(Command::SelectRunConfiguration("web".into()), cx));
    draw(&mut v);
    assert_eq!(ids(&mut v), [CommandId::RunSelectedConfiguration, CommandId::DebugSelectedConfiguration]);
    let chooser = |v: &mut VisualTestContext| bar(v).into_iter().find(|b| b.2 == CommandId::ChooseRunConfiguration).unwrap();
    let quiet = chooser(&mut v);
    let run = at(&mut v, CommandId::RunSelectedConfiguration);
    v.simulate_click(run, Modifiers::default());
    settle(cx, &f, |r| r.session().state().terminal().view(Panel::Run).tabs().any(|t| t.label() == "web" && t.running()));
    draw(&mut v);
    assert_eq!(ids(&mut v), [CommandId::Relaunch, CommandId::DebugSelectedConfiguration, CommandId::StopLaunch]);
    let marked = chooser(&mut v);
    assert!(marked.1 - marked.0 > quiet.1 - quiet.0, "its state's mark before the name");
    // Its list: a Stop on each running row; the list stays and follows.
    let list = at(&mut v, CommandId::ChooseRunConfiguration);
    v.simulate_click(list, Modifiers::default());
    draw(&mut v);
    let stop = |v: &mut VisualTestContext, name: &str| f.view.read_with(v, |r, _| {
        let row = r.session().state().navigation().unwrap().rows.iter().position(|row| row.label == name).unwrap();
        r.navigation_stop_bounds(row).map(|b| b.center())
    });
    assert!(stop(&mut v, "job").is_none(), "nothing to stop");
    let api = stop(&mut v, "api").expect("a Stop on the running row");
    v.simulate_click(api, Modifiers::default());
    settle(cx, &f, |r| !runs(r, "api"));
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| matches!(r.modal, Some(Modal::Navigation { .. })) && r.session().state().run_selected() == Some("web") && runs(r, "web")));
    assert!(stop(&mut v, "api").is_none());
    // Stop's key: the highlighted row's program.
    let selected = f.view.read_with(&v, |r, _| r.session().state().navigation().unwrap().rows.iter().position(|row| row.label == "web").unwrap());
    for _ in 0..selected { v.simulate_keystrokes("down"); }
    if let Some(up) = f.view.read_with(&v, |r, _| match r.modal { Some(Modal::Navigation { at, .. }) => at.checked_sub(selected), _ => None }) { for _ in 0..up { v.simulate_keystrokes("up"); } }
    v.simulate_keystrokes("ctrl-shift-f2");
    settle(cx, &f, |r| !runs(r, "web"));
    // A click elsewhere on a row chooses it.
    draw(&mut v);
    let job = f.view.read_with(&v, |r, _| r.navigation_row_center(r.session().state().navigation().unwrap().rows.iter().position(|row| row.label == "job").unwrap()));
    v.simulate_click(job, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().state().run_selected() == Some("job")));
    // The Run window's buttons are its front tab's, whatever the widget has.
    start_program(cx, &f, "job");
    start_program(cx, &f, "api");
    f.view.update(cx, |r, cx| r.dispatch(Command::SelectRunConfiguration("job".into()), cx));
    draw(&mut v);
    let heading = |v: &mut VisualTestContext, id: CommandId| f.view.read_with(v, |r, _| r.terminal_layout(Panel::Run).unwrap().buttons.iter().find(|b| b.1 == id).expect("in the heading").0.center());
    let stop = heading(&mut v, CommandId::StopLaunch);
    v.simulate_click(stop, Modifiers::default());
    settle(cx, &f, |r| !runs(r, "api"));
    assert!(f.view.read_with(&v, |r, _| runs(r, "job") && r.session().state().terminal().prompt().is_none()));
    draw(&mut v);
    let again = heading(&mut v, CommandId::Relaunch);
    v.simulate_click(again, Modifiers::default());
    settle(cx, &f, |r| runs(r, "api") && runs(r, "job"));
    // The widget's own Stop: the chosen one's.
    draw(&mut v);
    let stop = at(&mut v, CommandId::StopLaunch);
    v.simulate_click(stop, Modifiers::default());
    settle(cx, &f, |r| !runs(r, "job"));
    assert!(f.view.read_with(&v, |r, _| runs(r, "api")));
    // The narrowest window that shows the widget keeps its buttons apart; a narrower one leaves it out whole.
    start_program(cx, &f, "job");
    let shown = (600..900).step_by(10).find(|w| {
        v.simulate_resize(size(px(*w as f32), px(500.0)));
        draw(&mut v);
        !ids(&mut v).is_empty()
    }).expect("a width that shows it");
    assert_eq!(ids(&mut v), [CommandId::Relaunch, CommandId::DebugSelectedConfiguration, CommandId::StopLaunch], "at {shown}");
    let mut spans: Vec<(f32, f32)> = bar(&mut v).iter().map(|b| (b.0, b.1)).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(spans.windows(2).all(|w| w[0].1 <= w[1].0) && spans.iter().all(|s| s.1 <= shown as f32), "{spans:?}");
}

#[gpui::test]
fn gui_the_environment_and_working_directory_open_lists_to_choose_from(cx: &mut TestAppContext) {
    let (f, root) = ruby_project(cx);
    std::fs::create_dir_all(root.join("config/environments")).unwrap();
    std::fs::write(root.join("config/environments/staging.rb"), "").unwrap();
    settle(cx, &f, |r| r.session().state().project().is_some_and(|p| p.dirs().any(|d| d == "app")));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(700.0)));
    draw(&mut v);
    f.view.update_in(&mut v, |r, w, cx| r.run(CommandId::EditRunConfigurations, w, cx));
    draw(&mut v);
    let layout = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.run_dialog_layout().unwrap());
    let value = |v: &mut VisualTestContext, id| f.view.read_with(v, |r, _| r.session().state().run_dialog().unwrap().value(id).to_owned());
    let button = |v: &mut VisualTestContext, id| layout(v).fields.iter().find(|s| s.view.id == id).and_then(|s| s.choice).expect("the field's button").center();
    // Environment: its ▾ opens the list (the app's own environments too); the arrows and Enter set it.
    let env = button(&mut v, "environment");
    v.simulate_click(env, Modifiers::default());
    draw(&mut v);
    let labels: Vec<String> = layout(&mut v).picker.expect("the list").rows.iter().map(|(_, _, o)| o.label.clone()).collect();
    assert_eq!(labels, ["development", "test", "production", "staging"]);
    v.simulate_keystrokes("down down down enter");
    assert_eq!(value(&mut v, "environment"), "staging");
    assert!(layout(&mut v).picker.is_none(), "Enter closes it");
    // Working directory: its folder button lists the project's folders; typing narrows, a click sets.
    let cwd = button(&mut v, "cwd");
    v.simulate_click(cwd, Modifiers::default());
    draw(&mut v);
    assert_eq!(layout(&mut v).picker.unwrap().rows.first().map(|(_, _, o)| o.label.clone()).as_deref(), Some("the project folder"));
    v.simulate_input("app");
    draw(&mut v);
    let row = layout(&mut v).picker.unwrap().rows.iter().find(|(_, _, o)| o.value == "app").map(|(b, ..)| b.center()).expect("app listed");
    v.simulate_click(row, Modifiers::default());
    assert_eq!(value(&mut v, "cwd"), "app");
    // Alt+Down opens it from the keyboard too; Escape closes it and leaves the dialog open.
    v.simulate_click(cwd, Modifiers::default());
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| matches!(r.modal, Some(Modal::RunDialog { .. })) && r.session().state().run_dialog().unwrap().picker.is_none()));
}

/// The debugger's answers for a long array: `report_views` holds forty hashes, each its whole text far wider than a row.
fn answer_array(command: &str, args: &serde_json::Value) -> serde_json::Value {
    use serde_json::json;
    match command {
        "evaluate" => json!({"result": "[{\"id\"=>0, …}]", "type": "Array", "variablesReference": 90}),
        "variables" if args["variablesReference"] == 90 => json!({"variables": (0..40).map(|i| json!({"name": i.to_string(), "value": format!("{{\"id\"=>{i}, \"name\"=>\"{}\"}}", "x".repeat(300)), "type": "Hash", "variablesReference": 0})).collect::<Vec<_>>()}),
        _ => json!({}),
    }
}

#[gpui::test]
fn gui_the_evaluate_windows_answer_scrolls_and_copies_a_selected_value_whole(cx: &mut TestAppContext) {
    let (f, root) = ruby_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1000.0), px(700.0)));
    let path = root.join("app/x.rb");
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_stop_for_tests(&path, 2); cx.notify(); });
    draw(&mut v);
    v.simulate_keystrokes("alt-f8");
    v.simulate_keystrokes("ctrl-a");
    v.simulate_input("report_views");
    v.simulate_keystrokes("enter");
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_answer_for_tests(answer_array); cx.notify(); });
    draw(&mut v);
    // Open the array: its forty rows are more than the window holds.
    let first_row = f.view.read_with(&v, |r, _| r.evaluate_layout().unwrap().rows[0].0);
    v.simulate_click(first_row.center(), Modifiers::default());
    v.simulate_keystrokes("right");
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_answer_for_tests(answer_array); cx.notify(); });
    draw(&mut v);
    let total = f.view.read_with(&v, |r, _| r.session().state().evaluate_rows().len());
    let (shown, first) = f.view.read_with(&v, |r, _| { let l = r.evaluate_layout().unwrap(); (l.rows.len(), l.first) });
    assert!(total > shown + 10 && first == 0, "{total} rows, {shown} shown");
    // The wheel scrolls the answer (a notch is three rows; a trackpad's pixels add up), not past its end.
    let over = f.view.read_with(&v, |r, _| r.evaluate_layout().unwrap().rows[1].0.center());
    v.simulate_event(gpui::ScrollEvent { position: over, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, -1.0)), ..Default::default() });
    draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| r.evaluate_layout().unwrap().first), 3);
    v.simulate_event(gpui::ScrollEvent { position: over, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, -100.0)), ..Default::default() });
    draw(&mut v);
    let (first, shown) = f.view.read_with(&v, |r, _| { let l = r.evaluate_layout().unwrap(); (l.first, l.rows.len()) });
    assert_eq!(first + shown, total, "the last row at the bottom");
    // A click selects a row; the platform's Copy copies its value whole, not the cut row.
    let (row, i) = f.view.read_with(&v, |r, _| { let l = r.evaluate_layout().unwrap(); let (b, i, ..) = &l.rows[shown - 1]; (*b, *i) });
    v.simulate_click(gpui::point(row.center().x, row.center().y), Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().evaluate_window().unwrap().at), Some(i));
    v.simulate_keystrokes("ctrl-c");
    let copied = v.read(|cx| cx.read_from_clipboard().and_then(|item| item.text())).unwrap_or_default();
    assert_eq!(copied, format!("{{\"id\"=>39, \"name\"=>\"{}\"}}", "x".repeat(300)));
    assert!(f.view.read_with(&v, |r, _| r.modal.is_some()), "the window stays");
}

#[gpui::test]
fn gui_the_debug_toolbar_is_icons_named_by_tooltips_and_mutes_the_breakpoints(cx: &mut TestAppContext) {
    use code_core::session::DebugTool;
    let (f, root) = ruby_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(700.0)));
    let path = root.join("app/x.rb");
    f.view.update(&mut v, |r, cx| r.dispatch(Command::ToggleBreakpoint { line: Some(0) }, cx));
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_stop_for_tests(&path, 2); cx.notify(); });
    draw(&mut v);
    // Every tool as an icon of one size, in RubyMine's order, then Hide and ×.
    let buttons = f.view.read_with(&v, |r, _| r.results_buttons());
    let tools: Vec<DebugTool> = buttons.iter().filter_map(|(_, id, _)| DebugTool::of(*id)).collect();
    assert_eq!(tools, DebugTool::ALL);
    let widths: Vec<f32> = buttons.iter().filter(|(_, id, _)| DebugTool::of(*id).is_some()).map(|(b, ..)| f32::from(b.size.width)).collect();
    assert!(widths.windows(2).all(|w| w[0] == w[1]) && widths[0] < 40.0, "icons, not words: {widths:?}");
    let at = |v: &mut VisualTestContext, tool: DebugTool| f.view.read_with(v, |r, _| r.results_buttons().into_iter().find(|(_, id, _)| *id == tool.command()).unwrap().0.center());
    // The pointer over one names it and its key; over one that cannot run now, why.
    let resume = at(&mut v, DebugTool::Resume);
    v.simulate_mouse_move(resume, None, Modifiers::default());
    let tip = f.view.read_with(&v, |r, _| r.button_tip(resume));
    assert!(tip.as_deref().is_some_and(|t| t.starts_with("Resume") && t.contains("F9")), "{tip:?}");
    let pause = at(&mut v, DebugTool::Pause);
    assert_eq!(f.view.read_with(&v, |r, _| r.button_tip(pause)).as_deref(), Some("Pause Program — Nothing is running in the debugger"));
    // Mute: pressed, the breakpoint dimmed in the gutter, its tooltip saying so; again turns it back.
    let mute = at(&mut v, DebugTool::Mute);
    v.simulate_click(mute, Modifiers::default());
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.session().state().breakpoints_muted()));
    let tab = f.view.read_with(&v, |r, _| r.session().state().active().unwrap().id());
    assert!(f.view.read_with(&v, |r, _| matches!(r.session().state().debug_marks(tab, 0..1).first(), Some((0, code_core::session::DebugMark::Breakpoint { muted: true, .. })))));
    assert!(f.view.read_with(&v, |r, _| r.button_tip(mute)).is_some_and(|t| t.starts_with("Mute Breakpoints")));
    v.simulate_click(mute, Modifiers::default());
    assert!(!f.view.read_with(&v, |r, _| r.session().state().breakpoints_muted()));
    // View Breakpoints: the debug view's Breakpoints tab.
    let breakpoints = at(&mut v, DebugTool::Breakpoints);
    v.simulate_click(breakpoints, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().debug().unwrap().tab), code_core::session::DebugTab::Breakpoints);
    // Narrow: the toolbar draws without panicking and keeps the title's start.
    for w in [500.0, 300.0, 120.0] { v.simulate_resize(size(px(w), px(500.0))); draw(&mut v); }
}

#[gpui::test]
fn gui_the_stripe_switches_the_bottom_and_the_debug_window_has_tabs_across_it_with_the_programs_output(cx: &mut TestAppContext) {
    use code_core::session::{DebugTab, ToolWindow};
    use code_core::terminal::Panel;
    let (f, root) = ruby_project(cx);
    f.view.update(cx, |r, _| { r.session_mut_for_tests().dispatch(Command::SetToolWindowBar(true)); });
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(760.0)));
    let path = root.join("app/x.rb");
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_stop_for_tests(&path, 2); cx.notify(); });
    // Clicks are in the window's coordinates: the view starts right of the stripe.
    let win = |v: &mut VisualTestContext, p: gpui::Point<Pixels>| f.view.read_with(v, |r, _| r.global(Bounds { origin: p, size: size(px(0.0), px(0.0)) }).origin);
    let program = code_core::terminal::Program { program: "/bin/sh".into(), args: vec!["-c".into(), "printf 'Started GET /posts\\n'; exec cat".into()], env: vec![], cwd: root.clone(), label: "Debug Rails".into(), tap: None };
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_program_for_tests(program); cx.notify(); });
    draw(&mut v);
    // The stripe at the left edge: the Explorer, then the Terminal and Debug at its foot, Debug pressed.
    let stripe = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.stripe_buttons());
    let items: Vec<(frame::StripeItem, bool)> = stripe(&mut v).into_iter().map(|(_, i, on)| (i, on)).filter(|(i, _)| *i != frame::StripeItem::Tool(ToolWindow::Agents)).collect();
    assert_eq!(items, [(frame::StripeItem::Explorer, true), (frame::StripeItem::Tool(ToolWindow::Terminal), false), (frame::StripeItem::Tool(ToolWindow::Debug), true)]);
    let button = |v: &mut VisualTestContext, item| f.view.read_with(v, |r, _| r.stripe_buttons().into_iter().find(|(_, i, _)| *i == item).unwrap().0.center());
    assert!(f32::from(button(&mut v, frame::StripeItem::Explorer).x) < 0.0, "left of the view, which keeps its own coordinates");
    let terminal = button(&mut v, frame::StripeItem::Tool(ToolWindow::Terminal));
    assert!(f.view.read_with(&v, |r, _| r.button_tip(terminal)).is_some_and(|t| t.starts_with("Show / Hide Terminal")));
    // The Debug window: its tabs in one row across it, Output among them; Threads & Variables has the frames beside.
    let pane = f.view.read_with(&v, |r, _| r.debug_pane_drawn.clone().unwrap());
    assert_eq!(pane.tabs.iter().map(|(_, t, on)| (*t, *on)).collect::<Vec<_>>(), [(DebugTab::Variables, true), (DebugTab::Console, false), (DebugTab::Breakpoints, false), (DebugTab::Output, false)]);
    assert!(f32::from(pane.tabs[0].0.left()) < 20.0 && f32::from(pane.area.left()) > 200.0, "the tabs start at the window's left, the variables beside the frames");
    // Console fills the window; Output shows the program's terminal in its body, with no heading of its own.
    let tab = |v: &mut VisualTestContext, t: DebugTab| f.view.read_with(v, |r, _| r.debug_pane_drawn.as_ref().unwrap().tabs.iter().find(|(_, x, _)| *x == t).unwrap().0.center());
    let console = tab(&mut v, DebugTab::Console);
    let console = win(&mut v, console);
    v.simulate_click(console, Modifiers::default());
    draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| f32::from(r.debug_pane_drawn.as_ref().unwrap().area.left())), 0.0);
    let output = tab(&mut v, DebugTab::Output);
    let output = win(&mut v, output);
    v.simulate_click(output, Modifiers::default());
    draw(&mut v);
    let (area, layout) = f.view.read_with(&v, |r, _| (r.debug_output_area, r.terminal_layout(Panel::Run)));
    let (area, layout) = (area.expect("the output's place"), layout.expect("the program's terminal"));
    assert_eq!((layout.bounds, layout.header), (area, 0.0));
    assert!(f.view.read_with(&v, |r, _| r.session().state().bottom_panels(true)) == [false, false, false], "nothing stacked below it");
    // A click in it gives the program the keys (a Rails console takes what is typed).
    let inside = win(&mut v, area.center());
    v.simulate_click(inside, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| { let t = r.session().state().terminal(); t.focused() && t.panel() == Panel::Run }));
    // The Terminal's button: the shells take the bottom and the Debug window gives way; Debug's brings it back.
    let terminal = win(&mut v, terminal);
    v.simulate_click(terminal, Modifiers::default());
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| !r.session().state().debug_window_shown() && r.session().state().bottom_panels(true)[0]));
    let debug = button(&mut v, frame::StripeItem::Tool(ToolWindow::Debug));
    let debug = win(&mut v, debug);
    v.simulate_click(debug, Modifiers::default());
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.session().state().debug_window_shown() && !r.session().state().bottom_panels(true)[0]));
    // A narrow window: no stripe, the view has the whole width.
    v.simulate_resize(size(px(420.0), px(600.0)));
    draw(&mut v);
    assert!(stripe(&mut v).is_empty());
}

#[gpui::test]
fn gui_a_variables_right_click_menu_copies_watches_and_evaluates_and_copy_takes_the_selected_value(cx: &mut TestAppContext) {
    let (f, root) = ruby_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1000.0), px(700.0)));
    let path = root.join("app/x.rb");
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_stop_for_tests(&path, 2); cx.notify(); });
    draw(&mut v);
    let clipboard = |v: &mut VisualTestContext| v.read(|cx| cx.read_from_clipboard().and_then(|item| item.text())).unwrap_or_default();
    let menu = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| match &r.modal { Some(Modal::Context { entries, .. }) => entries.iter().filter_map(|e| match e { code_core::session::MenuEntry::Command(id) => Some(*id), _ => None }).collect::<Vec<_>>(), _ => Vec::new() });
    // The debug view: a right-click on `zz3` selects it and opens its menu; Copy Value copies it.
    let row = f.view.read_with(&v, |r, _| r.debug_pane_drawn.as_ref().unwrap().rows.iter().find(|(_, _, row, _)| matches!(row, code_core::session::PaneRow::Variable { name, .. } if name == "zz3")).map(|(b, ..)| b.center()).expect("zz3 shown"));
    v.simulate_event(gpui::MouseDownEvent { button: gpui::MouseButton::Right, position: row, modifiers: Modifiers::default(), click_count: 1, first_mouse: false });
    assert_eq!(menu(&mut v), [CommandId::CopyDebugValue, CommandId::CopyDebugName, CommandId::EvaluateDebugValue, CommandId::WatchDebugValue, CommandId::RemoveWatch]);
    v.simulate_keystrokes("enter");
    assert_eq!(clipboard(&mut v), "3");
    // Copy (its keys) takes the selected value while the variables have the keys.
    v.write_to_clipboard(gpui::ClipboardItem::new_string("old".into()));
    f.view.update_in(&mut v, |r, w, cx| r.run(CommandId::Copy, w, cx));
    assert_eq!(clipboard(&mut v), "3");
    // Evaluate Variable… opens the Evaluate window with it, evaluated.
    v.simulate_event(gpui::MouseDownEvent { button: gpui::MouseButton::Right, position: row, modifiers: Modifiers::default(), click_count: 1, first_mouse: false });
    v.simulate_keystrokes("down down enter");
    draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().evaluate_window().map(|w| w.text.clone())).as_deref(), Some("zz3"));
    assert!(f.view.read_with(&v, |r, _| matches!(r.modal, Some(Modal::Evaluate { .. }))));
    // In the window: a right-click on the answer's row opens the same menu over it (the window still drawn); Copy
    // Name copies its name; Escape returns to the window as it was.
    f.view.update(&mut v, |r, cx| { r.session_mut_for_tests().debug_answer_for_tests(|c, _| if c == "evaluate" { serde_json::json!({"result": "3", "type": "Integer", "variablesReference": 0}) } else { serde_json::json!({}) }); cx.notify(); });
    draw(&mut v);
    let answer = f.view.read_with(&v, |r, _| r.evaluate_layout().unwrap().rows[0].0.center());
    v.simulate_event(gpui::MouseDownEvent { button: gpui::MouseButton::Right, position: answer, modifiers: Modifiers::default(), click_count: 1, first_mouse: false });
    draw(&mut v);
    assert_eq!(menu(&mut v).first(), Some(&CommandId::CopyDebugValue));
    assert!(f.view.read_with(&v, |r, _| r.evaluate_layout().is_some()), "the window is drawn under its menu");
    v.simulate_keystrokes("down enter");
    assert_eq!(clipboard(&mut v), "zz3");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| matches!(r.modal, Some(Modal::Evaluate { result_focus: true, .. }))), "back to the window, its answer with the keys");
    v.simulate_event(gpui::MouseDownEvent { button: gpui::MouseButton::Right, position: answer, modifiers: Modifiers::default(), click_count: 1, first_mouse: false });
    v.simulate_keystrokes("escape");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| matches!(r.modal, Some(Modal::Evaluate { .. }))));
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn gui_the_debug_window_picks_between_programs_and_its_tools_act_on_the_one_shown(cx: &mut TestAppContext) {
    let (f, root) = programs_project(cx, &["api"]);
    let path = root.join("app/x.rb");
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(700.0)));
    start_program(cx, &f, "api");
    let two = |v: &mut VisualTestContext| { f.view.update(v, |r, cx| { r.session_mut_for_tests().debug_two_for_tests((&path, 2), (&path, 3)); cx.notify(); }); draw(v); };
    let button = |v: &mut VisualTestContext, id: CommandId| f.view.read_with(v, |r, _| r.results_buttons().into_iter().find(|(_, i, _)| *i == id).map(|(b, ..)| b));
    let shown = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| { let st = r.session().state(); (st.debug().unwrap().label.clone(), st.current_source().unwrap().line_of(st.selection().unwrap().head)) });
    let programs = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.session().state().debug_sessions().iter().map(|s| (s.label.clone(), s.running.is_some())).collect::<Vec<_>>());
    two(&mut v);
    assert_eq!(shown(&mut v), ("web".into(), 1));
    let picker = button(&mut v, CommandId::ChooseDebugSession).expect("the picker");
    v.simulate_mouse_move(picker.center(), None, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.bar_tip.as_ref().is_some_and(|(t, _)| t.starts_with("Choose Debugged Program"))));
    v.simulate_click(picker.center(), Modifiers::default());
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.session().state().navigation().is_some_and(|n| n.scope == code_core::navigation::Scope::Sessions && n.rows.len() == 2) && r.navigation_stop_bounds(0).is_none()));
    v.simulate_keystrokes("down enter");
    draw(&mut v);
    assert_eq!(shown(&mut v), ("worker".into(), 2));
    // The toolbar's Stop ends the one shown, though the run widget's program runs too.
    let stop = button(&mut v, CommandId::StopLaunch).unwrap();
    v.simulate_click(stop.center(), Modifiers::default());
    assert_eq!(programs(&mut v), [("web".into(), true), ("worker".into(), false)]);
    assert!(f.view.read_with(&v, |r, _| runs(r, "api")));
    // So does Stop's key with the keys in the Debug window; elsewhere it is the widget's.
    two(&mut v);
    f.view.update(&mut v, |r, cx| { r.results_focus = true; cx.notify(); });
    v.simulate_keystrokes("ctrl-shift-f2");
    assert_eq!(programs(&mut v), [("web".into(), false), ("worker".into(), true)]);
    assert!(f.view.read_with(&v, |r, _| runs(r, "api")));
    f.view.update(&mut v, |r, cx| { r.results_focus = false; cx.notify(); });
    v.simulate_keystrokes("ctrl-shift-f2");
    settle(cx, &f, |r| !runs(r, "api"));
    assert_eq!(programs(&mut v), [("web".into(), false), ("worker".into(), true)]);
    // A narrow window keeps the picker and the toolbar apart.
    v.simulate_resize(size(px(640.0), px(500.0)));
    draw(&mut v);
    let (picker, first) = (button(&mut v, CommandId::ChooseDebugSession).expect("the picker stays"), button(&mut v, CommandId::Relaunch).unwrap());
    assert!(picker.left() >= px(0.0) && picker.size.width > px(40.0) && picker.right() <= first.left(), "{picker:?} {first:?}");
}

#[gpui::test]
fn gui_a_compounds_programs_are_ticked_in_the_dialog(cx: &mut TestAppContext) {
    use code_core::{run_config::{COMMAND, COMPOUND}, session::{DialogButton, DialogCommand}};
    use crate::run_dialog::RunFocus;
    let (f, root) = ruby_project(cx);
    let file = root.join(".lenz/run.toml");
    let jobs: String = (0..30).map(|i| format!("[[configuration]]\nname = \"job {i:02}\"\nkind = \"command\"\nprogram = \"true\"\n")).collect();
    std::fs::write(&file, jobs).unwrap();
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(700.0)));
    f.view.update(&mut v, |r, cx| r.dispatch(Command::RunDialog(DialogCommand::Open(None)), cx));
    draw(&mut v);
    let layout = |v: &mut VisualTestContext| { draw(v); f.view.read_with(v, |r, _| r.run_dialog_layout().expect("drawn")) };
    let ticked = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.session().state().run_dialog().unwrap().members().into_iter().filter(|m| m.ticked).map(|m| m.label).collect::<Vec<_>>());
    let focus = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| match r.modal { Some(Modal::RunDialog { focus, .. }) => focus, _ => panic!("closed") });
    v.simulate_keystrokes("ctrl-n");
    // The last of the menu, which scrolls to it.
    for _ in 1..f.view.read_with(&v, |r, _| r.session().state().run_dialog().unwrap().choices().len()) { v.simulate_keystrokes("down"); }
    let menu = layout(&mut v).menu.unwrap();
    let at = menu.rows.iter().position(|(.., c)| c.kind == &COMPOUND).expect("a Compound row");
    assert_eq!((menu.rows[at - 1].2.kind, menu.rows[at - 1].2.heading, menu.rows[at].2.heading), (&COMMAND, Some("Other"), None), "under Other");
    v.simulate_click(menu.rows[at].0.center(), Modifiers::default());
    type_text(&mut v, "All");
    let l = layout(&mut v);
    assert_eq!(l.fields.iter().map(|s| s.view.label).collect::<Vec<_>>(), ["Name", "Configurations"]);
    let list = l.members.expect("the list");
    assert!(list.rows.len() < 30 && list.rows.iter().all(|(b, ..)| list.bounds.contains(&b.center()) && b.bottom() <= list.bounds.bottom()));
    // A click ticks a row and gives the list the keys; Space ticks the highlighted one.
    v.simulate_click(list.rows[2].0.center(), Modifiers::default());
    assert_eq!((ticked(&mut v), focus(&mut v)), (vec!["job 02".to_owned()], RunFocus::Members));
    v.simulate_keystrokes("down space up up up space");
    assert_eq!(ticked(&mut v), ["job 00", "job 02", "job 03"]);
    v.simulate_click(list.rows[2].0.center(), Modifiers::default());
    type_text(&mut v, "x");
    assert_eq!(ticked(&mut v), ["job 00", "job 03"], "ticked again, it is not; letters do nothing");
    assert!(layout(&mut v).fields.iter().all(|s| s.view.error.is_none()));
    // Tab leaves the list, and comes back to it.
    v.simulate_keystrokes("tab");
    assert_eq!(focus(&mut v), RunFocus::Tree);
    v.simulate_keystrokes("shift-tab");
    assert_eq!(focus(&mut v), RunFocus::Members);
    // In a low window the highlighted row stays in view; the wheel scrolls the list alone.
    v.simulate_resize(size(px(640.0), px(420.0)));
    let shown = |v: &mut VisualTestContext| { let m = layout(v).members.unwrap(); (m.at, m.rows.iter().map(|(_, i, _)| *i).collect::<Vec<_>>()) };
    for _ in 0..40 { v.simulate_keystrokes("down") }
    let (at, rows) = shown(&mut v);
    assert_eq!((at, rows.last()), (29, Some(&29)));
    assert!(!rows.contains(&0));
    let middle = layout(&mut v).members.unwrap().bounds.center();
    let turn = |v: &mut VisualTestContext, rows: f32| v.simulate_event(gpui::ScrollEvent { position: middle, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, rows)), ..Default::default() });
    turn(&mut v, 100.0);
    let (at, rows) = shown(&mut v);
    assert_eq!((at, rows.first()), (29, Some(&0)), "the highlighted row stays where it is");
    let first = layout(&mut v).members.unwrap().rows[1].clone();
    v.simulate_click(first.0.center(), Modifiers::default());
    assert_eq!((ticked(&mut v), shown(&mut v)), (["job 00", "job 01", "job 03"].map(String::from).to_vec(), (1, rows)), "a click takes the row it is on, and nothing moves");
    turn(&mut v, -100.0);
    assert_eq!(shown(&mut v).1.last(), Some(&29));
    v.simulate_keystrokes("home");
    assert_eq!(shown(&mut v).1.first(), Some(&0));
    for (w, h) in [(400.0, 260.0), (160.0, 120.0), (1.0, 1.0)] {
        v.simulate_resize(size(px(w), px(h)));
        draw(&mut v);
        v.simulate_keystrokes("down");
    }
    v.simulate_resize(size(px(1100.0), px(700.0)));
    let ok = layout(&mut v).buttons.iter().find(|(_, b, _)| *b == DialogButton::Ok).unwrap().0.center();
    v.simulate_click(ok, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.session().state().run_dialog().is_none()));
    let written = code_core::run_config::read(&root).unwrap().configurations;
    assert_eq!((written.len(), written.last().unwrap().members()), (31, &["job 03", "job 00", "job 01"].map(String::from)[..]));
}
