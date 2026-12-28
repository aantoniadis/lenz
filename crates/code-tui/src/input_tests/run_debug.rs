//! Breakpoints in the gutter, the Run and Debug choosers and the debug view, through the real mouse and keys.
use super::*;
use code_core::session::DebugMark;
use ratatui::buffer::Buffer;

const SCRIPT: &str = "a = 1\nb = 2\nc = a + b\nputs c\n";

fn buffer(a: &mut App, width: u16, height: u16) -> Buffer {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| a.draw(f)).unwrap();
    terminal.backend().buffer().clone()
}

fn ruby_project(dir: &Path) -> (App, std::path::PathBuf) {
    std::fs::create_dir_all(dir.join("app")).unwrap();
    let path = dir.join("app/x.rb");
    std::fs::write(&path, SCRIPT).unwrap();
    let mut a = app(dir);
    a.dispatch(Command::OpenRetained(path.clone()));
    settle(&mut a, |a| a.session.state().has_ruby() && a.session.state().current_source().is_some_and(|d| d.source() == path));
    (a, path)
}

/// The breakpoint column's glyph on each line's first row, as drawn (blank cells left out).
fn column(a: &App, buf: &Buffer) -> Vec<(usize, String)> {
    let g = &a.layout.panes[0];
    let x = g.debug_x.expect("a breakpoints column");
    g.debug_rows.iter().map(|&(y, line)| (line, buf[(x, y)].symbol().to_owned())).filter(|(_, s)| s != " ").collect()
}

fn click_line(a: &mut App, line: usize) {
    let g = &a.layout.panes[0];
    let y = g.debug_rows.iter().find(|(_, l)| *l == line).unwrap().0;
    click(a, g.debug_x.unwrap(), y);
}

#[test]
fn a_click_in_the_breakpoint_column_adds_and_removes_a_breakpoint_drawn_in_its_colour() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = ruby_project(dir.path());
    let buf = buffer(&mut a, 80, 20);
    assert!(column(&a, &buf).is_empty(), "a Ruby file has the column, empty");
    let g = &a.layout.panes[0];
    assert_eq!(g.debug_x, Some(g.gutter_x + g.ann + 2), "right of the two change-marker cells, left of the line number");
    click_line(&mut a, 2);
    let buf = buffer(&mut a, 80, 20);
    assert_eq!(column(&a, &buf), [(2, "●".to_owned())]);
    let palette = a.session.state().palette().clone();
    let x = a.layout.panes[0].debug_x.unwrap();
    let y = a.layout.panes[0].debug_rows.iter().find(|(_, l)| *l == 2).unwrap().0;
    assert_eq!(buf[(x, y)].fg, crate::render::color(DebugMark::Breakpoint { verified: None, conditional: false, enabled: true, muted: false }.color(&palette)));
    // The status line says what it is when the caret is on its line.
    assert!(a.session.caret_debug_tooltip().is_none());
    a.dispatch(Command::GoToLine(lenz_content::goto::LineColumn { line: 3, column: None }));
    assert_eq!(a.session.caret_debug_tooltip().as_deref(), Some("Breakpoint; click to remove"));
    // A click goes by the frame drawn for the source as it is now (the app draws after every event).
    buffer(&mut a, 80, 20);
    click_line(&mut a, 2);
    let buf = buffer(&mut a, 80, 20);
    assert!(column(&a, &buf).is_empty());
    assert!(a.session.state().breakpoints().is_empty());
    // As RubyMine's: the pointer on a line number shows a faint breakpoint where a click adds one, and the click adds
    // it there; again removes it.
    let g = &a.layout.panes[0];
    let numbers = g.debug_numbers.clone().expect("the line numbers' cells");
    let (x, y) = (numbers.end - 1, g.debug_rows.iter().find(|(_, l)| *l == 1).unwrap().0);
    a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: x, row: y, modifiers: KeyModifiers::NONE }));
    assert_eq!(a.breakpoint_hover, Some((0, 1)));
    let buf = buffer(&mut a, 80, 20);
    let dot = &buf[(a.layout.panes[0].debug_x.unwrap(), y)];
    assert_eq!((dot.symbol(), dot.fg), ("●", crate::render::color(code_core::chrome::mix(palette.bg, palette.error, 0.5))), "faint, not a breakpoint's colour");
    assert!(a.session.state().breakpoints().is_empty(), "hovering adds nothing");
    click(&mut a, x, y);
    let buf = buffer(&mut a, 80, 20);
    assert_eq!(column(&a, &buf), [(1, "●".to_owned())]);
    assert_eq!(buf[(a.layout.panes[0].debug_x.unwrap(), y)].fg, crate::render::color(DebugMark::Breakpoint { verified: None, conditional: false, enabled: true, muted: false }.color(&palette)));
    click(&mut a, x, y);
    buffer(&mut a, 80, 20);
    assert!(a.session.state().breakpoints().is_empty());
    // Off the gutter, nothing faint.
    a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: a.layout.panes[0].text.x + 2, row: y, modifiers: KeyModifiers::NONE }));
    assert_eq!(a.breakpoint_hover, None);
}

#[test]
fn a_narrow_pane_drops_the_column_and_a_plain_text_file_has_none() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = ruby_project(dir.path());
    buffer(&mut a, 14, 10);
    assert_eq!(a.layout.panes.first().and_then(|g| g.debug_x), None, "too narrow: the text keeps its 8 columns");
    std::fs::write(dir.path().join("notes.txt"), "x\n").unwrap();
    a.dispatch(Command::OpenRetained(dir.path().join("notes.txt")));
    settle(&mut a, |a| a.session.state().current_source().is_some_and(|d| d.source().ends_with("notes.txt")));
    buffer(&mut a, 80, 20);
    assert_eq!(a.layout.panes[0].debug_x, None);
    for (w, h) in [(1, 1), (2, 3), (10, 4), (0, 0)] { buffer(&mut a, w, h); }
}

#[test]
fn a_go_project_says_nothing_of_ruby() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("cmd/shop")).unwrap();
    std::fs::write(dir.path().join("go.mod"), "module example.com/shop\n").unwrap();
    let main = dir.path().join("cmd/shop/main.go");
    std::fs::write(&main, "package main\n\nfunc main() {\n}\n").unwrap();
    let mut a = app(dir.path());
    a.dispatch(Command::OpenRetained(main.clone()));
    settle(&mut a, |a| a.session.state().run_selected().is_some() && a.session.state().current_source().is_some_and(|d| d.source() == main));
    a.dispatch(Command::ToggleBreakpoint { line: Some(2) });
    let buf = buffer(&mut a, 120, 40);
    assert_eq!(column(&a, &buf), [(2, "●".to_owned())]);
    let mut screens = vec![draw_screen(&mut a, 120, 40)];
    // The form of what is found here; the menu's first group; the empty Debug window.
    a.run(CommandId::EditRunConfigurations);
    key(&mut a, KeyCode::Insert, KeyModifiers::NONE);
    let screen = draw_screen(&mut a, 120, 40);
    assert!(screen.contains("In this project") && screen.contains("Go program") && screen.contains("go test"), "{screen}");
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let screen = draw_screen(&mut a, 120, 40);
    assert!(screen.contains("Go program configuration") && screen.contains("Package "), "{screen}");
    screens.push(screen);
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    a.dispatch(Command::Debug(code_core::session::DebugCommand::Show));
    screens.push(draw_screen(&mut a, 120, 40));
    for screen in &screens { for word in ["Ruby", "Rails", "RSpec", "Minitest", "gem", "rdbg"] { assert!(!screen.contains(word), "{word}: {screen}") } }
}

#[test]
fn a_go_stop_shows_values_and_goroutines_as_go_writes_them() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = ruby_project(dir.path());
    let path = dir.path().canonicalize().unwrap().join("main.go");
    std::fs::write(&path, "package main\n\nfunc main() {\n\tprintln(v.name, err) // level\n}\n").unwrap();
    a.session.debug_stop_for_tests(&path, 4);
    settle(&mut a, |a| a.session.state().current_source().is_some_and(|d| d.source() == path));
    let screen = draw_screen(&mut a, 180, 30);
    assert!(screen.contains("// level  v = *main.visitor {name: \"Ada  L\"}  err = error nil"), "beside the line, the names the frame has: {screen}");
    assert!(screen.contains("Thread Go 1 main.main"), "{screen}");
    assert!(screen.contains("level = {main.Level} 2") && screen.contains("err = error nil"), "a type only where the value does not say it: {screen}");
    // A nil `error` is a value, not a failure.
    let buf = buffer(&mut a, 180, 30);
    let palette = a.session.state().palette().clone();
    let (x, y) = (0..30u16).find_map(|y| { let line: String = (0..180).map(|x| buf[(x, y)].symbol()).collect(); (!line.contains("println")).then(|| line.find("error nil").map(|i| (line[..i].chars().count() as u16, y))).flatten() }).unwrap();
    assert_ne!(buf[(x, y)].fg, crate::render::color(palette.error));
    assert_eq!(buf[(x, y)].fg, crate::render::color(palette.readable_on(palette.fg, palette.bg)));
}

/// A project whose Python answers nothing: a debugger's adapter that never asks for the program's tab.
#[cfg(target_os = "linux")]
fn python_project(dir: &Path) -> (App, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    for sub in [".lenz", ".venv/bin", ".venv/lib/python3.14/site-packages", "shop"] { std::fs::create_dir_all(dir.join(sub)).unwrap() }
    let dir = dir.canonicalize().unwrap();
    for (file, text) in [("seed.py", "def main():\n    size = 2\n    print(size, items)  # both\n\nmain()\n"), (".gitignore", ".venv\n"), (".venv/pyvenv.cfg", "version = 3.14.0\n"), (".venv/bin/python", "#!/bin/sh\nexec cat > /dev/null\n"),
        (".lenz/run.toml", "[[configuration]]\nname = \"Seed\"\nkind = \"python\"\nscript = \"seed.py\"\n")] { std::fs::write(dir.join(file), text).unwrap() }
    std::fs::set_permissions(dir.join(".venv/bin/python"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = dir.join("seed.py");
    let mut a = app(&dir);
    a.dispatch(Command::OpenRetained(path.clone()));
    settle(&mut a, |a| a.session.state().run_selected() == Some("Seed") && a.session.state().current_source().is_some_and(|d| d.source() == path));
    (a, path)
}

#[cfg(target_os = "linux")]
#[test]
fn a_python_stop_shows_values_as_python_writes_them() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = python_project(dir.path());
    buffer(&mut a, 180, 30);
    click_line(&mut a, 1);
    let buf = buffer(&mut a, 180, 30);
    assert_eq!(column(&a, &buf), [(1, "●".to_owned())]);
    a.session.debug_stop_for_tests(&path, 3);
    let screen = draw_screen(&mut a, 180, 30);
    assert!(screen.contains("# both  size = 2  items = ['tea  x']"), "beside the line, the names the frame has: {screen}");
    assert!(screen.contains("items = ['tea  x']") && screen.contains("cart = <shop.cart.Cart object at 0x7fc397adde80>") && screen.contains("size = {Size} 2"), "a type only where the value does not say it: {screen}");
}

#[cfg(target_os = "linux")]
#[test]
fn the_python_form_is_filled_by_mouse_and_by_keys() {
    use code_core::session::DialogButton;
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = python_project(dir.path());
    a.run(CommandId::EditRunConfigurations);
    key(&mut a, KeyCode::Insert, KeyModifiers::NONE);
    let screen = draw_screen(&mut a, 120, 40);
    assert!(screen.contains("Rails server"), "{screen}");
    let program = a.session.state().run_dialog().unwrap().choices().iter().position(|c| c.label() == "Python script or module").unwrap();
    for _ in 0..program { key(&mut a, KeyCode::Down, KeyModifiers::NONE); }
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    // By keys: the name, then the script; by the mouse: the module, which it cannot have too.
    a.handle(Event::Paste("Shop".into()));
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    a.handle(Event::Paste("seed.py".into()));
    let buf = buffer(&mut a, 120, 40);
    let (x, y) = (0..40u16).find_map(|y| { let line: String = (0..120).map(|x| buf[(x, y)].symbol()).collect(); line.find("Module ").map(|i| (line[..i].chars().count() as u16, y)) }).expect("its label");
    click(&mut a, x + 30, y);
    a.handle(Event::Paste("shop".into()));
    let dialog = |a: &App| { let d = a.session.state().run_dialog().unwrap(); (d.fields().iter().find_map(|f| f.error), d.disabled(DialogButton::Ok).is_some()) };
    let (why, refused) = dialog(&a);
    let why = why.expect("one of the two");
    assert!(refused && why.contains("script") && why.contains("module"), "{why}");
    let screen = draw_screen(&mut a, 120, 40);
    assert!(screen.contains(why), "{screen}");
    // A narrow terminal still shows it, and the keys mend it.
    let screen = draw_screen(&mut a, 60, 20);
    assert!(screen.contains("Module") && screen.contains("shop"), "{screen}");
    key(&mut a, KeyCode::BackTab, KeyModifiers::SHIFT);
    for _ in 0.."seed.py".len() { key(&mut a, KeyCode::Backspace, KeyModifiers::NONE); }
    assert_eq!(dialog(&a), (None, false));
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let list = code_core::run_config::read(dir.path()).unwrap().configurations;
    assert_eq!(list.iter().map(|c| (c.name.as_str(), c.text("script"), c.text("module"))).collect::<Vec<_>>(), [("Seed", Some("seed.py"), None), ("Shop", None, Some("shop"))]);
}

/// A Maven project with a file of its own, open.
fn java_project(dir: &Path) -> (App, std::path::PathBuf) {
    std::fs::create_dir_all(dir.join("src/main/java/shop")).unwrap();
    std::fs::write(dir.join("pom.xml"), "<project/>").unwrap();
    let path = dir.canonicalize().unwrap().join("src/main/java/shop/Main.java");
    std::fs::write(&path, "package shop;\n\nclass Main {\n    int serve(int count) {\n        return items.get(count); // size\n    }\n}\n").unwrap();
    let mut a = app(dir);
    a.dispatch(Command::OpenRetained(path.clone()));
    settle(&mut a, |a| a.session.state().current_source().is_some_and(|d| d.source() == path) && !a.session.state().hidden(CommandId::DebugConfiguration));
    (a, path)
}

#[test]
fn waiting_threads_are_seen_and_chosen() {
    use code_core::session::DebugTool;
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = java_project(dir.path());
    a.session.debug_stop_for_tests(&path, 5);
    let screen = draw_screen(&mut a, 180, 30);
    assert!(screen.contains("// size  items = ArrayList@63 size=1  count = 2"), "beside the line, the names the frame has: {screen}");
    assert!(screen.contains("size = {long} 2") && !screen.contains("{ArrayList}") && !screen.contains("{int}"), "a type only where the value does not say it: {screen}");
    // The pointer over Resume says that there is another.
    let resume = a.layout.controls.iter().find(|(id, _)| *id == DebugTool::Resume.command()).unwrap().1;
    a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: resume.x + 1, row: resume.y, modifiers: KeyModifiers::NONE }));
    let screen = draw_screen(&mut a, 180, 30);
    assert!(screen.contains("Resume Program (F9)") && screen.contains(" · 1 more thread is"), "{screen}");
    // The list by the mouse: each thread the program is stopped in says so.
    let row = |a: &App, i: u16| { let r = a.layout.debug_list.unwrap_or(a.layout.results); (r.x + 8, r.y + i) };
    let (x, y) = row(&a, 0);
    click(&mut a, x, y);
    let screen = draw_screen(&mut a, 180, 30);
    assert!(screen.contains("Thread http-1   ▾ 1 more stopped · 3 threads") && screen.contains("http-2   stopped here") && !screen.contains("Cleaner   stopped"), "{screen}");
    let (x, y) = row(&a, 1);
    click(&mut a, x, y);
    let screen = draw_screen(&mut a, 180, 30);
    assert!(screen.contains("Thread http-2   ▸ 1 more stopped · 3 threads"), "{screen}");
    // And by the keys.
    a.focus = crate::app::Focus::Results;
    a.debug_focus = crate::debug_panel::DebugFocus::List;
    key(&mut a, KeyCode::Home, KeyModifiers::NONE);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let screen = draw_screen(&mut a, 180, 30);
    assert!(screen.contains("Thread http-1   ▸ 1 more stopped · 3 threads"), "{screen}");
    for (w, h) in [(40, 12), (12, 5), (1, 1)] { draw_screen(&mut a, w, h); }
}

#[test]
fn the_java_forms_are_filled_by_mouse_and_by_keys() {
    use code_core::session::DialogButton;
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = java_project(dir.path());
    a.run(CommandId::EditRunConfigurations);
    let dialog = |a: &App| { let d = a.session.state().run_dialog().unwrap(); (d.fields().iter().find_map(|f| f.error), d.disabled(DialogButton::Ok).is_some()) };
    // The five are under one heading; each asks for what it needs, and says why it cannot be used without.
    let choices = a.session.state().run_dialog().unwrap().choices();
    let java = choices.iter().position(|c| c.heading == Some("Java, Kotlin")).expect("its heading");
    assert_eq!(choices[java..].iter().take(5).map(|c| c.label()).collect::<Vec<_>>(), ["Java application", "Kotlin application", "Maven", "Gradle", "JUnit"]);
    for (i, (name, label, value)) in [("Shop", "Main class ", "shop.Main"), ("Till", "Main class ", "shop.TillKt"), ("Web", "Goals ", "spring-boot:run"), ("Jobs", "Tasks ", "run"), ("Cart", "Test ", "shop.CartTest")].into_iter().enumerate() {
        key(&mut a, KeyCode::Insert, KeyModifiers::NONE);
        for _ in 0..java + i { key(&mut a, KeyCode::Down, KeyModifiers::NONE); }
        let screen = draw_screen(&mut a, 60, 20);
        assert!(screen.contains(&choices[java + i].label()), "in view in a narrow terminal: {screen}");
        key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        a.handle(Event::Paste(name.into()));
        let needed = i != 4;
        assert_eq!((dialog(&a).0.is_some(), dialog(&a).1), (needed, needed), "{name}: {:?}", dialog(&a));
        if let (Some(why), _) = dialog(&a) { let screen = draw_screen(&mut a, 120, 40); assert!(screen.contains(why), "{screen}"); }
        // The field by the mouse, or by the keys.
        if i % 2 == 0 {
            let buf = buffer(&mut a, 120, 40);
            let (x, y) = (0..40u16).find_map(|y| { let line: String = (0..120).map(|x| buf[(x, y)].symbol()).collect(); line.find(label).map(|i| (line[..i].chars().count() as u16, y)) }).expect("its label");
            click(&mut a, x + 30, y);
        } else {
            let at = a.session.state().run_dialog().unwrap().fields().iter().position(|f| f.label == label.trim()).unwrap();
            for _ in 0..at { key(&mut a, KeyCode::Tab, KeyModifiers::NONE); }
        }
        a.handle(Event::Paste(value.into()));
        assert_eq!(dialog(&a), (None, false), "{name}");
    }
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let list = code_core::run_config::read(dir.path()).unwrap().configurations;
    assert_eq!(list.iter().map(|c| (c.name.as_str(), c.text("main_class").or(c.text("test")).map(str::to_owned).unwrap_or_else(|| [c.list("tasks"), c.list("goals")].concat().join(" ")))).collect::<Vec<_>>(),
        [("Shop", "shop.Main".to_owned()), ("Till", "shop.TillKt".into()), ("Web", "spring-boot:run".into()), ("Jobs", "run".into()), ("Cart", "shop.CartTest".into())]);
}

/// A Cargo workspace whose program `Shop` Cargo builds until the file `built` is there, open. Its debugger says nothing.
#[cfg(target_os = "linux")]
fn rust_project(dir: &Path) -> (App, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    for sub in [".lenz", "tools", "shop/src/bin", "shop/tests", "store/src"] { std::fs::create_dir_all(dir.join(sub)).unwrap() }
    let dir = dir.canonicalize().unwrap();
    let at = dir.display();
    let run = format!("[[configuration]]\nname = \"Shop\"\nkind = \"cargo\"\npackage = \"shop\"\nenv = {{ PATH = \"{at}/tools:/usr/bin:/bin\" }}\n");
    let cargo = format!("#!/bin/sh\necho '   Compiling shop v0.1.0'\nuntil [ -e '{at}/built' ]; do sleep 0.02; done\n");
    for (file, text) in [("Cargo.toml", "[workspace]\nmembers = [\"shop\", \"store\"]\n"), ("shop/Cargo.toml", "[package]\nname = \"shop\"\n"), ("store/Cargo.toml", "[package]\nname = \"store\"\n"), ("shop/src/main.rs", "fn main() {\n    let (cart, total) = load();\n    println!(\"{cart:?} {total}\"); // both\n}\n"),
        ("shop/src/bin/seed.rs", "fn main() {}\n"), ("shop/tests/api.rs", "#[test]\nfn lists() {}\n"), ("store/src/lib.rs", ""), (".gitignore", "tools\nbuilt\n"), (".lenz/run.toml", &run), ("tools/cargo", &cargo), ("tools/lldb-dap", "#!/bin/sh\nexec cat > /dev/null\n")] { std::fs::write(dir.join(file), text).unwrap() }
    for tool in ["cargo", "lldb-dap"] { std::fs::set_permissions(dir.join("tools").join(tool), std::fs::Permissions::from_mode(0o755)).unwrap() }
    let path = dir.join("shop/src/main.rs");
    let mut a = app(&dir);
    a.dispatch(Command::OpenRetained(path.clone()));
    settle(&mut a, |a| a.session.state().run_selected() == Some("Shop") && a.session.state().current_source().is_some_and(|d| d.source() == path));
    (a, path)
}

#[cfg(target_os = "linux")]
#[test]
fn a_build_under_debug_is_seen() {
    use code_core::terminal::Panel;
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = rust_project(dir.path());
    draw_screen(&mut a, 140, 30);
    let cell = |a: &App, id: CommandId| a.layout.controls.iter().find(|(i, r)| *i == id && r.y == 0).map(|(_, r)| *r);
    let debug = cell(&a, CommandId::DebugSelectedConfiguration).unwrap();
    click(&mut a, debug.x + 1, debug.y);
    settle(&mut a, |a| a.session.state().debug_headline().is_some_and(|h| h.0 == "Waiting for the build") && a.session.state().terminal().view(Panel::Run).tabs().count() == 1);
    let screen = draw_screen(&mut a, 140, 30);
    assert!(screen.contains("Waiting for the build"), "{screen}");
    for step in [CommandId::StepOver, CommandId::StepInto, CommandId::StepOut, CommandId::Resume, CommandId::Pause] { assert!(a.session.disabled(step).is_some(), "{step:?}") }
    for (w, h) in [(40, 12), (12, 5), (1, 1), (140, 30)] { draw_screen(&mut a, w, h); }
    let stop = cell(&a, CommandId::StopLaunch).expect("Stop is on");
    click(&mut a, stop.x + 1, stop.y);
    settle(&mut a, |a| a.session.state().debug_headline().is_some_and(|h| h.0 == "Ended") && !runs(a, "Shop"));
    // The stop after a build shows Rust's own words beside its line and in its rows.
    a.session.debug_stop_for_tests(&path, 3);
    let screen = draw_screen(&mut a, 180, 30);
    assert!(screen.contains("cart = {items:size=1}  total = 2"), "beside the line: {screen}");
    assert!(screen.contains("cart = {&Cart} {items:size=1}") && screen.contains("stock = {HashMap<String, u32>} size=1") && !screen.contains("{u32} 2"), "{screen}");
}

#[cfg(target_os = "linux")]
#[test]
fn the_rust_forms_are_filled_by_mouse_and_by_keys() {
    use code_core::session::{DialogButton, DialogCommand};
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = rust_project(dir.path());
    a.run(CommandId::EditRunConfigurations);
    let dialog = |a: &App| { let d = a.session.state().run_dialog().unwrap(); (d.fields().iter().find_map(|f| f.error), d.disabled(DialogButton::Ok).is_some()) };
    let choices = a.session.state().run_dialog().unwrap().choices();
    let rust = choices.iter().position(|c| c.heading == Some("Rust")).expect("its heading");
    assert_eq!(choices[rust..].iter().take(2).map(|c| c.label()).collect::<Vec<_>>(), ["Cargo", "cargo test"]);
    // Each field's own names are there to choose from.
    let pickers: [&[(&str, &[&str], &str)]; 2] = [&[("bin", &["shop", "seed"], "seed"), ("package", &["shop", "store"], "shop")], &[("package", &["shop", "store"], "shop"), ("target", &["lib", "bin shop", "bin seed", "test api"], "test api")]];
    for (i, name) in ["Seed", "Api"].into_iter().enumerate() {
        key(&mut a, KeyCode::Insert, KeyModifiers::NONE);
        for _ in 0..rust + i { key(&mut a, KeyCode::Down, KeyModifiers::NONE); }
        let screen = draw_screen(&mut a, 60, 20);
        assert!(screen.contains(&choices[rust + i].label()), "in view in a narrow terminal: {screen}");
        key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        a.handle(Event::Paste(name.into()));
        assert_eq!(dialog(&a), (None, false), "{name}: nothing is needed");
        for (field, names, choose) in pickers[i] {
            a.dispatch(Command::RunDialog(DialogCommand::OpenPicker(field)));
            let shown: Vec<String> = a.session.state().run_dialog().unwrap().picker.iter().flat_map(|p| p.shown()).map(|o| o.label).collect();
            assert_eq!(shown, *names, "{name} {field}");
            let screen = draw_screen(&mut a, 120, 40);
            assert!(names.iter().all(|n| screen.contains(n)), "{screen}");
            a.handle(Event::Paste((*choose).into()));
            key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
            assert_eq!(dialog(&a), (None, false), "{name} {field}");
        }
    }
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let list = code_core::run_config::read(dir.path()).unwrap().configurations;
    assert_eq!(list.iter().map(|c| c.detail()).collect::<Vec<_>>(), ["cargo run -p shop", "cargo run -p shop --bin seed", "cargo test -p shop --test api"]);
}

/// A project with two scripts and a server of its own, open.
fn js_project(dir: &Path) -> (App, std::path::PathBuf) {
    std::fs::write(dir.join("package.json"), "{\"scripts\": {\"dev\": \"vite\", \"build\": \"vite build\"}}").unwrap();
    let path = dir.canonicalize().unwrap().join("server.ts");
    std::fs::write(&path, "const user = find(id);\n\nfunction serve(items: string[], total: number) {\n    // the basket\n    return items.slice(0, total);\n}\n").unwrap();
    let mut a = app(dir);
    a.dispatch(Command::OpenRetained(path.clone()));
    settle(&mut a, |a| a.session.state().current_source().is_some_and(|d| d.source() == path) && !a.session.state().hidden(CommandId::DebugConfiguration));
    (a, path)
}

#[test]
fn processes_are_seen_and_chosen() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = js_project(dir.path());
    a.session.debug_stop_for_tests(&path, 5);
    let screen = draw_screen(&mut a, 180, 30);
    assert!(screen.contains("items = (2) ['tea', 'milk']  total = 2"), "beside the line, the names the frame has: {screen}");
    assert!(screen.contains("user = {User} {name: 'Ada'}") && !screen.contains("{number}") && !screen.contains("{Array}"), "a type only where the value does not say it: {screen}");
    // The list by the mouse: a process and a worker each have a row.
    assert!(screen.contains("Thread server.ts [34]   ▸ 1 more stopped · 3 threads"), "{screen}");
    let row = |a: &App, i: u16| { let r = a.layout.debug_list.unwrap_or(a.layout.results); (r.x + 8, r.y + i) };
    let (x, y) = row(&a, 0);
    click(&mut a, x, y);
    let screen = draw_screen(&mut a, 180, 30);
    assert!(screen.contains("    worker 1 WorkerThread   stopped here") && screen.contains("npm-cli.js [12]") && !screen.contains("npm-cli.js [12]   stopped"), "{screen}");
    let (x, y) = row(&a, 1);
    click(&mut a, x, y);
    let screen = draw_screen(&mut a, 180, 30);
    assert!(screen.contains("Thread worker 1 WorkerThread   ▸ 1 more stopped · 3 threads"), "{screen}");
    // One that has ended has no row; the other stopped one is shown again.
    a.session.debug_thread_ends_for_tests(2);
    let screen = draw_screen(&mut a, 180, 30);
    assert!(screen.contains("Thread server.ts [34]   ▸") && !screen.contains("worker 1"), "{screen}");
    // And by the keys.
    a.focus = crate::app::Focus::Results;
    a.debug_focus = crate::debug_panel::DebugFocus::List;
    key(&mut a, KeyCode::Home, KeyModifiers::NONE);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let screen = draw_screen(&mut a, 180, 30);
    assert!(screen.contains("Thread server.ts [34]   ▾") && screen.contains("npm-cli.js [12]"), "{screen}");
    for (w, h) in [(40, 12), (12, 5), (1, 1)] { draw_screen(&mut a, w, h); }
}

#[test]
fn the_javascript_forms_are_filled_by_mouse_and_by_keys() {
    use code_core::session::DialogButton;
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = js_project(dir.path());
    a.run(CommandId::EditRunConfigurations);
    let dialog = |a: &App| { let d = a.session.state().run_dialog().unwrap(); (d.fields().iter().find_map(|f| f.error), d.disabled(DialogButton::Ok).is_some()) };
    // The seven are under one heading; what needs a value says so.
    let choices = a.session.state().run_dialog().unwrap().choices();
    let js = choices.iter().position(|c| c.heading == Some("JavaScript, TypeScript")).expect("its heading");
    assert_eq!(choices[js..].iter().take(7).map(|c| c.label()).collect::<Vec<_>>(), ["Package script", "Node file", "Vitest", "Jest", "Node tests", "Bun file", "Bun tests"]);
    for (i, (name, label, value)) in [("Web", "Script ", "dev"), ("Server", "File ", "server.ts"), ("Cart", "Test file or folder ", "cart.test.ts"), ("Old", "Test file or folder ", "old.test.js"), ("Unit", "Test file or folder ", "sum.test.mjs"), ("Quick", "File ", "server.ts"), ("Fast", "Test file or folder ", "fast.test.ts")].into_iter().enumerate() {
        key(&mut a, KeyCode::Insert, KeyModifiers::NONE);
        for _ in 0..js + i { key(&mut a, KeyCode::Down, KeyModifiers::NONE); }
        let screen = draw_screen(&mut a, 60, 20);
        assert!(screen.contains(&choices[js + i].label()), "in view in a narrow terminal: {screen}");
        key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        a.handle(Event::Paste(name.into()));
        let needed = label != "Test file or folder ";
        assert_eq!((dialog(&a).0.is_some(), dialog(&a).1), (needed, needed), "{name}: {:?}", dialog(&a));
        if let (Some(why), _) = dialog(&a) { let screen = draw_screen(&mut a, 120, 40); assert!(screen.contains(why), "{screen}"); }
        // The field by the mouse, or by the keys.
        if i % 2 == 0 {
            let buf = buffer(&mut a, 120, 40);
            let (x, y) = (0..40u16).find_map(|y| { let line: String = (0..120).map(|x| buf[(x, y)].symbol()).collect(); line.find(label).map(|i| (line[..i].chars().count() as u16, y)) }).expect("its label");
            click(&mut a, x + 30, y);
        } else {
            let at = a.session.state().run_dialog().unwrap().fields().iter().position(|f| f.label == label.trim()).unwrap();
            for _ in 0..at { key(&mut a, KeyCode::Tab, KeyModifiers::NONE); }
        }
        a.handle(Event::Paste(value.into()));
        assert_eq!(dialog(&a), (None, false), "{name}");
    }
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let list = code_core::run_config::read(dir.path()).unwrap().configurations;
    assert_eq!(list.iter().map(|c| (c.name.as_str(), ["script", "file", "path"].iter().find_map(|k| c.text(k)).unwrap_or_default())).collect::<Vec<_>>(),
        [("Web", "dev"), ("Server", "server.ts"), ("Cart", "cart.test.ts"), ("Old", "old.test.js"), ("Unit", "sum.test.mjs"), ("Quick", "server.ts"), ("Fast", "fast.test.ts")]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_debugged_program_shows_as_starting_before_its_tab_is_there() {
    use code_core::terminal::Panel;
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = python_project(dir.path());
    draw_screen(&mut a, 140, 30);
    let cell = |a: &App, id: CommandId| a.layout.controls.iter().find(|(i, r)| *i == id && r.y == 0).map(|(_, r)| *r);
    let debug = cell(&a, CommandId::DebugSelectedConfiguration).unwrap();
    click(&mut a, debug.x + 1, debug.y);
    let screen = draw_screen(&mut a, 140, 30);
    assert!(screen.contains("Starting…") && a.session.state().terminal().view(Panel::Run).tabs().next().is_none(), "{screen}");
    assert_eq!(a.session.disabled(CommandId::ShowRunWindow), Some("The program is starting"));
    let stop = cell(&a, CommandId::StopLaunch).expect("a Stop at once");
    click(&mut a, stop.x + 1, stop.y);
    let screen = draw_screen(&mut a, 140, 30);
    assert!(screen.contains("Ended") && !runs(&a, "Seed") && cell(&a, CommandId::StopLaunch).is_none(), "{screen}");
}

#[test]
fn the_debug_view_and_execution_point_show_after_a_stop() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = ruby_project(dir.path());
    a.dispatch(Command::ToggleBreakpoint { line: Some(1) });
    a.session.debug_stop_for_tests(&path, 2);
    settle(&mut a, |a| a.session.state().current_source().is_some_and(|d| d.source() == path));
    let screen = draw_screen(&mut a, 100, 30);
    assert!(screen.contains("Paused at a breakpoint") && screen.contains("<main> · x.rb:2"), "{screen}");
    assert!(screen.contains("a = 1  a = 1"), "the line naming `a` shows its value after its text: {screen}");
    assert!(screen.contains("➤ <main>   x.rb:2"), "a frame shows its method, then its place: {screen}");
    assert!(screen.contains("Thread #1 main") && screen.contains("Threads & Variables"), "{screen}");
    assert!(screen.contains("zz1 = 1") && !screen.contains("{Integer}"), "the variables beside the frames, a number without its type: {screen}");
    let buf = buffer(&mut a, 100, 30);
    assert_eq!(column(&a, &buf), [(1, "➤".to_owned())], "the execution point over the breakpoint on its line");
    assert_eq!(a.session.caret_debug_tooltip().as_deref().map(|t| t.starts_with("Stopped here (breakpoint)")), Some(true));
    // Keys: Tab gives the evaluate line the keys; a paste and Enter evaluate into the first row.
    a.focus = crate::app::Focus::Results;
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(a.debug_focus, crate::debug_panel::DebugFocus::Evaluate);
    a.handle(Event::Paste("a + 1".into()));
    assert_eq!(a.session.state().debug().unwrap().evaluate, "a + 1");
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(matches!(a.session.state().debug_pane().first(), Some(code_core::session::PaneRow::Variable { name, source: code_core::session::VarSource::Evaluated, .. }) if name == "a + 1"));
    // Alt+Enter watches what is typed.
    a.handle(Event::Paste("b".into()));
    key(&mut a, KeyCode::Enter, KeyModifiers::ALT);
    assert_eq!(a.session.state().debug().unwrap().debugger.watches().iter().map(|w| w.expression.as_str()).collect::<Vec<_>>(), ["b"]);
    // The line keeps its editing keys only: F10 still opens the menu, and types nothing.
    key(&mut a, KeyCode::F(10), KeyModifiers::NONE);
    assert!(matches!(a.modal.as_ref().map(|m| &m.kind), Some(Prompt::Navigation)), "F10 reaches the keymap");
    assert_eq!(a.session.state().navigation().map(|n| n.scope), Some(code_core::navigation::Scope::Actions));
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(a.session.state().debug().unwrap().evaluate, "", "the watch cleared the line; F10 typed nothing");
    // The variables: Down selects, Delete removes the selected watch.
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(a.session.state().debug().unwrap().pane_at, Some(1));
    key(&mut a, KeyCode::Delete, KeyModifiers::NONE);
    assert!(a.session.state().debug().unwrap().debugger.watches().is_empty());
    // The wheel scrolls the variables, and a selected row does not pull them back.
    let wheel = |a: &mut App, kind| { let r = a.layout.debug_pane.area; a.handle(Event::Mouse(MouseEvent { kind, column: r.x + 2, row: r.bottom() - 1, modifiers: KeyModifiers::NONE })); };
    draw_screen(&mut a, 100, 30);
    let first = |a: &App| a.layout.debug_pane.rows.first().map(|r| r.1);
    assert_eq!(first(&a), Some(0));
    wheel(&mut a, MouseEventKind::ScrollDown);
    draw_screen(&mut a, 100, 30);
    assert_eq!(first(&a), Some(3), "three rows a notch");
    draw_screen(&mut a, 100, 30);
    assert_eq!(first(&a), Some(3), "it stays where the wheel put it");
    for _ in 0..40 { wheel(&mut a, MouseEventKind::ScrollDown); }
    draw_screen(&mut a, 100, 30);
    let (shown, total) = (a.layout.debug_pane.rows.len(), a.session.state().debug_pane().len());
    assert_eq!(a.layout.debug_pane.rows.last().map(|r| r.1), Some(total - 1), "the last row at the bottom, no further: {shown} of {total}");
    for _ in 0..40 { wheel(&mut a, MouseEventKind::ScrollUp); }
    draw_screen(&mut a, 100, 30);
    assert_eq!(first(&a), Some(0));
    // Alt+3: the breakpoints; a click on a tab chooses it too.
    key(&mut a, KeyCode::Char('3'), KeyModifiers::ALT);
    let screen = draw_screen(&mut a, 100, 30);
    assert!(screen.contains("● app/x.rb:2  b = 2"), "a breakpoint shows its place, then its code: {screen}");
    let console = a.layout.debug_pane.tabs.iter().find(|(_, t)| *t == code_core::session::DebugTab::Console).unwrap().0;
    click(&mut a, console.x + 1, console.y);
    assert_eq!(a.session.state().debug().unwrap().tab, code_core::session::DebugTab::Console);
    // Evaluate Expression: the window; a pasted method keeps its lines, Alt+Enter adds one, Enter evaluates.
    a.run(CommandId::EvaluateExpression);
    assert!(matches!(a.modal.as_ref().map(|m| &m.kind), Some(Prompt::Evaluate { .. })));
    a.handle(Event::Paste("def twice(x)\n  x * 2\nend".into()));
    key(&mut a, KeyCode::Enter, KeyModifiers::ALT);
    a.handle(Event::Paste("twice(a)".into()));
    assert_eq!(a.session.state().evaluate_window().unwrap().text, "def twice(x)\n  x * 2\nend\ntwice(a)");
    let screen = draw_screen(&mut a, 100, 30);
    assert!(screen.contains(" Evaluate ") && screen.contains("  x * 2") && screen.contains("Evaluate  Enter") && screen.contains(" Result "), "{screen}");
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(matches!(a.session.state().evaluate_rows().first(), Some(code_core::session::PaneRow::Variable { name, .. }) if name == "def twice(x) …"));
    key(&mut a, KeyCode::Up, KeyModifiers::NONE);
    key(&mut a, KeyCode::Home, KeyModifiers::NONE);
    a.handle(Event::Paste("# ".into()));
    assert!(a.session.state().evaluate_window().unwrap().text.ends_with("\n# end\ntwice(a)"), "Up and Home move by line");
    // Ctrl+O adds a line too, where the terminal keeps Alt+Enter.
    key(&mut a, KeyCode::Char('o'), KeyModifiers::CONTROL);
    assert!(a.session.state().evaluate_window().unwrap().text.ends_with("\n# \nend\ntwice(a)"), "{:?}", a.session.state().evaluate_window().unwrap().text);
    for (w, h) in [(30, 8), (6, 3)] { draw_screen(&mut a, w, h); }
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    // Show Debugger gives the evaluate line the keys, ready to type.
    a.debug_focus = crate::debug_panel::DebugFocus::List;
    a.focus = crate::app::Focus::Text;
    a.run(CommandId::ShowDebugger);
    assert_eq!((a.focus, a.debug_focus), (crate::app::Focus::Results, crate::debug_panel::DebugFocus::Evaluate));
    assert!(a.modal.is_none() && a.session.state().evaluate_window().is_none());
    // One column: Frames is a tab; the list shows under the tabs when chosen.
    let screen = draw_screen(&mut a, 60, 30);
    assert!(screen.contains(" Frames ") && !screen.contains("➤ <main>"), "{screen}");
    key(&mut a, KeyCode::Char('1'), KeyModifiers::ALT);
    let screen = draw_screen(&mut a, 60, 30);
    assert!(screen.contains("➤ <main>"), "{screen}");
    for (w, h) in [(20, 8), (8, 4), (1, 1)] { draw_screen(&mut a, w, h); }
}

#[test]
fn run_and_debug_open_their_choosers_and_evaluate_reads_what_is_typed() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".lenz")).unwrap();
    std::fs::write(dir.path().join(".lenz/run.toml"), "[[configuration]]\nname = \"Seed\"\nkind = \"rake\"\ntask = \"db:seed\"\n").unwrap();
    let (mut a, _) = ruby_project(dir.path());
    a.run(CommandId::DebugConfiguration);
    settle(&mut a, |a| a.session.state().navigation().is_some_and(|n| !n.pending));
    let screen = draw_screen(&mut a, 100, 30);
    assert!(screen.contains(" Debug "), "{screen}");
    assert!(screen.contains("Seed") && screen.contains("rake db:seed") && screen.contains("Ruby: app/x.rb"), "{screen}");
    assert!(screen.contains("Enter debugs"), "{screen}");
    // Tab does not leave a chooser for Search Everywhere's tabs.
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(a.session.state().navigation().map(|n| n.scope), Some(code_core::navigation::Scope::Debug));
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.modal.is_none());
    // Evaluate with nothing debugged: the command is refused with its reason, nothing else happens.
    a.run(CommandId::EvaluateExpression);
    assert!(a.modal.is_none(), "Evaluate is not offered without a debug session");
}

#[test]
fn the_breakpoint_condition_chooser_sets_the_caret_lines_condition() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = ruby_project(dir.path());
    a.run(CommandId::EditBreakpointCondition);
    a.handle(Event::Paste("b > 1".into()));
    settle(&mut a, |a| a.session.state().navigation().is_some_and(|n| !n.pending && !n.rows.is_empty()));
    let screen = draw_screen(&mut a, 100, 30);
    assert!(screen.contains(" Breakpoint Condition ") && screen.contains("Stop only when this is true"), "{screen}");
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(a.session.state().breakpoints().at(&path, 0).and_then(|b| b.condition.clone()).as_deref(), Some("b > 1"));
    let buf = buffer(&mut a, 80, 20);
    assert_eq!(column(&a, &buf), [(0, "◆".to_owned())]);
}

#[test]
fn the_debug_keys_reach_their_commands() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = ruby_project(dir.path());
    buffer(&mut a, 80, 20);
    key(&mut a, KeyCode::F(8), KeyModifiers::CONTROL);
    assert!(a.session.state().breakpoints().at(&path, 0).is_some(), "Ctrl+F8 toggles the caret line's breakpoint");
    key(&mut a, KeyCode::F(9), KeyModifiers::ALT | KeyModifiers::SHIFT);
    assert_eq!(a.session.state().navigation().map(|n| n.scope), Some(code_core::navigation::Scope::Debug), "Alt+Shift+F9 opens Debug…");
}

#[test]
fn while_stopped_the_pointer_or_quick_documentation_on_a_variable_shows_its_value_and_inline_values_can_be_hidden() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = ruby_project(dir.path());
    // Documentation on hover off: resting on a name asks nothing until the program stops.
    a.dispatch(Command::SetDocumentationOnHover(false));
    draw(&mut a, 100, 30);
    let hit = |a: &App| { let h = a.layout.panes[0].hits.iter().find(|h| h.line == 2 && h.byte == 4).unwrap(); (h.x, h.y) };
    let rest = |a: &mut App, (x, y): (u16, u16)| {
        a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: x, row: y, modifiers: KeyModifiers::NONE }));
        a.next_deadline().is_some_and(|due| a.tick(due))
    };
    let over_a = hit(&a);
    assert!(!rest(&mut a, over_a));
    assert!(a.session.state().documentation().is_none());
    a.session.debug_stop_for_tests(&path, 3);
    settle(&mut a, |a| a.session.state().current_source().is_some_and(|d| d.source() == path));
    draw(&mut a, 100, 30);
    let over_a = hit(&a);
    assert!(rest(&mut a, over_a));
    let doc = a.session.state().documentation().expect("a's value");
    assert!(doc.debug && doc.preview.doc.source.contains("Integer"));
    // The app draws after every event; drawing opens the popup.
    let screen = draw_screen(&mut a, 100, 30);
    assert!(matches!(a.modal.as_ref().unwrap().kind, Prompt::Details { .. }));
    assert!(screen.contains("Integer"), "{screen}");
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.session.state().documentation().is_none() && a.modal.is_none());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), SCRIPT);
    // Quick Documentation with the caret on `a` answers the same, from the keyboard.
    a.dispatch(Command::GoToLine(lenz_content::goto::LineColumn { line: 3, column: Some(5) }));
    a.run(CommandId::Documentation);
    assert!(a.session.state().documentation().is_some_and(|d| d.debug));
    draw(&mut a, 100, 30);
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.modal.is_none());
    // Show Values Inline hides the values beside the lines; again shows them.
    assert!(draw_screen(&mut a, 100, 30).contains("c = a + b  a = 1"));
    a.run(CommandId::InlineValues);
    assert!(!a.session.state().inline_values());
    assert!(!draw_screen(&mut a, 100, 30).contains("a + b  a = 1"));
    a.run(CommandId::InlineValues);
    assert!(draw_screen(&mut a, 100, 30).contains("c = a + b  a = 1"));
}

#[test]
fn the_dialog_says_why_lenz_cannot_use_an_entry_and_leaves_it_as_written() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".lenz")).unwrap();
    let file = dir.path().join(".lenz/run.toml");
    let before = "[[configuration]]\nname = \"API\"\nkind = \"zig\"\npackage = \"./cmd/api\"\n";
    std::fs::write(&file, before).unwrap();
    let (mut a, _) = ruby_project(dir.path());
    a.run(CommandId::EditRunConfigurations);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Not understood") && screen.contains("API") && screen.contains("Lenz does not know the kind “zig”"), "{screen}");
    let footer = a.layout.run_dialog.buttons[0].0.y;
    assert!(a.layout.run_dialog.tools.iter().any(|(r, t)| *t == crate::run_dialog::Tool::File && r.y < footer), "the file opens from beside the reason");
    a.handle(Event::Paste("Mine".into()));
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(a.modal.is_none());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
}

#[test]
fn the_add_menu_scrolls_in_a_low_terminal_and_clicks_take_the_row_they_are_on() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = ruby_project(dir.path());
    a.run(CommandId::EditRunConfigurations);
    let choices = a.session.state().run_dialog().unwrap().choices();
    let kind = |a: &App| a.session.state().run_dialog().unwrap().kind();
    key(&mut a, KeyCode::Insert, KeyModifiers::NONE);
    for _ in 0..choices.len() + 3 { key(&mut a, KeyCode::Down, KeyModifiers::NONE) }
    draw_screen(&mut a, 60, 12);
    let g = &a.layout.run_dialog;
    let (menu, rows) = (g.menu, g.kinds.clone());
    assert_eq!(rows.last().unwrap().1, choices.len() - 1, "the highlighted one is drawn");
    assert!(rows.len() < choices.len(), "the terminal is too low for all of them");
    assert!(rows.iter().all(|(r, ..)| menu.intersection(*r) == *r) && menu.bottom() <= 12, "{rows:?} in {menu:?}");
    let (first, _, choice) = rows.first().unwrap().clone();
    click(&mut a, first.x + 1, first.y);
    assert_eq!(kind(&a), Some(choice.kind));
    key(&mut a, KeyCode::Insert, KeyModifiers::NONE);
    let screen = draw_screen(&mut a, 120, 90);
    assert!(screen.contains("Ruby") && screen.contains("Other"), "{screen}");
    // A heading takes no click.
    let g = &a.layout.run_dialog;
    let heading = g.kinds[0].0;
    click(&mut a, heading.x + 1, heading.y - 1);
    assert!(matches!(a.modal.as_ref().map(|m| &m.kind), Some(Prompt::RunDialog { adding: Some(_), .. })), "the menu stays open");
    for code in [KeyCode::End, KeyCode::Enter] { key(&mut a, code, KeyModifiers::NONE) }
    assert_eq!(kind(&a), Some(choices.last().unwrap().kind));
    for code in [KeyCode::Insert, KeyCode::End, KeyCode::Home, KeyCode::Enter] { key(&mut a, code, KeyModifiers::NONE) }
    assert_eq!(kind(&a), Some(choices[0].kind));
}

#[test]
fn the_wheel_scrolls_the_add_menu_and_a_fields_choices() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".lenz")).unwrap();
    std::fs::write(dir.path().join(".lenz/run.toml"), "[[configuration]]\nname = \"Seed\"\nkind = \"rake\"\ntask = \"db:seed\"\n").unwrap();
    std::fs::create_dir_all(dir.path().join("config/environments")).unwrap();
    for i in 0..20 { std::fs::write(dir.path().join(format!("config/environments/e{i:02}.rb")), "").unwrap() }
    let (mut a, _) = ruby_project(dir.path());
    let low = |a: &mut App| { draw_screen(a, 60, 14); };
    let turn = |a: &mut App, r: ratatui::layout::Rect, kind, times: usize| { for _ in 0..times { a.handle(Event::Mouse(MouseEvent { kind, column: r.x + 2, row: r.y + 1, modifiers: KeyModifiers::NONE })); } draw_screen(a, 60, 14); };
    a.run(CommandId::EditRunConfigurations);
    for _ in 0..3 { key(&mut a, KeyCode::Tab, KeyModifiers::NONE) }
    key(&mut a, KeyCode::Down, KeyModifiers::ALT);
    low(&mut a);
    // A field's choices: the list goes no further than its end, and the highlighted one stays where it is.
    let all: Vec<_> = a.session.state().run_dialog().unwrap().picker.as_ref().unwrap().shown().into_iter().map(|o| o.value.clone()).collect();
    let at = |a: &App| a.session.state().run_dialog().unwrap().picker.as_ref().unwrap().at;
    let rows = |a: &App| a.layout.run_dialog.picker_rows.iter().map(|(_, i)| *i).collect::<Vec<_>>();
    let list = a.layout.run_dialog.picker.unwrap();
    assert!(rows(&a).len() < all.len() && rows(&a)[0] == 0);
    turn(&mut a, list, MouseEventKind::ScrollDown, 1);
    assert_eq!((at(&a), rows(&a)[0]), (0, 3));
    turn(&mut a, list, MouseEventKind::ScrollDown, 40);
    assert_eq!((at(&a), rows(&a).last().copied()), (0, Some(all.len() - 1)));
    // A key goes on from the highlighted one, which comes into view.
    for _ in 0..3 { key(&mut a, KeyCode::PageDown, KeyModifiers::NONE) }
    low(&mut a);
    assert!(rows(&a).contains(&at(&a)), "{:?} shows {}", rows(&a), at(&a));
    turn(&mut a, list, MouseEventKind::ScrollUp, 1);
    let (row, i) = a.layout.run_dialog.picker_rows[1];
    click(&mut a, row.x + 1, row.y);
    assert_eq!(a.session.state().run_dialog().unwrap().value("environment"), all[i]);
    // The menu of +.
    key(&mut a, KeyCode::Insert, KeyModifiers::NONE);
    low(&mut a);
    let choices = a.session.state().run_dialog().unwrap().choices();
    let g = &a.layout.run_dialog;
    let menu = g.menu;
    assert!(g.kinds.len() < choices.len() && g.kinds[0].1 == 0);
    turn(&mut a, menu, MouseEventKind::ScrollDown, 40);
    let (row, i, choice) = a.layout.run_dialog.kinds.last().unwrap().clone();
    assert_eq!(i, choices.len() - 1);
    click(&mut a, row.x + 1, row.y);
    assert_eq!(a.session.state().run_dialog().unwrap().kind(), Some(choice.kind));
    // Opened again, it starts at its top.
    key(&mut a, KeyCode::Insert, KeyModifiers::NONE);
    low(&mut a);
    assert_eq!(a.layout.run_dialog.kinds[0].1, 0);
}

#[test]
fn the_dialog_imports_from_rubymine_only_with_ruby_in_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = ruby_project(dir.path());
    a.run(CommandId::EditRunConfigurations);
    assert!(draw_screen(&mut a, 120, 30).contains("Import from RubyMine"));
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    let other = dir.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    a.dispatch(Command::OpenRoot(other));
    a.run(CommandId::EditRunConfigurations);
    assert!(!draw_screen(&mut a, 120, 30).contains("RubyMine"));
    key(&mut a, KeyCode::Char('i'), KeyModifiers::ALT);
    assert_eq!(a.session.state().run_dialog().unwrap().notice, None);
}

#[test]
fn the_run_configurations_dialog_edits_fields_adds_by_kind_and_applies_on_ok() {
    use code_core::session::DialogButton;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".lenz")).unwrap();
    let file = dir.path().join(".lenz/run.toml");
    std::fs::write(&file, "# ours\n[[configuration]]\nname = \"Seed\"\nkind = \"rake\"\ntask = \"db:seed\"\n").unwrap();
    let (mut a, _) = ruby_project(dir.path());
    let before = std::fs::read_to_string(&file).unwrap();
    a.run(CommandId::EditRunConfigurations);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Run/Debug Configurations") && screen.contains("Rake") && screen.contains("Seed") && screen.contains("Task ") && screen.contains("Environment variables ") && screen.contains("Command") && screen.contains("OK  Enter"), "{screen}");
    let value = |a: &App, id| a.session.state().run_dialog().unwrap().value(id).to_owned();
    // The Name field has the keys, its text selected: a paste replaces it.
    a.handle(Event::Paste("Seed all".into()));
    assert_eq!(value(&a, "name"), "Seed all");
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    key(&mut a, KeyCode::End, KeyModifiers::NONE);
    a.handle(Event::Paste("[1]".into()));
    assert_eq!(value(&a, "task"), "db:seed[1]");
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    key(&mut a, KeyCode::Down, KeyModifiers::ALT);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(value(&a, "environment"), "development", "Alt+Down opens its list, Enter takes the first");
    // Insert opens the kinds; RSpec is the fifth.
    key(&mut a, KeyCode::Insert, KeyModifiers::NONE);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains(" Minitest"), "{screen}");
    for _ in 0..4 { key(&mut a, KeyCode::Down, KeyModifiers::NONE); }
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    a.handle(Event::Paste("Models".into()));
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    a.handle(Event::Paste("spec/models".into()));
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("RSpec configuration") && screen.contains("Spec file or folder ") && screen.contains("Command") && (screen.contains("bundle exec rspec spec/models") || screen.contains("rspec spec/models")), "{screen}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before, "nothing written before OK");
    // A click on OK.
    let ok = a.layout.run_dialog.buttons.iter().find(|(_, b)| *b == DialogButton::Ok).unwrap().0;
    click(&mut a, ok.x + 1, ok.y);
    assert!(a.modal.is_none() && a.session.state().run_dialog().is_none());
    let list = code_core::run_config::read(dir.path()).unwrap().configurations;
    assert_eq!(list.iter().map(|c| (c.name.as_str(), c.text("task").or(c.text("path")), c.text("environment"))).collect::<Vec<_>>(),
        [("Seed all", Some("db:seed[1]"), Some("development")), ("Models", Some("spec/models"), None)]);
    assert!(std::fs::read_to_string(&file).unwrap().starts_with("# ours\n"));
    // Escape cancels; the tree takes Delete; tiny terminals draw.
    a.run(CommandId::EditRunConfigurations);
    a.handle(Event::Paste("Gone".into()));
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.modal.is_none() && !std::fs::read_to_string(&file).unwrap().contains("Gone"));
    a.run(CommandId::EditRunConfigurations);
    for (w, h) in [(50, 14), (20, 6), (8, 3), (1, 1)] { draw_screen(&mut a, w, h); }
    key(&mut a, KeyCode::BackTab, KeyModifiers::SHIFT);
    assert!(matches!(a.modal.as_ref().map(|m| &m.kind), Some(Prompt::RunDialog { focus: crate::run_dialog::RunFocus::Tree, .. })));
    key(&mut a, KeyCode::Delete, KeyModifiers::NONE);
    assert_eq!(a.session.state().run_dialog().unwrap().tree().iter().filter(|r| r.entry.is_some()).count(), 1);
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(code_core::run_config::read(dir.path()).unwrap().configurations.len(), 2, "Cancel removed nothing");
}

#[test]
fn the_top_bar_runs_the_chosen_configuration_and_chooses_another() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".lenz")).unwrap();
    std::fs::write(dir.path().join(".lenz/run.toml"), "[[configuration]]\nname = \"Seed\"\nkind = \"rake\"\ntask = \"db:seed\"\n").unwrap();
    let (mut a, _) = ruby_project(dir.path());
    settle(&mut a, |a| a.session.state().run_selected().is_some());
    let screen = draw_screen(&mut a, 140, 30);
    let first = screen.lines().next().unwrap_or_default().to_owned();
    assert!(first.contains(" Seed ▾ ") && first.contains(" ▶ ") && first.contains(" Debug ") && !first.contains(" ■ "), "{first}");
    let cell = |a: &App, id: CommandId| a.layout.controls.iter().find(|(i, _)| *i == id).map(|(_, r)| *r).expect("the widget's cell");
    let chooser = cell(&a, CommandId::ChooseRunConfiguration);
    click(&mut a, chooser.x + 1, chooser.y);
    settle(&mut a, |a| a.session.state().navigation().is_some_and(|n| n.scope == code_core::navigation::Scope::Configurations && !n.pending));
    let screen = draw_screen(&mut a, 140, 30);
    assert!(screen.contains("Edit Run Configurations…") && screen.contains("selected · "), "{screen}");
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    let before = a.session.status_message();
    draw_screen(&mut a, 140, 30);
    let run = cell(&a, CommandId::RunSelectedConfiguration);
    click(&mut a, run.x + 1, run.y);
    assert!(a.session.state().terminal().active().is_some_and(|t| t.label() == "Seed") || a.session.status_message() != before, "the click ran the chosen configuration");
    // A narrow terminal leaves it out.
    let screen = draw_screen(&mut a, 80, 30);
    assert!(!screen.lines().next().unwrap_or_default().contains("Seed ▾"));
}

/// A project whose configurations each run until they are stopped.
#[cfg(target_os = "linux")]
fn programs_project(dir: &Path, names: &[&str]) -> App {
    std::fs::create_dir_all(dir.join(".lenz")).unwrap();
    let runs: String = names.iter().map(|n| format!("[[configuration]]\nname = \"{n}\"\nkind = \"command\"\nprogram = \"sleep\"\nargs = [\"30\"]\n")).collect();
    std::fs::write(dir.join(".lenz/run.toml"), runs).unwrap();
    let (mut a, _) = ruby_project(dir);
    settle(&mut a, |a| a.session.state().run_selected() == Some(names[0]));
    a
}

#[cfg(target_os = "linux")]
fn runs(a: &App, name: &str) -> bool { a.session.running(name).is_some() }

/// Starts `name` and waits until its program runs, so a Stop reaches the program.
#[cfg(target_os = "linux")]
fn start_program(a: &mut App, name: &str) {
    a.dispatch(Command::Launch { name: name.into(), debug: false });
    settle(a, |a| a.session.state().terminal().view(code_core::terminal::Panel::Run).tabs().any(|t| t.label() == name && t.running()));
}

#[cfg(target_os = "linux")]
#[test]
fn the_run_widget_follows_its_program_and_its_list_stops_another() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = programs_project(dir.path(), &["web", "api", "job"]);
    let first = |a: &mut App, width: u16| draw_screen(a, width, 30).lines().next().unwrap_or_default().to_owned();
    // The widget's cells are in the top row; the Run window's heading is below.
    let cell = |a: &App, id: CommandId| a.layout.controls.iter().find(|(i, r)| *i == id && r.y == 0).map(|(_, r)| *r).expect("the widget's cell");
    start_program(&mut a, "api");
    a.dispatch(Command::SelectRunConfiguration("web".into()));
    let bar = first(&mut a, 140);
    assert!(bar.contains(" web ▾ ") && bar.contains(" ▶ ") && !bar.contains(" ■ ") && !bar.contains('●'), "another program gives it no Stop: {bar}");
    let run = cell(&a, CommandId::RunSelectedConfiguration);
    click(&mut a, run.x + 1, run.y);
    settle(&mut a, |a| a.session.state().terminal().view(code_core::terminal::Panel::Run).tabs().any(|t| t.label() == "web" && t.running()));
    let bar = first(&mut a, 140);
    assert!(bar.contains(" ● web ▾ ") && bar.contains(" ↻ ") && bar.contains(" Debug ") && bar.contains(" ■ ") && !bar.contains(" ▶ "), "{bar}");
    // Its list: a Stop on each running row; the list stays and follows.
    let chooser = cell(&a, CommandId::ChooseRunConfiguration);
    click(&mut a, chooser.x + 1, chooser.y);
    draw_screen(&mut a, 140, 30);
    let row = |a: &App, name: &str| a.session.state().navigation().unwrap().rows.iter().position(|r| r.label == name).unwrap();
    let stop = |a: &App, name: &str| a.layout.navigation_stops.iter().find(|(at, _)| *at == row(a, name)).map(|(_, r)| *r);
    assert!(stop(&a, "job").is_none(), "nothing to stop");
    let api = stop(&a, "api").expect("a Stop on the running row");
    click(&mut a, api.x, api.y);
    settle(&mut a, |a| !runs(a, "api"));
    draw_screen(&mut a, 140, 30);
    assert!(a.modal.is_some() && a.session.state().run_selected() == Some("web") && runs(&a, "web") && stop(&a, "api").is_none());
    // Stop's key: the highlighted row's program.
    let web = row(&a, "web");
    a.modal.as_mut().unwrap().at = 0;
    for _ in 0..web { key(&mut a, KeyCode::Down, KeyModifiers::NONE); }
    key(&mut a, KeyCode::F(2), KeyModifiers::CONTROL | KeyModifiers::SHIFT);
    settle(&mut a, |a| !runs(a, "web"));
    // A click elsewhere on a row chooses it.
    draw_screen(&mut a, 140, 30);
    let (rows, job) = (a.layout.modal_rows, row(&a, "job") as u16);
    click(&mut a, rows.x + 4, rows.y + job);
    assert!(a.modal.is_none() && a.session.state().run_selected() == Some("job"));
    // The Run window's buttons are its front tab's, whatever the widget has.
    start_program(&mut a, "job");
    start_program(&mut a, "api");
    a.dispatch(Command::SelectRunConfiguration("job".into()));
    draw_screen(&mut a, 140, 30);
    let heading = |a: &App, id: CommandId| a.layout.controls.iter().find(|(i, r)| *i == id && r.y > 0).map(|(_, r)| *r).expect("in the heading");
    let stop = heading(&a, CommandId::StopLaunch);
    click(&mut a, stop.right() - 1, stop.y);
    settle(&mut a, |a| !runs(a, "api"));
    assert!(runs(&a, "job") && a.session.state().terminal().prompt().is_none());
    draw_screen(&mut a, 140, 30);
    let again = heading(&a, CommandId::Relaunch);
    click(&mut a, again.right() - 1, again.y);
    settle(&mut a, |a| runs(a, "api") && runs(a, "job"));
    // The widget's own Stop: the chosen one's.
    draw_screen(&mut a, 140, 30);
    let stop = cell(&a, CommandId::StopLaunch);
    click(&mut a, stop.x + 1, stop.y);
    settle(&mut a, |a| !runs(a, "job"));
    assert!(runs(&a, "api"));
    // The narrowest terminal that shows the widget shows it whole.
    start_program(&mut a, "job");
    let shown = (60..140).find(|w| first(&mut a, *w).contains("job ▾")).expect("a width that shows it");
    let bar = first(&mut a, shown);
    assert!(bar.contains(" ● job ▾ ") && bar.contains(" ↻ ") && bar.contains(" ■ "), "at {shown}: {bar}");
}

#[test]
fn the_environment_and_working_directory_open_lists_to_choose_from() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".lenz")).unwrap();
    std::fs::create_dir_all(dir.path().join("config/environments")).unwrap();
    std::fs::write(dir.path().join("config/environments/staging.rb"), "").unwrap();
    std::fs::write(dir.path().join(".lenz/run.toml"), "[[configuration]]\nname = \"Seed\"\nkind = \"rake\"\ntask = \"db:seed\"\n").unwrap();
    let (mut a, _) = ruby_project(dir.path());
    settle(&mut a, |a| a.session.state().project().is_some_and(|p| p.dirs().any(|d| d == "app")));
    a.run(CommandId::EditRunConfigurations);
    draw_screen(&mut a, 120, 34);
    let value = |a: &App, id| a.session.state().run_dialog().unwrap().value(id).to_owned();
    let button = |a: &App, id| a.layout.run_dialog.fields.iter().find(|(_, f, _)| *f == id).and_then(|(_, _, c)| *c).expect("the field's button");
    // Environment: its ▾ opens the list; the arrows and Enter set it.
    let env = button(&a, "environment");
    click(&mut a, env.x + 1, env.y);
    let screen = draw_screen(&mut a, 120, 34);
    assert!(screen.contains("staging") && screen.contains("Type to filter"), "{screen}");
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(value(&a, "environment"), "staging");
    assert!(a.session.state().run_dialog().unwrap().picker.is_none() && a.modal.is_some(), "Enter set it; the dialog stays");
    // Working directory: … lists the folders; typing narrows, a click sets.
    draw_screen(&mut a, 120, 34);
    let cwd = button(&a, "cwd");
    click(&mut a, cwd.x + 1, cwd.y);
    let screen = draw_screen(&mut a, 120, 34);
    assert!(screen.contains("the project folder") && screen.contains("Type to filter the folders"), "{screen}");
    for c in "app".chars() { key(&mut a, KeyCode::Char(c), KeyModifiers::NONE); }
    draw_screen(&mut a, 120, 34);
    let (row, _) = a.layout.run_dialog.picker_rows.first().copied().expect("a folder row");
    click(&mut a, row.x + 2, row.y);
    assert_eq!(value(&a, "cwd"), "app");
    // F4 opens it from the keyboard; Escape closes the list, not the dialog.
    a.run_focus(crate::run_dialog::RunFocus::Field("cwd"));
    key(&mut a, KeyCode::F(4), KeyModifiers::NONE);
    assert!(a.session.state().run_dialog().unwrap().picker.is_some());
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.session.state().run_dialog().unwrap().picker.is_none() && a.modal.is_some());
    for (w, h) in [(40, 12), (20, 6)] { draw_screen(&mut a, w, h); }
}

#[test]
fn the_evaluate_windows_answer_scrolls_and_copies_a_selected_value_whole() {
    use crossterm::event::{MouseEvent, MouseEventKind};
    use serde_json::json;
    let answer = |command: &str, args: &serde_json::Value| match command {
        "evaluate" => json!({"result": "[{\"id\"=>0, …}]", "type": "Array", "variablesReference": 90}),
        "variables" if args["variablesReference"] == 90 => json!({"variables": (0..40).map(|i| json!({"name": i.to_string(), "value": format!("{{\"id\"=>{i}, \"name\"=>\"{}\"}}", "x".repeat(300)), "type": "Hash", "variablesReference": 0})).collect::<Vec<_>>()}),
        _ => json!({}),
    };
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = ruby_project(dir.path());
    a.session.debug_stop_for_tests(&path, 2);
    settle(&mut a, |a| a.session.state().current_source().is_some_and(|d| d.source() == path));
    a.run(CommandId::EvaluateExpression);
    a.handle(Event::Paste("report_views".into()));
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    a.session.debug_answer_for_tests(answer);
    draw_screen(&mut a, 100, 30);
    // Open the array: forty rows, more than the window holds.
    let (row, _, _) = a.layout.evaluate.rows[0];
    click(&mut a, row.x + 4, row.y);
    key(&mut a, KeyCode::Right, KeyModifiers::NONE);
    a.session.debug_answer_for_tests(answer);
    draw_screen(&mut a, 100, 30);
    let total = a.session.state().evaluate_rows().len();
    let shown = a.layout.evaluate.rows.len();
    assert!(total > shown + 10 && a.layout.evaluate.rows[0].1 == 0, "{total} rows, {shown} shown");
    // The wheel scrolls the answer, not past its end.
    let wheel = |a: &mut App, kind, (x, y): (u16, u16)| a.handle(Event::Mouse(MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE }));
    let over = (row.x + 4, row.y + 1);
    wheel(&mut a, MouseEventKind::ScrollDown, over);
    draw_screen(&mut a, 100, 30);
    assert_eq!(a.layout.evaluate.rows[0].1, 3);
    for _ in 0..30 { wheel(&mut a, MouseEventKind::ScrollDown, over); }
    draw_screen(&mut a, 100, 30);
    assert_eq!(a.layout.evaluate.rows.last().unwrap().1, total - 1, "the last row at the bottom");
    // A click selects a row; Ctrl+C copies its value whole, not the cut row; the window stays.
    let (last, i, _) = *a.layout.evaluate.rows.last().unwrap();
    click(&mut a, last.x + 8, last.y);
    assert_eq!(a.session.state().evaluate_window().unwrap().at, Some(i));
    key(&mut a, KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(a.copy.as_deref(), Some(format!("{{\"id\"=>39, \"name\"=>\"{}\"}}", "x".repeat(300)).as_str()));
    assert!(a.modal.is_some());
    for (w, h) in [(40, 12), (20, 6)] { draw_screen(&mut a, w, h); }
}

#[test]
fn the_debug_toolbar_is_icons_named_on_hover_and_mutes_the_breakpoints() {
    use code_core::session::DebugTool;
    use crossterm::event::{MouseEvent, MouseEventKind};
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = ruby_project(dir.path());
    a.dispatch(Command::ToggleBreakpoint { line: Some(0) });
    a.session.debug_stop_for_tests(&path, 2);
    settle(&mut a, |a| a.session.state().current_source().is_some_and(|d| d.source() == path));
    draw_screen(&mut a, 120, 30);
    let tool = |a: &App, t: DebugTool| a.layout.controls.iter().find(|(id, _)| *id == t.command()).map(|(_, r)| *r).expect("drawn");
    let tools: Vec<DebugTool> = a.layout.controls.iter().filter_map(|(id, _)| DebugTool::of(*id)).collect();
    assert_eq!(tools.len(), DebugTool::ALL.len());
    assert!(DebugTool::ALL.iter().all(|t| tool(&a, *t).width == 2), "icons, not words");
    // The pointer over one names it and its key in the heading.
    let resume = tool(&a, DebugTool::Resume);
    a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: resume.x + 1, row: resume.y, modifiers: KeyModifiers::NONE }));
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Resume Program (F9)"), "{screen}");
    // Mute: shown pressed, the breakpoint dimmed; again turns it back.
    let mute = tool(&a, DebugTool::Mute);
    click(&mut a, mute.x + 1, mute.y);
    assert!(a.session.state().breakpoints_muted());
    let tab = a.session.state().active().unwrap().id();
    assert!(matches!(a.session.state().debug_marks(tab, 0..1).first(), Some((0, DebugMark::Breakpoint { muted: true, .. }))));
    draw_screen(&mut a, 120, 30);
    let mute = tool(&a, DebugTool::Mute);
    click(&mut a, mute.x + 1, mute.y);
    assert!(!a.session.state().breakpoints_muted());
    // View Breakpoints: the Breakpoints tab.
    draw_screen(&mut a, 120, 30);
    let b = tool(&a, DebugTool::Breakpoints);
    click(&mut a, b.x + 1, b.y);
    assert_eq!(a.session.state().debug().unwrap().tab, code_core::session::DebugTab::Breakpoints);
    for (w, h) in [(60, 20), (30, 10), (12, 6)] { draw_screen(&mut a, w, h); }
}

#[test]
fn the_stripe_switches_the_bottom_and_the_debug_window_has_tabs_across_it_with_the_programs_output() {
    use code_core::session::{DebugTab, ToolWindow};
    use code_core::terminal::Panel;
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = ruby_project(dir.path());
    a.dispatch(Command::SetToolWindowBar(true));
    a.session.debug_stop_for_tests(&path, 2);
    settle(&mut a, |a| a.session.state().current_source().is_some_and(|d| d.source() == path));
    let root = dir.path().to_path_buf();
    let program = code_core::terminal::Program { program: "/bin/sh".into(), args: vec!["-c".into(), "printf 'Started GET /posts\\n'; exec cat".into()], env: vec![], cwd: root, label: "Debug Rails".into(), tap: None };
    a.session.debug_program_for_tests(program);
    settle(&mut a, |a| a.session.state().terminal().view(Panel::Run).active().is_some_and(|t| t.frame().is_some()));
    let screen = draw_screen(&mut a, 120, 34);
    // The stripe at the left edge: the Explorer, then the Terminal and Debug at its foot.
    let ids: Vec<CommandId> = a.layout.stripe.iter().map(|(id, _)| *id).filter(|id| *id != CommandId::ShowAgentPanel).collect();
    assert_eq!(ids, [CommandId::ToggleExplorer, ToolWindow::Terminal.command(), ToolWindow::Debug.command()]);
    assert!(a.layout.stripe.iter().all(|(_, r)| r.x == 0), "at the left edge");
    // The Debug window's tabs in one row under its heading, Output among them.
    let tabs: Vec<DebugTab> = a.layout.debug_pane.tabs.iter().map(|(_, t)| *t).collect();
    assert_eq!(tabs, [DebugTab::Variables, DebugTab::Console, DebugTab::Breakpoints, DebugTab::Output]);
    assert!(screen.contains("Output"), "{screen}");
    let tab = |a: &App, t: DebugTab| a.layout.debug_pane.tabs.iter().find(|(_, x)| *x == t).unwrap().0;
    // Console fills the window (no frames beside it).
    let r = tab(&a, DebugTab::Console);
    click(&mut a, r.x + 2, r.y);
    draw_screen(&mut a, 120, 34);
    assert_eq!(a.session.state().debug().unwrap().tab, DebugTab::Console);
    assert_eq!(a.layout.debug_pane.area.x, a.layout.debug_pane.tab_row.x, "across the window");
    // Output: the program's terminal in the body, no heading of its own; nothing stacked below.
    let r = tab(&a, DebugTab::Output);
    click(&mut a, r.x + 2, r.y);
    draw_screen(&mut a, 120, 34);
    let body = a.layout.run_hosted.expect("the output's place");
    assert_eq!(a.layout.run.cells, body);
    let printed = |a: &App| a.session.state().terminal().view(Panel::Run).active().and_then(|t| t.frame()).is_some_and(|f| f.cells.iter().map(|c| c.text.as_str()).collect::<String>().contains("Started GET /posts"));
    settle(&mut a, printed);
    let screen = draw_screen(&mut a, 120, 34);
    assert!(screen.contains("Started GET /posts"), "{screen}");
    assert_eq!(a.session.state().bottom_panels(true), [false, false, false]);
    // A click in it gives the program the keys.
    click(&mut a, body.x + 3, body.y + 1);
    assert!({ let t = a.session.state().terminal(); t.focused() && t.panel() == Panel::Run });
    // The Terminal's button: the shells take the bottom and the Debug window gives way; Debug's brings it back.
    let button = |a: &App, id: CommandId| a.layout.stripe.iter().find(|(i, _)| *i == id).unwrap().1;
    let t = button(&a, CommandId::ShowTerminal);
    // The pointer on it names it and its keys.
    a.handle(Event::Mouse(crossterm::event::MouseEvent { kind: crossterm::event::MouseEventKind::Moved, column: t.x, row: t.y, modifiers: KeyModifiers::NONE }));
    let screen = draw_screen(&mut a, 120, 34);
    assert!(screen.contains("Show / Hide Terminal"), "{screen}");
    click(&mut a, t.x, t.y);
    draw_screen(&mut a, 120, 34);
    assert!(!a.session.state().debug_window_shown() && a.session.state().bottom_panels(true)[0]);
    let d = button(&a, CommandId::ShowDebugWindow);
    click(&mut a, d.x, d.y);
    draw_screen(&mut a, 120, 34);
    assert!(a.session.state().debug_window_shown() && !a.session.state().bottom_panels(true)[0]);
    // Narrow: no stripe; tiny sizes draw.
    draw_screen(&mut a, 80, 24);
    assert!(a.layout.stripe.is_empty());
    for (w, h) in [(40, 12), (12, 6)] { draw_screen(&mut a, w, h); }
}

#[test]
fn a_variables_right_click_menu_copies_watches_and_evaluates_and_copy_takes_the_selected_value() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = ruby_project(dir.path());
    a.session.debug_stop_for_tests(&path, 2);
    settle(&mut a, |a| a.session.state().current_source().is_some_and(|d| d.source() == path));
    draw_screen(&mut a, 120, 34);
    let right = |a: &mut App, x: u16, y: u16| a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Right), column: x, row: y, modifiers: KeyModifiers::NONE }));
    let menu = |a: &App| match a.modal.as_ref().map(|m| &m.kind) { Some(Prompt::Context { entries, .. }) => entries.iter().filter_map(|e| match e { MenuEntry::Command(id) => Some(*id), _ => None }).collect::<Vec<_>>(), _ => Vec::new() };
    // The debug view: a right-click on `zz3` selects it and opens its menu; Copy Value copies it.
    let i = a.session.state().debug_pane().iter().position(|r| matches!(r, code_core::session::PaneRow::Variable { name, .. } if name == "zz3")).unwrap();
    let (r, ..) = *a.layout.debug_pane.rows.iter().find(|(_, x, _)| *x == i).expect("zz3 shown");
    right(&mut a, r.x + 6, r.y);
    assert_eq!(menu(&a), [CommandId::CopyDebugValue, CommandId::CopyDebugName, CommandId::EvaluateDebugValue, CommandId::WatchDebugValue, CommandId::RemoveWatch]);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(a.copy.as_deref(), Some("3"));
    // Copy (from the menus) takes the selected value while the variables have the keys.
    a.copy = None;
    a.run(CommandId::Copy);
    assert_eq!(a.copy.as_deref(), Some("3"));
    // Evaluate Variable… opens the window with it, evaluated.
    draw_screen(&mut a, 120, 34);
    right(&mut a, r.x + 6, r.y);
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    draw_screen(&mut a, 120, 34);
    assert_eq!(a.session.state().evaluate_window().map(|w| w.text.clone()).as_deref(), Some("zz3"));
    assert!(matches!(a.modal.as_ref().map(|m| &m.kind), Some(Prompt::Evaluate { .. })));
    // In the window: the same menu on the answer's row, the window still drawn under it; Copy Name; then back.
    a.session.debug_answer_for_tests(|c, _| if c == "evaluate" { serde_json::json!({"result": "3", "type": "Integer", "variablesReference": 0}) } else { serde_json::json!({}) });
    draw_screen(&mut a, 120, 34);
    let (row, _, _) = a.layout.evaluate.rows[0];
    right(&mut a, row.x + 4, row.y);
    let screen = draw_screen(&mut a, 120, 34);
    assert_eq!(menu(&a).first(), Some(&CommandId::CopyDebugValue));
    assert!(screen.contains("Evaluate"), "the window under its menu: {screen}");
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(a.copy.as_deref(), Some("zz3"));
    draw_screen(&mut a, 120, 34);
    assert!(matches!(a.modal.as_ref().map(|m| &m.kind), Some(Prompt::Evaluate { result_focus: true })), "back to the window, its answer with the keys: {:?}", a.modal_title());
    for (w, h) in [(40, 12), (12, 6)] { draw_screen(&mut a, w, h); }
}

#[cfg(target_os = "linux")]
#[test]
fn the_debug_window_picks_between_programs_and_its_tools_act_on_the_one_shown() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = programs_project(dir.path(), &["api"]);
    let path = dir.path().join("app/x.rb");
    start_program(&mut a, "api");
    let two = |a: &mut App| { a.session.debug_two_for_tests((&path, 2), (&path, 3)); draw_screen(a, 140, 30) };
    // The window's heading, below the top bar.
    let cell = |a: &App, id: CommandId| a.layout.controls.iter().find(|(i, r)| *i == id && r.y > 0).map(|(_, r)| *r);
    let shown = |a: &App| { let st = a.session.state(); (st.debug().unwrap().label.clone(), st.current_source().unwrap().line_of(st.selection().unwrap().head)) };
    let programs = |a: &App| a.session.state().debug_sessions().iter().map(|s| (s.label.clone(), s.running.is_some())).collect::<Vec<_>>();
    let screen = two(&mut a);
    assert_eq!(shown(&a), ("web".into(), 1));
    assert!(screen.contains(" web ▾ · 1 more paused ") && screen.contains("Paused at a breakpoint"), "{screen}");
    let picker = cell(&a, CommandId::ChooseDebugSession).expect("the picker");
    a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: picker.x + 1, row: picker.y, modifiers: KeyModifiers::NONE }));
    assert!(draw_screen(&mut a, 140, 30).contains("Choose Debugged Program"), "its name shows while pointed at");
    click(&mut a, picker.x + 1, picker.y);
    let screen = draw_screen(&mut a, 140, 30);
    assert!(a.session.state().navigation().is_some_and(|n| n.scope == code_core::navigation::Scope::Sessions && n.rows.len() == 2), "{screen}");
    assert!(a.layout.navigation_stops.is_empty() && screen.contains("● worker") && screen.contains("<main> · x.rb:3"), "{screen}");
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    draw_screen(&mut a, 140, 30);
    assert_eq!(shown(&a), ("worker".into(), 2));
    // The toolbar's Stop ends the one shown, though the run widget's program runs too.
    let stop = cell(&a, CommandId::StopLaunch).unwrap();
    click(&mut a, stop.x + 1, stop.y);
    assert_eq!(programs(&a), [("web".into(), true), ("worker".into(), false)]);
    assert!(runs(&a, "api"));
    // So does Stop's key with the keys in the Debug window; elsewhere it is the widget's.
    two(&mut a);
    a.focus = Focus::Results;
    key(&mut a, KeyCode::F(2), KeyModifiers::CONTROL | KeyModifiers::SHIFT);
    assert_eq!(programs(&a), [("web".into(), false), ("worker".into(), true)]);
    assert!(runs(&a, "api"));
    a.focus = Focus::Text;
    key(&mut a, KeyCode::F(2), KeyModifiers::CONTROL | KeyModifiers::SHIFT);
    settle(&mut a, |a| !runs(a, "api"));
    assert_eq!(programs(&a), [("web".into(), false), ("worker".into(), true)]);
    // A narrow terminal keeps the program's name and the toolbar, and leaves the title out.
    let screen = draw_screen(&mut a, 60, 30);
    assert!(screen.contains(" web ▾") && !screen.contains("Ended") && screen.contains("↻ ■  ▶"), "{screen}");
}

#[test]
fn a_compounds_programs_are_ticked_in_the_dialog() {
    use code_core::{run_config::{COMMAND, COMPOUND}, session::DialogButton};
    use crate::run_dialog::RunFocus;
    use crossterm::event::{MouseEvent, MouseEventKind};
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".lenz")).unwrap();
    let jobs: String = (0..30).map(|i| format!("[[configuration]]\nname = \"job {i:02}\"\nkind = \"command\"\nprogram = \"true\"\n")).collect();
    std::fs::write(dir.path().join(".lenz/run.toml"), jobs).unwrap();
    let (mut a, _) = ruby_project(dir.path());
    a.run(CommandId::EditRunConfigurations);
    let ticked = |a: &App| a.session.state().run_dialog().unwrap().members().into_iter().filter(|m| m.ticked).map(|m| m.label).collect::<Vec<_>>();
    let focus = |a: &App| match a.modal.as_ref().map(|m| &m.kind) { Some(Prompt::RunDialog { focus, .. }) => *focus, _ => panic!("closed") };
    let press = |a: &mut App, keys: &[KeyCode]| for k in keys { key(a, *k, KeyModifiers::NONE) };
    press(&mut a, &[KeyCode::Insert]);
    // The last of the menu, which is longer than the dialog.
    press(&mut a, &[KeyCode::End]);
    draw_screen(&mut a, 120, 30);
    let kinds = a.layout.run_dialog.kinds.clone();
    let at = kinds.iter().position(|(.., c)| c.kind == &COMPOUND).expect("a Compound row");
    assert_eq!((kinds[at - 1].2.kind, kinds[at - 1].2.heading, kinds[at].2.heading), (&COMMAND, Some("Other"), None), "under Other");
    click(&mut a, kinds[at].0.x + 1, kinds[at].0.y);
    a.handle(Event::Paste("All".into()));
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Compound configuration") && screen.contains("Configurations") && screen.contains("[ ] job 00") && !screen.contains("Working directory"), "{screen}");
    // A click ticks a row and gives the list the keys; Space ticks the highlighted one.
    let rows = a.layout.run_dialog.members.clone();
    assert!(rows.len() < 30);
    click(&mut a, rows[2].0.x + 1, rows[2].0.y);
    assert_eq!((ticked(&a), focus(&a)), (vec!["job 02".to_owned()], RunFocus::Members));
    let space = KeyCode::Char(' ');
    press(&mut a, &[KeyCode::Down, space, KeyCode::Up, KeyCode::Up, KeyCode::Up, space]);
    assert_eq!(ticked(&a), ["job 00", "job 02", "job 03"]);
    click(&mut a, rows[2].0.x + 1, rows[2].0.y);
    press(&mut a, &[KeyCode::Char('x')]);
    a.handle(Event::Paste("y".into()));
    assert_eq!(ticked(&a), ["job 00", "job 03"], "ticked again, it is not; text does nothing");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("[x] job 00") && screen.contains("[ ] job 02") && screen.contains("job 03, job 00"), "{screen}");
    // Tab leaves the list, and comes back to it.
    press(&mut a, &[KeyCode::Tab]);
    assert_eq!(focus(&a), RunFocus::Tree);
    key(&mut a, KeyCode::BackTab, KeyModifiers::SHIFT);
    assert_eq!(focus(&a), RunFocus::Members);
    // In a low terminal the highlighted row stays in view; the wheel scrolls the list alone.
    let shown = |a: &mut App| { draw_screen(a, 80, 16); a.layout.run_dialog.members.iter().map(|(_, i)| *i).collect::<Vec<_>>() };
    press(&mut a, &[KeyCode::Down; 40]);
    let rows = shown(&mut a);
    assert!(rows.last() == Some(&29) && !rows.contains(&0), "{rows:?}");
    let (first, _) = a.layout.run_dialog.members[0];
    let turn = |a: &mut App, down: bool| for _ in 0..40 { a.handle(Event::Mouse(MouseEvent { kind: if down { MouseEventKind::ScrollDown } else { MouseEventKind::ScrollUp }, column: first.x, row: first.y, modifiers: KeyModifiers::NONE })); };
    turn(&mut a, false);
    let rows = shown(&mut a);
    assert_eq!(rows.first(), Some(&0));
    let second = a.layout.run_dialog.members[1].0;
    click(&mut a, second.x + 1, second.y);
    assert_eq!((ticked(&a), shown(&mut a)), (["job 00", "job 01", "job 03"].map(String::from).to_vec(), rows), "a click takes the row it is on, and nothing moves");
    turn(&mut a, true);
    assert_eq!(shown(&mut a).last(), Some(&29));
    press(&mut a, &[KeyCode::Home]);
    assert_eq!(shown(&mut a).first(), Some(&0));
    for (w, h) in [(50, 14), (20, 6), (8, 3), (1, 1)] { draw_screen(&mut a, w, h); press(&mut a, &[KeyCode::Down]); }
    draw_screen(&mut a, 120, 30);
    let ok = a.layout.run_dialog.buttons.iter().find(|(_, b)| *b == DialogButton::Ok).unwrap().0;
    click(&mut a, ok.x + 1, ok.y);
    assert!(a.session.state().run_dialog().is_none());
    let written = code_core::run_config::read(dir.path()).unwrap().configurations;
    assert_eq!((written.len(), written.last().unwrap().members()), (31, &["job 03", "job 00", "job 01"].map(String::from)[..]));
}
