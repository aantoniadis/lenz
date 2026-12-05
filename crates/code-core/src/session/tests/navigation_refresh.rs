use super::*;
use crate::navigation::Scope as NavigationScope;

fn project(d: &Path) -> (PathBuf, Session) {
    let root = d.join("project"); std::fs::create_dir(&root).unwrap();
    for i in 0..8 { write(&root, &format!("f{i}.rs"), format!("fn item_{i}() {{}}\n").as_bytes()); }
    let mut s = session(d);
    s.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut s, |s| scanned(s) && s.state().index_coverage().complete());
    (root, s)
}

fn shown(s: &Session) -> (usize, String) { (s.state().navigation().map_or(0, |n| n.rows.len()), s.navigation_status()) }

/// Pump completions until `done`, checking after each that the popup still shows its rows, no "Searching…", and
/// that no row is accepted while the refresh that will replace them runs.
fn refresh_until(s: &mut Session, scope: NavigationScope, done: impl Fn(&Session) -> bool) {
    let rx = s.completions();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !done(s) {
        assert!(std::time::Instant::now() < until, "timed out");
        if let Ok(c) = rx.recv_blocking_timeout() { s.dispatch(c); }
        let (rows, status) = shown(s);
        assert!(rows > 0 && !status.starts_with("Searching"), "{scope:?}: a background refresh blanked the results: {rows} rows, {status:?}");
        let n = s.state().navigation().unwrap();
        if n.pending { assert!(s.navigation_choice(n.revision, 0).is_none(), "{scope:?}: a row was accepted mid-refresh"); }
    }
}

/// Background project changes refresh Search Everywhere without blanking its displayed results: the user sees no
/// "Searching…" flash and no empty list until a refresh for the same query replaces them.
#[test]
fn search_everywhere_keeps_its_results_while_project_changes_refresh_them() {
    for scope in [NavigationScope::All, NavigationScope::Symbols] {
        let d = tempfile::tempdir().unwrap();
        let (root, mut s) = project(d.path());
        s.dispatch(Command::SearchEverywhere { scope, query: "item".into() });
        settle(&mut s, |s| s.state().navigation().is_some_and(|n| !n.pending && !n.rows.is_empty()));
        let has = |s: &Session, name: &str| s.state().navigation().is_some_and(|n| n.rows.iter().any(|row| row.label.contains(name)));
        assert!(has(&s, "item_7"));
        // Changed, added and deleted files reach the session through the watcher, a rescan and indexing batches.
        write(&root, "f0.rs", b"fn item_changed() {}\n");
        write(&root, "added.rs", b"fn item_added() {}\n");
        std::fs::remove_file(root.join("f7.rs")).unwrap();
        refresh_until(&mut s, scope, |s| s.state().navigation().is_some_and(|n| !n.pending) && has(s, "item_added") && !has(s, "item_7"));
    }
}

/// With nothing changing, an open Search Everywhere holds still, also over an open tab with unsaved edits (captured
/// sources take their own analysis path) and the watcher's late registration report.
#[test]
fn an_idle_search_everywhere_holds_its_results() {
    for scope in [NavigationScope::All, NavigationScope::Symbols] {
        let d = tempfile::tempdir().unwrap();
        let (root, mut s) = project(d.path());
        open(&mut s, Command::Open(root.join("f0.rs")), "f0.rs");
        let tab = s.state().active().unwrap().id(); let expected = s.state().current_source().unwrap().key();
        s.dispatch(Command::Edit { tab, expected, edits: vec![crate::text::TextEdit { range: 0..0, text: "fn item_draft() {}\n".into() }], kind: crate::text::EditKind::Paste });
        let query = if scope == NavigationScope::All { "" } else { "item" };
        s.dispatch(Command::SearchEverywhere { scope, query: query.into() });
        settle(&mut s, |s| s.state().navigation().is_some_and(|n| !n.pending && !n.rows.is_empty()));
        let before = shown(&s);
        let until = std::time::Instant::now() + Duration::from_millis(300);
        refresh_until(&mut s, scope, |_| std::time::Instant::now() >= until);
        settle(&mut s, |s| s.state().navigation().is_some_and(|n| !n.pending));
        assert_eq!(shown(&s), before, "{scope:?}: an idle search changed what it shows");
    }
}

/// With the saved index off every open parses the folder again: the indexing status says so, and stops saying it
/// once the saved index is back on.
#[test]
fn indexing_status_says_when_the_saved_index_is_off() {
    let d = tempfile::tempdir().unwrap();
    let (_, mut s) = project(d.path());
    s.dispatch(Command::SearchEverywhere { scope: NavigationScope::Symbols, query: "item".into() });
    s.dispatch(Command::SetPersistentIndex(false)); // indexes again; nothing is applied before the status is read
    assert!(s.navigation_status().contains("Indexing symbols: 0/8 files (saved index off)"), "{}", s.navigation_status());
    s.dispatch(Command::SetPersistentIndex(true));
    let status = s.navigation_status();
    assert!(status.contains("Indexing symbols: 0/8 files") && !status.contains("saved index off"), "{status}");
}
