//! A Claude Code in the terminal, with the same keys and the same command-menu choices in both adapters: what it draws is
//! opened, stepped, hidden, followed into the code and drawn again, and AI Features goes off and on. After each input both
//! sessions hold the same state, and both projects end with the same bytes. A stand-in plays Claude Code in each.
use super::*;
use code_core::agent::canvas::{CanvasId, Change, Here, Step};
use code_core::session::canvas_demo::{self, checkout, split, CART, ORDERS};
use code_core::session::{CanvasCommand, ClaudeFolders, ClaudeStatus, StandInClaude};
use code_core::terminal::{Panel, Side};
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use serde_json::{json, Value};
use std::path::PathBuf;

mod walk;

/// Both adapters over their own copy of one project: the GUI in a test window, the TUI drawn to a test terminal.
struct Pair {
    gui: gpui::Entity<ReaderView>,
    visual: VisualTestContext,
    tui: App,
    terminal: ratatui::Terminal<ratatui::backend::TestBackend>,
    roots: [PathBuf; 2],
    _dir: tempfile::TempDir,
}

/// `files` in a project for each adapter, AI Features on, `open` showing.
fn pair(cx: &mut TestAppContext, files: &[(&str, &str)], open: &str) -> Pair {
    let dir = tempfile::tempdir().unwrap();
    let make = |side: &str| -> (Session, PathBuf) {
        let base = dir.path().canonicalize().unwrap().join(side);
        let (root, runtime) = (base.join("project"), base.join("run"));
        for dir in [&root, &runtime] { std::fs::create_dir_all(dir).unwrap(); }
        for (name, text) in files { std::fs::write(root.join(name), text).unwrap(); }
        let mut session = Session::new(config(&base.join("private")));
        session.set_claude_folders(ClaudeFolders { claude: None, runtime });
        let program = base.join("my-claude");
        std::fs::write(&program, "#!/bin/sh\nexec cat\n").unwrap();
        std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        session.set_claude_program(program.clone());
        session.set_pi_program(program);
        session.dispatch(Command::OpenRoot(root.clone()));
        (session, root)
    };
    let ((gs, groot), (ts, troot)) = (make("gui"), make("tui"));
    let gui = cx.new(|cx| ReaderView::new(gs, None, cx));
    let window = code_gui::testing::window(cx, &gui);
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(640.0)));
    let focus = gui.read_with(&visual, |v, _| v.focus_handle());
    visual.update(|w, cx| focus.focus(w, cx));
    let mut tui = App::new(config(&dir.path().join("tui-app")), None);
    tui.session = ts;
    let terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 32)).unwrap();
    let mut p = Pair { gui, visual, tui, terminal, roots: [groot, troot], _dir: dir };
    p.settle("the project", |s| s.state().project().is_some());
    p.open(open);
    p
}

impl Pair {
    /// Works both sessions' completions until `done` holds in both.
    fn settle(&mut self, what: &str, done: impl Fn(&Session) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            self.gui.update(&mut self.visual, |v, cx| v.poll(cx));
            while let Ok(c) = self.tui.session.completions().try_recv() { self.tui.apply(c); }
            if self.gui.read_with(&self.visual, |v, _| done(v.session())) && done(&self.tui.session) { break; }
            assert!(Instant::now() < deadline, "both adapters did not reach {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
        self.draw();
    }

    /// Works both sessions' completions for `ms` milliseconds, for late work that must change nothing.
    fn drain(&mut self, ms: u64) {
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            self.gui.update(&mut self.visual, |v, cx| v.poll(cx));
            while let Ok(c) = self.tui.session.completions().try_recv() { self.tui.apply(c); }
            std::thread::sleep(Duration::from_millis(2));
        }
        self.draw();
    }

    fn draw(&mut self) {
        self.visual.update(|w, cx| { let _ = w.draw(cx); });
        let tui = &mut self.tui;
        self.terminal.draw(|f| tui.draw(f)).unwrap();
    }

    /// A command as the core runs it in both, for setup that is not under test.
    fn dispatch(&mut self, command: Command) {
        let c = command.clone();
        self.gui.update(&mut self.visual, |v, cx| v.dispatch_for_test(c, cx));
        self.tui.dispatch(command);
    }

    fn open(&mut self, name: &str) {
        let [g, t] = self.roots.clone();
        self.gui.update(&mut self.visual, |v, cx| v.dispatch_for_test(Command::Open(g.join(name)), cx));
        self.tui.dispatch(Command::Open(t.join(name)));
        let name = name.to_owned();
        self.settle(&format!("{name} open"), move |s| s.state().loading().is_none() && s.state().current_source().is_some_and(|d| d.source().ends_with(&name)));
    }

    /// The same key in both: `gui` as GPUI names it, `code` and `modifiers` as the terminal sends it.
    fn key(&mut self, gui: &str, code: KeyCode, modifiers: KeyModifiers) {
        self.visual.simulate_keystrokes(gui);
        self.tui.handle(Event::Key(KeyEvent::new(code, modifiers)));
        self.draw();
    }

    /// `id` chosen from each adapter's command menu (F10) with Down and Enter.
    fn command(&mut self, id: CommandId) {
        self.visual.simulate_keystrokes("f10");
        let at = self.gui.read_with(&self.visual, |v, _| v.session().command_menu().iter().position(|a| a.id == id)).unwrap_or_else(|| panic!("no {id:?} in the GUI menu"));
        for _ in 0..at { self.visual.simulate_keystrokes("down"); }
        self.visual.simulate_keystrokes("enter");
        self.tui.handle(Event::Key(KeyEvent::new(KeyCode::F(10), KeyModifiers::NONE)));
        let at = crate::app::tests::action_at(&self.tui, id).unwrap_or_else(|| panic!("no {id:?} in the TUI menu"));
        for _ in 0..at { self.tui.handle(Event::Key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE))); }
        self.tui.handle(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
        self.draw();
    }

    /// A press on the value at a line's end, from 0, in each adapter where it is drawn.
    fn press_value(&mut self, line: usize) {
        self.draw();
        let at = self.gui.read_with(&self.visual, |v, _| v.value_for_test(line)).expect("a value in the window");
        self.visual.simulate_click(at, gpui::Modifiers::default());
        let (at, _) = *self.tui.layout.panes[0].values.iter().find(|(_, l)| *l == line).expect("a value in the terminal");
        for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
            self.tui.handle(Event::Mouse(MouseEvent { kind, column: at.x, row: at.y, modifiers: KeyModifiers::NONE }));
        }
        self.draw();
    }

    /// `id` as a key or a button runs it, where the way through the menu is not under test.
    fn run(&mut self, id: CommandId) {
        let gui = self.gui.clone();
        self.visual.update(|w, cx| gui.update(cx, |v, cx| v.run(id, w, cx)));
        self.tui.run(id);
        self.draw();
    }

    /// Both sessions' view of one thing, with each project's own root written as ROOT.
    fn both<T: std::fmt::Debug + PartialEq>(&self, of: impl Fn(&Session) -> T) -> T {
        let g = self.gui.read_with(&self.visual, |v, _| of(v.session()));
        let t = of(&self.tui.session);
        assert_eq!(g, t, "the GUI and the TUI differ");
        t
    }

    /// Each project's files and their bytes, by path from its root.
    fn files(&self) -> Vec<(String, Vec<u8>)> {
        let list = |root: &Path| {
            let mut out = Vec::new();
            let mut stack = vec![root.to_path_buf()];
            while let Some(dir) = stack.pop() {
                for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                    let path = entry.path();
                    if path.file_name().is_some_and(|n| n == ".git") { continue; }
                    if path.is_dir() { stack.push(path); continue; }
                    out.push((path.strip_prefix(root).unwrap().display().to_string(), std::fs::read(&path).unwrap()));
                }
            }
            out.sort();
            out
        };
        let (g, t) = (list(&self.roots[0]), list(&self.roots[1]));
        assert_eq!(g, t, "both projects hold the same files");
        t
    }
    fn typed(&mut self, text: &str) {
        self.visual.simulate_input(text);
        self.tui.handle(Event::Paste(text.into()));
        self.draw();
    }

    /// A Claude Code in the terminal of each.
    fn connect(&mut self) -> [StandInClaude; 2] {
        let envs = [self.gui.read_with(&self.visual, |v, _| v.session().claude_env_for_test()), self.tui.session.claude_env_for_test()];
        let claudes = envs.map(|env| StandInClaude::start(&env, 7).unwrap());
        self.settle("the connection", |s| s.claude_status() == Some(ClaudeStatus::Ready("Claude")));
        claudes
    }

    /// What each stand-in does while the sessions go on answering; `work` gets the root of its project. Both results with that
    /// written as ROOT.
    fn claudes(&mut self, claudes: &mut [StandInClaude; 2], work: impl Fn(&mut StandInClaude, &Path) -> Value + Sync) -> Value {
        let roots = self.roots.clone();
        let said = std::thread::scope(|threads| {
            let working: Vec<_> = claudes.iter_mut().zip(&roots).map(|(claude, root)| { let work = &work; threads.spawn(move || work(claude, root)) }).collect();
            self.settle("what Claude does", |_| working.iter().all(|w| w.is_finished()));
            working.into_iter().zip(&roots).map(|(w, root)| w.join().unwrap().to_string().replace(root.to_str().unwrap(), "ROOT")).collect::<Vec<_>>()
        });
        assert_eq!(said[0], said[1], "the two heard something else");
        serde_json::from_str(&said[0]).unwrap()
    }

    /// Each Claude draws `canvas`.
    fn shows(&mut self, claudes: &mut [StandInClaude; 2], canvas: &Value) {
        let answer = self.claudes(claudes, |claude, _| { let (said, refused) = claude.show(canvas).unwrap(); json!([said, refused]) });
        assert_eq!(answer[1], false, "{answer}");
    }
}

/// The lit line in the code in front, and the values at the ends of lines.
type EditorMarks = (Option<usize>, Vec<(usize, String)>);

/// What the canvas used last shows and what can be done with it, in the terms both adapters present.
#[derive(Debug, PartialEq)]
struct CanvasShown {
    tabs: Vec<String>,
    /// The tab in front.
    front: String,
    /// `Stop 3 of 4`, and the stop's name.
    at: (String, String),
    /// The switch, which of it shows, and what becomes of each stop.
    states: (Vec<String>, usize, Vec<Change>),
    open: Vec<usize>,
    hidden: usize,
    here: Vec<Here>,
    /// The code behind each stop that has some.
    code: Vec<(usize, u32, Vec<String>)>,
    /// The lines of the values that take several.
    values: Vec<(usize, Vec<String>)>,
    so_far: Vec<(String, String)>,
    /// Why each of its commands is off.
    off: Vec<Option<&'static str>>,
    /// The line pointed at and the values in the file that shows.
    marks: Option<EditorMarks>,
}

fn canvas(s: &Session) -> Option<CanvasShown> {
    use CommandId::*;
    let v = s.state().canvas()?;
    Some(CanvasShown {
        tabs: s.state().tabs().iter().map(|t| t.title()).collect(), front: s.state().active().map(|t| t.title()).unwrap_or_default(),
        at: (v.counted(), v.title(v.at())), states: (v.states(), v.state(), (0..v.rows()).filter_map(|row| v.stop(row)).map(|stop| stop.change).collect()), open: (0..v.rows()).filter(|row| v.is_open(*row)).collect(), hidden: v.hidden(),
        here: (0..v.rows()).filter_map(|row| v.stop(row)).map(|stop| stop.here).collect(),
        code: v.snippets().iter().map(|c| (c.row, c.first, c.lines.clone())).collect(),
        values: v.values().iter().map(|c| (c.row, c.lines.clone())).collect(),
        so_far: v.so_far().into_iter().map(|(name, value)| (name, format!("{value:?}"))).collect(),
        off: [CanvasFirst, CanvasBack, CanvasNext, CanvasLast, CanvasToggleStop, CanvasHideStop, CanvasOnlyLine, CanvasShowAll, CanvasExpandAll, CanvasSwitchState, ShowInFiles, OpenCanvasCode].map(|id| s.disabled(id)).to_vec(),
        marks: s.state().active().filter(|t| !t.is_canvas()).map(|t| { let m = s.state().agent_marks(t.id()); (m.step, m.chips.into_iter().map(|c| (c.line, format!("{}{}", c.lead, c.text))).collect()) }),
    })
}

const VALUE: &str = r#"{"count": 3, "total": 6, "items": [1, 2]}"#;
const IN_FULL: [&str; 5] = ["{", "  \"count\": 3,", "  \"total\": 6,", "  \"items\": [1, 2]", "}"];

/// How an item is added: the quantity and the item meet in the cart, which then knows its total.
fn added(title: &str, last: &str) -> Value {
    json!({"id": "how-add", "canvas": {"shape": "steps", "title": title, "asked": "add", "nodes": [
        {"id": "qty", "title": "params[:qty]", "value": "\"3\"", "text": "The quantity arrives with the request.", "at": {"file": "orders.rb", "lines": [3, 3]}},
        {"id": "item", "title": "item", "value": "nil", "at": {"file": "orders.rb", "lines": [4, 4]}},
        {"id": "add", "title": "Cart#add", "value": VALUE, "from_run": true, "text": "It doubles the count.", "at": {"file": "cart.rb", "lines": [2, 5]}},
        {"id": "done", "kind": "step", "title": last}],
        "edges": [{"from": "qty", "to": "add"}, {"from": "item", "to": "add"}, {"from": "add", "to": "done"}]}})
}

#[gpui::test]
fn a_canvas_is_drawn_opened_hidden_stepped_followed_and_reopened_alike_in_both_adapters(cx: &mut TestAppContext) {
    let mut p = pair(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], "cart.rb");
    p.gui.update(&mut p.visual, |v, _| v.enable_draft_input_for_test());
    p.tui.enable_draft_input_for_test();
    let before = p.files();
    p.settle("the index", |s| s.state().index_coverage().indexed == 2);
    let mut claudes = p.connect();
    assert_eq!(p.both(canvas), None);

    // Drawn while the keys are in the editor, it waits; the command brings it to the front with the keys.
    p.shows(&mut claudes, &added("How an item is added", "The total is known"));
    assert_eq!(p.both(|s| s.state().active().map(|t| t.title())), Some("cart.rb".into()));
    p.command(CommandId::GoToCanvas);
    p.drain(50);
    let drawn = p.both(canvas).expect("a canvas");
    assert_eq!((drawn.tabs, drawn.front, drawn.at), (vec!["cart.rb".to_owned(), "How an item is added".into()], "How an item is added".into(), ("Stop 3 of 4".into(), "Cart#add".into())));
    assert_eq!((drawn.open, drawn.here, drawn.so_far.len()), (vec![2], vec![Here::Same, Here::Same, Here::Same, Here::Nowhere], 3));
    assert_eq!(drawn.code, [(2, 2, ["def add(item, qty)", "  count = qty.to_i", "  @total = count * 2", "end"].map(str::to_owned).to_vec())]);
    assert_eq!(drawn.values, [(2, IN_FULL.map(str::to_owned).to_vec())]);

    // Each key does the same in both: where the user is, what is open, what is hidden.
    for (gui, code, stop, open, hidden) in [("space", KeyCode::Char(' '), 3, vec![], 0), ("space", KeyCode::Char(' '), 3, vec![2], 0), ("home", KeyCode::Home, 1, vec![0, 2], 0), ("down", KeyCode::Down, 2, vec![1, 2], 0),
        ("space", KeyCode::Char(' '), 2, vec![2], 0), ("l", KeyCode::Char('l'), 2, vec![2], 3), ("a", KeyCode::Char('a'), 2, vec![2], 0), ("h", KeyCode::Char('h'), 3, vec![2], 1), ("up", KeyCode::Up, 1, vec![0, 2], 1),
        ("a", KeyCode::Char('a'), 1, vec![0, 2], 0), ("end", KeyCode::End, 4, vec![2, 3], 0), ("down", KeyCode::Down, 4, vec![2, 3], 0), ("up", KeyCode::Up, 3, vec![2], 0)] {
        p.key(gui, code, KeyModifiers::NONE);
        let now = p.both(canvas).unwrap();
        assert_eq!((now.at.0, now.open, now.hidden), (format!("Stop {stop} of 4"), open, hidden), "{gui}");
    }

    // To the code behind the stop, and an edit there; the stop says so.
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the stop's file", |s| s.state().loading().is_none() && s.state().current_source().is_some_and(|d| d.source().ends_with("cart.rb")));
    let followed = p.both(canvas).unwrap();
    assert_eq!((followed.front.as_str(), followed.marks), ("cart.rb", Some((Some(1), vec![(1, format!("in a run: Cart#add = {VALUE}"))]))));
    // All of its value, from the menu and by a press on it, each time closed by Escape.
    for press in [false, true] {
        if press { p.press_value(1); } else { p.command(CommandId::ShowValue); }
        p.settle("the value", |s| s.state().documentation().is_some());
        let told = p.both(|s| s.state().documentation().map(|d| (d.title, d.preview.doc.text.trim_end().to_owned(), d.at.clone()))).unwrap();
        assert_eq!((told.0, told.1), ("Value", format!("In a run, the agent says\nCart#add = {}", IN_FULL.join("\n"))), "pressed: {press}");
        p.key("escape", KeyCode::Esc, KeyModifiers::NONE);
        assert!(p.both(|s| s.state().documentation().is_none()) && p.tui.modal.is_none());
    }
    p.typed("# ");
    let edited = |s: &Session| s.state().canvas().is_some_and(|v| (0..v.rows()).filter_map(|row| v.stop(row)).any(|stop| stop.here == Here::Changed));
    p.settle("the stop to change", edited);
    let changed = p.both(canvas).unwrap();
    assert_eq!((changed.here, changed.marks), (vec![Here::Same, Here::Same, Here::Changed, Here::Nowhere], Some((Some(1), vec![]))), "its value is no longer told in the code");
    p.command(CommandId::Save);
    p.settle("saved", |s| !s.state().tab_dirty(s.state().active().unwrap().id()));
    let saved = p.files();
    assert_ne!(saved, before);

    // Drawn again: in its place, checked against the code as it is now, with what the user did.
    p.shows(&mut claudes, &added("How an item is added now", "The total is kept"));
    p.command(CommandId::GoToCanvas);
    p.drain(50);
    let again = p.both(canvas).unwrap();
    assert_eq!((again.tabs, again.front.as_str(), again.at.0.as_str()), (vec!["cart.rb".to_owned(), "How an item is added now".into()], "How an item is added now", "Stop 3 of 4"));
    assert_eq!((&again.open, again.here), (&vec![2], vec![Here::Same, Here::Same, Here::Same, Here::Nowhere]));
    assert_eq!(again.code.first().and_then(|c| c.2.first()).map(String::as_str), Some("#   def add(item, qty)"));

    // Closed, it opens again as it was left. Another folder has none, nor has this one after it.
    p.command(CommandId::Close);
    assert_eq!(p.both(|s| s.state().tabs().iter().map(|t| t.title()).collect::<Vec<_>>()), ["cart.rb"]);
    p.command(CommandId::GoToCanvas);
    let reopened = p.both(canvas).unwrap();
    assert_eq!((reopened.front, reopened.at, reopened.open, reopened.code), (again.front, again.at, again.open, again.code));
    let [gui, tui] = p.roots.clone();
    let others = [gui.with_file_name("other"), tui.with_file_name("other")];
    for other in &others { std::fs::create_dir_all(other).unwrap(); }
    for [g, t] in [others, [gui, tui]] {
        p.gui.update(&mut p.visual, |v, cx| v.dispatch_for_test(Command::OpenRoot(g), cx));
        p.tui.dispatch(Command::OpenRoot(t));
        assert_eq!(p.both(canvas), None);
    }
    assert_eq!(p.files(), saved, "only the edit changed a file");
}

#[gpui::test]
fn a_map_is_walked_hidden_switched_and_saved_alike_in_both_adapters(cx: &mut TestAppContext) {
    let mut p = pair(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], "cart.rb");
    let before = p.files();
    p.settle("the index", |s| s.state().index_coverage().indexed == 2);
    let mut claudes = p.connect();
    p.shows(&mut claudes, &checkout());
    p.command(CommandId::GoToCanvas);
    p.drain(50);
    let on = |p: &mut Pair| p.both(canvas).unwrap().at;
    let said = |count: &str, title: &str| (count.to_owned(), title.to_owned());
    assert_eq!(on(&mut p), said("Stop 1 of 10", "POST /checkout"));
    // Along the first line to its end, then along the others: side by side in the window, one under the other in the terminal.
    for (n, title) in ["Orders#create", "check the cart", "add up the price", "charge the card", "send the receipt", "save the order", "orders", "Stripe", "Mail server"].iter().enumerate() {
        p.key("down", KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(on(&mut p), said(&format!("Stop {} of 10", n + 2), title));
    }
    p.key("left", KeyCode::Left, KeyModifiers::NONE);
    p.key("h", KeyCode::Char('h'), KeyModifiers::NONE);
    assert_eq!((on(&mut p).1.as_str(), p.both(canvas).unwrap().hidden), ("Mail server", 1));
    p.key("l", KeyCode::Char('l'), KeyModifiers::NONE);
    assert_eq!(p.both(canvas).unwrap().hidden, 8, "its line has two stops");
    p.key("home", KeyCode::Home, KeyModifiers::NONE);
    assert_eq!(on(&mut p).1, "send the receipt");
    p.key("a", KeyCode::Char('a'), KeyModifiers::NONE);
    for _ in 0..2 { p.key("e", KeyCode::Char('e'), KeyModifiers::NONE); p.drain(50); }
    assert_eq!(p.both(canvas).unwrap().open, Vec::<usize>::new());

    p.key("home", KeyCode::Home, KeyModifiers::NONE);
    p.key("down", KeyCode::Down, KeyModifiers::NONE);
    p.key("s", KeyCode::Char('s'), KeyModifiers::NONE);
    p.drain(50);
    let after = p.both(canvas).unwrap();
    assert_eq!((after.states.1, after.at, after.code.len()), (1, said("Stop 2 of 11", "Orders#create"), 2), "its lines and the new ones");
    p.command(CommandId::CanvasLast);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(on(&mut p).1, "Mail server", "it has no code to go to");
    assert_eq!(p.files(), before);

    p.command(CommandId::SaveAs);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the file", |s| s.state().notices().iter().any(|m| m.starts_with("Saved the canvas as splitting-orders-create.canvas.json")));
    let files = p.files();
    let saved = String::from_utf8(files.iter().find(|f| f.0 == "splitting-orders-create.canvas.json").unwrap().1.clone()).unwrap();
    for part in ["\"map\"", "\"Receipt\"", "check the cart", "Pricing.quote"] { assert!(saved.contains(part), "{part} in {saved}"); }
}

#[gpui::test]
fn a_plan_is_shown_switched_and_saved_alike_in_both_adapters(cx: &mut TestAppContext) {
    let mut p = pair(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], "cart.rb");
    let before = p.files();
    p.settle("the index", |s| s.state().index_coverage().indexed == 2);
    let mut claudes = p.connect();
    p.shows(&mut claudes, &split());
    p.command(CommandId::GoToCanvas);
    p.drain(50);
    let now = p.both(canvas).unwrap();
    assert_eq!(now.states, (vec!["Now".into(), "After".into()], 0, vec![Change::Same, Change::Same, Change::Leaves]));
    p.key("down", KeyCode::Down, KeyModifiers::NONE);
    p.key("s", KeyCode::Char('s'), KeyModifiers::NONE);
    p.drain(50);
    let after = p.both(canvas).unwrap();
    assert_eq!((after.states.1, after.states.2.clone(), after.at.1.as_str()), (1, vec![Change::Same, Change::Changes, Change::New], "Cart#add"));
    assert_eq!(after.code.iter().map(|c| (c.0, c.1, c.2.len())).collect::<Vec<_>>(), [(1, 2, 4), (1, 1, 3)], "its lines and the new ones");
    assert!(after.off.contains(&Some("The planned code is in no file yet")));
    p.key("down", KeyCode::Down, KeyModifiers::NONE);
    assert!(p.both(canvas).unwrap().off.contains(&Some("This code is not written yet")));
    p.command(CommandId::CanvasSwitchState);
    p.command(CommandId::CanvasSwitchState);
    assert_eq!(p.both(canvas).unwrap().at.1, "Cart#price", "a look at the other state changes nothing");
    assert_eq!(p.files(), before);

    // The file has both states, and opens on the code as it is.
    p.command(CommandId::SaveAs);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the file", |s| s.state().notices().iter().any(|m| m.starts_with("Saved the canvas as split-cart-add.canvas.json")));
    let files = p.files();
    let saved = String::from_utf8(files.iter().find(|f| f.0 == "split-cart-add.canvas.json").unwrap().1.clone()).unwrap();
    for part in ["\"states\"", "@total", "Cart#price", "price(qty.to_i)"] { assert!(saved.contains(part), "{part} in {saved}"); }
    let [gui, tui] = p.roots.clone();
    p.gui.update(&mut p.visual, |v, cx| v.dispatch_for_test(Command::Open(gui.join("split-cart-add.canvas.json")), cx));
    p.tui.dispatch(Command::Open(tui.join("split-cart-add.canvas.json")));
    p.settle("the canvas of the file", |s| s.state().canvas().is_some_and(|v| v.state() == 0));
    assert_eq!(p.both(canvas).unwrap().states, now.states);
}

#[gpui::test]
fn a_canvas_is_saved_opened_and_followed_alike_in_both_adapters(cx: &mut TestAppContext) {
    let mut p = pair(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], "cart.rb");
    p.settle("the index", |s| s.state().index_coverage().indexed == 2);
    let mut claudes = p.connect();
    p.shows(&mut claudes, &added("How an item is added", "The total is known"));
    p.command(CommandId::GoToCanvas);
    p.command(CommandId::SaveAs);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the file", |s| s.state().notices().iter().any(|m| m == "Saved the canvas as how-an-item-is-added.canvas.json, without 1 value from a run"));
    let name = "how-an-item-is-added.canvas.json";
    let files = p.files();
    assert_eq!(files.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["cart.rb", name, "orders.rb"]);

    let drawn = p.both(canvas).unwrap();
    let open = |p: &mut Pair, name: &str| {
        let [gui, tui] = p.roots.clone();
        p.gui.update(&mut p.visual, |v, cx| v.dispatch_for_test(Command::Open(gui.join(name)), cx));
        p.tui.dispatch(Command::Open(tui.join(name)));
    };
    open(&mut p, name);
    p.settle("the canvas of the file", |s| s.state().canvas_in(0).is_some_and(|c| c.file));
    p.drain(50);
    let read = p.both(canvas).unwrap();
    assert_eq!((read.tabs.len(), &read.front, &read.here, &read.code), (3, &drawn.front, &drawn.here, &drawn.code));
    for root in p.roots.clone() { let text = std::fs::read_to_string(root.join(name)).unwrap(); std::fs::write(root.join(name), text.replace("How an item is added", "As written since")).unwrap(); }
    p.settle("its new title", |s| s.state().active().is_some_and(|t| t.title() == "As written since"));
    p.command(CommandId::ShowInSource);
    p.settle("its text", |s| s.state().active().is_some_and(|t| t.title() == name) && s.state().current_source().is_some());
    p.command(CommandId::ShowAsCanvas);
    p.settle("the canvas", |s| s.state().canvas_in(0).is_some());
    p.both(canvas);

    // One that Lenz cannot show is a text, with the same reason.
    for root in &p.roots { std::fs::write(root.join("broken.canvas.json"), "{}").unwrap(); }
    open(&mut p, "broken.canvas.json");
    p.settle("its text", |s| s.state().active().is_some_and(|t| t.title() == "broken.canvas.json") && s.state().current_source().is_some());
    assert!(p.both(|s| s.state().notices()).iter().any(|n| n.starts_with("broken.canvas.json is not a canvas Lenz can show: ")));
}

/// What of AI each adapter's session offers and shows.
#[derive(Debug, PartialEq)]
struct AiShown { on: bool, commands: Vec<CommandId>, status: Option<ClaudeStatus>, canvases: usize }

fn ai(s: &Session) -> AiShown {
    AiShown { on: s.state().ai_on(), commands: s.command_menu().iter().map(|a| a.id).filter(|id| id.is_ai()).collect(), status: s.claude_status(), canvases: s.state().tabs().iter().filter(|t| t.is_canvas()).count() }
}

#[gpui::test]
fn ai_features_turned_off_and_on_from_the_menu_alike_in_both_adapters(cx: &mut TestAppContext) {
    let mut p = pair(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], "cart.rb");
    let before = p.files();
    let mut claudes = p.connect();
    p.shows(&mut claudes, &added("How an item is added", "The total is known"));
    p.command(CommandId::GoToCanvas);
    let on = p.both(ai);
    assert_eq!((on.on, on.status, on.canvases), (true, Some(ClaudeStatus::Ready("Claude")), 1));
    assert!([CommandId::StartClaudeCode, CommandId::AskClaudeAboutThis, CommandId::ShowInFiles].iter().all(|id| on.commands.contains(id)), "{:?}", on.commands);

    // Off: the canvas goes, every command but the setting itself, the item, and the connection.
    p.command(CommandId::AiFeatures);
    let off = p.both(ai);
    assert_eq!((off.on, off.status, off.canvases), (false, None, 0));
    assert!(off.commands.is_empty() && p.both(|s| s.command_menu().iter().any(|a| a.id == CommandId::AiFeatures)), "{:?}", off.commands);
    assert_eq!(p.claudes(&mut claudes, |claude, _| json!(claude.show(&added("Again", "Again")).is_ok_and(|(_, refused)| !refused))), false);

    p.command(CommandId::AiFeatures);
    let again = p.both(ai);
    assert_eq!((again.on, again.status, again.canvases, again.commands), (true, Some(ClaudeStatus::NotConnected), 0, on.commands));
    assert_eq!(p.files(), before, "no file changed");
}

/// Both panels of terminals, in the terms both adapters present.
#[derive(Debug, PartialEq)]
struct Panels { shown: [bool; 2], tabs: [Vec<String>; 2], front: [Option<String>; 2], keys: Option<Panel> }

fn panels(s: &Session) -> Panels {
    let t = s.state().terminal();
    // The shells and the agents (programs Lenz runs have the Run panel, apart).
    const PANELS: [Panel; 2] = [Panel::Shells, Panel::Agents];
    let front = PANELS.map(|p| t.view(p).active().map(|t| t.label().to_owned()));
    Panels { shown: PANELS.map(|p| t.view(p).shown()), tabs: PANELS.map(|p| t.view(p).tabs().map(|t| t.label().to_owned()).collect()), front, keys: t.focused().then(|| t.panel()) }
}

#[gpui::test]
fn agents_run_in_a_panel_of_their_own_alike_in_both_adapters(cx: &mut TestAppContext) {
    let mut p = pair(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], "cart.rb");
    let before = p.files();
    let panels = |p: &Pair| p.both(panels);
    let shown = |p: &Pair| (panels(p).shown, panels(p).keys);

    p.command(CommandId::ShowAgentPanel);
    assert_eq!(shown(&p), ([false, true], None));
    p.command(CommandId::StartClaudeCode);
    p.run(CommandId::StartClaudeCode);
    p.run(CommandId::NewTerminal);
    p.settle("three programs", |s| s.state().terminal().tabs().len() == 3 && s.state().terminal().tabs().iter().all(|t| t.running()));
    let all = panels(&p);
    assert_eq!(all.tabs, [vec!["Terminal 1".to_owned()], vec!["Claude Code".to_owned(), "Claude Code 2".to_owned()]]);
    assert_eq!((all.shown, all.keys), ([true, true], Some(Panel::Shells)));

    // Next and Close are about the panel with the keys.
    p.command(CommandId::FocusAgent);
    assert_eq!(panels(&p).keys, Some(Panel::Agents));
    p.run(CommandId::NextTerminal);
    assert_eq!(panels(&p).front, [Some("Terminal 1".into()), Some("Claude Code".into())]);
    p.run(CommandId::CloseTerminal);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(panels(&p).tabs[1], ["Claude Code 2"]);

    // Start Agent… offers the same two in both.
    p.run(CommandId::StartAgent);
    p.key("down", KeyCode::Down, KeyModifiers::NONE);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("pi", |s| s.state().terminal().tabs().iter().all(|t| t.running()));
    assert_eq!((&panels(&p).tabs[1], panels(&p).front[1].as_deref()), (&vec!["Claude Code 2".to_owned(), "pi".to_owned()], Some("pi")));
    p.run(CommandId::StartClaudeCode);
    p.settle("Claude Code", |s| s.state().terminal().tabs().iter().all(|t| t.running()));
    assert_eq!(panels(&p).tabs[1], ["Claude Code 2", "pi", "Claude Code"]);
    for _ in 0..2 { p.run(CommandId::CloseTerminal); p.key("enter", KeyCode::Enter, KeyModifiers::NONE); }
    assert_eq!(panels(&p).tabs[1], ["Claude Code 2"]);

    p.run(CommandId::ShowTerminal);
    assert_eq!(shown(&p), ([true, true], Some(Panel::Shells)), "it was there: the first press goes to it");
    p.run(CommandId::ShowTerminal);
    assert_eq!(shown(&p).0, [false, true]);

    // AI Features off takes the panel, not the program that runs in it.
    p.run(CommandId::AiFeatures);
    let off = panels(&p);
    assert_eq!((off.shown, &off.tabs[0], off.tabs[1].len()), ([true, false], &vec!["Claude Code 2".to_owned(), "Terminal 1".to_owned()], 0));
    p.run(CommandId::AiFeatures);
    assert_eq!(panels(&p), off);
    assert_eq!(p.files(), before, "no file changed");
}

/// The agents' panel moved and dragged in both: the same side and the same columns, with the agent still typed to there.
#[gpui::test]
fn the_agent_panel_moves_and_drags_alike_in_both_adapters(cx: &mut TestAppContext) {
    let mut p = pair(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], "cart.rb");
    let before = p.files();
    p.command(CommandId::StartClaudeCode);
    // As many columns in the window as in the terminal.
    let char_w = p.gui.read_with(&p.visual, |v, _| v.agent_panel_for_test().unwrap().1);
    p.visual.simulate_resize(gpui::size(gpui::px(120.0 * char_w + 1.0), gpui::px(640.0)));
    p.draw();
    let dock = |p: &Pair| p.both(|s| s.state().agent_dock());
    let says = |text: &'static str| move |s: &Session| s.state().terminal().view(Panel::Agents).active().and_then(|t| t.frame()).is_some_and(|f| f.cells.iter().map(|c| c.text.as_str()).collect::<String>().contains(text));
    assert_eq!(dock(&p), Some((Side::Right, 40)));
    p.settle("Claude Code", |s| s.state().terminal().view(Panel::Agents).active().is_some_and(|t| t.frame().is_some()));

    // Its edge dragged `by` columns; every panel starts where it is painted.
    let drag = |p: &mut Pair, by: i16| {
        let (b, char_w) = p.gui.read_with(&p.visual, |v, _| v.agent_panel_for_test().unwrap());
        let (area, left) = (p.tui.layout.agents.area, f32::from(b.left()) <= 0.0);
        assert_eq!(left, area.x == 0);
        let from = gpui::point(if left { b.right() - gpui::px(2.0) } else { b.left() + gpui::px(2.0) }, gpui::px(300.0));
        let to = from + gpui::point(gpui::px(f32::from(by) * char_w), gpui::px(0.0));
        p.visual.simulate_mouse_down(from, gpui::MouseButton::Left, Default::default());
        p.visual.simulate_mouse_move(to, gpui::MouseButton::Left, Default::default());
        p.visual.simulate_mouse_up(to, gpui::MouseButton::Left, Default::default());
        let x = if left { area.right() } else { area.x - 1 };
        for (kind, column) in [(MouseEventKind::Down(MouseButton::Left), x), (MouseEventKind::Drag(MouseButton::Left), x.saturating_add_signed(by)), (MouseEventKind::Up(MouseButton::Left), x.saturating_add_signed(by))] {
            p.tui.handle(Event::Mouse(MouseEvent { kind, column, row: 15, modifiers: KeyModifiers::NONE }));
        }
        p.draw();
    };
    drag(&mut p, -8);
    assert_eq!(dock(&p), Some((Side::Right, 48)));

    // Left from the button's own menu, and further there.
    p.run(CommandId::MoveAgentPanel);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(dock(&p), Some((Side::Left, 48)));
    drag(&mut p, 6);
    assert_eq!(dock(&p), Some((Side::Left, 54)));
    p.command(CommandId::NarrowAgentPanel);
    assert_eq!(dock(&p), Some((Side::Left, 50)));
    p.run(CommandId::FocusAgent);
    p.typed("hello");
    p.settle("the agent's answer", says("hello"));

    // Closed and opened again it stands where it stood; at the bottom it has no side.
    p.run(CommandId::ShowAgentPanel);
    assert_eq!(dock(&p), None);
    p.run(CommandId::ShowAgentPanel);
    assert_eq!(dock(&p), Some((Side::Left, 50)));
    p.command(CommandId::AgentPanelBottom);
    assert_eq!((dock(&p), p.both(|s| s.state().layout().agent_side)), (None, Some(Side::Bottom)));
    p.command(CommandId::AgentPanelRight);
    assert_eq!(dock(&p), Some((Side::Right, 50)));
    assert_eq!(p.files(), before, "no file changed");
}

/// Sixteen canvases drawn, drawn again, walked, hidden, shown in windows of many sizes and closed, over and over in both apps at
/// once. Memory is sampled after a cycle, when no tab shows one, and must settle; both apps hold the same state throughout. Run
/// it in release, alone:
/// `cargo test --release -p code-tui --features gui-test --lib canvases_stress -- --ignored --nocapture`.
#[gpui::test]
#[ignore = "release-mode stress probe of ten minutes; LENZ_CANVAS_STRESS_SECONDS sets another length"]
fn canvases_stress(cx: &mut TestAppContext) {
    let seconds = std::env::var("LENZ_CANVAS_STRESS_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(600);
    let rss_mib = || std::fs::read_to_string("/proc/self/status").ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("VmRSS:"))?.split_whitespace().next()?.parse::<f64>().ok()).map(|kib| kib / 1024.0);
    let mut p = pair(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], "cart.rb");
    let before = p.files();
    p.settle("the index", |s| s.state().index_coverage().indexed == 2);
    let mut claudes = p.connect();
    let (started, mut cycles, mut samples) = (Instant::now(), 0usize, vec![(0, 0.0, rss_mib())]);
    while started.elapsed() < Duration::from_secs(seconds) {
        for (turn, title) in ["How it runs", "How it runs now"].into_iter().enumerate() {
            for n in 0..16 { let stops = 3 + (cycles * 7 + n * 5 + turn) % 40; p.shows(&mut claudes, &canvas_demo::canvas(&format!("c{n}"), &format!("{title} {n}"), stops, stops * 2)); }
        }
        for n in 0..16 {
            p.dispatch(Command::ShowCanvas(CanvasId(format!("c{n}"))));
            let (w, h) = [(1440, 900), (900, 500), (520, 380), (240, 200)][(cycles + n) % 4];
            p.visual.simulate_resize(gpui::size(gpui::px(w as f32), gpui::px(h as f32)));
            p.terminal.backend_mut().resize(w / 8, h / 16);
            for command in [CanvasCommand::Step(Step::First), CanvasCommand::Step(Step::Next), CanvasCommand::Toggle, CanvasCommand::Hide, CanvasCommand::OnlyLine, CanvasCommand::ShowAll, CanvasCommand::ExpandAll, CanvasCommand::ExpandAll, CanvasCommand::Step(Step::Last)] {
                p.dispatch(Command::Canvas(command));
                p.draw();
            }
            assert!(p.both(canvas).is_some_and(|c| c.front == format!("How it runs now {n}")));
            let tab = p.both(|s| s.state().active().map(|t| t.id())).unwrap();
            p.dispatch(Command::CloseTab(tab));
        }
        p.draw();
        assert_eq!(p.both(|s| s.state().tabs().iter().filter(|t| t.is_canvas()).count()), 0);
        cycles += 1;
        if started.elapsed().as_secs_f64() >= samples.len() as f64 * seconds as f64 / 60.0 { samples.push((cycles, started.elapsed().as_secs_f64(), rss_mib())); }
    }
    assert_eq!(p.files(), before, "no file changed");
    println!("{}", json!({"schema": 3, "probe": "canvases_stress", "seconds": started.elapsed().as_secs_f64(), "cycles": cycles, "canvases_drawn": cycles * 32,
        "samples": samples.iter().map(|(cycle, seconds, rss)| json!({"cycle": cycle, "seconds": seconds, "rss_mib": rss})).collect::<Vec<_>>(), "memory_kind": "Linux VmRSS of one process with both apps"}));
}
