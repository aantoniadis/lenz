//! Find and replace in the terminal: the prompt's two fields, the keys that replace, and what is drawn.
use super::*;

#[test]
fn pasted_find_completes_in_a_large_standalone_text_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reader.txt");
    let source: String = (0..100_000).map(|i| format!("READER_LINE_{i:06} plain reader fixture {i}\n")).collect();
    std::fs::write(&path, &source).unwrap();
    let mut a = App::new(config(dir.path()), Some(path.clone()));
    settle(&mut a, |a| a.session.state().current_source().is_some());
    draw(&mut a, 120, 36);
    key(&mut a, KeyCode::Home, KeyModifiers::CONTROL);
    key(&mut a, KeyCode::Char('f'), KeyModifiers::CONTROL);
    key(&mut a, KeyCode::Char('a'), KeyModifiers::CONTROL);
    a.handle(Event::Paste("not_present".into()));
    let until = Instant::now() + Duration::from_secs(10);
    let mut repaint = false;
    while !settled(&a) {
        assert!(Instant::now() < until);
        if let Ok(done) = a.session.completions().try_recv() { repaint = a.apply(done); }
        else { std::thread::sleep(std::time::Duration::from_millis(1)); }
    }
    assert!(repaint, "completed searches must repaint even when there is no match to reveal");
    assert_eq!(a.session.state().active().unwrap().find().unwrap().counter(), "No results");
    let screen = draw_screen(&mut a, 120, 36);
    assert!(screen.contains("No results"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}

fn open(dir: &Path, text: &str) -> (App, std::path::PathBuf) {
    let path = dir.join("a.txt");
    std::fs::write(&path, text).unwrap();
    let mut a = App::with_text_input(config(dir), Some(path.clone()), true);
    settle(&mut a, |a| a.session.state().current_source().is_some());
    draw(&mut a, 80, 24);
    (a, path)
}

fn text(a: &App) -> String {
    let source = a.session.state().current_source().unwrap();
    source.copy_range(0..source.len_bytes()).unwrap()
}

fn settled(a: &App) -> bool {
    a.session.state().active().and_then(|t| t.find()).is_some_and(|f| !f.pending())
}

fn type_text(a: &mut App, text: &str) {
    for c in text.chars() {
        key(a, KeyCode::Char(c), KeyModifiers::NONE);
    }
}

fn find_prompt(a: &mut App, query: &str) {
    key(a, KeyCode::Char('f'), KeyModifiers::CONTROL);
    assert!(a.modal.as_ref().is_some_and(|m| m.kind == Prompt::Find), "Ctrl+F opens the find prompt");
    type_text(a, query);
    settle(a, settled);
}

#[test]
fn the_find_prompt_replaces_the_current_match_and_every_listed_match() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = open(dir.path(), "Foo foo\nfood foo\n");
    find_prompt(&mut a, "foo");
    assert_eq!(a.session.state().selection().map(|s| s.range()), Some(0..3), "the first match is selected");
    // Tab gives the second field the keys; typing there is the replacement, not a new query.
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    assert!(a.modal.as_ref().is_some_and(|m| m.secondary_focus), "Tab moves to the replacement field");
    type_text(&mut a, "bar");
    assert_eq!(a.session.replace_text(), "bar");
    assert_eq!(a.session.state().active().unwrap().find().unwrap().query(), "foo");
    // Shift-Tab goes back to the query; Tab returns to the replacement, as in the GUI.
    key(&mut a, KeyCode::BackTab, KeyModifiers::SHIFT);
    assert!(a.modal.as_ref().is_some_and(|m| !m.secondary_focus));
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    assert!(a.modal.as_ref().is_some_and(|m| m.secondary_focus));
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut a, settled);
    assert_eq!(text(&a), "bar foo\nfood foo\n");
    assert!(a.modal.as_ref().is_some_and(|m| m.kind == Prompt::Find), "the prompt stays open for the next replace");
    assert_eq!(a.session.state().active().unwrap().find().unwrap().current(), Some(0), "the next match is current");
    // Alt+A replaces every remaining match from the same prompt.
    key(&mut a, KeyCode::Char('a'), KeyModifiers::ALT);
    settle(&mut a, settled);
    assert_eq!(text(&a), "bar bar\nbard bar\n");
    assert_eq!(std::fs::read(&path).unwrap(), b"Foo foo\nfood foo\n", "replace never writes the file");
    // Each explicit replace is one undo step once the prompt is closed.
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.modal.is_none() && a.session.state().active().unwrap().find().is_none());
    key(&mut a, KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert_eq!(text(&a), "bar foo\nfood foo\n", "one Undo takes the whole Replace All");
    key(&mut a, KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert_eq!(text(&a), "Foo foo\nfood foo\n");
    assert_eq!(std::fs::read(&path).unwrap(), b"Foo foo\nfood foo\n");
}

#[test]
fn an_empty_replacement_deletes_the_current_match_and_an_invalid_pattern_replaces_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = open(dir.path(), "one\ntwo\nthree\n");
    find_prompt(&mut a, "two");
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    // A match never spans a line break, so the empty replacement leaves that line's ending behind.
    assert_eq!(text(&a), "one\n\nthree\n", "an empty replacement deletes the match");
    assert_eq!(std::fs::read(&path).unwrap(), b"one\ntwo\nthree\n");

    // A bad expression says so; nothing is replaced and the prompt keeps its text.
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    key(&mut a, KeyCode::Char('f'), KeyModifiers::CONTROL);
    type_text(&mut a, "(");
    key(&mut a, KeyCode::Char('r'), KeyModifiers::ALT);
    settle(&mut a, settled);
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    type_text(&mut a, "x");
    let before = text(&a);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(text(&a), before);
    assert!(a.session.state().notices().iter().any(|n| n == "Replace: The search pattern is invalid"), "{:?}", a.session.state().notices());
    draw(&mut a, 80, 24);
    let screen = draw_screen(&mut a, 80, 24);
    assert!(screen.contains("unclosed group"), "the prompt shows why the pattern cannot match");
}

#[test]
fn read_only_mode_refuses_replace_and_the_prompt_shows_the_counter_and_the_replace_field() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _path) = open(dir.path(), "foo foo\n");
    find_prompt(&mut a, "foo");
    draw(&mut a, 80, 24);
    let screen = draw_screen(&mut a, 80, 24);
    assert!(!screen.contains("Replace"), "the replace row starts closed: {screen:?}");
    assert!(screen.contains("1 of 2"), "the counter follows the match: {screen:?}");
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    let screen = draw_screen(&mut a, 80, 24);
    assert!(screen.contains("Replace") && screen.contains("All"), "Tab shows the replacement field and its buttons: {screen:?}");
    type_text(&mut a, "bar");
    a.session.dispatch(Command::SetReadOnly(true));
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(text(&a), "foo foo\n");
    assert!(a.session.state().notices().iter().any(|n| n == "Replace: Read-only mode is on"), "{:?}", a.session.state().notices());
    // Modal input never reaches the document: Esc closes find, then typing edits the text.
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    a.session.dispatch(Command::SetReadOnly(false));
    type_text(&mut a, "x");
    assert_eq!(text(&a), "x foo\n", "typing replaced the still-selected match in the document");
}

fn mark(a: &App, id: CommandId) -> ratatui::layout::Rect {
    a.layout.find_marks.iter().find(|(m, _)| *m == id).map(|(_, r)| *r).unwrap_or_else(|| panic!("{id:?} is drawn"))
}

fn click_mark(a: &mut App, id: CommandId) {
    draw(a, 80, 24);
    let r = mark(a, id);
    super::click(a, r.x, r.y);
    settle(a, |a| a.session.state().active().and_then(|t| t.find()).is_none_or(|f| !f.pending()));
}

#[test]
fn every_find_mark_runs_its_command_when_clicked() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = open(dir.path(), "foo Foo\nfoo\n");
    find_prompt(&mut a, "foo");
    let counter = |a: &App| a.session.state().active().unwrap().find().unwrap().counter();
    assert_eq!(counter(&a), "1 of 3");
    click_mark(&mut a, CommandId::NextMatch);
    assert_eq!(counter(&a), "2 of 3");
    click_mark(&mut a, CommandId::PreviousMatch);
    assert_eq!(counter(&a), "1 of 3");
    for id in [CommandId::WholeWord, CommandId::RegularExpression, CommandId::WholeWord, CommandId::RegularExpression, CommandId::MatchCase] {
        click_mark(&mut a, id);
    }
    assert!(a.session.find_options().case);
    assert_eq!(counter(&a), "1 of 2");
    // The chevron shows the replace row and gives it the keys; its marks replace.
    click_mark(&mut a, CommandId::ToggleReplace);
    assert!(a.session.replace_open() && a.modal.as_ref().unwrap().secondary_focus);
    type_text(&mut a, "bar");
    click_mark(&mut a, CommandId::PreserveCase);
    assert!(a.session.preserve_case());
    click_mark(&mut a, CommandId::ReplaceMatch);
    assert_eq!(text(&a), "bar Foo\nfoo\n");
    click_mark(&mut a, CommandId::MatchCase);
    click_mark(&mut a, CommandId::ReplaceAll);
    assert_eq!(text(&a), "bar Bar\nbar\n", "Preserve Case keeps Foo's capital");
    click_mark(&mut a, CommandId::ToggleReplace);
    assert!(!a.session.replace_open());
    click_mark(&mut a, CommandId::CloseFind);
    assert!(a.modal.is_none() && a.session.state().active().unwrap().find().is_none());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "foo Foo\nfoo\n", "nothing is written");
}

#[test]
fn a_hovered_mark_shows_its_tooltip_and_the_keys_it_names_run_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _path) = open(dir.path(), "foo foo\nfoo foo\n");
    find_prompt(&mut a, "foo");
    let hover = |a: &mut App, id: CommandId| {
        draw(a, 80, 24);
        let r = mark(a, id);
        let repaint = a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: r.x, row: r.y, modifiers: KeyModifiers::NONE }));
        assert!(repaint, "a new hovered mark repaints its tooltip");
        draw_screen(a, 80, 24)
    };
    assert!(hover(&mut a, CommandId::NextMatch).contains("Next Match (Enter, F3)"));
    assert!(hover(&mut a, CommandId::ToggleReplace).contains("Toggle Replace (Ctrl+Alt+R)"));
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    key(&mut a, KeyCode::F(3), KeyModifiers::NONE);
    let counter = |a: &App| a.session.state().active().unwrap().find().unwrap().counter();
    assert_eq!(counter(&a), "3 of 4", "Enter and F3 step and the prompt stays");
    key(&mut a, KeyCode::Enter, KeyModifiers::SHIFT);
    key(&mut a, KeyCode::F(3), KeyModifiers::SHIFT);
    assert_eq!(counter(&a), "1 of 4");
    key(&mut a, KeyCode::Char('r'), KeyModifiers::CONTROL | KeyModifiers::ALT);
    assert!(a.session.replace_open() && a.modal.as_ref().unwrap().secondary_focus);
    key(&mut a, KeyCode::Char('r'), KeyModifiers::CONTROL | KeyModifiers::ALT);
    assert!(!a.session.replace_open() && !a.modal.as_ref().unwrap().secondary_focus, "again, from the replace row, closes it");
    // VS Code's keymap: Ctrl+H is Toggle Replace in the prompt, not the field's delete-word.
    a.dispatch(Command::SetKeymapPreset(code_core::keymap::KeymapPreset::VsCode));
    key(&mut a, KeyCode::Char('h'), KeyModifiers::CONTROL);
    settle(&mut a, settled);
    assert!(a.session.replace_open() && a.modal.as_ref().unwrap().secondary_focus);
    assert_eq!(a.session.state().active().unwrap().find().unwrap().query(), "foo");
    assert!(hover(&mut a, CommandId::ReplaceAll).contains("Replace All (Alt+A, Ctrl+Alt+Enter)"));
    type_text(&mut a, "x");
    key(&mut a, KeyCode::Enter, KeyModifiers::CONTROL | KeyModifiers::ALT);
    settle(&mut a, settled);
    assert_eq!(text(&a), "x x\nx x\n");
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.modal.is_none() && a.session.state().active().unwrap().find().is_none());
}

#[test]
fn history_select_all_matches_and_find_in_selection_through_the_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _path) = open(dir.path(), "alpha beta\nbeta alpha beta\n");
    a.dispatch(Command::Select(code_core::session::Selection { anchor: 7, head: 7 }));
    key(&mut a, KeyCode::Char('f'), KeyModifiers::CONTROL);
    settle(&mut a, settled);
    let find = |a: &App| a.session.state().active().unwrap().find().unwrap().query().to_owned();
    assert_eq!(a.modal.as_ref().unwrap().input, "beta", "Ctrl+F seeds the word at the caret");
    assert_eq!(a.session.state().active().unwrap().find().unwrap().counter(), "1 of 3", "the match at the caret");
    // The seed is selected: typing replaces it. Enter commits a search; Up walks back to the earlier one, Down returns.
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    key(&mut a, KeyCode::Char('a'), KeyModifiers::CONTROL);
    type_text(&mut a, "alpha");
    settle(&mut a, settled);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    key(&mut a, KeyCode::Up, KeyModifiers::NONE);
    assert_eq!((find(&a), a.modal.as_ref().unwrap().input.clone()), ("beta".into(), "beta".into()));
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(a.modal.as_ref().unwrap().input, "alpha");
    settle(&mut a, settled);
    // Select All Matches (IntelliJ: Ctrl+Alt+Shift+J) makes a cursor per match and gives them the keys.
    key(&mut a, KeyCode::Char('j'), KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT);
    assert_eq!(a.session.state().active().unwrap().selections().count(), 2);
    assert!(a.modal.is_none());
    // Find in Selection (Alt+L) keeps the matches inside the selection the find opened from.
    a.dispatch(Command::Select(code_core::session::Selection { anchor: 11, head: 27 }));
    key(&mut a, KeyCode::Char('f'), KeyModifiers::CONTROL);
    key(&mut a, KeyCode::Char('a'), KeyModifiers::CONTROL);
    type_text(&mut a, "beta");
    settle(&mut a, settled);
    assert_eq!(a.session.state().active().unwrap().find().unwrap().counter().split_once(" of ").unwrap().1, "3");
    key(&mut a, KeyCode::Char('l'), KeyModifiers::ALT);
    settle(&mut a, settled);
    assert!(a.session.state().active().unwrap().find().unwrap().scope().is_some());
    assert_eq!(a.session.state().active().unwrap().find().unwrap().counter().split_once(" of ").unwrap().1, "2");
}

#[test]
fn the_find_box_compacts_by_priority_and_survives_tiny_terminals() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _path) = open(dir.path(), "foo foo\n");
    find_prompt(&mut a, "foo");
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    let shown = |a: &App, id: CommandId| a.layout.find_marks.iter().any(|(m, _)| *m == id);
    draw(&mut a, 80, 24);
    for id in [CommandId::ToggleReplace, CommandId::MatchCase, CommandId::NextMatch, CommandId::CloseFind, CommandId::PreserveCase, CommandId::ReplaceAll] {
        assert!(shown(&a, id), "{id:?} at 80 columns");
    }
    // Narrower: the toggles go first, then the buttons; the query and the counter stay.
    draw(&mut a, 34, 24);
    assert!(!shown(&a, CommandId::MatchCase) && shown(&a, CommandId::NextMatch) && shown(&a, CommandId::CloseFind));
    assert!(draw_screen(&mut a, 34, 24).contains("1 of 2"));
    draw(&mut a, 20, 24);
    assert!(!shown(&a, CommandId::NextMatch));
    assert!(draw_screen(&mut a, 20, 24).contains("1 of 2"));
    for (w, h) in [(12, 5), (8, 4), (3, 3), (1, 1), (0, 0)] {
        draw(&mut a, w, h);
        let screen = ratatui::layout::Rect::new(0, 0, w, h);
        for r in a.layout.find_fields.iter().chain(a.layout.find_marks.iter().map(|(_, r)| r)) {
            assert!(r.width == 0 || screen.contains(r.as_position()) && r.right() <= w, "{r:?} in {w}x{h}");
        }
    }
    // A click at a tiny size still lands on nothing it should not; the prompt and the text survive.
    super::click(&mut a, 0, 0);
    draw(&mut a, 80, 24);
    assert_eq!(text(&a), "foo foo\n");
}

#[test]
fn the_keymap_steps_with_the_prompt_closed_and_opens_find_with_its_replace_row() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _path) = open(dir.path(), "foo foo foo\n");
    find_prompt(&mut a, "foo");
    // A click in the text leaves the prompt and places the caret there; the matches stay and F3 / Shift+F3 (keymap
    // bindings) step them.
    draw(&mut a, 120, 30);
    let row = a.layout.panes[0].rows.iter().find(|(_, line, _)| *line == 0).map(|(y, _, _)| *y).unwrap();
    let x = a.layout.panes[0].text.x + 9;
    super::click(&mut a, x, row);
    assert!(a.modal.is_none());
    assert!(a.session.state().active().unwrap().find().is_some_and(|f| f.matches().len() == 3), "the find stays");
    assert_eq!(a.session.state().selection().map(|s| s.head), Some(9), "the click placed the caret");
    let counter = |a: &App| a.session.state().active().unwrap().find().unwrap().counter();
    key(&mut a, KeyCode::F(3), KeyModifiers::NONE);
    assert_eq!(counter(&a), "2 of 3");
    key(&mut a, KeyCode::F(3), KeyModifiers::SHIFT);
    assert_eq!(counter(&a), "1 of 3");
    // Ctrl+Alt+R from the text opens find with the replace row shown and focused; typing goes to the replacement.
    key(&mut a, KeyCode::Char('r'), KeyModifiers::CONTROL | KeyModifiers::ALT);
    settle(&mut a, settled);
    assert!(a.modal.as_ref().is_some_and(|m| m.kind == Prompt::Find && m.secondary_focus) && a.session.replace_open());
    type_text(&mut a, "x");
    assert_eq!(a.session.replace_text(), "x");
    assert_eq!(a.session.state().active().unwrap().find().unwrap().query(), "foo");
}

#[test]
fn f6_gives_the_text_the_keys_and_keeps_the_find_until_escape() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, path) = open(dir.path(), "foo foo foo\n");
    find_prompt(&mut a, "foo");
    let screen = draw_screen(&mut a, 80, 24);
    assert!(screen.contains("F6 editor"), "the hint names the key: {screen}");
    // Close's tooltip names it too.
    draw(&mut a, 80, 24);
    let r = mark(&a, CommandId::CloseFind);
    a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: r.x, row: r.y, modifiers: KeyModifiers::NONE }));
    assert!(draw_screen(&mut a, 80, 24).contains("Close (Escape) · Back to Editor (F6)"));
    // From the replace row as well as the query.
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    key(&mut a, KeyCode::F(6), KeyModifiers::NONE);
    assert!(a.modal.is_none());
    let find = |a: &App| a.session.state().active().unwrap().find().map(|f| f.counter());
    assert_eq!(find(&a).as_deref(), Some("1 of 3"), "the find and its matches stay");
    assert!(draw_screen(&mut a, 80, 24).contains("foo foo foo"));
    // The text has the keys: typing edits it at the caret; F3 still steps the matches.
    key(&mut a, KeyCode::F(3), KeyModifiers::NONE);
    assert_eq!(find(&a).as_deref(), Some("2 of 3"));
    key(&mut a, KeyCode::F(3), KeyModifiers::SHIFT);
    assert_eq!(find(&a).as_deref(), Some("1 of 3"));
    key(&mut a, KeyCode::Right, KeyModifiers::NONE);
    type_text(&mut a, "!");
    assert_eq!(text(&a), "foo! foo foo\n");
    // Escape closes the find.
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(find(&a), None);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "foo foo foo\n", "nothing is written");
}

#[test]
fn a_burst_of_find_enter_and_escape_still_lands_on_the_match() {
    // As a terminal delivers typed-ahead keys: Ctrl+F, the query, Enter and Escape all arrive before the search
    // finishes. The prompt closes with Escape, and the match it was asked for is still selected and shown.
    let dir = tempfile::tempdir().unwrap();
    let source: String = (0..20_000).map(|i| format!("READER_LINE_{i:06} plain reader fixture {i}\n")).collect();
    let (mut a, path) = open(dir.path(), &source);
    a.dispatch(Command::Select(code_core::session::Selection { anchor: 10_000 * 41, head: 10_000 * 41 }));
    key(&mut a, KeyCode::Char('f'), KeyModifiers::CONTROL);
    type_text(&mut a, "READER_LINE_000000");
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.modal.is_none());
    settle(&mut a, |a| a.session.state().selection().is_some_and(|s| s.range() == (0..18)));
    assert!(a.session.state().active().unwrap().find().is_none(), "Escape closed the find");
    assert!(draw_screen(&mut a, 120, 30).contains("READER_LINE_000000"), "the view shows the match");
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}
