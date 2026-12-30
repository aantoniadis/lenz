//! A dbt model in both adapters: its Jinja painted, a held key on a `ref` linking and following it, its documentation,
//! and typing a `ref` suggesting the project's models.
use super::*;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use lenz_content::highlight::Capture;

#[gpui::test]
fn dbt_names_link_document_and_complete_alike_in_both_adapters(cx: &mut TestAppContext) {
    for dark in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("shop");
        let orders = root.join("models/orders.sql");
        let text = "select id from {{ ref('stg_orders') }}\nwhere id > 0\n";
        for (path, text) in [
            ("dbt_project.yml", "name: shop\n"),
            ("models/orders.sql", text),
            ("models/stg_orders.sql", "select 1 as id\n"),
            ("models/schema.yml", "models:\n  - name: stg_orders\n    description: Orders as sent\n"),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let make = |name: &str| { let mut c = config(&dir.path().join(name)); c.dark = dark; c };
        let mut core = Session::new(make("gui"));
        core.dispatch(Command::OpenRoot(root.clone()));
        let gui = cx.new(|cx| ReaderView::new(core, Some(orders.clone()), cx));
        let window = code_gui::testing::window(cx, &gui);
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        visual.simulate_resize(gpui::size(gpui::px(900.0), gpui::px(500.0)));
        let focus = gui.read_with(&visual, |view, _| view.focus_handle());
        visual.update(|window, cx| focus.focus(window, cx));
        let mut tui = App::new(make("tui"), Some(root.clone()));
        tui.session.dispatch(Command::Open(orders.clone()));
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(110, 30)).unwrap();
        let settle = |visual: &mut VisualTestContext, tui: &mut App, terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>, done: &dyn Fn(&State) -> bool| {
            let until = Instant::now() + Duration::from_secs(10);
            loop {
                gui.update(visual, |view, cx| view.poll(cx));
                while let Ok(completion) = tui.session.completions().try_recv() { tui.apply(completion); }
                visual.update(|window, cx| { let _ = window.draw(cx); });
                terminal.draw(|frame| tui.draw(frame)).unwrap();
                if gui.read_with(visual, |view, _| done(view.session().state())) && done(tui.session.state()) { break; }
                assert!(Instant::now() < until, "GUI {:?}; TUI {:?}", gui.read_with(visual, |view, _| view.session().state().notices()), tui.session.state().notices());
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let key = |tui: &mut App, code, modifiers| { tui.handle(Event::Key(KeyEvent::new(code, modifiers))); };
        let ready = |state: &State| state.project().is_some_and(|p| matches!(p.coverage(), code_core::project::Coverage::Complete(_)))
            && state.current_source().is_some_and(|d| d.source() == orders) && state.view(state.active().unwrap().id()).is_some_and(|v| v.highlights().is_some());
        settle(&mut visual, &mut tui, &mut terminal, &ready);

        // Both paint the same colours: SQL around the tag, Jinja in it.
        let paint = |state: &State| {
            let view = state.view(state.active().unwrap().id()).unwrap();
            let parsed = view.highlights().unwrap();
            [0, 18, 23].map(|at| parsed.capture_at(0, at))
        };
        let colours = paint(tui.session.state());
        assert_eq!(gui.read_with(&visual, |view, _| paint(view.session().state())), colours);
        assert_eq!((colours[0], colours[2]), (Some(Capture::Keyword), Some(Capture::String)));

        // Quick Documentation from the caret.
        let at = text.find("stg_orders").unwrap() + 2;
        let (x, y) = gui.read_with(&visual, |view, _| view.text_point_of(at)).unwrap();
        let place = gpui::point(gpui::px(x), gpui::px(y));
        let hit = tui.layout.panes[0].hits.iter().find(|h| h.line == 0 && h.byte == at).unwrap().clone();
        let mouse = |tui: &mut App, kind, modifiers| { tui.handle(Event::Mouse(MouseEvent { kind, column: hit.x, row: hit.y, modifiers })); };
        visual.simulate_click(place, gpui::Modifiers::default());
        mouse(&mut tui, MouseEventKind::Down(MouseButton::Left), KeyModifiers::NONE);
        mouse(&mut tui, MouseEventKind::Up(MouseButton::Left), KeyModifiers::NONE);
        assert_eq!((gui.read_with(&visual, |view, _| view.session().state().selection().map(|s| s.head)), tui.session.state().selection().map(|s| s.head)), (Some(at), Some(at)));
        visual.simulate_keystrokes("ctrl-q");
        // A terminal takes Ctrl+Q for itself: the command menu has it.
        key(&mut tui, KeyCode::F(10), KeyModifiers::NONE); tui.handle(Event::Paste("quick documentation".into())); key(&mut tui, KeyCode::Enter, KeyModifiers::NONE);
        settle(&mut visual, &mut tui, &mut terminal, &|state| state.documentation().is_some_and(|d| d.preview.doc.text.contains("Orders as sent")));
        let drawn = terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect::<String>();
        assert!(drawn.contains("Orders as sent"), "{drawn}");
        visual.simulate_keystrokes("escape"); key(&mut tui, KeyCode::Esc, KeyModifiers::NONE);

        // A click with Ctrl held follows the name, although it is in a string; F12 does the same after Back.
        let followed = |state: &State| state.current_source().is_some_and(|d| d.source().ends_with("stg_orders.sql"));
        visual.simulate_click(place, gpui::Modifiers { control: true, ..Default::default() });
        mouse(&mut tui, MouseEventKind::Down(MouseButton::Left), KeyModifiers::CONTROL);
        mouse(&mut tui, MouseEventKind::Up(MouseButton::Left), KeyModifiers::CONTROL);
        settle(&mut visual, &mut tui, &mut terminal, &followed);
        visual.simulate_keystrokes("alt-left"); key(&mut tui, KeyCode::Left, KeyModifiers::ALT);
        settle(&mut visual, &mut tui, &mut terminal, &ready);
        visual.simulate_keystrokes("f12"); key(&mut tui, KeyCode::F(12), KeyModifiers::NONE);
        settle(&mut visual, &mut tui, &mut terminal, &followed);
        visual.simulate_keystrokes("alt-left"); key(&mut tui, KeyCode::Left, KeyModifiers::ALT);
        settle(&mut visual, &mut tui, &mut terminal, &ready);

        // Typing a ref: its opening quote suggests, Enter inserts, and the quote and bracket stay paired.
        gui.update(&mut visual, |view, _| view.enable_draft_input_for_test()); tui.enable_draft_input_for_test();
        visual.simulate_keystrokes("ctrl-end"); key(&mut tui, KeyCode::End, KeyModifiers::CONTROL);
        for c in "-- {{ ref('".chars() {
            visual.simulate_keystrokes(&if c == ' ' { "space".to_owned() } else { c.to_string() });
            key(&mut tui, KeyCode::Char(c), KeyModifiers::NONE);
        }
        settle(&mut visual, &mut tui, &mut terminal, &|state| state.completion().is_some());
        let labels = |state: &State| state.completion().unwrap().rows().map(|r| (r.label.clone(), r.detail.clone())).collect::<Vec<_>>();
        let offered = labels(tui.session.state());
        assert_eq!(gui.read_with(&visual, |view, _| labels(view.session().state())), offered);
        assert_eq!(offered[0].0, "stg_orders");
        let drawn = terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect::<String>();
        assert!(drawn.contains("stg_orders"), "{drawn}");
        visual.simulate_keystrokes("enter"); key(&mut tui, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(gui.read_with(&visual, |view, _| snapshot(view.session().state())), snapshot(tui.session.state()));
        assert!(snapshot(tui.session.state()).text.unwrap().contains("ref('stg_orders')"), "{:?}", snapshot(tui.session.state()).text);
        for (w, h, cols, rows) in [(280., 180., 35, 8), (70., 55., 8, 3)] {
            visual.simulate_resize(gpui::size(gpui::px(w), gpui::px(h)));
            visual.update(|window, cx| { let _ = window.draw(cx); });
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(cols, rows)).unwrap().draw(|f| tui.draw(f)).unwrap();
        }
        assert_eq!(std::fs::read_to_string(&orders).unwrap(), text, "nothing was saved");
    }
}

/// A click on a model's run control asks first, with the target in every row; then the run, the rows beside the model and
/// the lineage are the same in both.
#[cfg(unix)]
#[gpui::test]
fn dbt_runs_shows_rows_and_lineage_alike_in_both_adapters(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let make = |side: &str| {
        let root = dir.path().join(side).join("shop");
        for (path, text) in [
            ("dbt_project.yml", "name: shop\nprofile: shop\n"), ("profiles.yml", "shop: {target: dev, outputs: {dev: {type: duckdb}, prod: {type: redshift}}}\n"),
            ("models/orders.sql", "select id from {{ ref('stg_orders') }}\n"), ("models/stg_orders.sql", "select 1 as id\n"), ("models/totals.sql", "select * from {{ ref('orders') }}\n"),
            (".venv/pyvenv.cfg", "version = 3.12.1\n"), (".venv/bin/python", "#!/bin/sh\n"),
            (".venv/bin/dbt", "#!/bin/sh\necho \"$*\" >> \"$PWD/told\"\n[ \"$1\" = show ] && echo '{\"node\": \"orders\", \"show\": [{\"id\": 7, \"name\": null}]}'\nexit 0\n"),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            if text.starts_with("#!") { std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        }
        (config(&dir.path().join(side).join("private")), root)
    };
    let ((gc, groot), (tc, troot)) = (make("gui"), make("tui"));
    let mut session = Session::new(gc);
    session.dispatch(Command::OpenRoot(groot.clone()));
    let gui = cx.new(|cx| ReaderView::new(session, Some(groot.join("models/orders.sql")), cx));
    let window = code_gui::testing::window(cx, &gui);
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(700.0)));
    let focus = gui.read_with(&visual, |v, _| v.focus_handle());
    visual.update(|w, cx| focus.focus(w, cx));
    let mut tui = App::new(tc, Some(troot.clone()));
    tui.dispatch(Command::OpenRetained(troot.join("models/orders.sql")));
    tui.focus = crate::app::Focus::Text;
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 40)).unwrap();
    let settle = |visual: &mut VisualTestContext, tui: &mut App, terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>, done: &dyn Fn(&Session) -> bool| {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            gui.update(visual, |v, cx| v.poll(cx));
            while let Ok(completion) = tui.session.completions().try_recv() { tui.apply(completion); }
            visual.update(|w, cx| { let _ = w.draw(cx); });
            terminal.draw(|f| tui.draw(f)).unwrap();
            if gui.read_with(visual, |v, _| done(v.session())) && done(&tui.session) { break; }
            assert!(Instant::now() < until, "GUI {:?}; TUI {:?}", gui.read_with(visual, |v, _| v.session().state().notices()), tui.session.state().notices());
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let key = |visual: &mut VisualTestContext, tui: &mut App, name: &str, code| { visual.simulate_keystrokes(name); tui.handle(Event::Key(KeyEvent::new(code, KeyModifiers::NONE))); };
    // The folders that hold what Lenz makes differ; the rest of each line is the same.
    let told = |root: &Path| -> Vec<String> {
        std::fs::read_to_string(root.join("told")).unwrap_or_default().lines().map(|l| l.split(' ').filter(|w| !w.starts_with('/')).collect::<Vec<_>>().join(" ")).collect()
    };
    let marks = |s: &Session| s.state().active().map(|t| s.state().test_controls(t.id(), 0..100).iter().map(|c| (c.line, c.mark.glyph())).collect::<Vec<_>>()).unwrap_or_default();
    settle(&mut visual, &mut tui, &mut terminal, &|s| marks(s) == [(0, '▶')] && !s.state().hidden(CommandId::DbtActions));

    // The run control opens the choices, which name the target; Enter runs the first.
    let (x, y) = gui.read_with(&visual, |v, _| v.run_control_point(0, 0)).unwrap();
    visual.simulate_click(gpui::point(gpui::px(x), gpui::px(y)), gpui::Modifiers::default());
    let (column, row) = (tui.layout.panes[0].run_x.unwrap(), tui.layout.panes[0].runs[0].0);
    tui.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column, row, modifiers: KeyModifiers::NONE }));
    tui.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Up(MouseButton::Left), column, row, modifiers: KeyModifiers::NONE }));
    let rows = |s: &Session| s.state().navigation().map(|n| n.rows.iter().map(|r| (r.label.clone(), r.detail.clone(), r.disabled)).collect::<Vec<_>>()).unwrap_or_default();
    settle(&mut visual, &mut tui, &mut terminal, &|s| !rows(s).is_empty());
    let offered = rows(&tui.session);
    assert_eq!(gui.read_with(&visual, |v, _| rows(v.session())), offered);
    assert_eq!((offered[0].0.as_str(), offered[0].1.as_str()), ("Build orders", "dev (duckdb) · dbt build --select orders --target dev"));
    let drawn = |terminal: &ratatui::Terminal<ratatui::backend::TestBackend>| terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect::<String>();
    assert!(drawn(&terminal).contains("Build orders and what uses it") && drawn(&terminal).contains("dev (duckdb)"), "{}", drawn(&terminal));
    assert!(told(&groot).is_empty() && told(&troot).is_empty(), "a click alone runs nothing");
    key(&mut visual, &mut tui, "enter", KeyCode::Enter);
    let ran = |root: &Path, n: usize| told(root).len() == n;
    settle(&mut visual, &mut tui, &mut terminal, &|s| ran(&groot, 1) && ran(&troot, 1) && !s.state().test_results().running());
    assert_eq!(told(&groot), told(&troot));
    assert!(told(&troot)[0].starts_with("build ") && told(&troot)[0].contains("--select orders") && told(&troot)[0].contains("--target dev"), "{:?}", told(&troot));

    // The rows open beside the model, as a table, from each one's menu of commands.
    let run = |visual: &mut VisualTestContext, tui: &mut App, id: CommandId| { visual.update(|w, cx| gui.update(cx, |v, cx| v.run(id, w, cx))); tui.run(id); };
    run(&mut visual, &mut tui, CommandId::DbtRows);
    let table = |s: &Session| s.state().shown(1).is_some_and(|t| t.title() == "orders (dev).csv" && s.state().csv(t.id()).is_some());
    settle(&mut visual, &mut tui, &mut terminal, &table);
    settle(&mut visual, &mut tui, &mut terminal, &|s| s.state().shown(1).is_some_and(|t| s.state().view(t.id()).is_some()));
    assert!(drawn(&terminal).contains("NULL") && drawn(&terminal).contains("name"), "{}", drawn(&terminal));
    assert_eq!((gui.read_with(&visual, |v, _| v.session().state().focused_pane()), tui.session.state().focused_pane()), (0, 0));

    // What it needs, and what uses it.
    let calls = |s: &Session| { let r = s.state().results(); r.map(|r| (0..r.hits().len()).filter_map(|i| r.call(i)).map(|c| (c.depth, c.name, c.label)).collect::<Vec<_>>()).unwrap_or_default() };
    for (id, other) in [(CommandId::DbtUpstream, "stg_orders"), (CommandId::DbtDownstream, "totals")] {
        run(&mut visual, &mut tui, id);
        let wanted = vec![(0, "orders".to_owned(), "model"), (1, other.to_owned(), "model")];
        settle(&mut visual, &mut tui, &mut terminal, &|s| calls(s) == wanted);
        assert!(drawn(&terminal).contains(other), "{}", drawn(&terminal));
    }
    // Nothing of it breaks a small window.
    run(&mut visual, &mut tui, CommandId::DbtActions);
    for (w, h, cols, rows) in [(280., 180., 35, 8), (70., 55., 8, 3)] {
        visual.simulate_resize(gpui::size(gpui::px(w), gpui::px(h)));
        visual.update(|window, cx| { let _ = window.draw(cx); });
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(cols, rows)).unwrap().draw(|f| tui.draw(f)).unwrap();
    }
}

/// The columns of a project alike in both: a wrong one is a problem on its line, typing suggests the right ones, one leads
/// to where it is made and shows what it is made of, and renaming it, or a model with its file, is reviewed first.
#[gpui::test]
fn dbt_columns_are_checked_suggested_followed_and_renamed_alike_in_both_adapters(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    const TOTALS: &str = "select o.amuont, o.paid\nfrom {{ ref('stg_orders') }} o\n";
    let make = |side: &str| {
        let root = dir.path().join(side).join("shop");
        for (path, text) in [
            ("dbt_project.yml", "name: shop\n"), ("models/totals.sql", TOTALS),
            ("models/stg_orders.sql", "select id, amount, amount - open as paid from {{ ref('raw_orders') }}\n"), ("seeds/raw_orders.csv", "id,amount,open\n1,2,3\n"),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        (config(&dir.path().join(side).join("private")), root)
    };
    let ((gc, groot), (tc, troot)) = (make("gui"), make("tui"));
    let mut session = Session::new(gc);
    session.dispatch(Command::OpenRoot(groot.clone()));
    let gui = cx.new(|cx| ReaderView::new(session, Some(groot.join("models/totals.sql")), cx));
    let window = code_gui::testing::window(cx, &gui);
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(700.0)));
    let focus = gui.read_with(&visual, |v, _| v.focus_handle());
    visual.update(|w, cx| focus.focus(w, cx));
    let mut tui = App::new(tc, Some(troot.clone()));
    tui.dispatch(Command::OpenRetained(troot.join("models/totals.sql")));
    tui.focus = crate::app::Focus::Text;
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 40)).unwrap();
    let settle = |visual: &mut VisualTestContext, tui: &mut App, terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>, what: &str, done: &dyn Fn(&Session) -> bool| {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            gui.update(visual, |v, cx| v.poll(cx));
            while let Ok(completion) = tui.session.completions().try_recv() { tui.apply(completion); }
            visual.update(|w, cx| { let _ = w.draw(cx); });
            terminal.draw(|f| tui.draw(f)).unwrap();
            let both = (gui.read_with(visual, |v, _| done(v.session())), done(&tui.session));
            if both == (true, true) { break; }
            assert!(Instant::now() < until, "{what} {both:?}: GUI {:?}; TUI {:?}", gui.read_with(visual, |v, _| v.session().state().notices()), tui.session.state().notices());
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let key = |visual: &mut VisualTestContext, tui: &mut App, name: &str, code, modifiers| { visual.simulate_keystrokes(name); tui.handle(Event::Key(KeyEvent::new(code, modifiers))); };
    let run = |visual: &mut VisualTestContext, tui: &mut App, id: CommandId| { visual.update(|w, cx| gui.update(cx, |v, cx| v.run(id, w, cx))); tui.run(id); };
    let drawn = |terminal: &ratatui::Terminal<ratatui::backend::TestBackend>| terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect::<String>();
    let caret = |visual: &mut VisualTestContext, tui: &mut App, at: usize| {
        let selection = code_core::session::Selection { anchor: at, head: at };
        gui.update(visual, |v, cx| v.dispatch_for_test(Command::Select(selection), cx));
        tui.session.dispatch(Command::Select(selection));
    };
    let problems = |s: &Session| s.state().active().and_then(|t| s.state().diagnostics(t.id())).map(|f| f.items.iter().map(|d| (d.range.clone(), d.message.clone())).collect::<Vec<_>>()).unwrap_or_default();

    // The wrong name, on its line and in the list of problems.
    settle(&mut visual, &mut tui, &mut terminal, "the problem", &|s| !problems(s).is_empty());
    assert_eq!(problems(&tui.session), [(9..15, "No column amuont in o. It has id, amount, paid".to_owned())]);
    assert_eq!(gui.read_with(&visual, |v, _| problems(v.session())), problems(&tui.session));
    assert!(drawn(&terminal).contains("No column amuont"), "{}", drawn(&terminal));

    // Typing suggests the columns that are there.
    gui.update(&mut visual, |view, _| view.enable_draft_input_for_test()); tui.enable_draft_input_for_test();
    caret(&mut visual, &mut tui, 15);
    for _ in 0..6 { key(&mut visual, &mut tui, "backspace", KeyCode::Backspace, KeyModifiers::NONE); }
    key(&mut visual, &mut tui, "a", KeyCode::Char('a'), KeyModifiers::NONE);
    settle(&mut visual, &mut tui, &mut terminal, "the suggestions", &|s| s.state().completion().and_then(|c| c.rows().next()).is_some_and(|r| r.label == "amount"));
    assert!(drawn(&terminal).contains("paid  column"), "{}", drawn(&terminal));
    key(&mut visual, &mut tui, "enter", KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut visual, &mut tui, &mut terminal, "no problem", &|s| problems(s).is_empty() && s.state().current_source().is_some_and(|d| d.copy_range(0..23).is_some_and(|t| t == "select o.amount, o.paid")));

    // What a column is made of, and where it is made.
    caret(&mut visual, &mut tui, 21);
    let calls = |s: &Session| { let r = s.state().results(); r.map(|r| (0..r.hits().len()).filter_map(|i| r.call(i)).map(|c| (c.depth, c.name, c.label)).collect::<Vec<_>>()).unwrap_or_default() };
    run(&mut visual, &mut tui, CommandId::DbtColumnUpstream);
    settle(&mut visual, &mut tui, &mut terminal, "the lineage", &|s| calls(s).len() == 2);
    assert_eq!(gui.read_with(&visual, |v, _| calls(v.session())), calls(&tui.session));
    assert!(calls(&tui.session)[1].1.contains("paid") && drawn(&terminal).contains("paid"), "{:?}", calls(&tui.session));

    // Renaming it keeps the name that this model gives it, for who reads this one. Then its model, whose file goes along: reviewed first, and applied from the review.
    let text = |s: &Session| s.state().current_source().map(|d| d.copy_range(0..d.len_bytes()).unwrap()).unwrap_or_default();
    run(&mut visual, &mut tui, CommandId::CloseResults);
    for (at, to, says, now) in [
        (21, "settled", "Rename the column paid to settled", "select o.amount, o.settled as paid\nfrom {{ ref('stg_orders') }} o\n"),
        (50, "orders", "Renames the file models/stg_orders.sql to orders.sql", "select o.amount, o.settled as paid\nfrom {{ ref('orders') }} o\n"),
    ] {
        caret(&mut visual, &mut tui, at);
        run(&mut visual, &mut tui, CommandId::RenameSymbol);
        visual.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(to.into())));
        visual.simulate_keystrokes("ctrl-v enter");
        tui.handle(Event::Paste(to.into())); tui.handle(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
        settle(&mut visual, &mut tui, &mut terminal, says, &|s| s.workspace_preview().is_some());
        let review = tui.session.workspace_preview().unwrap().text().to_owned();
        assert!(review.contains(says) && drawn(&terminal).contains(says), "{review}\n{}", drawn(&terminal));
        assert_eq!(gui.read_with(&visual, |v, _| v.session().workspace_preview().unwrap().text().to_owned()), review);
        assert!(groot.join("models/stg_orders.sql").exists() && troot.join("models/stg_orders.sql").exists(), "nothing moves before it is applied");
        key(&mut visual, &mut tui, "a", KeyCode::Char('a'), KeyModifiers::NONE);
        settle(&mut visual, &mut tui, &mut terminal, "applied", &|s| !s.workspace_busy() && s.workspace_preview().is_none() && text(s) == now);
    }
    for root in [&groot, &troot] {
        assert!(!root.join("models/stg_orders.sql").exists() && root.join("models/orders.sql").exists());
        assert_eq!(std::fs::read_to_string(root.join("models/totals.sql")).unwrap(), TOTALS, "the text is a draft until it is saved");
    }
    settle(&mut visual, &mut tui, &mut terminal, "no problem after it", &|s| problems(s).is_empty());
    for (w, h, cols, rows) in [(280., 180., 35, 8), (70., 55., 8, 3)] {
        visual.simulate_resize(gpui::size(gpui::px(w), gpui::px(h)));
        visual.update(|window, cx| { let _ = window.draw(cx); });
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(cols, rows)).unwrap().draw(|f| tui.draw(f)).unwrap();
    }
}
