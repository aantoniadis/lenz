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
    settle(&mut a, |a| a.session.state().current_source().is_some_and(|d| d.source() == path));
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
    assert!(screen.contains("    a = {Integer} 1"), "the variables beside the frames: {screen}");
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
fn the_run_configurations_dialog_edits_fields_adds_by_kind_and_applies_on_ok() {
    use code_core::session::{DialogButton, FieldId};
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
    assert_eq!(value(&a, FieldId::Name), "Seed all");
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    key(&mut a, KeyCode::End, KeyModifiers::NONE);
    a.handle(Event::Paste("[1]".into()));
    assert_eq!(value(&a, FieldId::Target), "db:seed[1]");
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    key(&mut a, KeyCode::Down, KeyModifiers::ALT);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(value(&a, FieldId::Environment), "development", "Alt+Down opens its list, Enter takes the first");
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
    let list = code_core::run_config::read(dir.path()).unwrap();
    assert_eq!(list.iter().map(|c| (c.name.as_str(), c.target.as_deref(), c.environment.as_deref())).collect::<Vec<_>>(),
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
    assert_eq!(code_core::run_config::read(dir.path()).unwrap().len(), 2, "Cancel removed nothing");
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

#[test]
fn the_environment_and_working_directory_open_lists_to_choose_from() {
    use code_core::session::FieldId;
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
    let env = button(&a, FieldId::Environment);
    click(&mut a, env.x + 1, env.y);
    let screen = draw_screen(&mut a, 120, 34);
    assert!(screen.contains("staging") && screen.contains("Type to filter"), "{screen}");
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(value(&a, FieldId::Environment), "staging");
    assert!(a.session.state().run_dialog().unwrap().picker.is_none() && a.modal.is_some(), "Enter set it; the dialog stays");
    // Working directory: … lists the folders; typing narrows, a click sets.
    draw_screen(&mut a, 120, 34);
    let cwd = button(&a, FieldId::Cwd);
    click(&mut a, cwd.x + 1, cwd.y);
    let screen = draw_screen(&mut a, 120, 34);
    assert!(screen.contains("the project folder") && screen.contains("Type to filter the folders"), "{screen}");
    for c in "app".chars() { key(&mut a, KeyCode::Char(c), KeyModifiers::NONE); }
    draw_screen(&mut a, 120, 34);
    let (row, _) = a.layout.run_dialog.picker_rows.first().copied().expect("a folder row");
    click(&mut a, row.x + 2, row.y);
    assert_eq!(value(&a, FieldId::Cwd), "app");
    // F4 opens it from the keyboard; Escape closes the list, not the dialog.
    a.run_focus(crate::run_dialog::RunFocus::Field(FieldId::Cwd));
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
    let program = code_core::terminal::Program { program: "/bin/sh".into(), args: vec!["-c".into(), "printf 'Started GET /posts\\n'; exec cat".into()], env: vec![], cwd: root, label: "Debug Rails".into() };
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
