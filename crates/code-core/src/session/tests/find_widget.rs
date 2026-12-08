//! The find widget's shared behaviour: opening and seeding, the replace row, find history, Find in Selection,
//! Preserve Case and Select All Matches.
use super::*;

fn opened_with(d: &Path, text: &str) -> Session {
    let path = write(d, "w.txt", text.as_bytes());
    let mut s = session(d);
    open(&mut s, Command::Open(path), "w.txt");
    s
}

fn query(s: &Session) -> String {
    s.state().active().unwrap().find().unwrap().query().to_owned()
}

fn found_matches(s: &Session) -> Vec<(usize, std::ops::Range<usize>)> {
    s.state().active().unwrap().find().unwrap().matches().to_vec()
}

#[test]
fn opening_find_seeds_the_word_at_the_caret_and_ctrl_h_shows_the_replace_row() {
    let d = tempfile::tempdir().unwrap();
    let mut s = opened_with(d.path(), "alpha beta\nalpha beta\n");
    s.dispatch(Command::Select(Selection { anchor: 7, head: 7 }));
    s.dispatch(Command::OpenFind { replace: false });
    settle(&mut s, found);
    assert_eq!(query(&s), "beta");
    assert_eq!(s.state().active().unwrap().find().unwrap().counter(), "1 of 2", "the match the caret is inside is current");
    assert_eq!(s.menu_action(CommandId::ToggleReplace).on, Some(false), "Ctrl+F leaves the replace row as it was");
    // A single-line selection wins over the word, and Ctrl+H shows the row; Ctrl+F later keeps it.
    s.dispatch(Command::Select(Selection { anchor: 0, head: 3 }));
    s.dispatch(Command::OpenFind { replace: true });
    settle(&mut s, found);
    assert_eq!(query(&s), "alp");
    assert_eq!(s.menu_action(CommandId::ToggleReplace).on, Some(true));
    s.dispatch(Command::OpenFind { replace: false });
    assert_eq!(s.menu_action(CommandId::ToggleReplace).on, Some(true));
    s.dispatch(Command::SetReplaceOpen(false));
    assert_eq!(s.menu_action(CommandId::ToggleReplace).on, Some(false));
    // Nothing to seed from on an empty line: the last query stays.
    s.dispatch(Command::Find("beta".into()));
    s.dispatch(Command::Select(Selection { anchor: 17, head: 17 }));
    s.dispatch(Command::OpenFind { replace: false });
    assert_eq!(query(&s), "beta");
    let mut none = session(d.path());
    none.dispatch(Command::OpenFind { replace: true });
    assert!(none.state().active().is_none(), "no file, no find");
}

#[test]
fn find_history_walks_committed_queries_once_each_and_returns_to_the_typed_text() {
    let d = tempfile::tempdir().unwrap();
    let mut s = opened_with(d.path(), "one two three\n");
    assert_eq!(s.disabled(CommandId::FindHistoryBack), Some("No find is open"));
    for q in ["one", "two", "one"] {
        s.dispatch(Command::Find(q.into()));
        s.dispatch(Command::FindStep { forward: true });
    }
    assert_eq!(s.disabled(CommandId::FindHistoryForward), Some("Already at the newest search"));
    // "one" was searched again: it is the newest, once. Back passes over the query shown.
    s.dispatch(Command::FindHistory { back: true });
    assert_eq!(query(&s), "two");
    s.dispatch(Command::FindHistory { back: true });
    assert_eq!(query(&s), "two", "the oldest stays");
    s.dispatch(Command::FindHistory { back: false });
    assert_eq!(query(&s), "one");
    s.dispatch(Command::FindHistory { back: false });
    assert_eq!(query(&s), "one", "past the newest is the text shown before the walk");
    // Typing ends a walk; walking back from typed text starts at the newest and returns to it.
    s.dispatch(Command::Find("thr".into()));
    s.dispatch(Command::FindHistory { back: true });
    assert_eq!(query(&s), "one");
    s.dispatch(Command::FindHistory { back: false });
    assert_eq!(query(&s), "thr");
    // Typing alone commits nothing; closing commits; the history is bounded.
    s.dispatch(Command::CloseFind);
    for i in 0..FIND_HISTORY + 10 {
        s.dispatch(Command::Find(format!("q{i}")));
        s.dispatch(Command::FindStep { forward: true });
    }
    for _ in 0..FIND_HISTORY + 10 { s.dispatch(Command::FindHistory { back: true }); }
    assert_eq!(query(&s), "q10", "the oldest kept is the 50th newest");
}

#[test]
fn find_in_selection_limits_matches_and_replace_all_to_the_selection_find_opened_from() {
    let d = tempfile::tempdir().unwrap();
    let mut s = opened_with(d.path(), "foo\nfoo foo\nfoo\n");
    s.enable_text_input_for_test();
    s.dispatch(Command::Select(Selection { anchor: 1, head: 1 }));
    s.dispatch(Command::OpenFind { replace: false });
    settle(&mut s, found);
    assert_eq!(s.disabled(CommandId::FindInSelection), Some("Select text, then open find"));
    // A multiline selection seeds nothing but is what the find is limited to.
    s.dispatch(Command::Select(Selection { anchor: 15, head: 4 }));
    s.dispatch(Command::OpenFind { replace: false });
    assert_eq!(query(&s), "foo");
    assert_eq!(s.disabled(CommandId::FindInSelection), None);
    s.dispatch(Command::ToggleFindInSelection);
    settle(&mut s, found);
    assert_eq!(s.menu_action(CommandId::FindInSelection).on, Some(true));
    assert_eq!(found_matches(&s), vec![(1, 0..3), (1, 4..7), (2, 0..3)]);
    assert_eq!(s.state().active().unwrap().find().unwrap().scope(), Some(4..15));
    // Stepping selects matches without moving the scope; typing keeps it.
    s.dispatch(Command::FindStep { forward: true });
    s.dispatch(Command::Find("fo".into()));
    settle(&mut s, found);
    assert_eq!(found_matches(&s).len(), 3);
    s.dispatch(Command::Find("foo".into()));
    settle(&mut s, found);
    s.dispatch(Command::SetReplaceText("x".into()));
    s.dispatch(Command::ReplaceFind { all: true });
    settle(&mut s, found);
    assert_eq!(source_text(s.state().current_source().unwrap()), "foo\nx x\nx\n");
    // The edit moved the scope with the text; turning it off searches the whole document again.
    assert_eq!(s.state().active().unwrap().find().unwrap().scope(), Some(4..9));
    s.dispatch(Command::ToggleFindInSelection);
    settle(&mut s, found);
    assert_eq!(found_matches(&s), vec![(0, 0..3)]);
}

#[test]
fn preserve_case_replaces_each_match_in_its_own_case_shape() {
    let d = tempfile::tempdir().unwrap();
    let mut s = opened_with(d.path(), "FOO foo Foo fOo\n");
    s.enable_text_input_for_test();
    s.dispatch(Command::Find("foo".into()));
    settle(&mut s, found);
    s.dispatch(Command::SetReplaceText("bar".into()));
    assert_eq!(s.menu_action(CommandId::PreserveCase).on, Some(false));
    s.dispatch(Command::TogglePreserveCase);
    assert_eq!(s.menu_action(CommandId::PreserveCase).on, Some(true));
    s.dispatch(Command::ReplaceFind { all: true });
    assert_eq!(source_text(s.state().current_source().unwrap()), "BAR bar Bar bar\n");
    // A single replace too; writing back a match's own text steps on instead of editing.
    let tab = s.state().active().unwrap().id();
    s.dispatch(Command::Undo { tab });
    settle(&mut s, found);
    s.dispatch(Command::SetReplaceText("FOO".into()));
    s.dispatch(Command::Select(Selection { anchor: 0, head: 0 }));
    s.dispatch(Command::Find("foo".into()));
    settle(&mut s, found);
    s.dispatch(Command::ReplaceFind { all: false });
    assert_eq!(source_text(s.state().current_source().unwrap()), "FOO foo Foo fOo\n", "FOO in FOO's shape is unchanged");
    assert_eq!(s.state().active().unwrap().find().unwrap().current(), Some(1));
    s.dispatch(Command::Select(Selection { anchor: 8, head: 8 }));
    s.dispatch(Command::Find("foo".into()));
    settle(&mut s, found);
    s.dispatch(Command::SetReplaceText("bar".into()));
    s.dispatch(Command::ReplaceFind { all: false });
    assert_eq!(source_text(s.state().current_source().unwrap()), "FOO foo Bar fOo\n");
}

#[test]
fn select_all_matches_makes_every_match_a_selection_with_the_current_one_primary() {
    let d = tempfile::tempdir().unwrap();
    let mut s = opened_with(d.path(), "foo x foo\nfoo\n");
    assert_eq!(s.disabled(CommandId::SelectAllMatches), Some("No find is open"));
    s.dispatch(Command::Select(Selection { anchor: 5, head: 5 }));
    s.dispatch(Command::Find("foo".into()));
    settle(&mut s, found);
    assert_eq!(s.disabled(CommandId::SelectAllMatches), None, "read-only text can be selected");
    s.dispatch(Command::SelectAllMatches);
    let tab = s.state().active().unwrap();
    assert_eq!(tab.selection().map(|s| s.range()), Some(6..9), "the current match stays primary");
    assert_eq!(tab.selections().map(|s| s.range()).collect::<Vec<_>>(), vec![6..9, 0..3, 10..13]);
    s.dispatch(Command::Find("nothing".into()));
    settle(&mut s, found);
    assert_eq!(s.disabled(CommandId::SelectAllMatches), Some("No matches to select"));
    s.dispatch(Command::SelectAllMatches);
    assert_eq!(s.state().active().unwrap().selections().count(), 3, "refused: the selections stay");
    let dense = tempfile::tempdir().unwrap();
    let mut many = opened_with(dense.path(), &"x ".repeat(crate::find::MATCH_LIMIT + 3));
    many.dispatch(Command::Find("x".into()));
    settle(&mut many, found);
    assert!(many.disabled(CommandId::SelectAllMatches).is_some_and(|why| why.contains("10,000")));
}

#[test]
fn widget_tooltips_name_the_action_and_its_keys_in_the_active_keymap() {
    let d = tempfile::tempdir().unwrap();
    let mut s = opened_with(d.path(), "foo foo\n");
    s.enable_text_input_for_test();
    s.dispatch(Command::Find("foo".into()));
    settle(&mut s, found);
    s.dispatch(Command::SetReplaceText("x".into()));
    let tips = |s: &Session| [CommandId::NextMatch, CommandId::PreviousMatch, CommandId::MatchCase, CommandId::WholeWord, CommandId::RegularExpression,
        CommandId::FindInSelection, CommandId::PreserveCase, CommandId::ReplaceMatch, CommandId::ReplaceAll, CommandId::CloseFind,
        CommandId::ToggleReplace, CommandId::SelectAllMatches].map(|id| s.find_tooltip(id));
    assert_eq!(tips(&s), [
        "Next Match (Enter, F3)", "Previous Match (Shift+Enter, Shift+F3)", "Match Case (Alt+C)", "Whole Word (Alt+W)",
        "Regular Expression (Alt+R)", "Find in Selection (Alt+L) — Select text, then open find", "Preserve Case", "Replace (Enter)",
        "Replace All (Alt+A)", "Close (Escape) · Back to Editor (F6)", "Toggle Replace (Ctrl+Alt+R)", "Select All Matches (Ctrl+Alt+Shift+J)",
    ].map(str::to_owned));
    s.dispatch(Command::SetKeymapPreset(crate::keymap::KeymapPreset::VsCode));
    let vs = tips(&s);
    assert_eq!(vs[8], "Replace All (Alt+A, Ctrl+Alt+Enter)");
    assert_eq!(vs[10], "Toggle Replace (Ctrl+H)");
    assert_eq!(vs[11], "Select All Matches (Alt+Enter)");
    // A terminal does not deliver Ctrl+H (it is Backspace there) or Ctrl+Alt+Shift+J: its tooltips leave them out.
    assert_eq!(s.find_terminal_tooltip(CommandId::ToggleReplace), "Toggle Replace");
    assert_eq!(s.find_terminal_tooltip(CommandId::ReplaceAll), "Replace All (Alt+A, Ctrl+Alt+Enter)");
    assert_eq!(s.find_tooltip(CommandId::ListMatches), "List All Matches (Alt+M)");
    s.set_mac_shortcuts(true);
    assert_eq!(s.find_tooltip(CommandId::ReplaceAll), "Replace All (Opt+A, Cmd+Opt+Enter)");
    s.dispatch(Command::Find("none".into()));
    settle(&mut s, found);
    assert_eq!(s.find_tooltip(CommandId::ReplaceAll), "Replace All (Opt+A, Cmd+Opt+Enter) — No matches to replace");
}

#[test]
fn closing_find_while_its_search_runs_still_selects_the_match_it_was_going_to_show() {
    let d = tempfile::tempdir().unwrap();
    let text: String = (0..2_000).map(|i| format!("line {i:04}\n")).collect();
    let mut s = opened_with(d.path(), &text);
    s.dispatch(Command::Select(Selection { anchor: 5_000, head: 5_000 }));
    // Typed ahead: the query, then Escape, before the search finishes.
    s.dispatch(Command::Find("line 0007".into()));
    s.dispatch(Command::CloseFind);
    assert!(s.state().active().unwrap().find().is_none(), "the find is closed at once");
    settle(&mut s, |s| s.state().selection().is_some_and(|sel| sel.range() == (70..79)));
    assert!(s.state().active().unwrap().find().is_none());
    // A find that never searched (or whose query was emptied) closes without moving anything.
    s.dispatch(Command::Select(Selection { anchor: 5_000, head: 5_000 }));
    s.dispatch(Command::Find("line 0009".into()));
    s.dispatch(Command::Find("line 0010".into()));
    s.dispatch(Command::Find(String::new()));
    s.dispatch(Command::CloseFind);
    let rx = s.completions();
    for _ in 0..50 { while let Ok(done) = rx.try_recv() { s.dispatch(done); } std::thread::sleep(std::time::Duration::from_millis(2)); }
    assert_eq!(s.state().selection().map(|sel| sel.range()), Some(5_000..5_000));
}
