use super::*;

#[test]
fn markdown_prose_wraps_at_words_and_keeps_every_grapheme() {
    let source = "alpha beta gamma e\u{301}👩🏽‍💻 delta";
    let ranges = wrap_ranges(source, 12);
    assert_eq!(ranges.iter().map(|r| &source[r.clone()]).collect::<Vec<_>>(),
        ["alpha beta ", "gamma e\u{301}👩🏽‍💻 ", "delta"]);
    assert_eq!(ranges.iter().map(|r| &source[r.clone()]).collect::<String>(), source);
    for cols in [1, 2, 5, 12] {
        let ranges = wrap_ranges(source, cols);
        assert_eq!(ranges.iter().map(|r| &source[r.clone()]).collect::<String>(), source);
        assert!(ranges.iter().all(|r| r.start < r.end));
    }
}

#[test]
fn markdown_inline_code_has_its_own_foreground_in_both_appearances() {
    for dark in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let mut a = app(dir.path(), dark);
        open(&mut a, dir.path(), "code.md", b"Plain `code` text.\n");
        a.dispatch(Command::ToggleMarkdownSource);
        settle(&mut a, |a| matches!(a.session.state().rendering(), Some(Rendering::Preview(_))));
        let buffer = draw(&mut a, 40, 16);
        let palette = a.session.state().palette();
        let layout = a.layout.panes[0].markdown.as_ref().unwrap();
        let at = layout.preview.doc.text.find("code").unwrap();
        let hit = a.layout.panes[0].hits.iter().find(|h| h.byte == at).unwrap();
        // The shared reading colours: a neutral chip, not a syntax colour.
        let reading = lenz_content::theme::ReadingColors::new(palette);
        assert_eq!(buffer[(hit.x, hit.y)].fg, color(reading.chip_fg));
        assert_eq!(buffer[(hit.x, hit.y)].bg, color(reading.chip_bg));
        assert_ne!(buffer[(hit.x, hit.y)].bg, color(palette.bg), "inline code stands off the page");
        let plain = a.layout.panes[0].hits.iter().find(|h| h.byte == 0).unwrap();
        assert_eq!(buffer[(plain.x, plain.y)].fg, color(reading.text));
        assert_eq!(std::fs::read(dir.path().join("code.md")).unwrap(), b"Plain `code` text.\n");
    }
}

#[test]
fn terminal_cells_preserve_source_bytes_through_tabs_wide_and_combining_text() {
    let shown = code_core::shown::shown_line("\té界e\u{301}", &[]);
    let cells = source_cells(&shown, 0..shown.text.len(), 0, 20);
    assert_eq!(
        cells
            .iter()
            .map(|c| (c.x, c.width, c.byte))
            .collect::<Vec<_>>(),
        vec![
            (0, 1, 0),
            (1, 1, 0),
            (2, 1, 0),
            (3, 1, 0),
            (4, 1, 1),
            (5, 2, 3),
            (7, 1, 6)
        ]
    );
}

#[test]
fn horizontal_clipping_never_draws_half_a_wide_character() {
    let shown = code_core::shown::shown_line("a界b", &[]);
    let cells = source_cells(&shown, 0..shown.text.len(), 2, 2);
    assert_eq!(
        cells.iter().map(|c| (c.x, c.text)).collect::<Vec<_>>(),
        vec![(1, "b")]
    );
}

fn app(dir: &std::path::Path, dark: bool) -> App {
    use lenz_content::theme::{ThemeOverrides, ThemePaths};
    let providers = dir.join("providers.json");
    let settings: serde_json::Map<String, serde_json::Value> =
        code_core::semantics::provider::PROVIDERS
            .iter()
            .map(|p| {
                (
                    p.id.into(),
                    serde_json::json!({"executable": format!("/nonexistent/{}", p.id)}),
                )
            })
            .collect();
    std::fs::write(
        &providers,
        serde_json::json!({"providers":settings,"trusted":[std::fs::canonicalize(std::env::temp_dir()).unwrap()]}).to_string(),
    )
    .unwrap();
    // The tool window stripe moves the screen right: the tests that are about it turn it on.
    if !dir.join("settings.json").exists() { std::fs::write(dir.join("settings.json"), r#"{"tool_window_bar":false}"#).unwrap(); }
    App::new(
        code_core::session::Config {
            themes: ThemePaths::under(&dir.join("config"), &dir.join("state"), "lenz-code"),
            recent: dir.join("recent.json"),
            settings: dir.join("settings.json"),
            providers,
            cache: dir.join("cache"),
            idle: std::time::Duration::ZERO,
            clock: std::sync::Arc::new(std::time::Instant::now),
            overrides: ThemeOverrides::default(),
            dark,
        },
        None,
    )
}

fn draw(app: &mut App, width: u16, height: u16) -> Buffer {
    let mut terminal =
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    terminal.backend().buffer().clone()
}

fn text(buffer: &Buffer) -> String {
    buffer.content.iter().map(|cell| cell.symbol()).collect()
}

fn settle(app: &mut App, done: impl Fn(&App) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !done(app) {
        assert!(
            std::time::Instant::now() < deadline,
            "reader did not settle"
        );
        if let Ok(c) = app.session.completions().try_recv() {
            app.apply(c);
        } else {
            std::thread::yield_now();
        }
    }
}

fn open(app: &mut App, dir: &std::path::Path, name: &str, bytes: &[u8]) {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    app.dispatch(Command::Open(path));
    settle(app, |a| a.session.state().current_source().is_some());
}

#[test]
fn indexing_percentage_is_visible_in_the_footer_and_status_dialog() {
    let profile = code_core::test_profile::dir();
    let mut build =
        std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    build.args(["build", "-q", "-p", "code-core", "--example", "fake_lsp"]);
    if profile.ends_with("release") {
        build.arg("--release");
    }
    assert!(build.status().unwrap().success());
    let fake = profile.join(format!("examples/fake_lsp{}", std::env::consts::EXE_SUFFIX));
    for dark in [true, false] {
        let now = std::sync::Arc::new(std::sync::Mutex::new(std::time::Instant::now()));
        let clock = now.clone();
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        std::fs::write(
            base.join("providers.json"),
            serde_json::json!({"providers":{"rust-analyzer":{"executable":fake}},"trusted":[std::fs::canonicalize(std::env::temp_dir()).unwrap()]}).to_string(),
        )
        .unwrap();
        let mut app = App::new(
            code_core::session::Config {
                themes: lenz_content::theme::ThemePaths::under(
                    &base.join("config"),
                    &base.join("state"),
                    "lenz-code",
                ),
                recent: base.join("recent.json"),
                settings: base.join("settings.json"),
                providers: base.join("providers.json"),
                cache: base.join("cache"),
                idle: code_core::semantics::IDLE,
                clock: std::sync::Arc::new(move || *clock.lock().unwrap()),
                overrides: Default::default(),
                dark,
            },
            None,
        );
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname='progress'\nversion='0.1.0'\n",
        )
        .unwrap();
        open(&mut app, dir.path(), "main.rs", b"fn main() {}\n");
        settle(&mut app, |a| {
            a.session
                .state()
                .provider()
                .is_some_and(|p| p.status == code_core::semantics::Status::Ready)
        });
        app.apply(code_core::session::Completion::Semantic(code_core::semantics::Event::Message {
                session: 1,
                message: serde_json::json!({"jsonrpc":"2.0", "method":"$/progress", "params":{"token":"ruby-index", "value":{"kind":"begin", "title":"Indexing Ruby files", "percentage":42}}}),
            }));
        // Past the moment a ready server's indexing stays quiet in the footer.
        *now.lock().unwrap() += code_core::semantics::REINDEX_QUIET;
        for (width, height) in [(100, 30), (60, 15)] {
            assert!(text(&draw(&mut app, width, height)).contains("42%"));
            app.handle(crossterm::event::Event::Key(
                crossterm::event::KeyEvent::new(
                    crossterm::event::KeyCode::F(2),
                    crossterm::event::KeyModifiers::NONE,
                ),
            ));
            app.handle(crossterm::event::Event::Key(crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Enter, crossterm::event::KeyModifiers::NONE,
            )));
            assert!(text(&draw(&mut app, width, height)).contains("42%"));
            app.handle(crossterm::event::Event::Key(
                crossterm::event::KeyEvent::new(
                    crossterm::event::KeyCode::Esc,
                    crossterm::event::KeyModifiers::NONE,
                ),
            ));
        }
        // An error it logs: the footer keeps the state (it would flicker between files), its words in the details.
        app.apply(code_core::session::Completion::Semantic(code_core::semantics::Event::Message {
                session: 1,
                message: serde_json::json!({"jsonrpc":"2.0", "method":"window/logMessage", "params":{"type":1, "message":"Error processing initialized: (Gem::ConflictError)"}}),
            }));
        for (width, height) in [(100, 30), (60, 15)] {
            let drawn = text(&draw(&mut app, width, height));
            assert!(drawn.contains(" LSP ") && !drawn.contains("LSP error"), "{drawn}");
            app.handle(crossterm::event::Event::Key(crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::F(2), crossterm::event::KeyModifiers::NONE,
            )));
            app.handle(crossterm::event::Event::Key(crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Enter, crossterm::event::KeyModifiers::NONE,
            )));
            let shown = text(&draw(&mut app, width, height));
            assert!(shown.contains("Server error: Error processing"), "{shown}");
            app.handle(crossterm::event::Event::Key(crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Esc, crossterm::event::KeyModifiers::NONE,
            )));
        }
        assert_eq!(
            std::fs::read(dir.path().join("main.rs")).unwrap(),
            b"fn main() {}\n"
        );
    }
}

#[test]
fn nerd_reader_icons_preserve_tab_mouse_targets_and_source_bytes() {
    use crossterm::event::{Event, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    for dark in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path(), dark);
        open(&mut app, dir.path(), "sample.rs", b"fn main() {}\n");
        app.dispatch(Command::OpenRoot(dir.path().to_owned()));
        settle(&mut app, |a| {
            a.session
                .state()
                .project()
                .is_some_and(|p| p.rows().iter().any(|r| r.name.as_ref() == "sample.rs"))
        });
        app.icons_override = Some(true);
        let buffer = draw(&mut app, 100, 24);
        assert!(text(&buffer).contains("\u{e7a8} sample.rs"));
        let glyphs: Vec<_> = buffer
            .content
            .iter()
            .filter(|c| c.symbol() == "\u{e7a8}")
            .collect();
        assert!(
            glyphs.len() >= 2,
            "Rust icons appear in both explorer and tab"
        );
        assert!(
            glyphs
                .iter()
                .all(|c| c.fg != color(app.session.state().palette().fg)),
            "file icons keep their own color"
        );
        assert!(text(&buffer).contains("☰"));
        assert!(text(&buffer).contains("F10"));
        let (id, tab) = app.layout.panes[0].tabs[0];
        app.handle(Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: tab.x + 1,
            row: tab.y,
            modifiers: KeyModifiers::NONE,
        }));
        assert_eq!(app.session.state().active().unwrap().id(), id);
        for (w, h) in [(48, 12), (18, 5), (1, 1), (0, 0)] {
            draw(&mut app, w, h);
        }
        app.icons_override = Some(false);
        let buffer = draw(&mut app, 100, 24);
        assert!(!text(&buffer).contains('\u{e7a8}'));
        assert!(text(&buffer).contains("sample.rs"));
        // Without LENZ_ICONS the File Icons setting decides: on by default.
        app.icons_override = None;
        assert!(text(&draw(&mut app, 100, 24)).contains("\u{e7a8} sample.rs"));
        // The View menu's File Icons turns them off (remembered), and on again; it replaces LENZ_ICONS.
        app.run(CommandId::FileIcons);
        assert!(!text(&draw(&mut app, 100, 24)).contains('\u{e7a8}'));
        assert!(!app.session.state().file_icons());
        app.icons_override = Some(false);
        app.run(CommandId::FileIcons);
        assert_eq!((app.icons_override, app.session.state().file_icons()), (None, true));
        assert!(text(&draw(&mut app, 100, 24)).contains("\u{e7a8} sample.rs"));
        assert_eq!(
            std::fs::read(dir.path().join("sample.rs")).unwrap(),
            b"fn main() {}\n"
        );
    }
}

#[test]
fn focused_reader_tab_has_a_visible_accent_in_light_and_dark() {
    for dark in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path(), dark);
        open(&mut app, dir.path(), "sample.rs", b"fn main() {}\n");
        let buffer = draw(&mut app, 90, 20);
        let tab = app.layout.panes[0].tabs[0].1;
        let p = app.session.state().palette();
        assert_eq!(buffer[(tab.x + 1, tab.y)].fg, color(p.accent));
        assert!(
            buffer[(tab.x + 1, tab.y)]
                .modifier
                .contains(Modifier::UNDERLINED)
        );
        app.focus = Focus::Tree;
        let buffer = draw(&mut app, 90, 20);
        assert!(
            !buffer[(tab.x + 1, tab.y)]
                .modifier
                .contains(Modifier::UNDERLINED)
        );
    }
}

#[test]
fn actual_empty_constructor_renders_dark_light_narrow_and_zero_and_closes_scrolled_help() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    for dark in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path(), dark);
        for (width, height) in [(100, 30), (18, 7), (1, 1), (0, 0)] {
            draw(&mut app, width, height);
        }
        app.handle(Event::Key(KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE)));
        assert!(matches!(app.modal.as_ref().unwrap().kind, Prompt::Help));
        let help = text(&draw(&mut app, 100, 40));
        assert!(help.contains("Ctrl+S") && help.contains("Ctrl+Z") && help.contains("bracketed paste"));
        draw(&mut app, 24, 9);
        app.handle(Event::Key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE)));
        draw(&mut app, 24, 9);
        let end = app.modal.as_ref().unwrap().top;
        app.handle(Event::Key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)));
        draw(&mut app, 24, 9);
        assert!(app.modal.as_ref().unwrap().top <= end);
        app.handle(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        assert!(app.modal.is_none());
        assert!(app.session.state().tabs().is_empty());
    }
}

#[test]
fn theme_chooser_shows_current_source_help_and_wrapped_choices_in_both_appearances() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    for dark in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut a = app(dir.path(), dark);
        a.run(CommandId::ChooseTheme);
        let current = a.session.theme_source();
        let buffer = draw(&mut a, 100, 26);
        let shown = text(&buffer);
        for expected in [
            "Theme",
            "Enter selects",
            "Follow system",
            &format!("Current: {current}"),
        ] {
            assert!(shown.contains(expected), "missing {expected}: {shown}");
        }
        assert_eq!(&a.layout.modal_items[..2], &[0, 1]);
        assert_eq!(a.layout.modal.width, 70);
        for (width, height) in [(28, 18), (12, 8), (4, 4), (1, 1), (0, 0), (28, 18)] {
            draw(&mut a, width, height);
            a.handle(Event::Key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE)));
            draw(&mut a, width, height);
            let end = a.modal.as_ref().unwrap().at;
            a.handle(Event::Key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)));
            draw(&mut a, width, height);
            assert_eq!(a.modal.as_ref().unwrap().at, end - 1);
            assert_eq!(a.session.theme_source(), current);
            if a.layout.modal_rows.height > 0 {
                assert!(
                    a.layout.modal_items.contains(&(end - 1)),
                    "selected wrapped choice is visible"
                );
            }
        }
        a.handle(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        assert!(a.modal.is_none());
    }
}

#[test]
fn source_renders_find_selection_unicode_and_independent_splits() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), true);
    open(
        &mut app,
        dir.path(),
        "sample.rs",
        "fn main() {\n\tlet é界 = 3;\n}\n".as_bytes(),
    );
    settle(&mut app, |a| a.session.state().highlights().is_some());
    app.dispatch(Command::Find("é界".into()));
    settle(&mut app, |a| {
        a.session
            .state()
            .active()
            .and_then(|t| t.find())
            .is_some_and(|f| !f.pending())
    });
    let buffer = draw(&mut app, 90, 20);
    assert!(text(&buffer).contains("é界"));
    assert!(
        buffer
            .content
            .iter()
            .any(|c| c.bg == color(app.session.state().palette().sel_bg))
    );
    let pane = &app.layout.panes[0];
    let hit = pane
        .hits
        .iter()
        .find(|h| h.line == 1 && h.byte == 7)
        .unwrap();
    assert_eq!(hit.width, 2);
    let tab = app.session.state().active().unwrap();
    let location = (
        tab.source().to_owned(),
        tab.top_line(),
        tab.column(),
        tab.selection(),
    );
    app.dispatch(Command::Split(Split::Columns));
    draw(&mut app, 90, 20);
    assert_eq!(app.layout.panes.len(), 2);
    app.dispatch(Command::Scroll(2));
    let tab = app.session.state().shown(0).unwrap();
    assert_eq!(
        (
            tab.source().to_owned(),
            tab.top_line(),
            tab.column(),
            tab.selection()
        ),
        location
    );
    app.dispatch(Command::Split(Split::Rows));
    draw(&mut app, 22, 8);
    assert_eq!(app.layout.panes.len(), 2);
}

#[test]
fn source_folds_and_sticky_rows_keep_source_hits() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), false);
    open(
        &mut app,
        dir.path(),
        "fold.rs",
        b"fn main() {\n  let x_with_a_much_longer_name = 1;\n  let y = 2;\n}\n",
    );
    settle(&mut app, |a| {
        a.session
            .state()
            .active()
            .is_some_and(|t| a.session.state().view(t.id()).is_some_and(|view| view.folds().is_some()))
    });
    app.dispatch(Command::ToggleFold(0));
    let buffer = draw(&mut app, 70, 16);
    assert!(text(&buffer).contains('▸'));
    assert!(
        !app.layout.panes[0]
            .rows
            .iter()
            .any(|(_, line, _)| *line == 1)
    );
    app.dispatch(Command::ExpandAll);
    app.dispatch(Command::SetStickyScroll(true));
    settle(&mut app, |a| {
        a.session
            .state()
            .active()
            .is_some_and(|t| a.session.state().view(t.id()).is_some_and(|view| view.declarations().is_some()))
    });
    app.dispatch(Command::Scroll(1));
    let buffer = draw(&mut app, 70, 16);
    assert!(
        app.layout.panes[0]
            .rows
            .iter()
            .any(|(_, line, _)| *line == 0)
    );
    // The pinned line covers the longer scrolled line beneath it entirely.
    let y = app.layout.panes[0].rows.iter().find(|(_, line, _)| *line == 0).unwrap().0;
    let row: String = (0..70).map(|x| buffer[(x, y)].symbol()).collect();
    assert!(row.contains("fn main() {") && !row.contains("name"), "{row}");
}

#[test]
fn binary_files_show_the_shared_note_instead_of_their_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), true);
    open(&mut app, dir.path(), "prog", b"\x7fELF\0\x02\x01garbage\n");
    let screen = text(&draw(&mut app, 60, 12));
    assert!(screen.contains("Binary file, 15 B: contents not shown") && !screen.contains("garbage"), "{screen}");
    // A tiny terminal clips the note, never the bytes.
    assert!(!text(&draw(&mut app, 12, 4)).contains("garbage"));
}

#[test]
fn raster_image_and_markdown_preview_use_shared_decoded_content() {
    let dir = tempfile::tempdir().unwrap();
    let image_path = dir.path().join("tiny.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]))
        .save(&image_path)
        .unwrap();
    let mut app = app(dir.path(), true);
    app.dispatch(Command::Open(image_path));
    settle(&mut app, |a| a.session.state().current_source().is_some());
    assert!(text(&draw(&mut app, 50, 15)).contains('▀'));
    app.dispatch(Command::Close);
    open(&mut app, dir.path(), "tiny.svg", br##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="#ff0000"/></svg>"##);
    assert!(text(&draw(&mut app, 50, 15)).contains('▀'));
    app.dispatch(Command::Close);
    open(
        &mut app,
        dir.path(),
        "notes.md",
        b"# Heading\n\nSome **strong** and `code`.\n\n![tiny](tiny.png)\n",
    );
    app.dispatch(Command::ToggleMarkdownSource);
    settle(
        &mut app,
        |a| matches!(a.session.state().rendering(), Some(Rendering::Preview(preview)) if preview.images.is_some()),
    );
    let buffer = draw(&mut app, 50, 15);
    assert!(text(&buffer).contains("Heading"));
    assert!(
        buffer
            .content
            .iter()
            .any(|c| c.symbol() == "H" && c.modifier.contains(Modifier::BOLD))
    );
    assert!(text(&buffer).contains("Some strong and code."));
    assert!(
        text(&buffer).contains('▀'),
        "local Markdown image uses decoded core pixels"
    );
    assert!(app.layout.panes[0].preview);
    let hit = app.layout.panes[0]
        .hits
        .iter()
        .find(|h| h.byte == 0)
        .unwrap();
    assert_eq!(buffer[(hit.x, hit.y)].symbol(), "H");
    let tab = app.session.state().active().unwrap();
    app.preview_selection = Some((
        tab.id(),
        crate::app::PreviewSource::new(&app.session.state().view(tab.id()).unwrap()),
        code_core::session::Selection { anchor: 0, head: 7 },
    ));
    let selected = draw(&mut app, 50, 15);
    assert!(
        selected
            .content
            .iter()
            .any(|c| c.symbol() == "H" && c.bg == color(app.session.state().palette().sel_bg))
    );
}

#[test]
fn many_long_tab_titles_keep_the_active_tab_visible() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), true);
    for n in 0..9 {
        let path = dir
            .path()
            .join(format!("very-long-source-file-title-{n}.txt"));
        std::fs::write(&path, n.to_string()).unwrap();
        app.dispatch(Command::OpenRetained(path));
        settle(&mut app, |a| a.session.state().loading().is_none());
    }
    draw(&mut app, 35, 9);
    let id = app.session.state().active().unwrap().id();
    assert!(
        app.layout.panes[0]
            .tabs
            .iter()
            .any(|(tab, rect)| *tab == id && rect.width > 0)
    );
}

#[test]
fn markdown_rows_are_cached_scroll_to_code_tail_and_resize_at_the_same_text() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), true);
    let code = (0..300)
        .map(|i| format!("let value_{i} = {i};\n"))
        .collect::<String>();
    let source = format!(
        "# Header\n\n{}\n\n```rust\n{code}```\n\nTAIL_SENTINEL\n",
        "a paragraph word ".repeat(300)
    );
    open(&mut app, dir.path(), "long.md", source.as_bytes());
    app.dispatch(Command::ToggleMarkdownSource);
    settle(&mut app, |a| {
        matches!(a.session.state().rendering(), Some(Rendering::Preview(_)))
    });
    draw(&mut app, 72, 18);
    let cached = app.layout.panes[0].markdown.clone().unwrap();
    app.dispatch(Command::ScrollRows(40));
    draw(&mut app, 72, 18);
    assert!(std::sync::Arc::ptr_eq(
        &cached,
        app.layout.panes[0].markdown.as_ref().unwrap()
    ));
    let before = app.layout.panes[0].hits.first().unwrap().byte;
    draw(&mut app, 34, 14);
    let after = app.layout.panes[0].hits.first().unwrap().byte;
    assert!(
        after <= before && before - after < 40,
        "resize retained rendered text anchor: {before} -> {after}"
    );
    app.dispatch(Command::Scroll(usize::MAX));
    let tail = draw(&mut app, 34, 14);
    assert!(text(&tail).contains("TAIL_SENTINEL"));
    assert!(
        app.session.state().top_line() > 250,
        "rendered scrolling reports its source line to core"
    );
}

#[test]
fn tall_local_markdown_images_keep_layout_metadata_bounded_on_resize() {
    use std::sync::Arc;
    let source: Arc<str> = "![tall](tall.png)\n".into();
    let doc = lenz_content::markdown::parse(
        source.clone(),
        lenz_content::markdown::Limits::DEFAULT,
        &mut 1000,
        &|| true,
    )
    .unwrap();
    let preview = Arc::new(code_core::markdown::Preview {
        version: 0,
        doc: Arc::new(doc),
        syntax: Arc::default(),
        images: Some(std::collections::HashMap::from([(
            0,
            Ok(Arc::new(
                lenz_content::image::Pixels::from_raw(1, 8192, vec![255; 8192 * 4]).unwrap(),
            )),
        )])),
    });
    let source_doc =
        code_core::document::Document::decode("tall.md".into(), 1, source.as_bytes());
    let source_snapshot = code_core::text::TextSnapshot::from_document(code_core::text::BufferId(1), &source_doc);
    for width in [160, 18, 1000, 1, 160] {
        let layout = MarkdownLayout::new(preview.clone(), width, &source_snapshot);
        // twenty rows of image at most, its caption and the blank row after it
        assert!(
            layout.rows.len() <= 22,
            "image layout rows: {}",
            layout.rows.len()
        );
        assert_eq!(layout.source_lines.len(), layout.rows.len());
    }
}

#[test]
fn navigation_popup_shows_scopes_types_details_and_toggle_state_in_both_appearances() {
    for dark in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut a = app(dir.path(), dark);
        a.run(CommandId::FindAction);
        a.handle(crossterm::event::Event::Paste("soft wrap".into()));
        settle(&mut a, |a| {
            a.session.state().navigation().is_some_and(|s| !s.pending)
        });
        let buffer = draw(&mut a, 100, 26);
        let shown = text(&buffer);
        for expected in [
            "Search Everywhere",
            "All",
            "Files",
            "Symbols",
            "Actions",
            "Soft Wrap",
            "Action",
        ] {
            assert!(shown.contains(expected), "missing {expected}: {shown}");
        }
        assert!(shown.contains('✓') || shown.contains('○'));
        let revision = a.session.state().navigation().unwrap().revision;
        assert_eq!(a.layout.navigation_revision, Some(revision));
        assert!(!a.layout.modal_items.is_empty());
        for (width, height) in [(42, 12), (20, 8), (4, 4), (1, 1), (0, 0), (100, 26)] {
            a.handle(crossterm::event::Event::Resize(width, height));
            draw(&mut a, width, height);
        }
    }
}

#[test]
fn navigation_empty_popup_scroll_and_resize_are_clamped() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = app(dir.path(), true);
    a.run(CommandId::FindAction);
    settle(&mut a, |a| {
        a.session.state().navigation().is_some_and(|s| !s.pending)
    });
    let key = |a: &mut App, code| {
        a.handle(crossterm::event::Event::Key(
            crossterm::event::KeyEvent::new(code, crossterm::event::KeyModifiers::NONE),
        ));
    };
    use crossterm::event::KeyCode;
    draw(&mut a, 30, 10);
    key(&mut a, KeyCode::End);
    draw(&mut a, 30, 10);
    let last = a.modal.as_ref().unwrap().at;
    key(&mut a, KeyCode::Up);
    draw(&mut a, 20, 8);
    assert_eq!(a.modal.as_ref().unwrap().at, last.saturating_sub(1));
    a.handle(crossterm::event::Event::Paste("xxxxxxxxxxnoresult".into()));
    settle(&mut a, |a| {
        a.session.state().navigation().is_some_and(|s| !s.pending)
    });
    let shown = text(&draw(&mut a, 100, 26));
    assert!(shown.contains("No matching results"));
    assert_eq!(a.modal.as_ref().unwrap().at, 0);
    key(&mut a, KeyCode::Enter);
    assert!(a.modal.is_some());
    key(&mut a, KeyCode::Esc);
    assert!(a.modal.is_none());
    assert!(a.session.state().navigation().is_none());
}

#[test]
fn navigation_files_show_distinct_paths_and_disabled_actions_explain_why() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::create_dir(dir.path().join("tests")).unwrap();
    for path in ["src/NetworkParserEngine.rs", "tests/NetworkParserEngine.rs"] {
        std::fs::write(dir.path().join(path), "// read only\n").unwrap();
    }
    let mut a = app(dir.path(), true);
    a.dispatch(Command::OpenRoot(dir.path().to_owned()));
    settle(&mut a, |a| {
        a.session
            .state()
            .project()
            .is_some_and(|p| matches!(p.coverage(), code_core::project::Coverage::Complete(_)))
    });
    a.run(CommandId::FindFile);
    a.handle(crossterm::event::Event::Paste("NPE".into()));
    settle(&mut a, |a| {
        a.session.state().navigation().is_some_and(|s| !s.pending)
    });
    let shown = text(&draw(&mut a, 100, 26));
    for path in [
        "NetworkParserEngine.rs",
        "src/NetworkParserEngine.rs",
        "tests/NetworkParserEngine.rs",
        "File",
    ] {
        assert!(shown.contains(path), "missing {path}: {shown}");
    }
    a.run(CommandId::FindAction);
    settle(&mut a, |a| {
        a.session.state().navigation().is_some_and(|s| !s.pending)
    });
    let (index, reason) = a
        .session
        .state()
        .navigation()
        .unwrap()
        .rows
        .iter()
        .enumerate()
        .find_map(|(index, row)| row.disabled.map(|why| (index, why)))
        .expect("an empty reader has disabled actions");
    a.modal.as_mut().unwrap().at = a.navigation_order().iter().position(|row| *row == index).unwrap();
    a.modal.as_mut().unwrap().reveal_selection = true;
    let shown = text(&draw(&mut a, 100, 26));
    assert!(shown.contains(reason));
    a.handle(crossterm::event::Event::Key(
        crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        ),
    ));
    assert!(a.modal.is_some());
    assert!(a.session.state().current_source().is_none());
}

#[test]
fn navigation_long_unicode_query_keeps_typed_tail_and_caret_visible_in_tiny_frames() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = app(dir.path(), true);
    a.run(CommandId::SearchEverywhere);
    let query = format!("{}α界e\u{301}終Z", "obsolete-prefix-".repeat(20));
    a.handle(crossterm::event::Event::Paste(query.clone()));
    for (width, tail) in [(12, "α界e\u{301}終Z"), (10, "e\u{301}終Z"), (8, "終Z")] {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 8)).unwrap();
        terminal.draw(|frame| a.draw(frame)).unwrap();
        let content = inner(a.layout.modal);
        let y = content.y + 1;
        let mut x = content.x;
        for grapheme in tail.graphemes(true) {
            assert_eq!(terminal.backend().buffer()[(x, y)].symbol(), grapheme);
            x += grapheme.width() as u16;
        }
        assert_eq!(terminal.get_cursor_position().unwrap(), (x, y).into());
        assert!(
            x < content.right(),
            "caret must remain inside the query input"
        );
        assert_eq!(a.modal.as_ref().unwrap().input, query);
    }
}

#[test]
fn recent_files_popup_shows_one_heading_file_names_paths_and_query_tail_in_both_appearances() {
    for dark in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut a = app(dir.path(), dark);
        for folder in ["first", "second"] {
            std::fs::create_dir_all(dir.path().join(folder)).unwrap();
            open(
                &mut a,
                dir.path(),
                &format!("{folder}/same.txt"),
                b"hello\n",
            );
        }
        a.run(CommandId::RecentFiles);
        settle(&mut a, |a| {
            a.session.state().navigation().is_some_and(|s| !s.pending)
        });
        let shown = text(&draw(&mut a, 100, 26));
        for expected in ["Recent Files", "same.txt", "first", "second", "File"] {
            assert!(shown.contains(expected), "missing {expected}: {shown}");
        }
        assert!(a.layout.navigation_scopes.is_empty(), "no tabs beside it");
        assert!(!shown.contains("Search Everywhere"));
        assert!(!shown.contains("Symbols"));
        assert!(!shown.contains("Actions"));
        a.handle(crossterm::event::Event::Paste("α界".repeat(40)));
        settle(&mut a, |a| {
            a.session.state().navigation().is_some_and(|s| !s.pending)
        });
        for (w, h) in [(20, 8), (4, 4), (1, 1), (0, 0), (100, 26)] {
            draw(&mut a, w, h);
        }
        a.handle(crossterm::event::Event::Key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Esc,
                crossterm::event::KeyModifiers::NONE,
            ),
        ));
        assert!(a.modal.is_none());
    }
}

#[test]
fn chrome_reserves_menu_position_commands_and_ellipsizes_unicode_status() {
    for dark in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let mut a = app(dir.path(), dark);
        open(&mut a, dir.path(), "sample.txt", b"hello\n");
        a.independent_view = Some((2, 3));
        a.dispatch(Command::Notice("界e\u{301} diagnostic\n".repeat(30)));
        for (width, height) in [(120, 26), (60, 18), (28, 10), (8, 5), (1, 1), (0, 0), (120, 26)] {
            let buffer = draw(&mut a, width, height);
            for (_, rect) in &a.layout.controls {
                assert!(rect.right() <= width);
                assert!(rect.bottom() <= height);
            }
            for rect in a.layout.command_menus.iter().chain([&a.layout.app_menu]) {
                assert!(rect.right() <= width);
                assert!(rect.bottom() <= height);
            }
            if width >= 60 {
                let top: String = (0..width).map(|x| buffer[(x, 0)].symbol()).collect();
                assert!(top.starts_with(" ☰  ‹  › ") && top.contains("command") && top.ends_with(" ? "), "top: {top:?}");
                let footer: String = (0..width).map(|x| buffer[(x, height - 1)].symbol()).collect();
                assert!(footer.contains("F10"));
                assert!(footer.contains("View 2/3"));
                assert!(footer.contains(&code_core::chrome::position_label(&a.session.status_position())), "{footer}");
                assert!(footer.contains('…'));
                assert!(a.layout.panes[0].tabs.iter().all(|(_, rect)| rect.y == 1));
                // The message's target, after the encoding's.
                let (_, message) = a.layout.controls.iter().rev().find(|(id, _)| *id == CommandId::StatusDetails).unwrap();
                let shown: String = (message.x..message.right()).map(|x| buffer[(x, message.y)].symbol()).collect();
                assert!(shown.contains('界'));
                assert!(shown.contains("e\u{301}"));
                assert!(shown.ends_with('…'));
                let (id, back) = a.layout.controls.iter().find(|(id, _)| *id == CommandId::Back).unwrap();
                assert!(a.session.disabled(*id).is_some());
                assert_eq!(buffer[(back.x, back.y)].fg, color(a.session.state().palette().dim));
            }
        }
    }
}

#[test]
fn search_dialog_shows_labelled_fields_toggles_and_refusal_in_both_appearances_and_tiny_frames() {
    for dark in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut a = app(dir.path(), dark);
        a.dispatch(Command::OpenRoot(dir.path().to_owned()));
        settle(&mut a, |a| a.session.state().project().is_some());
        a.run(CommandId::SearchProject);
        a.handle(crossterm::event::Event::Paste("foo".into()));
        a.run(CommandId::MatchCase);
        let shown = text(&draw(&mut a, 100, 30));
        for expected in [
            "Search in Project",
            "Find    foo",
            "Files   All files",
            "✓ Aa Match case",
            "○ W Whole word",
            "○ .* Regular expression",
            "Enter search",
        ] {
            assert!(shown.contains(expected), "missing {expected}: {shown}");
        }
        assert_eq!(a.layout.search_fields.len(), 2);
        assert_eq!(a.layout.search_toggles.len(), 3);
        assert!(a.layout.modal.y > 1, "centered, not at the top: {:?}", a.layout.modal);
        a.run(CommandId::RegularExpression);
        a.handle(crossterm::event::Event::Paste("(".into()));
        let shown = text(&draw(&mut a, 100, 30));
        assert!(shown.contains("unclosed group — fix the expression"), "{shown}");
        for (width, height) in [(44, 16), (30, 10), (4, 4), (1, 1), (0, 0), (100, 30)] {
            a.handle(crossterm::event::Event::Resize(width, height));
            draw(&mut a, width, height);
            let area = Rect::new(0, 0, width, height);
            assert!(area.union(a.layout.modal) == area || a.layout.modal.is_empty(), "{width}x{height}: {:?}", a.layout.modal);
            for r in a.layout.search_fields.iter().chain(a.layout.search_toggles.iter().map(|(_, r)| r)) {
                assert!(a.layout.modal.union(*r) == a.layout.modal || r.is_empty(), "{width}x{height}: {r:?} in {:?}", a.layout.modal);
            }
        }
    }
}

#[test]
fn breadcrumbs_separate_crumbs_shrink_outer_ones_and_keep_the_focused_one_in_both_appearances() {
    use crate::app::{Focus, Prompt};
    use crossterm::event::{Event, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    use code_core::breadcrumbs::Crumb;
    for dark in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("proj");
        std::fs::create_dir_all(root.join("crates/reader/src/ui")).unwrap();
        let mut a = app(dir.path(), dark);
        a.dispatch(Command::OpenRoot(root.clone()));
        settle(&mut a, |a| a.session.state().project().is_some());
        let source = b"struct S;\nimpl S {\n    fn render_toolbar(&self) {\n        let x = 1;\n    }\n}\n";
        open(&mut a, &root, "crates/reader/src/ui/widgets.rs", source);
        a.dispatch(Command::SetBreadcrumbs(true));
        a.dispatch(Command::GoToLine(lenz_content::goto::LineColumn { line: 4, column: None }));
        settle(&mut a, |a| {
            a.session.state().breadcrumbs_for(0).is_some_and(|b| {
                b.crumbs.first().is_some_and(|c| c.name() == "crates")
                    && b.crumbs.iter().filter(|c| matches!(c, Crumb::Decl { .. })).count() == 2
            })
        });
        let row = |buffer: &Buffer, y: u16| {
            (0..buffer.area.width).map(|x| buffer[(x, y)].symbol()).collect::<String>()
        };
        let buffer = draw(&mut a, 100, 8);
        let y = a.layout.panes[0].crumbs[0].1.y;
        let bar = row(&buffer, y);
        assert!(bar.contains(" crates › reader › src › ui › widgets.rs › impl S › render_toolbar "), "{bar}");
        assert!(!bar.contains("render_toolbar ›"), "no separator after the innermost: {bar}");
        let (_, innermost) = *a.layout.panes[0].crumbs.last().unwrap();
        assert!(buffer[(innermost.x + 1, y)].modifier.contains(Modifier::BOLD));
        // Narrow: folders, then the outer declaration, shrink to "…"; the file and the innermost stay.
        let shown = |a: &App| a.layout.panes[0].crumbs.iter().map(|c| c.0).collect::<Vec<_>>();
        let buffer = draw(&mut a, 60, 8);
        let bar = row(&buffer, y);
        assert!(bar.contains(" … › widgets.rs › impl S › render_toolbar "), "{bar}");
        assert_eq!(shown(&a), vec![4, 5, 6], "{bar}");
        let buffer = draw(&mut a, 52, 8);
        let bar = row(&buffer, y);
        assert!(bar.contains(" … › widgets.rs › … › render_toolbar"), "{bar}");
        assert_eq!(shown(&a), vec![4, 6], "{bar}");
        // A focused crumb stays shown, highlighted.
        a.focus = Focus::Breadcrumbs;
        a.crumb_at = 1;
        let buffer = draw(&mut a, 60, 8);
        let bar = row(&buffer, y);
        assert!(bar.contains(" reader "), "{bar}");
        let (_, r) = *a.layout.panes[0].crumbs.iter().find(|c| c.0 == 1).unwrap();
        assert_eq!(buffer[(r.x + 1, y)].bg, color(a.session.state().palette().selected_bg));
        a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x + 1, row: r.y, modifiers: KeyModifiers::NONE }));
        assert_eq!(a.modal.as_ref().map(|m| &m.kind), Some(&Prompt::Siblings { pane: 0, crumb: 1 }));
        for (width, height) in [(34, 8), (12, 4), (3, 3), (1, 2), (0, 0)] {
            a.handle(Event::Resize(width, height));
            draw(&mut a, width, height);
            for (_, r) in a.layout.panes.iter().flat_map(|p| &p.crumbs) {
                assert!(r.right() <= width && r.bottom() <= height, "{width}x{height}: {r:?}");
            }
        }
        assert_eq!(std::fs::read(root.join("crates/reader/src/ui/widgets.rs")).unwrap(), source);
    }
}

#[test]
fn explorer_and_tabs_show_git_letters_apart_from_the_dirty_mark() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use lenz_content::branches::FileStatus;
    use lenz_content::git::testing::{commit_all, repo, write as put};
    let state = tempfile::tempdir().unwrap();
    let r = repo();
    put(r.path(), "clean.txt", "clean\n");
    put(r.path(), "edited.txt", "base\n");
    commit_all(r.path(), "base");
    put(r.path(), "edited.txt", "edited\n");
    put(r.path(), "new.txt", "new\n");
    put(r.path(), "a_really_long_untracked_name.txt", "new\n");
    let mut app = app(state.path(), true);
    app.dispatch(Command::OpenRoot(r.path().to_path_buf()));
    let row = |a: &App, p: &str| a.session.state().tree_rows().find(|r| &*r.path == p).cloned();
    settle(&mut app, |a| row(a, "new.txt").is_some_and(|r| a.session.state().row_status(&r) == Some(FileStatus::Untracked)));
    app.enable_draft_input_for_test();
    app.dispatch(Command::OpenRetained(r.path().join("clean.txt")));
    settle(&mut app, |a| a.session.state().current_source().is_some());
    draw(&mut app, 60, 12);
    app.handle(Event::Key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE)));
    let lines = |b: &Buffer| (0..b.area.height).map(|y| (0..b.area.width).map(|x| b[(x, y)].symbol()).collect::<String>()).collect::<Vec<_>>();
    let rows = lines(&draw(&mut app, 60, 12));
    let tree = app.layout.tree;
    let explorer = |name: &str| rows[usize::from(tree.y)..usize::from(tree.bottom())].iter()
        .map(|l| l.chars().skip(usize::from(tree.x)).take(usize::from(tree.width) - 1).collect::<String>())
        .find(|l| l.contains(name)).unwrap_or_else(|| panic!("{name}: {rows:#?}")).trim_end().to_string();
    assert!(explorer("clean.txt").ends_with(" ●") && !explorer("clean.txt").contains(" M"), "{rows:#?}");
    assert!(explorer("edited.t").ends_with(" M"), "{rows:#?}");
    assert!(explorer("new.txt").ends_with(" U"), "{rows:#?}");
    // A name longer than the explorer stops a blank cell before its letter, and nothing of it follows the letter.
    assert!(explorer("a_really").ends_with(" U"), "{rows:#?}");
    assert!(rows[1].contains(" ● clean.txt  "), "dirty draft over a Git-clean file: the mark, no letter: {:?}", rows[1]);
    app.handle(Event::Key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)));
    settle(&mut app, |a| a.session.state().active().is_some_and(|t| !a.session.state().tab_dirty(t.id()) && a.session.state().tab_status(t.id()) == Some(FileStatus::Modified)));
    let rows = lines(&draw(&mut app, 60, 12));
    assert!(rows[1].contains(" clean.txt M ") && !rows[1].contains("●"), "{:?}", rows[1]);
    assert_eq!(std::fs::read_to_string(r.path().join("clean.txt")).unwrap(), "xclean\n");
}

/// The explorer colours names as IntelliJ does: untracked ones (also inside an untracked folder) apart from ignored
/// ones, and those apart from tracked and hidden names; the ignored file gets no status letter.
#[test]
fn explorer_names_show_untracked_and_ignored_files_in_their_own_colours() {
    use code_core::project::NameTone;
    use lenz_content::git::testing::{commit_all, repo, write as put};
    let state = tempfile::tempdir().unwrap();
    let r = repo();
    put(r.path(), "clean.txt", "clean\n");
    put(r.path(), ".gitignore", "*.log\n");
    commit_all(r.path(), "base");
    put(r.path(), "new.txt", "new\n");
    put(r.path(), "app.log", "log\n");
    let mut app = app(state.path(), true);
    app.dispatch(Command::OpenRoot(r.path().to_path_buf()));
    let row = |a: &App, p: &str| a.session.state().tree_rows().find(|r| &*r.path == p).cloned();
    settle(&mut app, |a| row(a, "app.log").is_some_and(|r| a.session.state().row_tone(&r) == NameTone::Ignored)
        && row(a, "new.txt").is_some_and(|r| a.session.state().row_tone(&r) == NameTone::Untracked));
    let p = **app.session.state().palette();
    for (cols, rows) in [(60, 12), (48, 10)] {
        let buffer = draw(&mut app, cols, rows);
        let tree = app.layout.tree;
        let name = |name: &str| (tree.y..tree.bottom()).find_map(|y| {
            let line: String = (tree.x..tree.right() - 1).map(|x| buffer[(x, y)].symbol()).collect();
            let at = line.find(name)?;
            let x = tree.x + line[..at].chars().count() as u16;
            Some((buffer[(x, y)].fg, line))
        }).unwrap_or_else(|| panic!("no {name}"));
        assert_eq!(name("new.txt").0, color(NameTone::Untracked.color(&p)));
        assert_eq!(name("app.log").0, color(NameTone::Ignored.color(&p)));
        assert_eq!(name("clean.txt").0, color(p.fg));
        assert_eq!(name(".gitignore").0, color(p.dim));
        assert!(!name("app.log").1.trim_end().ends_with(" U"), "ignored is no change: {:?}", name("app.log").1);
        assert!(name("new.txt").1.trim_end().ends_with(" U"));
    }
    assert_ne!(NameTone::Untracked.color(&p), NameTone::Ignored.color(&p));
    assert_ne!(NameTone::Ignored.color(&p), p.dim);
}

#[test]
fn the_keymap_dialog_draws_its_rows_and_capture_hint_at_any_size() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    let dir = tempfile::tempdir().unwrap();
    let mut a = app(dir.path(), true);
    a.run(CommandId::Keymap);
    let screen = text(&draw(&mut a, 100, 30));
    assert!(screen.contains("Keymap: IntelliJ"), "the preset heads the dialog");
    assert!(screen.contains("Save — Ctrl+S"), "rows name their chords");
    assert!(screen.contains("Enter rebinds"), "the footer explains the keys");
    // Capture: the title says what the next key does.
    a.handle(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
    let screen = text(&draw(&mut a, 100, 30));
    assert!(screen.contains("press the new shortcut"), "{screen}");
    a.handle(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
    // Tiny terminals keep the dialog drawable, scrollable and dismissible.
    for (w, h) in [(40, 8), (20, 4), (1, 1)] {
        a.run(CommandId::Keymap);
        draw(&mut a, w, h);
        for _ in 0..3 {
            a.handle(Event::Key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE)));
            a.handle(Event::Key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)));
            draw(&mut a, w, h);
        }
        a.handle(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        assert!(a.modal.is_none(), "{w}x{h}");
    }
}

#[test]
fn editor_gutter_marks_change_letters_in_their_own_colours_against_head() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use lenz_content::git::testing::{commit_all, repo, write as put};
    use code_core::markers::{BaselineKind, LineChange};
    let state = tempfile::tempdir().unwrap();
    let r = repo();
    put(r.path(), "a.txt", "one\ntwo\nthree\n");
    commit_all(r.path(), "base");
    let mut app = app(state.path(), true);
    app.dispatch(Command::OpenRoot(r.path().to_path_buf()));
    app.enable_draft_input_for_test();
    app.dispatch(Command::OpenRetained(r.path().join("a.txt")));
    settle(&mut app, |a| a.session.state().current_source().is_some());
    let tab = |a: &App| a.session.state().active().unwrap().id();
    // The debounce thread runs for real here: the markers settle once the draft rests.
    settle(&mut app, |a| a.session.state().markers(tab(a)).is_some_and(|m| !m.pending()));
    assert_eq!(draw(&mut app, 60, 12)[(app.layout.panes[0].gutter_x, 2)].symbol(), " ", "a committed file: no letter");
    // Typing at the caret's start changes line 1 of the draft: one modified line against HEAD.
    app.handle(Event::Key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE)));
    settle(&mut app, |a| a.session.state().markers(tab(a)).is_some_and(|m| !m.pending() && m.change(0) == Some(LineChange::Modified)));
    let buffer = draw(&mut app, 60, 12);
    let pane = &app.layout.panes[0];
    let rows = |b: &Buffer| (pane.text.y..pane.text.bottom()).map(|y| (0..pane.text.x).map(|x| b[(x, y)].symbol()).collect::<String>()).collect::<Vec<_>>();
    let gutters = rows(&buffer);
    assert!(gutters[0].contains("▎   1"), "the changed line's bar: {:?}", gutters);
    assert!(gutters[1].contains("   ") && !gutters[1].contains('▎'), "unchanged lines: {:?}", gutters);
    // The letter carries the modified colour, distinct from the line numbers' (identified without colour too).
    let p = app.session.state().palette().clone();
    let letter_x = pane.gutter_x;
    assert_eq!(buffer[(letter_x, pane.text.y)].fg, color(LineChange::Modified.color(&p)));
    assert_ne!(color(LineChange::Added.color(&p)), color(LineChange::Modified.color(&p)));
    assert!(buffer[(pane.text.x, pane.text.y)].symbol().is_ascii(), "the text starts after the markers");
    let markers = app.session.state().markers(tab(&app)).unwrap();
    assert_eq!(markers.drawn_version(), Some(app.session.state().current_source().unwrap().key().version), "the drawn blocks describe the draft version shown");
    assert_eq!(markers.baseline().map(code_core::markers::Baseline::kind), Some(BaselineKind::Head));
    assert_eq!(markers.summary().as_deref().map(|s| s.starts_with("vs HEAD (main · ")), Some(true), "{:?}", markers.summary());
    // The status bar has no baseline cell; Status Details, from a click on the message, names it.
    assert!(!lines_of(&draw(&mut app, 80, 12)).iter().any(|l: &String| l.contains("vs HEAD")), "no baseline in the status bar");
    let (_, message) = *app.layout.controls.iter().find(|(id, _)| *id == CommandId::StatusDetails).unwrap();
    app.handle(Event::Mouse(crossterm::event::MouseEvent { kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: message.x + 1, row: message.y, modifiers: KeyModifiers::NONE }));
    assert!(lines_of(&draw(&mut app, 80, 24)).iter().any(|l: &String| l.contains("vs HEAD (main · ")), "Status Details names the baseline");
    app.handle(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
    assert_eq!(std::fs::read_to_string(r.path().join("a.txt")).unwrap(), "one\ntwo\nthree\n");
}

fn lines_of(buffer: &Buffer) -> Vec<String> {
    (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer[(x, y)].symbol()).collect::<String>()).collect()
}

#[test]
fn change_letters_share_the_gutter_with_folds_bookmarks_blame_and_line_numbers() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use lenz_content::git::testing::{commit_all, repo, write as put};
    let state = tempfile::tempdir().unwrap();
    let r = repo();
    put(r.path(), "code.rs", "fn main() {\n    one();\n    two();\n}\n");
    commit_all(r.path(), "base");
    let mut app = app(state.path(), true);
    app.dispatch(Command::OpenRoot(r.path().to_path_buf()));
    app.enable_draft_input_for_test();
    app.dispatch(Command::OpenRetained(r.path().join("code.rs")));
    settle(&mut app, |a| a.session.state().current_source().is_some());
    app.dispatch(Command::SetAnnotate(true));
    app.dispatch(Command::ToggleBookmark);
    let tab = |a: &App| a.session.state().active().unwrap().id();
    settle(&mut app, |a| {
        let s = a.session.state();
        s.active().is_some_and(|t| t.blame_status() == Some(code_core::blame::Status::Ready) && s.places().bookmark(t.source(), 0).is_some())
    });
    app.handle(Event::Key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE)));
    settle(&mut app, |a| a.session.state().markers(tab(a)).is_some_and(|m| !m.pending() && m.change(0).is_some()));
    let buffer = draw(&mut app, 100, 16);
    let pane = &app.layout.panes[0];
    assert!(pane.ann > 0, "the blame column is drawn beside the markers");
    let (gx, y) = (pane.gutter_x, pane.text.y);
    let blame: String = (gx..gx + pane.ann).map(|x| buffer[(x, y)].symbol()).collect();
    assert!(blame.starts_with("Not committed"), "the changed line's blame is left of the markers: {blame:?}");
    let next: String = (gx..gx + pane.ann).map(|x| buffer[(x, y + 1)].symbol()).collect();
    assert!(next.starts_with("20"), "an unchanged line keeps its commit's date: {next:?}");
    let cells: String = (gx + pane.ann..pane.text.x).map(|x| buffer[(x, y)].symbol()).collect();
    assert!(cells.contains('▎'), "the change's bar: {cells:?}");
    assert!(cells.contains('●'), "the bookmark: {cells:?}");
    assert!(cells.contains('1'), "the line number: {cells:?}");
    assert!(cells.contains('▾'), "the fold mark: {cells:?}");
    let p = app.session.state().palette().clone();
    assert_eq!(buffer[(gx + pane.ann, y)].symbol(), "▎", "the bar takes the first marker cell");
    assert_eq!(buffer[(gx + pane.ann, y)].fg, color(code_core::markers::LineChange::Modified.color(&p)));
}

#[test]
fn short_dialogs_keep_errors_and_consequences_above_the_actions() {
    for dark in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut a = app(dir.path(), dark);
        a.prompt(Prompt::GoTo);
        a.modal.as_mut().unwrap().error = Some("That line is past the file's end".into());
        draw(&mut a, 18, 8);
        assert!(a.layout.modal_rows.height > 0);
        assert!(a.layout.form_buttons.unwrap().iter().all(|b| b.y >= a.layout.modal_rows.bottom()));

    }
}

#[test]
fn selected_empty_lines_show_their_line_endings_without_changing_text() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    for original in ["\n\nend\n", "\r\n\r\nend\r\n"] {
        for dark in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let mut a = app(dir.path(), dark);
            open(&mut a, dir.path(), "selection.txt", original.as_bytes());
            let key = |a: &mut App, code, modifiers| { a.handle(Event::Key(KeyEvent::new(code, modifiers))); };
            draw(&mut a, 80, 16);
            key(&mut a, KeyCode::Home, KeyModifiers::CONTROL);
            key(&mut a, KeyCode::Down, KeyModifiers::SHIFT);
            key(&mut a, KeyCode::Down, KeyModifiers::SHIFT);
            for width in [80, 16] {
                let buffer = draw(&mut a, width, 16);
                let area = a.layout.panes[0].text;
                let p = a.session.state().palette();
                for line in 0..2 {
                    assert_eq!(buffer[(area.x, area.y + line)].bg, color(p.sel_bg), "each selected empty line needs a visible cell");
                    assert_eq!(buffer[(area.x + 1, area.y + line)].bg, color(p.bg), "newline selection occupies one cell");
                }
                assert_eq!(buffer[(area.x, area.y + 2)].bg, color(p.bg), "the exclusive endpoint does not select the next line");
                assert_eq!(buffer[(area.x, area.y + 3)].bg, color(p.bg), "the final empty line has no newline to select");
            }
            key(&mut a, KeyCode::Home, KeyModifiers::CONTROL);
            key(&mut a, KeyCode::Down, KeyModifiers::NONE);
            key(&mut a, KeyCode::Down, KeyModifiers::NONE);
            key(&mut a, KeyCode::End, KeyModifiers::NONE);
            key(&mut a, KeyCode::Down, KeyModifiers::SHIFT);
            let buffer = draw(&mut a, 80, 16);
            let area = a.layout.panes[0].text;
            let p = a.session.state().palette();
            for x in 0..3 { assert_eq!(buffer[(area.x + x, area.y + 2)].bg, color(p.bg)); }
            assert_eq!(buffer[(area.x + 3, area.y + 2)].bg, color(p.sel_bg), "a newline-only selection leaves preceding text alone");
            key(&mut a, KeyCode::Home, KeyModifiers::CONTROL);
            key(&mut a, KeyCode::Down, KeyModifiers::SHIFT);
            key(&mut a, KeyCode::Char('j'), KeyModifiers::ALT);
            let buffer = draw(&mut a, 80, 16);
            let area = a.layout.panes[0].text;
            let p = a.session.state().palette();
            for y in 0..2 { assert_eq!(buffer[(area.x, area.y + y)].bg, color(p.sel_bg), "secondary selections show line endings too"); }
            key(&mut a, KeyCode::Char('a'), KeyModifiers::CONTROL);
            let buffer = draw(&mut a, 80, 16);
            let area = a.layout.panes[0].text;
            let p = a.session.state().palette();
            for x in 0..4 { assert_eq!(buffer[(area.x + x, area.y + 2)].bg, color(p.sel_bg)); }
            assert_eq!(buffer[(area.x + 4, area.y + 2)].bg, color(p.bg));
            assert_eq!(buffer[(area.x, area.y + 3)].bg, color(p.bg));
            assert_eq!(a.session.state().selected_text().as_deref(), Some(original));
            assert_eq!(std::fs::read(dir.path().join("selection.txt")).unwrap(), original.as_bytes());
        }
    }
}

#[test]
fn project_results_nest_folders_share_a_line_row_and_title_the_preview() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proj");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.rs"), "fn main() {\n        let needle = needle + 1;\n}\n").unwrap();
    let mut a = app(dir.path(), true);
    a.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut a, |a| a.session.state().project().is_some_and(|p| matches!(p.coverage(), code_core::project::Coverage::Complete(_))));
    a.dispatch(Command::Search { query: "needle".into(), scope: code_core::session::SearchIn::Project });
    settle(&mut a, |a| a.session.state().results().is_some_and(|r| r.done() && r.hits().len() == 2 && r.preview().is_some()));
    let buffer = draw(&mut a, 100, 30);
    let rows: Vec<String> = text(&buffer).chars().collect::<Vec<_>>().chunks(100).map(|row| row.iter().collect()).collect();
    let header = rows.iter().position(|row| row.contains("“needle”")).expect("the header names the query");
    assert!(rows[header].contains("2 matches") && rows[header].contains("Rerun  Collapse  ×"), "{}", rows[header]);
    assert!(rows[header + 1].contains("▎▾ src/  2"), "{}", rows[header + 1]);
    assert!(rows[header + 2].contains("   ▾ a.rs  2"), "the file nests in its folder: {}", rows[header + 2]);
    // Both matches share their line's row: its number, the text without indentation, each match emphasized.
    assert!(rows[header + 3].contains("2  let needle = needle + 1;"), "{}", rows[header + 3]);
    let list = a.layout.results;
    let in_list = |row: &String| row.chars().skip(list.x as usize).take(list.width as usize).collect::<String>();
    assert!(rows[header + 4..].iter().all(|row| !in_list(row).contains("let needle")), "one row for the line");
    assert!(rows[header + 1].contains("src/a.rs:2"), "the preview names its file and line: {}", rows[header + 1]);
    let found = a.session.state().palette().found_bg;
    let emphasized = (list.x..list.right()).filter(|&x| buffer[(x, header as u16 + 3)].bg == color(found)).count();
    assert_eq!(emphasized, 12, "both matches are emphasized");
    assert_eq!(std::fs::read(root.join("src/a.rs")).unwrap(), b"fn main() {\n        let needle = needle + 1;\n}\n");
}

#[test]
fn the_number_column_keeps_its_background_past_the_last_line() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = app(dir.path(), true);
    open(&mut a, dir.path(), "short.rs", b"fn main() {}\nfn other() {}\n");
    let buffer = draw(&mut a, 80, 20);
    let pane = &a.layout.panes[0];
    let gutter = a.session.state().palette().gutter_bg;
    // Every row below the text, across the number column, has the column's background and no digits.
    let lines = a.session.state().current_source().unwrap().line_count() as u16;
    for y in pane.text.y + lines..pane.text.bottom() {
        for x in pane.gutter_x..pane.text.x {
            let cell = &buffer[(x, y)];
            assert_eq!(cell.bg, color(gutter), "({x}, {y})");
            assert!(!cell.symbol().chars().any(|c| c.is_ascii_digit()));
        }
    }
}

/// Only status bar cells that say something are controls: no Status Details target over blank space; the position
/// is Go to Line.
#[test]
fn status_bar_controls_cover_only_drawn_cells() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), false);
    open(&mut app, dir.path(), "notes.txt", b"one\ntwo\n");
    let buffer = draw(&mut app, 130, 20);
    assert_eq!(app.session.status_message(), "");
    // Status Details' only target is the encoding, never the empty message.
    let details: Vec<Rect> = app.layout.controls.iter().filter(|(id, _)| *id == CommandId::StatusDetails).map(|(_, r)| *r).collect();
    assert_eq!(details.len(), 1, "{details:?}");
    assert_eq!((details[0].x..details[0].right()).map(|x| buffer[(x, 19)].symbol()).collect::<String>(), "UTF-8");
    assert!(app.layout.controls.iter().any(|(id, r)| *id == CommandId::GoToLine && r.y == 19));
}

#[test]
fn markdown_lists_show_each_marker_once_and_keep_tight_items_together() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), false);
    open(&mut app, dir.path(), "lists.md", b"- a\n- b\n\n1. one\n2. two\n\n- [ ] task\n- [x] done\n");
    app.dispatch(Command::ToggleMarkdownSource);
    settle(&mut app, |a| matches!(a.session.state().rendering(), Some(Rendering::Preview(_))));
    let buffer = draw(&mut app, 50, 20);
    // Left of the scrollbar column.
    let right = app.layout.panes[0].strip.x;
    // The Source toggle floating over the first line is not the list's text.
    let toggle = app.layout.controls.iter().find(|(id, _)| *id == CommandId::MarkdownSource).map(|(_, r)| *r).expect("the Source toggle");
    let rows: Vec<String> = (0..20).map(|y| (0..right).map(|x| if toggle.contains(ratatui::layout::Position { x, y }) { " " } else { buffer[(x, y)].symbol() }).collect::<String>().trim_end().to_owned()).collect();
    let shown = |s: &str| rows.iter().position(|r| r.ends_with(s)).unwrap_or_else(|| panic!("{s:?} not in {rows:#?}"));
    for (row, marker) in [("a", "•"), ("one", "1."), ("task", "□"), ("done", "▣")] {
        let r = &rows[shown(row)];
        assert_eq!(r.matches(marker).count(), 1, "{r:?}");
        assert!(!r.contains("[ ]") && !r.contains("[x]"), "{r:?}");
    }
    assert_eq!(shown("b"), shown("a") + 1, "tight items are not separated by a blank row");
}

#[test]
fn markdown_callouts_are_titled_once_and_front_matter_is_a_line_under_the_title() {
    use crossterm::event::{Event, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), true);
    let source = "---\nstatus: draft\ntags: [alpha, beta]\n---\n# Title\n\n> [!warning] Outer\n> outer body\n>\n> > [!tip] Inner\n> > inner body\n>\n> back to outer\n\n> [!note]\n> untitled\n\n## Tasks\n\n- [x] done\n- [ ] open\n\n```sh\nrun it\n```\n";
    open(&mut app, dir.path(), "c.md", source.as_bytes());
    app.dispatch(Command::ToggleMarkdownSource);
    settle(&mut app, |a| matches!(a.session.state().rendering(), Some(Rendering::Preview(_))));
    let buffer = draw(&mut app, 60, 40);
    let rows: Vec<String> = (0..40).map(|y| (0..60).map(|x| buffer[(x, y)].symbol()).collect()).collect();
    let screen = rows.concat();
    // The title leads; the front matter is one line under it: chips for the status and tags, the reading time.
    let title = rows.iter().position(|r| r.contains("Title")).expect("the title");
    assert!(rows[title + 1].contains("draft") && rows[title + 1].contains("alpha") && rows[title + 1].contains("beta") && rows[title + 1].contains("1 min read"), "{:?}", rows[title + 1]);
    assert!(!screen.contains("Properties") && !screen.contains("status"), "{screen}");
    assert!(rows[title + 2].contains("─────"), "a rule under it: {:?}", rows[title + 2]);
    // A heading shows how far its section's tasks have come.
    assert!(rows.iter().any(|r| r.contains("Tasks") && r.contains("1 of 2")), "{screen}");
    // A code block's header names its language; its Copy runs the shared command on that block.
    let (copy, ..) = *app.layout.panes[0].copies.first().expect("a Copy control");
    assert!(rows[copy.y as usize].contains("sh") && rows[copy.y as usize].contains("Copy"));
    app.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: copy.x + 1, row: copy.y, modifiers: KeyModifiers::NONE }));
    assert_eq!(app.copy.take().as_deref(), Some("run it"));
    assert!(app.session.disabled(CommandId::CopyCodeBlock).is_none());
    // A tiny terminal clips the title line, code header and captions; it never panics.
    for (w, h) in [(8, 3), (1, 1), (24, 6)] {
        draw(&mut app, w, h);
    }
    assert_eq!(screen.matches("Outer").count(), 1, "the outer callout is titled once: {screen}");
    assert!(!screen.contains("Warning"), "a resumed callout gets no kind label: {screen}");
    assert!(screen.contains("Inner") && screen.contains("back to outer"));
    assert!(screen.contains("Note"), "an untitled callout shows its kind: {screen}");
    assert_eq!(std::fs::read(dir.path().join("c.md")).unwrap(), source.as_bytes());
    // Front matter too long for a line is the property table instead; with no title it leads the page.
    let long = "---\na: 1\nb: 2\nc: 3\nd: 4\ne: 5\nf: 6\ng: 7\n---\nBody.\n";
    open(&mut app, dir.path(), "long.md", long.as_bytes());
    app.dispatch(Command::ToggleMarkdownSource);
    settle(&mut app, |a| matches!(a.session.state().rendering(), Some(Rendering::Preview(_))) && a.session.state().current_source().is_some_and(|d| d.source().ends_with("long.md")));
    let screen = text(&draw(&mut app, 60, 20));
    assert!(screen.contains("Properties") && screen.contains("Body."), "{screen}");
}

#[test]
fn markdown_table_cells_wrap_instead_of_being_cut() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), true);
    let long = "every word of this long cell stays visible when the column is narrow";
    open(&mut app, dir.path(), "t.md", format!("| Key | Meaning |\n| --- | --- |\n| `listen` | {long} |\n").as_bytes());
    app.dispatch(Command::ToggleMarkdownSource);
    settle(&mut app, |a| matches!(a.session.state().rendering(), Some(Rendering::Preview(_))));
    let screen = text(&draw(&mut app, 44, 20));
    for word in long.split(' ').chain(["Key", "Meaning", "listen"]) {
        assert!(screen.contains(word), "{word:?} cut from {screen}");
    }
    assert!(screen.contains('┼') && screen.contains('│'), "a header rule and column separators");
    // In a terminal wider than the prose measure a table of few columns keeps to it; one of many columns may not.
    let wide = "| A | B | C | D | E | F |\n| --- | --- | --- | --- | --- | --- |\n";
    open(&mut app, dir.path(), "w.md", format!("| Key | Meaning |\n| --- | --- |\n| k | {} |\n\n{wide}| {} | b | c | d | e | f |\n", long.repeat(3), long.repeat(3)).as_bytes());
    app.dispatch(Command::ToggleMarkdownSource);
    settle(&mut app, |a| matches!(a.session.state().rendering(), Some(Rendering::Preview(_))) && a.session.state().current_source().is_some_and(|d| d.source().ends_with("w.md")));
    let buffer = draw(&mut app, 170, 30);
    // A table is as wide as the rule under its header.
    let extent = |y: u16| (0..170).filter(|x| matches!(buffer[(*x, y)].symbol(), "─" | "┼")).count();
    let rules: Vec<u16> = (0..30).filter(|y| (0..170).any(|x| buffer[(x, *y)].symbol() == "┼")).collect();
    let [narrow, many] = rules[..] else { panic!("two tables: {rules:?}") };
    assert!(extent(narrow) <= 100, "two columns keep to the prose measure: {}", extent(narrow));
    assert!(extent(many) > 100, "six columns may use more of the terminal: {}", extent(many));
    // A tiny terminal clips, never panics.
    draw(&mut app, 8, 3);
}

/// Track cells whose centre lies on the thumb: what the strip paints and what a press hits.
fn thumb_cells(bar: &lenz_content::scrollbar::Scrollbar, cells: u16) -> Vec<u16> {
    let Some((start, size)) = bar.thumb(f32::from(cells), 1.0) else { return Vec::new() };
    (0..cells).filter(|&c| (start..=start + size).contains(&(f32::from(c) + 0.5))).collect()
}

#[test]
fn scrollbar_column_shows_thumb_and_marks() {
    use code_core::markers::{scrollbar_mark_color, scrollbar_thumb_color};
    use lenz_content::scrollbar::{place, MarkKind};
    let dir = tempfile::tempdir().unwrap();
    let mut a = app(dir.path(), true);
    let source: String = (0..300).map(|n| if n == 200 { "    let = ;\n".to_owned() } else { format!("// {n}\n") }).collect();
    open(&mut a, dir.path(), "long.rs", source.as_bytes());
    let tab = a.session.state().active().unwrap().id();
    draw(&mut a, 80, 20);
    settle(&mut a, |a| a.session.state().diagnostics(tab).is_some_and(|d| !d.items.is_empty()));
    let buffer = draw(&mut a, 80, 20);
    let (strip, text) = (a.layout.panes[0].strip, a.layout.panes[0].text);
    assert_eq!((strip.x, strip.y, strip.width, strip.height), (79, text.y, 1, text.height), "the pane's last column, beside its text");
    let p = a.session.state().palette().clone();
    let (bar, marks) = a.session.state().scrollbar(0).unwrap();
    let placed = place(&marks, bar.total, usize::from(strip.height));
    let thumb = thumb_cells(&bar, strip.height);
    assert!(!thumb.is_empty() && thumb[0] == 0, "{thumb:?}");
    for &c in &thumb { assert_eq!(buffer[(strip.x, strip.y + c)].bg, color(scrollbar_thumb_color(&p)), "thumb cell {c}"); }
    let error = placed.iter().position(|i| i.is_some_and(|i| marks[i].kind == MarkKind::Error)).expect("an error mark") as u16;
    let cell = &buffer[(strip.x, strip.y + error)];
    assert_eq!((cell.symbol(), cell.fg, cell.bg), ("━", color(scrollbar_mark_color(MarkKind::Error, &p)), color(p.gutter_bg)));
    let plain = (0..strip.height).find(|&c| placed[usize::from(c)].is_none() && !thumb.contains(&c)).unwrap();
    let cell = &buffer[(strip.x, strip.y + plain)];
    assert_eq!((cell.symbol(), cell.bg), ("│", color(p.gutter_bg)), "the track");
}

#[test]
fn tiny_terminal_drops_the_strip_before_text() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = app(dir.path(), true);
    open(&mut a, dir.path(), "tiny.txt", b"abcdefghijklmnopqrstuvwxyz\n");
    for w in 1..=40 {
        for h in 1..=6 {
            draw(&mut a, w, h);
            let g = &a.layout.panes[0];
            assert!(g.strip.is_empty() || g.text.width >= 12, "{w}x{h}: {:?} {:?}", g.text, g.strip);
            assert!(g.strip.is_empty() || g.strip.x == g.text.right(), "{w}x{h}");
        }
    }
    draw(&mut a, 12, 4);
    assert!(a.layout.panes[0].strip.is_empty(), "{:?}", a.layout.panes[0].strip);
    // 12x4 has no text row under the bars; two more rows show the text, still without a strip.
    let buffer = draw(&mut a, 12, 6);
    let g = &a.layout.panes[0];
    assert!(g.strip.is_empty() && g.text.width > 0 && g.text.height > 0, "{:?} {:?}", g.text, g.strip);
    assert!(text(&buffer).contains("ab"), "the text is still drawn: {:?}", text(&buffer));
}

#[test]
fn scrollbar_strip_does_not_cover_text() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = app(dir.path(), true);
    open(&mut a, dir.path(), "a.txt", "line\n".repeat(100).as_bytes());
    draw(&mut a, 80, 20);
    a.dispatch(Command::Split(code_core::session::Split::Columns));
    draw(&mut a, 80, 20);
    for g in &a.layout.panes {
        assert_eq!(a.session.state().text_size(g.pane).map(|s| s.0), Some(usize::from(g.text.width)), "pane {}", g.pane);
        assert!(g.strip.width == 1 && g.strip.x == g.text.right() && !g.text.intersects(g.strip), "pane {}: {:?} {:?}", g.pane, g.text, g.strip);
    }
    assert_eq!(a.layout.panes[0].strip.x + 1, a.layout.divider.x, "the first pane's strip sits left of the divider");
}

#[test]
fn test_run_controls_use_the_shared_glyph_and_colour_in_both_appearances() {
    for dark in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("spec")).unwrap();
        let mut a = app(dir.path(), dark);
        open(&mut a, dir.path(), "spec/post_spec.rb", b"describe 'Post' do\n  it 'saves' do\n  end\nend\n");
        settle(&mut a, |a| a.session.state().active().is_some_and(|t| !a.session.state().test_controls(t.id(), 0..10).is_empty()));
        let buffer = draw(&mut a, 60, 12);
        let g = &a.layout.panes[0];
        let x = g.run_x.unwrap();
        assert_eq!(g.runs.iter().map(|(_, line)| *line).collect::<Vec<_>>(), [0, 1]);
        let palette = a.session.state().palette();
        for &(y, _) in &g.runs {
            assert_eq!(buffer[(x, y)].symbol(), "▶");
            assert_eq!(buffer[(x, y)].fg, color(code_core::test_results::Mark::NotRun.color(palette)));
            assert_eq!(buffer[(x, y)].bg, color(palette.gutter_bg));
        }
        // The same text outside a test path draws no control and no extra cell.
        open(&mut a, dir.path(), "post.rb", b"describe 'Post' do\n  it 'saves' do\n  end\nend\n");
        let buffer = draw(&mut a, 60, 12);
        let g = &a.layout.panes[0];
        assert!(g.run_x.is_none() && g.runs.is_empty());
        // Only the breakpoints' cell every Ruby file has.
        assert_eq!(g.text.x - g.gutter_x, number_cells(4) + 3 + MARKER_CELLS + 1);
        assert!(!text(&buffer).contains('▶'));
    }
}
