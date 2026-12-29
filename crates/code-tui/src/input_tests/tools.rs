//! The Language Tools page, through the real keys and mouse. A stand-in `go` installs gopls and one for `curl` brings a
//! wrong file, so an install of Delve fails here; each waits while the file `hold` is there.
use super::*;
use code_core::{session::ToolsCommand, tools::ToolButton};
use std::os::unix::fs::PermissionsExt;

pub(crate) fn program(path: &Path, script: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Writes a Go project with `main.go` into `home`, and settings in `providers` that find the stand-ins and no real tool.
/// The project's folder.
pub(crate) fn shop(home: &Path, providers: &Path) -> PathBuf {
    let (bin, root, none) = (home.join("bin"), home.join("shop"), home.join("none"));
    let wait = format!("while [ -e '{}/hold' ]; do /bin/sleep 0.02; done", home.display());
    program(&bin.join("go"), &format!("if [ \"$1\" = version ]; then echo go version go1.26.0 linux/amd64; exit; fi\n{wait}\n/bin/mkdir -p \"$GOBIN\"\nprintf '#!/bin/sh\\necho golang.org/x/tools/gopls v0.24.0\\n' > \"$GOBIN/gopls\"\n/bin/chmod 755 \"$GOBIN/gopls\""));
    program(&bin.join("curl"), &format!("while [ \"$1\" != --output ]; do shift; done\necho FIXTURE_DOWNLOAD\n{wait}\necho other > \"$2\""));
    let mut all: serde_json::Map<_, _> = code_core::semantics::provider::PROVIDERS.iter()
        .map(|p| (p.id.to_owned(), serde_json::json!({ "executable": format!("/nonexistent/{}", p.id) }))).collect();
    all.insert("gopls".into(), serde_json::json!({ "env": { "PATH": bin, "GOBIN": none, "GOPATH": none, "HOME": home } }));
    std::fs::create_dir_all(providers.parent().unwrap()).unwrap();
    std::fs::write(providers, serde_json::json!({ "providers": all }).to_string()).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("main.go"), "package main\n").unwrap();
    root
}

struct Shop { _dir: tempfile::TempDir, home: PathBuf, root: PathBuf }

fn opened() -> (Shop, App) {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let root = shop(&home, &config(dir.path()).providers);
    let mut a = App::with_text_input(config(dir.path()), Some(root.clone()), false);
    a.dispatch(Command::OpenRetained(root.join("main.go")));
    settle(&mut a, |a| a.session.state().current_source().is_some_and(|d| d.source().ends_with("main.go")) && a.session.state().project().is_some_and(|p| matches!(p.coverage(), code_core::project::Coverage::Complete(_))));
    a.dispatch(Command::Tools(ToolsCommand::Open(None)));
    looked(&mut a);
    draw(&mut a, 110, 30);
    (Shop { _dir: dir, home, root }, a)
}

fn looked(a: &mut App) { settle(a, |a| a.session.installing().is_none() && a.session.state().tools().is_some_and(|page| !page.looking)); }

fn press(a: &mut App, code: KeyCode) { key(a, code, KeyModifiers::NONE); }

/// The state as drawn, and the button, of tool `name`.
fn drawn(a: &mut App, name: &str) -> (String, Option<ToolButton>) {
    draw(a, 110, 30);
    let row = a.layout.tools.rows.iter().find(|r| r.drawn.1.starts_with(name)).unwrap();
    (row.drawn.2.clone(), row.button.map(|(_, button)| button))
}

fn page(a: &App) -> &code_core::session::ToolsPage { a.session.state().tools().unwrap() }

#[test]
fn the_page_opens_from_the_menu_and_keeps_the_document() {
    let (shop, mut a) = opened();
    press(&mut a, KeyCode::Esc);
    assert!(a.modal.is_none() && a.session.state().tools().is_none());
    press(&mut a, KeyCode::F(2)); press(&mut a, KeyCode::Home);
    let at = a.choices().iter().position(|c| matches!(c.target, ChoiceTarget::Action(CommandId::LanguageTools))).unwrap();
    for _ in 0..at { press(&mut a, KeyCode::Down); }
    press(&mut a, KeyCode::Enter);
    looked(&mut a);
    let screen = draw_screen(&mut a, 110, 30);
    for text in ["Language Tools", "This project", "All languages", "Go", "Server", "gopls 0.24.0", "Debugger", "Delve 1.28.0", "Missing", "Install"] { assert!(screen.contains(text), "{text}: {screen}"); }
    // Keys and pastes of the text and of the window stay with the page.
    for code in [KeyCode::Char('x'), KeyCode::Delete, KeyCode::Backspace, KeyCode::F(5)] { press(&mut a, code); }
    for c in ['s', 'v', 'z'] { key(&mut a, KeyCode::Char(c), KeyModifiers::CONTROL); }
    a.handle(Event::Paste("typed".into()));
    assert!(matches!(a.modal.as_ref().map(|m| &m.kind), Some(Prompt::Tools { .. })));
    let state = a.session.state();
    assert!(!state.tab_dirty(state.active().unwrap().id()));
    assert_eq!(std::fs::read(shop.root.join("main.go")).unwrap(), b"package main\n");
    // The tabs, by a click and by A.
    draw(&mut a, 110, 30);
    let all = a.layout.tools.tabs.iter().find(|(_, all)| *all).unwrap().0;
    click(&mut a, all.x + 1, all.y);
    looked(&mut a);
    assert!(page(&a).all && page(&a).rows.len() > 15);
    press(&mut a, KeyCode::Char('a'));
    looked(&mut a);
    assert_eq!((page(&a).all, page(&a).rows.len()), (false, 2));
    // The file's own tools have commands that lead to their rows.
    for (id, name) in [(CommandId::InstallDebugger, "Delve"), (CommandId::InstallServer, "gopls")] {
        for code in [KeyCode::Esc, KeyCode::F(2), KeyCode::Home] { press(&mut a, code); }
        let at = a.choices().iter().position(|c| matches!(c.target, ChoiceTarget::Action(row) if row == id)).unwrap();
        for _ in 0..at { press(&mut a, KeyCode::Down); }
        press(&mut a, KeyCode::Enter);
        looked(&mut a);
        assert_eq!(page(&a).rows[page(&a).at].tool.name, name);
        // It says what the tool does and how it comes before anything is fetched.
        let screen = draw_screen(&mut a, 200, 40);
        for text in if name == "Delve" { ["debugs Go", "SHA-256"] } else { ["Go", "golang.org/x/tools/gopls@v0.24.0"] } { assert!(screen.contains(text), "{text}: {screen}"); }
    }
    assert!(a.session.installing().is_none() && !shop.home.join("config/lenz-code/servers").exists());
}

#[test]
fn a_press_installs_and_a_click_does_too() {
    let (shop, mut a) = opened();
    std::fs::write(shop.home.join("hold"), "").unwrap();
    assert_eq!(drawn(&mut a, "Delve"), ("Missing".into(), Some(ToolButton::Install)));
    press(&mut a, KeyCode::End); press(&mut a, KeyCode::Enter);
    assert_eq!(drawn(&mut a, "Delve"), ("Installing…".into(), Some(ToolButton::Cancel)));
    // A row alone is only chosen; its button installs.
    let (row, button) = { let row = a.layout.tools.rows.iter().find(|r| r.drawn.1.starts_with("gopls")).unwrap(); (row.area, row.button.unwrap().0) };
    click(&mut a, row.x + 2, row.y);
    assert_eq!((page(&a).at, drawn(&mut a, "gopls").0), (0, "Missing".to_owned()));
    press(&mut a, KeyCode::End);
    click(&mut a, button.x + 1, button.y);
    assert_eq!((drawn(&mut a, "gopls"), drawn(&mut a, "Delve").0), (("Waiting".into(), Some(ToolButton::Cancel)), "Installing…".to_owned()));
    std::fs::remove_file(shop.home.join("hold")).unwrap();
    looked(&mut a);
    assert_eq!((drawn(&mut a, "gopls"), drawn(&mut a, "Delve")), (("Installed by Lenz".into(), None), ("Missing".into(), Some(ToolButton::Retry))));
    press(&mut a, KeyCode::End);
    let screen = draw_screen(&mut a, 110, 30);
    assert!(screen.contains("What came is not the file Lenz expects") && screen.contains("FIXTURE_DOWNLOAD"), "{screen}");
    key(&mut a, KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(a.copy.as_deref().is_some_and(|text| text.contains("FIXTURE_DOWNLOAD")));
    // C ends it.
    std::fs::write(shop.home.join("hold"), "").unwrap();
    press(&mut a, KeyCode::Enter); press(&mut a, KeyCode::Char('c'));
    looked(&mut a);
    assert_eq!(drawn(&mut a, "Delve"), ("Missing".into(), Some(ToolButton::Install)));
}

#[test]
fn the_page_closes_and_the_status_bar_leads_back() {
    let (shop, mut a) = opened();
    std::fs::write(shop.home.join("hold"), "").unwrap();
    for code in [KeyCode::End, KeyCode::Enter, KeyCode::Esc] { press(&mut a, code); }
    let screen = draw_screen(&mut a, 110, 30);
    assert!(a.modal.is_none() && a.session.installing() == Some("Delve") && screen.contains("Installing Delve…"), "{screen}");
    let at = a.layout.controls.iter().find(|(id, _)| *id == CommandId::LanguageTools).unwrap().1;
    click(&mut a, at.x, at.y);
    settle(&mut a, |a| a.session.state().tools().is_some_and(|page| !page.looking));
    assert_eq!((page(&a).rows[page(&a).at].tool.name, drawn(&mut a, "Delve").0), ("Delve", "Installing…".to_owned()));
    press(&mut a, KeyCode::Char('c'));
}

/// Debug that misses its debugger puts the way to it into the status bar.
#[test]
fn a_click_on_what_debug_missed_opens_its_row() {
    let (shop, mut a) = opened();
    std::fs::write(shop.root.join("go.mod"), "module shop\n\ngo 1.26\n").unwrap();
    std::fs::write(shop.root.join("main.go"), "package main\n\nfunc main() {}\n").unwrap();
    press(&mut a, KeyCode::Esc);
    press(&mut a, KeyCode::F(5));
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while a.session.state().tool_offer().is_none() {
        assert!(std::time::Instant::now() < until, "{:?}", a.session.state().notices());
        while let Ok(done) = a.session.completions().try_recv() { a.apply(done); }
        a.dispatch(Command::Launch { name: "shop".into(), debug: true });
        std::thread::sleep(Duration::from_millis(5));
    }
    let screen = draw_screen(&mut a, 110, 30);
    assert!(screen.contains("Install Delve…"), "{screen}");
    let at = a.layout.controls.iter().find(|(id, _)| *id == CommandId::InstallMissing).unwrap().1;
    click(&mut a, at.x, at.y);
    looked(&mut a);
    assert_eq!((page(&a).rows[page(&a).at].tool.name, drawn(&mut a, "Delve").0), ("Delve", "Missing".to_owned()));
}

#[test]
fn a_narrow_window_shows_every_state_and_button() {
    let (_shop, mut a) = opened();
    press(&mut a, KeyCode::Char('a'));
    looked(&mut a);
    for (w, h) in [(40, 12), (20, 6), (64, 20), (110, 30)] {
        for code in [KeyCode::End, KeyCode::Down, KeyCode::Up, KeyCode::Down, KeyCode::Home] { press(&mut a, code); }
        for at in 0..page(&a).rows.len() {
            let screen = draw_screen(&mut a, w, h);
            assert_eq!(page(&a).at, at);
            let (says, button) = { let row = &page(&a).rows[at]; (row.says(), row.button()) };
            let row = a.layout.tools.rows.iter().find(|r| r.drawn.0).unwrap_or_else(|| panic!("row {at} is not shown at {w} × {h}"));
            assert!(row.drawn.2.starts_with(&says) && row.area.right() <= w && row.area.bottom() <= h, "{} at {w} × {h}", row.drawn.1);
            assert_eq!(row.button.map(|(_, b)| b), button);
            if let Some((cell, b)) = row.button { assert!(cell.width > 0 && row.area.intersection(cell) == cell && screen.contains(b.label().split(' ').next().unwrap()), "{} at {w} × {h}", row.drawn.1) }
            assert!(screen.contains(says.split(' ').next().unwrap()), "{says} at {w} × {h}: {screen}");
            press(&mut a, KeyCode::Down);
        }
        // What is said about it is in reach, whether beside the list or in its place.
        press(&mut a, KeyCode::Tab);
        draw(&mut a, w, h);
        assert!(a.layout.tools.visible > 0 && !a.layout.tools.detail.is_empty(), "{w} × {h}");
        press(&mut a, KeyCode::Esc);
        assert!(!page(&a).reading, "Escape leaves the text first");
    }
    for (w, h) in [(1, 1), (2, 2), (20, 6)] { for code in [KeyCode::End, KeyCode::Up, KeyCode::Tab, KeyCode::End, KeyCode::Up, KeyCode::Tab] { draw(&mut a, w, h); press(&mut a, code); } }
    press(&mut a, KeyCode::Esc);
    assert!(a.modal.is_none());
}

#[test]
fn long_details_scroll_and_stay_in_range() {
    let (shop, mut a) = opened();
    program(&shop.home.join("bin/curl"), "i=0; while [ $i -lt 3000 ]; do echo \"line $i of output\"; i=$((i+1)); done; exit 1");
    press(&mut a, KeyCode::End); press(&mut a, KeyCode::Enter);
    looked(&mut a);
    draw(&mut a, 110, 30);
    press(&mut a, KeyCode::Tab); press(&mut a, KeyCode::End);
    let at = |a: &mut App, w, h| { draw(a, w, h); let g = &a.layout.tools; (g.line, g.visible, g.lines) };
    let (line, visible, lines) = at(&mut a, 110, 30);
    assert!(lines > 500 && line + visible == lines, "{line} {visible} {lines}");
    press(&mut a, KeyCode::Up);
    assert_eq!(at(&mut a, 110, 30).0, line - 1);
    for (w, h) in [(40, 12), (160, 60), (20, 6)] {
        press(&mut a, KeyCode::End);
        let (line, visible, lines) = at(&mut a, w, h);
        assert!(visible > 0 && line + visible <= lines, "{w} × {h}");
        press(&mut a, KeyCode::End); press(&mut a, KeyCode::Up);
        let (line, visible, lines) = at(&mut a, w, h);
        assert_eq!(line + visible + 1, lines, "{w} × {h}");
    }
    // The wheel, and another row at its beginning.
    draw(&mut a, 110, 30);
    let (area, before) = (a.layout.tools.detail, a.layout.tools.line);
    a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::ScrollUp, column: area.x + 1, row: area.y + 1, modifiers: KeyModifiers::NONE }));
    assert_eq!(at(&mut a, 110, 30).0, before - 3);
    press(&mut a, KeyCode::Tab); press(&mut a, KeyCode::Home);
    assert_eq!(at(&mut a, 110, 30).0, 0);
}

/// A narrow window cuts a row's state; the text under the list has all of it.
#[test]
fn what_a_row_says_is_whole_in_the_text_under_it() {
    let (_shop, mut a) = opened();
    a.dispatch(Command::Tools(ToolsCommand::Open(Some("jdtls"))));
    looked(&mut a);
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(110, 40)).unwrap();
    terminal.draw(|f| a.draw(f)).unwrap();
    let area = a.layout.tools.detail;
    let shown = area.rows().map(|row| row.positions().map(|at| terminal.backend().buffer()[at].symbol()).collect::<String>().trim().to_owned()).collect::<Vec<_>>().join(" ");
    for part in ["There is no such file", "providers.json names /nonexistent/jdtls as `executable` for jdtls"] { assert!(shown.contains(part), "{part}: {shown}"); }
}
