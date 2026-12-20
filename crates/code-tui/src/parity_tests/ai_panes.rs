//! Lineage, Sketch, Recording and the chat replayed with the same keys, clicks and command-menu choices in both
//! adapters: after each input both sessions hold the same semantic state (status, step, selection, view, the open
//! file, value chips, fades, dialogs, the conversation and its references), and both projects end with the same files. Scripted Agents answer; a Recording's shell driver
//! really runs.
use super::*;
use code_core::agent::lineage::Status;
use code_core::agent::recording::{Driver, Recipe};
use code_core::session::lineage_demo::{answer, CART, LOCAL, ORDERS};
use code_core::session::{AgentsPaths, ScriptedAgent, TestAgentsHost};
use lenz_content::goto::LineColumn;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

#[cfg(unix)]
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

/// Each side's Agents: one scripted Agent per adapter, so both hear the same questions.
struct Agents { lineage: [Arc<ScriptedAgent>; 2], sketch: [Arc<ScriptedAgent>; 2], chat: [Arc<ScriptedAgent>; 2] }

fn git(root: &Path, args: &[&str]) {
    let out = std::process::Command::new("git").current_dir(root).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// `files` in a project for each adapter (a Git repository when `repo`), a local Agent configured, `lineage` and
/// `sketch` answering, `recipe` for Recordings, `open` showing.
fn pair(cx: &mut TestAppContext, files: &[(&str, &str)], lineage: &[String], sketch: &[String], recipe: Option<Recipe>, open: &str) -> (Pair, Agents) {
    pair_with(cx, files, lineage, sketch, &[], recipe, open)
}

/// As [`pair`], with `chat` answering the chat's questions.
fn pair_with(cx: &mut TestAppContext, files: &[(&str, &str)], lineage: &[String], sketch: &[String], chat: &[String], recipe: Option<Recipe>, open: &str) -> (Pair, Agents) {
    pair_for(cx, files, lineage, sketch, chat, recipe, open, |_, _| ())
}

/// As [`pair_with`]; `more` sets up each session in its own folder before the project opens.
#[allow(clippy::too_many_arguments)]
fn pair_for(cx: &mut TestAppContext, files: &[(&str, &str)], lineage: &[String], sketch: &[String], chat: &[String], recipe: Option<Recipe>, open: &str, more: impl Fn(&mut Session, &Path)) -> (Pair, Agents) {
    let dir = tempfile::tempdir().unwrap();
    let scripted = |answers: &[String]| Arc::new(ScriptedAgent { answers: answers.to_vec(), ..Default::default() });
    let agents = Agents { lineage: [scripted(lineage), scripted(lineage)], sketch: [scripted(sketch), scripted(sketch)], chat: [scripted(chat), scripted(chat)] };
    let make = |side: usize| -> (Session, PathBuf) {
        let base = dir.path().join(["gui", "tui"][side]);
        let root = base.join("project");
        std::fs::create_dir_all(&root).unwrap();
        for (name, text) in files {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        if recipe.is_some() {
            git(&root, &["init", "-q"]);
            git(&root, &["-c", "user.name=t", "-c", "user.email=t@example.com", "add", "."]);
            git(&root, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "demo"]);
        }
        let paths = AgentsPaths { agents: base.join("config/lenz/agents.toml"), secrets: base.join("config/lenz/secrets.toml") };
        std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
        std::fs::write(&paths.agents, LOCAL).unwrap();
        let mut session = Session::new(config(&base.join("private")));
        session.set_agents_env(paths, Arc::new(TestAgentsHost::default()));
        session.set_lineage_env(agents.lineage[side].clone(), None);
        session.set_sketch_env(agents.sketch[side].clone(), None);
        session.set_chat_env(agents.chat[side].clone());
        if let Some(recipe) = recipe { session.set_recording_env(agents.lineage[side].clone(), vec![recipe]); }
        more(&mut session, &base);
        session.dispatch(Command::OpenRoot(root.clone()));
        (session, root)
    };
    let ((gs, groot), (ts, troot)) = (make(0), make(1));
    let gui = cx.new(|cx| ReaderView::new(gs, None, cx));
    let window = cx.update(|cx| cx.open_window(Default::default(), |_, _| gui.clone())).unwrap();
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(640.0)));
    let focus = gui.read_with(&visual, |v, _| v.focus_handle());
    visual.update(|w, cx| focus.focus(w, cx));
    let mut tui = App::new(config(&dir.path().join("tui-app")), None);
    tui.session = ts;
    let terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 32)).unwrap();
    let mut p = Pair { gui, visual, tui, terminal, roots: [groot, troot], _dir: dir };
    p.settle("the project", |s| s.state().project().is_some());
    if recipe.is_some() {
        p.dispatch(Command::SetProjectToolsTrusted(true));
        p.settle("trust", |s| s.disabled(CommandId::UntrustProjectTools).is_none());
    }
    p.open(open);
    (p, agents)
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
        let at = self.tui.choices().iter().position(|c| matches!(c.target, crate::app::ChoiceTarget::Action(x) if x == id)).unwrap_or_else(|| panic!("no {id:?} in the TUI menu"));
        for _ in 0..at { self.tui.handle(Event::Key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE))); }
        self.tui.handle(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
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
}

/// What a Lineage shows, in the terms both adapters present.
#[derive(Debug, PartialEq)]
struct LineageShown {
    title: String,
    status: Status,
    graph: bool,
    selected: Option<usize>,
    /// Its canvas: which stop of how many, the open ones and how many are hidden.
    canvas: Option<(String, Vec<usize>, usize)>,
    /// Where the code around the step is, and the value chips in the open files.
    code: Option<String>,
    chips: Vec<(u32, String)>,
    /// Whether its tab is the active one.
    active: bool,
    /// The values so far.
    known: Vec<String>,
}

fn lineage(s: &Session) -> Option<LineageShown> {
    let v = s.state().lineage()?;
    Some(LineageShown {
        title: v.title(), status: v.status.clone(), graph: v.graph.is_some(), selected: v.selected(),
        canvas: v.canvas.as_ref().map(|c| (c.counted(), (0..c.rows()).filter(|row| c.is_open(*row)).collect(), c.hidden())),
        code: v.pointer().map(|(file, line)| format!("{file}:{line}")), active: s.state().result_active(),
        chips: s.state().tabs().iter().flat_map(|t| s.state().lineage_chips(t.id())).map(|c| (c.line, c.text)).collect(),
        known: v.canvas.as_ref().map_or_else(Vec::new, |c| c.so_far().into_iter().map(|(name, value)| format!("{name} {value:?}")).collect()),
    })
}

fn file(s: &Session) -> Option<String> { s.state().current_source().and_then(|d| d.source().file_name().map(|n| n.to_string_lossy().into_owned())) }

#[gpui::test]
fn lineage_asks_steps_cancels_and_resets_alike_in_both_adapters(cx: &mut TestAppContext) {
    let (mut p, agents) = pair(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], &[answer()], &[], None, "cart.rb");
    let before = p.files();
    // What Lenz confirms of an answer depends on the symbol index: asked before it is complete, less is Verified.
    p.settle("the index", |s| s.state().index_coverage().indexed == 2);
    p.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));

    // Asked while the Agent holds; another file opened mid-run; Cancel from the menu; the late answer is dropped.
    for a in &agents.lineage { a.hold.store(true, Ordering::Relaxed); }
    p.command(CommandId::LineageCameFrom);
    p.settle("asking", |s| s.state().lineage().is_some_and(|v| matches!(v.status, Status::Asking { .. })));
    let asking = p.both(lineage).expect("a Lineage");
    assert_eq!((asking.title.as_str(), asking.graph), ("Where did count come from?", false));
    p.open("orders.rb");
    assert_eq!(p.both(|s| lineage(s).map(|l| l.status)), Some(asking.status.clone()), "switching files keeps the question running");
    p.command(CommandId::CancelLineage);
    assert_eq!(p.both(|s| lineage(s).map(|l| l.status)), Some(Status::Cancelled));
    for a in &agents.lineage { a.hold.store(false, Ordering::Relaxed); }
    p.drain(300);
    assert_eq!(p.both(|s| lineage(s).map(|l| (l.status, l.graph))), Some((Status::Cancelled, false)));

    // Asked again from cart.rb: a fresh question, the asked value selected and narrated.
    p.open("cart.rb");
    p.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    p.command(CommandId::LineageCameFrom);
    p.settle("the answer", |s| s.state().lineage().is_some_and(|v| v.status == Status::Done));
    let shown = p.both(lineage).expect("a Lineage");
    assert_eq!((shown.selected, shown.graph), (Some(3), true));
    assert_eq!((shown.canvas, shown.known.len()), (Some(("Stop 4 of 4".into(), vec![3], 0)), 2), "{:?}", shown.known);
    assert_eq!(shown.chips.len(), 3, "{:?}", shown.chips);

    // Stepped, closed, hidden and shown again by the same keys: each stop has its code in both.
    for (gui, code, step, open, hidden) in [("home", KeyCode::Home, 0, vec![0], 0), ("down", KeyCode::Down, 1, vec![1], 0), ("end", KeyCode::End, 3, vec![3], 0), ("up", KeyCode::Up, 2, vec![2], 0),
        ("left", KeyCode::Left, 1, vec![1], 0), ("right", KeyCode::Right, 2, vec![2], 0), ("h", KeyCode::Char('h'), 3, vec![3], 1), ("a", KeyCode::Char('a'), 3, vec![3], 0),
        ("home", KeyCode::Home, 0, vec![0], 0), ("space", KeyCode::Char(' '), 0, vec![], 0), ("space", KeyCode::Char(' '), 0, vec![0], 0)] {
        p.key(gui, code, KeyModifiers::NONE);
        p.settle("the step's file", |s| s.state().loading().is_none());
        let now = p.both(lineage).expect("a Lineage");
        assert_eq!((now.selected, now.canvas), (Some(step), Some((format!("Stop {} of 4", step + 1), open, hidden))), "{gui}");
        assert_eq!((now.active, now.code.as_deref()), (true, Some(["orders.rb:3", "cart.rb:2", "cart.rb:3", "cart.rb:4"][step])), "{gui}");
    }
    // Enter opens the step's code in both, and the command goes back to the Lineage.
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the step's file", |s| s.state().loading().is_none() && s.state().current_source().is_some());
    assert_eq!(p.both(file).as_deref(), Some("orders.rb"));
    p.command(CommandId::FocusAgentPanel);
    assert!(p.both(lineage).is_some_and(|l| l.active));
    // Typing goes into no document in either, and Escape keeps the tab; closing it ends the Lineage and its chips.
    p.key("x", KeyCode::Char('x'), KeyModifiers::NONE);
    p.key("escape", KeyCode::Esc, KeyModifiers::NONE);
    assert!(p.both(lineage).is_some_and(|l| l.active));
    p.command(CommandId::Close);
    p.settle("the file behind it", |s| s.state().loading().is_none());
    assert_eq!(p.both(lineage), None);
    assert!(p.both(|s| s.state().active().map(|t| s.state().agent_marks(t.id()).is_empty())) == Some(true));
    p.both(file);

    // A narrowed question from the menu, back on the asked line.
    p.open("cart.rb");
    p.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    p.command(CommandId::LineageWhyNil);
    p.settle("the narrowed answer", |s| s.state().lineage().is_some_and(|v| !v.status.running()));
    let narrowed = p.both(lineage).expect("a Lineage");
    assert_eq!((narrowed.title.as_str(), narrowed.status), ("Where did count come from? (why can this be nil?)", Status::Done));
    p.command(CommandId::Close);
    assert_eq!(p.both(lineage), None);
    assert_eq!(p.files(), before, "no file changed");
    assert_eq!(agents.lineage[0].asked.lock().unwrap().len(), agents.lineage[1].asked.lock().unwrap().len());
}

/// What the Case picker and a Sketch show, in the terms both adapters present: the panel's chips and the one the keys
/// are on, and the original's lines with their fades and lights.
#[derive(Debug, PartialEq)]
struct SketchShown {
    picker: Option<(String, Vec<String>, usize, String, bool)>,
    title: Option<String>,
    strip: Option<(code_core::agent::sketch::Strip, Option<usize>)>,
    original: Option<Vec<code_core::agent::sketch::OriginalLine>>,
    runs: Vec<(String, String)>,
    selected: Option<(usize, usize)>,
    compared: bool,
    fades: Vec<usize>,
    file: Option<String>,
}

fn sketch(s: &Session) -> SketchShown {
    let state = s.state();
    SketchShown {
        picker: state.case_picker().map(|p| (p.title(), p.rows(), p.selected, p.typed.clone(), p.loading)),
        title: state.sketch().map(|v| v.title()),
        strip: state.sketch().map(|v| (v.strip(), v.chip)),
        original: state.sketch_original(0, 99),
        runs: state.sketch().map(|v| v.runs.iter().map(|r| (format!("{} = {}", r.case.subject, r.case.value), format!("{:?}", r.status))).collect()).unwrap_or_default(),
        selected: state.sketch().and_then(|v| v.selected),
        compared: state.sketch().is_some_and(|v| v.comparison.is_some()),
        fades: state.tabs().iter().flat_map(|t| state.sketch_fades(t.id())).map(|(line, _)| line).collect(),
        file: file(s),
    }
}

/// What of AI each adapter's session offers and shows.
#[derive(Debug, PartialEq)]
struct AiShown { on: bool, setting: Option<&'static str>, commands: Vec<CommandId>, status: Option<String>, sketch: SketchShown, lineage: bool, dialog: bool }

fn ai(s: &Session) -> AiShown {
    let menu = s.command_menu();
    AiShown {
        on: s.state().ai_on(),
        setting: menu.iter().find(|a| a.id == CommandId::AiFeatures).map(|a| a.label),
        commands: menu.iter().map(|a| a.id).filter(|id| id.is_ai()).collect(),
        status: s.agent_status().map(|(label, _)| label),
        sketch: sketch(s), lineage: s.state().lineage().is_some(), dialog: s.state().agents().is_some(),
    }
}

#[gpui::test]
fn ai_features_turned_off_and_on_from_the_menu_alike_in_both_adapters(cx: &mut TestAppContext) {
    use code_core::session::sketch_demo::{express, ORDERS, SHIPPING};
    let (mut p, _agents) = pair(cx, &[("shipping.rb", SHIPPING), ("orders.rb", ORDERS)], &[], &[express()], None, "shipping.rb");
    let before = p.files();
    p.dispatch(Command::GoToLine(LineColumn { line: 3, column: Some(5) }));
    p.settle("Sketch for Case… enabled", |s| s.disabled(CommandId::SketchCase).is_none());
    p.command(CommandId::SketchCase);
    p.settle("the Cases", cases_read);
    p.key("right", KeyCode::Right, KeyModifiers::NONE);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the Sketch", |s| s.state().sketch().and_then(|v| v.runs.first()).is_some_and(|r| r.status == code_core::agent::sketch::Status::Done));
    let on = p.both(ai);
    assert!(on.on && on.commands.contains(&CommandId::SketchCase) && on.status.is_some() && !on.sketch.fades.is_empty(), "{on:?}");

    // Off from each command menu: the Sketch, its fades, the status bar's Agent and every AI command go in both.
    p.key("f10", KeyCode::F(10), KeyModifiers::NONE);
    p.key("escape", KeyCode::Esc, KeyModifiers::NONE);
    p.command(CommandId::AiFeatures);
    p.settle("the file behind the Sketch", |s| s.state().loading().is_none() && s.state().current_source().is_some());
    let off = p.both(ai);
    assert_eq!((off.on, off.commands.len(), &off.status, off.sketch.title.as_deref(), off.sketch.fades.len(), off.lineage, off.dialog), (false, 0, &None, None, 0, false, false), "{off:?}");
    assert_eq!(off.setting, Some("AI Features"));
    p.drain(200);
    assert_eq!(p.both(ai), off, "nothing late brings AI back");

    // On again: the commands return and nothing reopens by itself.
    p.command(CommandId::AiFeatures);
    let again = p.both(ai);
    assert!(again.on && again.commands == on.commands && again.sketch.title.is_none() && again.status.is_none(), "{again:?}");
    assert_eq!(p.files(), before);
}

fn cases_read(s: &Session) -> bool { s.state().sketch().is_some_and(|v| !v.cases.loading) }

/// The strip's chips as they read.
fn chips(shown: &SketchShown) -> Vec<String> { shown.strip.iter().flat_map(|(strip, _)| &strip.chips).map(|c| c.text()).collect() }

#[gpui::test]
fn sketch_two_cases_and_compare_alike_in_both_adapters(cx: &mut TestAppContext) {
    use code_core::session::sketch_demo::{express, pickup, ORDERS, SHIPPING};
    let done = |run: usize| move |s: &Session| s.state().sketch().and_then(|v| v.runs.get(run)).is_some_and(|r| r.status == code_core::agent::sketch::Status::Done);
    let (mut p, agents) = pair(cx, &[("shipping.rb", SHIPPING), ("orders.rb", ORDERS)], &[], &[express(), pickup()], None, "shipping.rb");
    let before = p.files();
    p.dispatch(Command::GoToLine(LineColumn { line: 3, column: Some(5) }));
    p.settle("Sketch for Case… enabled", |s| s.disabled(CommandId::SketchCase).is_none());

    // Sketch for Case… from the menu opens the panel; its Other… chip by keys, a pasted Case, Enter.
    p.command(CommandId::SketchCase);
    p.settle("the Cases", cases_read);
    let opened = p.both(sketch);
    assert_eq!(chips(&opened), [":pickup · 1 caller", ":express · 2 callers", "Other…", "Compare"]);
    assert!(opened.picker.is_none() && opened.original.as_ref().is_some_and(|lines| lines.len() == 12), "{opened:?}");
    p.key("end", KeyCode::End, KeyModifiers::NONE);
    p.key("left", KeyCode::Left, KeyModifiers::NONE);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    assert!(p.both(sketch).picker.is_some_and(|x| x.0 == "Sketch cost for Case…" && x.1.len() == 2));
    p.key("ctrl-a", KeyCode::Char('a'), KeyModifiers::CONTROL);
    p.visual.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("speed = :express".into())));
    p.visual.simulate_keystrokes("ctrl-v");
    p.tui.handle(Event::Paste("speed = :express".into()));
    assert_eq!(p.both(sketch).picker.map(|x| x.3), Some("speed = :express".into()));
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the first Sketch", done(0));
    let first = p.both(sketch);
    assert_eq!(first.title.as_deref(), Some("cost for speed = :express"));

    // c: the chips pick the second Case; Enter asks the first of them; both Sketches line up.
    p.key("c", KeyCode::Char('c'), KeyModifiers::NONE);
    let compare = p.both(sketch);
    assert_eq!(chips(&compare), [":express", ":pickup · 1 caller", "Other…", "One Case"]);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the second Sketch", done(1));
    let both = p.both(sketch);
    assert_eq!((both.title.as_deref(), both.compared, both.picker.is_none()), (Some("cost: speed = :express vs speed = :pickup"), true, true));

    // Lines selected by the same keys: Down, End, Left and Right across the Cases, with the same fades.
    for (gui, code) in [("down", KeyCode::Down), ("end", KeyCode::End), ("left", KeyCode::Left), ("right", KeyCode::Right), ("home", KeyCode::Home)] {
        p.key(gui, code, KeyModifiers::NONE);
        assert!(p.both(sketch).selected.is_some(), "{gui}");
    }
    // N goes back to the chips, on the compared Case; Other… there and Escape ask nothing and keep both Sketches.
    p.key("n", KeyCode::Char('n'), KeyModifiers::NONE);
    assert_eq!(p.both(sketch).strip.and_then(|(_, chip)| chip), Some(1));
    p.key("right", KeyCode::Right, KeyModifiers::NONE);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    assert!(p.both(sketch).picker.is_some_and(|x| x.0 == "Compare cost with Case…"));
    p.key("escape", KeyCode::Esc, KeyModifiers::NONE);
    let kept = p.both(sketch);
    assert_eq!((kept.picker, kept.runs.len()), (None, 2));
    // Go to Canvas or Sketch from the menu comes back to it from the code its line opened.
    p.key("down", KeyCode::Down, KeyModifiers::NONE);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the line's file", |s| s.state().loading().is_none() && s.state().current_source().is_some());
    p.command(CommandId::FocusAgentPanel);
    assert!(p.both(|s| s.state().result_active()));
    // Closing its tab closes the Sketch and its fades in both; no file changed.
    p.command(CommandId::Close);
    let closed = p.both(sketch);
    assert_eq!((closed.title, closed.fades.len(), closed.picker), (None, 0, None));
    assert_eq!(p.files(), before);
    assert_eq!(agents.sketch[0].asked.lock().unwrap().len(), agents.sketch[1].asked.lock().unwrap().len());
}

/// A Recording's dialog and what the Lineage shows of it, with each project's root written as ROOT.
#[derive(Debug, PartialEq)]
struct RecordingShown {
    dialog: Option<(&'static str, String)>,
    busy: bool,
    chips: Vec<(u32, String)>,
    terminal_tabs: usize,
}

/// `text` with each session's own scratch folder (`lenz-recording-<process>-<session>-<n>`) written as SCRATCH.
fn scratch(text: &str) -> String {
    let mut parts = text.split("lenz-recording-");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        out.push_str("SCRATCH");
        if let Some((_, after)) = part.split_once('/') { out.push('/'); out.push_str(after); }
    }
    out
}

impl Pair {
    fn recording(&self) -> RecordingShown {
        let shown = |s: &Session, root: &Path| {
            let real = std::fs::canonicalize(root).unwrap().display().to_string();
            RecordingShown {
                dialog: s.recording_prompt().map(|(t, text)| (t, scratch(&text.replace(&real, "ROOT").replace(&root.display().to_string(), "ROOT")))),
                busy: s.recording(),
                chips: lineage(s).map(|l| l.chips).unwrap_or_default(),
                terminal_tabs: s.state().terminal().tabs().len(),
            }
        };
        let g = self.gui.read_with(&self.visual, |v, _| shown(v.session(), &self.roots[0]));
        let t = shown(&self.tui.session, &self.roots[1]);
        assert_eq!(g, t, "the GUI and the TUI differ");
        t
    }

    fn finished(&mut self) {
        self.settle("the Recording's end", |s| !s.recording() && !s.recording_cleaning_for_test());
    }

    /// Asks the Lineage once, then Record values from the menu, until the plan shows.
    fn record(&mut self) {
        if self.both(|s| s.state().lineage().is_none()) {
            self.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
            self.command(CommandId::LineageCameFrom);
            self.settle("the Lineage", |s| s.state().lineage().is_some_and(|v| v.status == Status::Done));
        }
        self.command(CommandId::RecordValues);
        self.settle("the plan", |s| s.recording_prompt().is_some() || !s.recording());
        assert_eq!(self.recording().dialog.map(|d| d.0), Some(code_core::session::RECORDING_PLAN_TITLE));
    }
}

#[gpui::test]
fn recording_confirms_and_cancels_alike_in_both_adapters(cx: &mut TestAppContext) {
    use code_core::session::recording_demo::{answer as recording, DRIVER, RECIPE};
    let (mut p, _agents) = pair(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], &[answer(), recording(DRIVER, &[], &[])], &[], Some(RECIPE), "cart.rb");
    let before = p.files();
    // Escape cancels the plan: nothing runs in either.
    p.record();
    let plan = p.recording();
    assert!(plan.dialog.as_ref().is_some_and(|d| d.1.starts_with("Record the values of count in one real run")), "{plan:?}");
    p.key("x", KeyCode::Char('x'), KeyModifiers::NONE);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(p.recording(), plan, "the dialog keeps every key and Enter runs nothing");
    p.key("escape", KeyCode::Esc, KeyModifiers::NONE);
    p.finished();
    let cancelled = p.recording();
    assert_eq!((cancelled.dialog, cancelled.busy, cancelled.terminal_tabs), (None, false, 0));
    // R runs it once in a terminal tab; the recorded values replace the examples in both.
    p.record();
    p.key("r", KeyCode::Char('r'), KeyModifiers::NONE);
    p.finished();
    let recorded = p.recording();
    assert_eq!((recorded.dialog.as_ref(), recorded.terminal_tabs), (None, 1));
    assert!(recorded.chips.iter().any(|(_, t)| t.contains("count = 5")), "{:?}", recorded.chips);
    assert_eq!(p.files(), before, "a driver in a scratch file leaves the project as it was");
}

#[gpui::test]
fn files_a_recording_adds_are_kept_and_removed_alike_in_both_adapters(cx: &mut TestAppContext) {
    use code_core::session::recording_demo::{answer as recording, DRIVER, RECIPE};
    let recipe = Recipe { driver: Driver::Project { folder: "spec", suffix: "_spec.sh" }, create: true, ..RECIPE };
    let driver = recording(DRIVER, &[("spec/helper.sh", "# helper\n"), ("spec/other.sh", "# other\n")], &[]);
    let (mut p, _agents) = pair(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], &[answer(), driver], &[], Some(recipe), "cart.rb");
    p.record();
    p.key("r", KeyCode::Char('r'), KeyModifiers::NONE);
    p.finished();
    let review = p.recording();
    let (title, text) = review.dialog.clone().expect("the first added file");
    assert_eq!(title, code_core::session::RECORDING_REVIEW_TITLE);
    assert!(text.starts_with("The Recording added spec/lenz_recording_spec.sh (2 more after it)"), "{text}");
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(p.recording(), review, "Enter answers nothing");
    // K keeps the driver, Escape removes the helper, Escape removes the last.
    p.key("k", KeyCode::Char('k'), KeyModifiers::NONE);
    assert!(p.recording().dialog.is_some_and(|d| d.1.starts_with("The Recording added spec/helper.sh (1 more after it)")));
    p.key("escape", KeyCode::Esc, KeyModifiers::NONE);
    assert!(p.recording().dialog.is_some_and(|d| d.1.starts_with("The Recording added spec/other.sh.")));
    p.key("escape", KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(p.recording().dialog, None);
    let names: Vec<String> = p.files().into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["cart.rb", "orders.rb", "spec/lenz_recording_spec.sh"]);
}

#[gpui::test]
fn a_recording_cancelled_while_it_runs_records_nothing_alike_in_both_adapters(cx: &mut TestAppContext) {
    use code_core::session::recording_demo::{answer as recording, RECIPE};
    let driver = recording("echo \"$LENZ_PROBE_FILE\"\nexec sleep 1000\n", &[], &[]);
    let (mut p, _agents) = pair(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], &[answer(), driver], &[], Some(RECIPE), "cart.rb");
    let before = p.files();
    p.record();
    let examples = p.recording().chips;
    p.key("r", KeyCode::Char('r'), KeyModifiers::NONE);
    p.settle("the driver running", |s| s.state().terminal().active().is_some_and(|t| t.running()));
    // Cancel Recording from the menu; the terminal asks before stopping its program, and Enter stops it.
    p.command(CommandId::CancelRecording);
    p.settle("the Stop question", |s| s.state().terminal().prompt().is_some());
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.finished();
    let cancelled = p.recording();
    assert_eq!((cancelled.dialog, cancelled.busy), (None, false));
    assert_eq!(cancelled.chips, examples, "the examples stay: nothing was recorded");
    assert_eq!(p.files(), before);
}

#[gpui::test]
fn sketch_class_states_and_compare_alike_in_both_adapters(cx: &mut TestAppContext) {
    use code_core::session::sketch_demo::{order_new, order_paid, ORDER};
    let done = |run: usize| move |s: &Session| s.state().sketch().and_then(|v| v.runs.get(run)).is_some_and(|r| r.status == code_core::agent::sketch::Status::Done);
    let (mut p, agents) = pair(cx, &[("order.rb", ORDER)], &[], &[order_paid(), order_new()], None, "order.rb");
    let before = p.files();
    p.dispatch(Command::GoToLine(LineColumn { line: 7, column: Some(5) }));
    p.settle("Sketch Class for State… enabled", |s| s.disabled(CommandId::SketchClass).is_none());

    // Sketch Class for State… from the menu proposes the states the class writes; Enter asks the first.
    p.command(CommandId::SketchClass);
    p.settle("the states", cases_read);
    assert_eq!(chips(&p.both(sketch)), [":paid · 1 write", ":new · 1 write", ":shipped · 1 write", "Other…", "Compare"]);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the class Sketch", done(0));
    let first = p.both(sketch);
    assert_eq!(first.title.as_deref(), Some("Order for status = :paid"));
    assert!(!first.fades.is_empty(), "{first:?}");

    // c: Compare with a second state; Enter asks the first one left.
    p.key("c", KeyCode::Char('c'), KeyModifiers::NONE);
    assert_eq!(chips(&p.both(sketch)), [":paid", ":new · 1 write", ":shipped · 1 write", "Other…", "One State"]);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the second Sketch", done(1));
    let both = p.both(sketch);
    assert_eq!((both.title.as_deref(), both.compared), (Some("Order: status = :paid vs status = :new"), true));

    // c again goes back to the first state; closing the tab closes it.
    p.key("c", KeyCode::Char('c'), KeyModifiers::NONE);
    let one = p.both(sketch);
    assert_eq!((one.title.as_deref(), one.runs.len(), one.compared), (Some("Order for status = :paid"), 1, false));
    p.command(CommandId::Close);
    assert_eq!(p.both(sketch).title, None);
    assert_eq!(p.files(), before);
    assert_eq!(agents.sketch[0].asked.lock().unwrap().len(), agents.sketch[1].asked.lock().unwrap().len());
}

/// What the chat shows, in the terms both adapters present: the conversation as the shared rows, the composer's text,
/// the references' chips and the open file.
#[derive(Debug, PartialEq)]
struct ChatShown {
    shown: bool,
    draft: String,
    chips: Vec<(String, code_core::session::ChipKind)>,
    turns: Vec<(String, Status, Option<String>, Vec<String>)>,
    rows: Vec<(code_core::agent::chat::rows::RowKind, String)>,
    file: Option<String>,
}

fn chat(s: &Session) -> Option<ChatShown> {
    let v = s.state().chat()?;
    Some(ChatShown {
        shown: v.shown, draft: v.draft.clone(),
        chips: s.state().chat_chips().iter().map(|c| (c.label(40), c.kind)).collect(),
        turns: v.turns.iter().map(|t| (t.question.clone(), t.status.clone(), t.answer.clone(), t.cites.iter().map(|c| c.label()).collect())).collect(),
        rows: s.state().chat_rows(38).into_iter().map(|r| (r.kind, r.text)).collect(),
        file: file(s),
    })
}

impl Pair {
    /// The same text typed into whatever has the keys in both.
    fn typed(&mut self, text: &str) {
        self.visual.simulate_input(text);
        self.tui.handle(Event::Paste(text.into()));
        self.draw();
    }

    /// A press on the chat pane's control `hit` where each adapter drew it.
    fn press(&mut self, hit: code_core::session::ChatHit) {
        self.draw();
        let at = self.gui.update(&mut self.visual, |v, _| v.chat_control_for_test(hit)).unwrap_or_else(|| panic!("no {hit:?} in the GUI pane"));
        self.visual.simulate_click(at, gpui::Modifiers::default());
        let (rect, _) = *self.tui.layout.chat.controls.iter().find(|(_, h)| *h == hit).unwrap_or_else(|| panic!("no {hit:?} in the TUI pane"));
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
        self.tui.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: rect.x + u16::from(rect.width > 1), row: rect.y, modifiers: KeyModifiers::NONE }));
        self.draw();
    }

    /// Whether the chat's composer has the keys, the same in both.
    fn chat_keys(&self) -> bool {
        let (g, t) = (self.gui.read_with(&self.visual, |v, _| v.chat_has_keys_for_test()), self.tui.chat_has_keys());
        assert_eq!(g, t, "the GUI and the TUI differ on who has the keys");
        t
    }
}

#[gpui::test]
fn chat_asks_cites_attaches_cancels_and_closes_alike_in_both_adapters(cx: &mut TestAppContext) {
    use code_core::session::{ChatHit, ChipKind};
    let said = "## Why\n\n`qty` is **cast** in the cart.\n\n- one\n\n```ruby\ncount = qty.to_i\n```";
    let reply = serde_json::json!({"answer": said, "cites": [{"file": "cart.rb", "start": 3, "end": 3}, {"file": "orders.rb", "start": 3, "end": 4}]}).to_string();
    let (mut p, agents) = pair_with(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], &[], &[], &[reply], None, "cart.rb");
    let before = p.files();
    assert_eq!(p.both(chat), None, "no chat before AI Chat");

    // AI Chat shows the pane with the editor's file attached, and gives it the keys.
    p.command(CommandId::AiChat);
    let shown = p.both(chat).unwrap();
    assert!(shown.shown && shown.turns.is_empty() && shown.chips == [("cart.rb ×".to_owned(), ChipKind::Follows)], "{shown:?}");
    assert!(p.chat_keys());
    // Typed text goes to the composer; Up, Down and Tab change nothing of the conversation or the file.
    p.typed("Why to_i?");
    p.key("up", KeyCode::Up, KeyModifiers::NONE);
    p.key("tab", KeyCode::Tab, KeyModifiers::NONE);
    p.key("down", KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(p.both(chat).unwrap().draft, "Why to_i?");
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the answer", |s| s.state().chat().is_some_and(|c| c.turns.len() == 1 && c.running().is_none()));
    let shown = p.both(chat).unwrap();
    assert_eq!(shown.turns, [("Why to_i?".to_owned(), Status::Done, Some(said.to_owned()), vec!["cart.rb:3".to_owned(), "orders.rb:3–4".to_owned()])]);
    assert!(shown.draft.is_empty() && shown.rows.iter().any(|(_, text)| text == "count = qty.to_i") && p.chat_keys(), "{shown:?}");
    let sent = p.both(|s| s.chat_sent_for_test().to_vec());
    assert!(sent.len() == 1 && sent[0].1.contains("- cart.rb, open in the editor") && sent[0].1.ends_with("Why to_i?") && !sent[0].0.contains("qty.to_i"), "both sent the same reference and question: {sent:?}");

    // From a menu the composer opened: one of the chat's own commands leaves the keys in the composer, a dismissed
    // menu gives them back, and any other command takes them with it.
    p.command(CommandId::WidenChat);
    assert!(p.chat_keys(), "Widen Chat chosen from the composer's menu");
    p.key("f10", KeyCode::F(10), KeyModifiers::NONE);
    p.key("escape", KeyCode::Esc, KeyModifiers::NONE);
    assert!(p.chat_keys(), "a dismissed menu");
    p.command(CommandId::RelativeLineNumbers);
    assert!(!p.chat_keys(), "another command takes the keys to the text");
    p.command(CommandId::AiChat);
    assert!(p.both(chat).unwrap().shown && p.chat_keys(), "AI Chat from the text gives the shown pane the keys");

    // Copy gives the Agent's text; a cited line opens its file, where the text takes the keys.
    p.press(ChatHit::Copy(0));
    assert_eq!(p.visual.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text())).as_deref(), Some(said));
    assert_eq!(p.tui.copy.take().as_deref(), Some(said));
    p.press(ChatHit::Cite { turn: 0, cite: 1 });
    p.settle("orders.rb open", |s| s.state().loading().is_none() && s.state().current_source().is_some_and(|d| d.source().ends_with("orders.rb")));
    let shown = p.both(chat).unwrap();
    assert!(shown.file.as_deref() == Some("orders.rb") && shown.chips == [("orders.rb ×".to_owned(), ChipKind::Follows)] && !p.chat_keys(), "{shown:?}");

    // References: kept by a press, taken off by ×, offered once the chat stopped following, added from the menu.
    p.press(ChatHit::Pin);
    assert_eq!(p.both(chat).unwrap().chips, [("orders.rb ×".to_owned(), ChipKind::Pinned)]);
    assert!(p.chat_keys(), "a press in the pane gives it the keys");
    p.press(ChatHit::Remove(0));
    p.press(ChatHit::Remove(0));
    assert_eq!(p.both(chat).unwrap().chips, [("+ orders.rb".to_owned(), ChipKind::Offered)]);
    p.key("escape", KeyCode::Esc, KeyModifiers::NONE);
    assert!(!p.chat_keys());
    p.command(CommandId::ChatAddSelection);
    assert_eq!(p.both(chat).unwrap().chips, [("orders.rb ×".to_owned(), ChipKind::Pinned)]);
    assert!(p.chat_keys(), "the question comes next: typed into the text it would replace the selected code");

    // A second question is cancelled while the Agent works: it returns to the composer in both.
    for agent in &agents.chat { agent.hold.store(true, Ordering::Relaxed); }
    assert!(p.chat_keys(), "AI Chat gives a shown pane the keys");
    p.typed("And then?");
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    // Both Agents hold the question and both sessions have heard so: one may still be preparing when the other asks.
    let asked = agents.chat.clone();
    p.settle("the second question asked", move |s| {
        asked.iter().all(|a| a.asked.lock().unwrap().len() == 2) && s.state().chat().is_some_and(|c| matches!(c.turns.get(1).map(|t| &t.status), Some(Status::Asking { .. })))
    });
    p.drain(50);
    assert!(p.both(chat).unwrap().turns[1].1.running());
    p.press(ChatHit::Cancel);
    let shown = p.both(chat).unwrap();
    assert!(shown.turns[1].1 == Status::Cancelled && shown.draft == "And then?" && p.chat_keys(), "{shown:?}");
    for agent in &agents.chat { agent.hold.store(false, Ordering::Relaxed); }
    p.drain(100);
    assert_eq!(p.both(chat).unwrap().turns[1].1, Status::Cancelled, "the late answer changes nothing");

    // New Chat starts over and keeps what is typed; AI Chat from the pane hides it, × does too.
    p.press(ChatHit::New);
    let shown = p.both(chat).unwrap();
    assert!(shown.turns.is_empty() && shown.draft == "And then?" && shown.chips == [("orders.rb ×".to_owned(), ChipKind::Follows)], "{shown:?}");
    p.command(CommandId::AiChat);
    assert!(!p.both(chat).unwrap().shown && !p.chat_keys(), "AI Chat chosen from the composer's menu hides the pane, as its key does");
    p.command(CommandId::AiChat);
    assert!(p.both(chat).unwrap().shown && p.chat_keys());
    p.press(ChatHit::Close);
    assert!(!p.both(chat).unwrap().shown && !p.chat_keys());
    assert_eq!(p.files(), before, "the chat changed no file");
}

#[gpui::test]
fn chat_asks_a_lineage_from_the_pane_and_keeps_its_card_alike_in_both_adapters(cx: &mut TestAppContext) {
    use code_core::agent::chat::rows::RowKind;
    use code_core::agent::chat::CardKind;
    use code_core::session::ChatHit;
    let (mut p, agents) = pair_with(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], &[answer()], &[], &[serde_json::json!({"answer": "It was cast.", "cites": []}).to_string()], None, "cart.rb");
    let before = p.files();
    let came_from = ChatHit::Ask(CommandId::LineageCameFrom);
    let rows = |s: &Session| chat(s).map(|c| c.rows).unwrap_or_default();
    let row = |kind: RowKind, text: &str| (kind, text.to_owned());
    // The question sent at the end says what is Verified, which depends on the symbol index.
    p.settle("the index", |s| s.state().index_coverage().indexed == 2);
    p.command(CommandId::AiChat);
    assert!(p.chat_keys());

    // With the caret on no name the ask opens nothing in either, and the composer keeps the keys.
    p.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(12) }));
    p.press(came_from);
    assert!(p.both(lineage).is_none() && p.chat_keys());

    // On a name, asked from the pane while the Agent holds: the Lineage takes the keys and both show its card.
    p.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    for a in &agents.lineage { a.hold.store(true, Ordering::Relaxed); }
    p.press(came_from);
    p.settle("asking", |s| s.state().lineage().is_some_and(|v| matches!(v.status, Status::Asking { .. })));
    p.drain(50);
    assert_eq!(p.both(rows), [row(RowKind::Question, "Lineage  Where did count come from?"), row(RowKind::Sent, "Asking local…"), row(RowKind::Blank, ""), row(RowKind::Cites, "Open Lineage")]);
    assert!(!p.chat_keys());
    for a in &agents.lineage { a.hold.store(false, Ordering::Relaxed); }
    p.settle("the Lineage", |s| s.state().lineage().is_some_and(|v| v.status == Status::Done));
    assert_eq!(p.both(rows)[1..], [row(RowKind::Sent, "4 steps"), row(RowKind::Blank, ""), row(RowKind::Cites, "Open Lineage")]);

    // AI Chat gives the composer the keys beside the open Lineage; the card's control gives them to the Lineage,
    // whose tab is then closed in both. The card keeps what it said and opens the Lineage again, as it was, with no
    // Agent run; so does Go to Canvas or Sketch.
    p.command(CommandId::AiChat);
    assert!(p.chat_keys() && p.both(lineage).is_some());
    let card = p.both(|s| s.state().card_control_for_test(CardKind::Lineage));
    p.press(card);
    assert!(!p.chat_keys());
    let shown = p.both(lineage).expect("the Lineage");
    let laid = p.both(rows);
    for reopen in [true, false] {
        p.command(CommandId::Close);
        assert!(p.both(lineage).is_none(), "the Lineage's was the active tab in both");
        assert_eq!(p.both(rows), laid, "the closed Lineage's card reads as the open one's");
        if reopen { p.press(card); } else { p.command(CommandId::FocusAgentPanel); }
        assert!(!p.chat_keys());
        assert_eq!(p.both(lineage).as_ref(), Some(&shown));
    }

    // A question typed after the card is sent with the Lineage's steps and the one selected, the same from both.
    p.command(CommandId::AiChat);
    p.typed("Why 3?");
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the answer", |s| s.state().chat().is_some_and(|c| c.turns.last().is_some_and(|t| t.answer.is_some())));
    let sent = p.both(|s| s.chat_sent_for_test().iter().map(|(_, question)| question.clone()).collect::<Vec<_>>());
    assert!(sent.len() == 1 && sent[0].contains("\n3. cart.rb:3 `count` = 3 (") && sent[0].contains("It is open, with step 4 selected.") && sent[0].ends_with("Why 3?"), "{sent:?}");
    assert_eq!(agents.lineage.iter().map(|a| a.asked.lock().unwrap().len()).collect::<Vec<_>>(), [1, 1]);
    assert_eq!(p.files(), before, "asking changed no file");
}

#[gpui::test]
fn chats_are_listed_filtered_opened_and_deleted_alike_in_both_adapters(cx: &mut TestAppContext) {
    use code_core::agent::chat::list::Target;
    use code_core::agent::chat::rows::RowKind;
    use code_core::session::ChatHit;
    let reply = serde_json::json!({"answer": "It is cast.", "cites": []}).to_string();
    let (mut p, _agents) = pair_with(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], &[], &[], &[reply], None, "cart.rb");
    let before = p.files();
    p.command(CommandId::AiChat);
    let mut ids = Vec::new();
    for question in ["Why to_i?", "What is RATE?"] {
        if !ids.is_empty() { p.press(ChatHit::New); }
        p.typed(question);
        p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
        p.settle("the answer", |s| s.state().chat().is_some_and(|c| c.turns.len() == 1 && c.running().is_none()));
        ids.push(p.both(|s| s.state().chat().map(|c| c.id)).unwrap());
    }
    let listed = |s: &Session| -> Vec<(bool, String)> {
        s.state().chat_rows(60).into_iter().filter_map(|r| match r.kind { RowKind::Chat { at } => Some((at, r.text.split("  ").next().unwrap_or_default().trim().to_owned())), _ => None }).collect()
    };
    let row = |at: bool, text: &str| (at, text.to_owned());
    let all = "Delete all chats of this project…";

    // Newest first, the shown one highlighted; a filter narrows it and Enter opens what is left.
    p.press(ChatHit::Chats);
    assert_eq!(p.both(listed), [row(true, "What is RATE?"), row(false, "Why to_i?"), row(false, all)]);
    p.typed("TO_I");
    assert_eq!(p.both(listed), [row(true, "Why to_i?")]);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(p.both(|s| (s.state().chat_listed(), s.state().chat_title(), s.state().chat().map(|c| (c.id, c.draft.clone())))), (false, "Why to_i?".into(), Some((ids[0], String::new()))));
    assert!(p.chat_keys());

    // From the menu, Delete All shows the list and asks there; Keep, then a press on a row.
    let asks = |s: &Session| s.state().chat_rows(60).iter().any(|r| r.text == "Delete 2 chats? They cannot be brought back.");
    p.command(CommandId::ChatDeleteAll);
    p.settle("the chats on disk", |s| s.state().chats_read_for_test());
    assert!(p.both(asks) && p.chat_keys());
    p.press(ChatHit::Keep);
    assert!(!p.both(asks));
    p.press(ChatHit::Show(ids[1]));
    assert_eq!(p.both(|s| s.state().chat().map(|c| c.id)), Some(ids[1]));
    // Delete from the keys, answered with Enter: the list stays with the other one.
    p.command(CommandId::ChatList);
    p.settle("the chats on disk", |s| s.state().chats_read_for_test());
    p.key("delete", KeyCode::Delete, KeyModifiers::NONE);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(p.both(listed), [row(true, "Why to_i?"), row(false, all)]);
    p.press(ChatHit::Delete(Target::Chat(ids[0])));
    p.press(ChatHit::DeleteNow);
    assert_eq!(p.both(|s| (listed(s), s.state().chat_rows(60)[0].text.clone())), (Vec::new(), "No chats in this project yet.".into()));
    p.key("escape", KeyCode::Esc, KeyModifiers::NONE);
    assert!(!p.both(|s| s.state().chat_listed()) && p.chat_keys());
    assert_eq!(p.files(), before, "the chats changed no file");
}

#[gpui::test]
fn a_chat_on_disk_opens_and_is_deleted_alike_in_both_adapters(cx: &mut TestAppContext) {
    use code_core::session::ChatHit;
    let reply = serde_json::json!({"answer": "It is cast.", "cites": []}).to_string();
    let (mut p, _agents) = pair_with(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], &[], &[], &[reply], None, "cart.rb");
    let before = p.files();
    p.command(CommandId::AiChat);
    p.typed("Why to_i?");
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the answer", |s| s.state().chat().is_some_and(|c| c.turns.len() == 1 && c.running().is_none()));
    // After another folder, this one knows the conversation only from disk.
    let [gui, tui] = p.roots.clone();
    let others = [gui.with_file_name("other"), tui.with_file_name("other")];
    for other in &others { std::fs::create_dir_all(other).unwrap(); }
    for [g, t] in [others, [gui, tui]] {
        p.gui.update(&mut p.visual, |v, cx| v.dispatch_for_test(Command::OpenRoot(g), cx));
        p.tui.dispatch(Command::OpenRoot(t));
    }
    let shown = |s: &Session| (s.state().chat_title(), s.state().chat_rows(60).into_iter().map(|r| r.text).collect::<Vec<_>>());
    assert!(!p.both(shown).1.iter().any(|row| row.contains("to_i")));
    p.press(ChatHit::Chats);
    p.settle("the chats on disk", |s| s.state().chats_read_for_test());
    assert!(p.both(shown).1[0].starts_with("Why to_i?"));
    p.typed("to_i");
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the chat", |s| !s.state().chat_listed());
    let (title, rows) = p.both(shown);
    assert!(title == "Why to_i?" && rows.iter().any(|row| row == "It is cast.") && p.chat_keys(), "{title} {rows:?}");
    p.command(CommandId::ChatDelete);
    p.settle("the chats on disk", |s| s.state().chats_read_for_test());
    p.press(ChatHit::DeleteNow);
    assert_eq!(p.both(shown).1, ["No chats in this project yet."]);
    assert_eq!(p.files(), before, "the chats changed no file");
}

#[gpui::test]
fn chat_changes_are_applied_undone_saved_and_refused_alike_in_both_adapters(cx: &mut TestAppContext) {
    use code_core::session::ChatHit;
    let reply = serde_json::json!({"answer": "Done.", "cites": []}).to_string();
    let (mut p, agents) = pair_with(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], &[], &[], &[reply], None, "cart.rb");
    p.gui.update(&mut p.visual, |v, _| v.enable_draft_input_for_test());
    p.tui.enable_draft_input_for_test();
    for agent in &agents.chat { *agent.changes.lock().unwrap() = vec![serde_json::json!({"file": "cart.rb", "old": "qty.to_i", "new": "Integer(qty)"}), serde_json::json!({"file": "orders.rb", "old": "params[:qty]", "new": "params.fetch(:qty)"})]; }
    let before = p.files();
    let stand = |s: &Session| s.chat_changes_for_test().iter().map(|(place, state)| format!("{place} {}", state.label())).collect::<Vec<_>>();
    let are = |states: [&'static str; 2]| move |s: &Session| s.chat_changes_for_test().iter().map(|c| c.1.label()).eq(states);
    p.command(CommandId::AiChat);
    p.typed("Make qty strict");
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the answer", |s| s.state().chat().is_some_and(|c| c.turns.len() == 1 && c.running().is_none()));
    assert_eq!(p.both(stand), ["cart.rb:3 Proposed", "orders.rb:3 Proposed"]);
    p.both(chat);

    // One by its control, the rest from the menu: drafts change, the files do not, and the shown tab stays.
    p.press(ChatHit::Change { turn: 0, change: Some(0), undo: false });
    p.settle("one applied", are(["Applied", "Proposed"]));
    assert!(p.chat_keys());
    p.both(chat);
    p.command(CommandId::ChatApplyChanges);
    p.settle("both applied", are(["Applied", "Applied"]));
    assert_eq!(p.both(chat).unwrap().file.as_deref(), Some("cart.rb"));
    assert_eq!((p.both(|s| s.state().tabs().len()), p.files()), (2, before.clone()));
    p.press(ChatHit::Change { turn: 0, change: None, undo: true });
    p.settle("both undone", are(["Undone", "Undone"]));
    p.press(ChatHit::Change { turn: 0, change: Some(0), undo: false });
    p.settle("applied again", are(["Applied", "Undone"]));

    // Saved, the file has it; the change still says Applied and can be undone.
    p.command(CommandId::Save);
    p.settle("saved", |s| !s.state().tab_dirty(s.state().active().unwrap().id()));
    let saved = p.files();
    assert_eq!(saved.iter().find(|f| f.0 == "cart.rb").map(|f| String::from_utf8(f.1.clone()).unwrap()), Some(CART.replace("qty.to_i", "Integer(qty)")));
    assert_eq!(p.both(stand), ["cart.rb:3 Applied", "orders.rb:3 Undone"]);
    p.press(ChatHit::Change { turn: 0, change: Some(0), undo: true });
    p.settle("undone after the save", are(["Undone", "Undone"]));
    assert_eq!(p.files(), saved, "only the draft");
    assert!(p.both(|s| s.disabled(CommandId::ChatUndoChanges).is_some() && s.disabled(CommandId::ChatApplyChanges).is_none()));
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
    open: Vec<usize>,
    hidden: usize,
    here: Vec<code_core::agent::canvas::Here>,
    /// The code behind each stop that has some.
    code: Vec<(usize, u32, Vec<String>)>,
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
        at: (v.counted(), v.title(v.at())), open: (0..v.rows()).filter(|row| v.is_open(*row)).collect(), hidden: v.hidden(),
        here: (0..v.rows()).filter_map(|row| v.stop(row)).map(|stop| stop.here).collect(),
        code: v.snippets().iter().map(|c| (c.row, c.first, c.lines.clone())).collect(),
        so_far: v.so_far().into_iter().map(|(name, value)| (name, format!("{value:?}"))).collect(),
        off: [CanvasFirst, CanvasBack, CanvasNext, CanvasLast, CanvasToggleStop, CanvasHideStop, CanvasOnlyLine, CanvasShowAll, CanvasAttachStop, OpenResultCode].map(|id| s.disabled(id)).to_vec(),
        marks: s.state().active().filter(|t| !t.is_result()).map(|t| { let m = s.state().agent_marks(t.id()); (m.step, m.chips.into_iter().map(|c| (c.line, c.text)).collect()) }),
    })
}

/// How an item is added: the quantity and the item meet in the cart, which then knows its total.
fn added(title: &str, last: &str) -> serde_json::Value {
    serde_json::json!({"id": "how-add", "canvas": {"shape": "steps", "title": title, "asked": "add", "nodes": [
        {"id": "qty", "title": "params[:qty]", "value": "\"3\"", "text": "The quantity arrives with the request.", "at": {"file": "orders.rb", "lines": [3, 3]}},
        {"id": "item", "title": "item", "value": "nil", "at": {"file": "orders.rb", "lines": [4, 4]}},
        {"id": "add", "title": "Cart#add", "value": "6", "text": "It doubles the count.", "at": {"file": "cart.rb", "lines": [2, 5]}},
        {"id": "done", "kind": "step", "title": last}],
        "edges": [{"from": "qty", "to": "add"}, {"from": "item", "to": "add"}, {"from": "add", "to": "done"}]}})
}

#[gpui::test]
fn a_canvas_is_drawn_opened_hidden_stepped_followed_and_reopened_alike_in_both_adapters(cx: &mut TestAppContext) {
    use code_core::agent::canvas::Here;
    use code_core::session::ChatHit;
    let reply = serde_json::json!({"answer": "Look at the canvas.", "cites": []}).to_string();
    let (mut p, agents) = pair_with(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], &[], &[], &[reply], None, "cart.rb");
    p.gui.update(&mut p.visual, |v, _| v.enable_draft_input_for_test());
    p.tui.enable_draft_input_for_test();
    let before = p.files();
    p.settle("the index", |s| s.state().index_coverage().indexed == 2);
    let draws = |canvas: serde_json::Value| for agent in &agents.chat { *agent.draws.lock().unwrap() = vec![canvas.clone()]; };
    let answered = |turns: usize| move |s: &Session| s.state().chat().is_some_and(|c| c.turns.len() == turns && c.running().is_none());
    assert_eq!(p.both(canvas), None);

    // Drawn while the chat has the keys: it comes to the front, and the keys stay where they are.
    draws(added("How an item is added", "The total is known"));
    p.command(CommandId::AiChat);
    p.typed("Draw how add works");
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the canvas", answered(1));
    p.drain(50);
    let drawn = p.both(canvas).expect("a canvas");
    assert_eq!((drawn.tabs, drawn.front, drawn.at), (vec!["cart.rb".to_owned(), "How an item is added".into()], "How an item is added".into(), ("Stop 3 of 4".into(), "Cart#add".into())));
    assert_eq!((drawn.open, drawn.here, drawn.so_far.len()), (vec![2], vec![Here::Same, Here::Same, Here::Same, Here::Nowhere], 3));
    assert_eq!(drawn.code, [(2, 2, ["def add(item, qty)", "  count = qty.to_i", "  @total = count * 2", "end"].map(str::to_owned).to_vec())]);
    assert!(p.chat_keys());

    // The command gives it the keys. Each key does the same in both: where the user is, what is open, what is hidden.
    p.command(CommandId::FocusAgentPanel);
    assert!(!p.chat_keys());
    for (gui, code, stop, open, hidden) in [("space", KeyCode::Char(' '), 3, vec![], 0), ("space", KeyCode::Char(' '), 3, vec![2], 0), ("home", KeyCode::Home, 1, vec![0, 2], 0), ("down", KeyCode::Down, 2, vec![1, 2], 0),
        ("space", KeyCode::Char(' '), 2, vec![2], 0), ("l", KeyCode::Char('l'), 2, vec![2], 3), ("a", KeyCode::Char('a'), 2, vec![2], 0), ("h", KeyCode::Char('h'), 3, vec![2], 1), ("up", KeyCode::Up, 1, vec![0, 2], 1),
        ("a", KeyCode::Char('a'), 1, vec![0, 2], 0), ("end", KeyCode::End, 4, vec![2, 3], 0), ("down", KeyCode::Down, 4, vec![2, 3], 0), ("up", KeyCode::Up, 3, vec![2], 0)] {
        p.key(gui, code, KeyModifiers::NONE);
        let now = p.both(canvas).unwrap();
        assert_eq!((now.at.0, now.open, now.hidden), (format!("Stop {stop} of 4"), open, hidden), "{gui}");
    }
    p.command(CommandId::CanvasAttachStop);
    assert_eq!(p.both(|s| s.state().chat_chips().iter().map(|c| c.label(40)).collect::<Vec<_>>()), ["cart.rb:2–5 ×"]);

    // To the code behind the stop, and an edit there; the stop says so.
    p.command(CommandId::FocusAgentPanel);
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the stop's file", |s| s.state().loading().is_none() && s.state().current_source().is_some_and(|d| d.source().ends_with("cart.rb")));
    let followed = p.both(canvas).unwrap();
    assert_eq!((followed.front.as_str(), followed.marks), ("cart.rb", Some((Some(1), vec![(1, "Cart#add = 6".to_owned())]))));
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
    draws(added("How an item is added now", "The total is kept"));
    p.command(CommandId::AiChat);
    p.typed("Draw it again");
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the canvas again", answered(2));
    p.drain(50);
    let again = p.both(canvas).unwrap();
    assert_eq!((again.tabs, again.front.as_str(), again.at.0.as_str()), (vec!["cart.rb".to_owned(), "How an item is added now".into()], "How an item is added now", "Stop 3 of 4"));
    assert_eq!((again.open, again.here), (vec![2], vec![Here::Same, Here::Same, Here::Same, Here::Nowhere]));
    assert_eq!(again.code.first().and_then(|c| c.2.first()).map(String::as_str), Some("#   def add(item, qty)"));

    // After another folder, this one knows the chat and its canvas only from disk.
    let [gui, tui] = p.roots.clone();
    let others = [gui.with_file_name("other"), tui.with_file_name("other")];
    for other in &others { std::fs::create_dir_all(other).unwrap(); }
    for [g, t] in [others, [gui, tui]] {
        p.gui.update(&mut p.visual, |v, cx| v.dispatch_for_test(Command::OpenRoot(g), cx));
        p.tui.dispatch(Command::OpenRoot(t));
    }
    assert_eq!(p.both(canvas), None);
    p.settle("the index", |s| s.state().index_coverage().indexed == 2);
    p.press(ChatHit::Chats);
    p.settle("the chats on disk", |s| s.state().chats_read_for_test());
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.settle("the chat", |s| !s.state().chat_listed());
    p.press(ChatHit::Canvas { turn: 1, drawn: 0 });
    p.settle("the canvas from disk", |s| s.state().canvas().is_some_and(|v| !v.snippets().is_empty()));
    p.drain(50);
    let reopened = p.both(canvas).unwrap();
    assert_eq!((reopened.front, reopened.at.0.as_str(), reopened.here, reopened.code, reopened.so_far), (again.front, "Stop 3 of 4", vec![Here::Same, Here::Same, Here::Same, Here::Nowhere], again.code, again.so_far));
    assert_eq!(p.files(), saved, "only the edit changed a file");
}

/// Sixteen canvases drawn, drawn again, walked, hidden, shown in windows of many sizes and closed with their chat, over and
/// over in both apps at once. Memory is sampled after a cycle, when nothing is open, and must settle; both apps hold the same
/// state throughout. Run it in release, alone:
/// `cargo test --release -p code-tui --features gui-test --lib canvases_stress -- --ignored --nocapture`.
#[gpui::test]
#[ignore = "release-mode stress probe of ten minutes; LENZ_CANVAS_STRESS_SECONDS sets another length"]
fn canvases_stress(cx: &mut TestAppContext) {
    use code_core::agent::canvas::{CanvasId, Owner, Step};
    use code_core::agent::chat::list::Target;
    use code_core::session::{canvas_demo, CanvasCommand, ChatCommand};
    let seconds = std::env::var("LENZ_CANVAS_STRESS_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(600);
    let rss_mib = || std::fs::read_to_string("/proc/self/status").ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("VmRSS:"))?.split_whitespace().next()?.parse::<f64>().ok()).map(|kib| kib / 1024.0);
    let reply = serde_json::json!({"answer": "Look at the canvases.", "cites": []}).to_string();
    let (mut p, agents) = pair_with(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], &[], &[], &[reply], None, "cart.rb");
    let before = p.files();
    p.settle("the index", |s| s.state().index_coverage().indexed == 2);
    p.dispatch(Command::Chat(ChatCommand::Open));
    let (started, mut cycles, mut samples) = (Instant::now(), 0usize, vec![(0, 0.0, rss_mib())]);
    while started.elapsed() < Duration::from_secs(seconds) {
        p.dispatch(Command::Chat(ChatCommand::New));
        for (turn, title) in ["How it runs", "How it runs now"].into_iter().enumerate() {
            for agent in &agents.chat { *agent.draws.lock().unwrap() = (0..16).map(|n| { let stops = 3 + (cycles * 7 + n * 5 + turn) % 40; canvas_demo::canvas(&format!("c{n}"), &format!("{title} {n}"), stops, stops * 2) }).collect(); }
            p.dispatch(Command::Chat(ChatCommand::Edit(lenz_content::field_edit::Command::Insert("Draw it".into()))));
            p.dispatch(Command::Chat(ChatCommand::Send));
            p.settle("the canvases", |s| s.state().chat().is_some_and(|c| c.turns.len() > turn && c.canvases.len() == 16 && c.running().is_none()));
        }
        let chat = p.both(|s| s.state().chat().map(|c| c.id)).unwrap();
        for n in 0..16 {
            p.dispatch(Command::ShowCanvas(CanvasId { owner: Owner::Chat(chat), name: format!("c{n}") }));
            let (w, h) = [(1440, 900), (900, 500), (520, 380), (240, 200)][(cycles + n) % 4];
            p.visual.simulate_resize(gpui::size(gpui::px(w as f32), gpui::px(h as f32)));
            p.terminal.backend_mut().resize(w / 8, h / 16);
            for command in [CanvasCommand::Step(Step::First), CanvasCommand::Step(Step::Next), CanvasCommand::Toggle, CanvasCommand::Hide, CanvasCommand::OnlyLine, CanvasCommand::ShowAll, CanvasCommand::Step(Step::Last)] {
                p.dispatch(Command::Canvas(command));
                p.draw();
            }
            assert!(p.both(canvas).is_some_and(|c| c.front == format!("How it runs now {n}")));
            if n % 2 == 0 { let tab = p.both(|s| s.state().active().map(|t| t.id())).unwrap(); p.dispatch(Command::CloseTab(tab)); }
        }
        p.dispatch(Command::Chat(ChatCommand::Delete(Some(Target::Chat(chat)))));
        p.settle("the chats on disk", |s| s.state().chats_read_for_test());
        p.dispatch(Command::Chat(ChatCommand::DeleteNow));
        p.draw();
        assert_eq!(p.both(|s| (s.state().canvas().is_some(), s.state().tabs().iter().filter(|t| t.is_result()).count())), (false, 0));
        for agent in &agents.chat { for kept in [&agent.asked, &agent.told, &agent.replies] { *kept.lock().unwrap() = Vec::new(); } for kept in [&agent.conversations, &agent.ended] { *kept.lock().unwrap() = Vec::new(); } }
        // Ends the timers of the light over a working chat, which wait for the test's clock.
        p.visual.executor().advance_clock(Duration::from_secs(1));
        cycles += 1;
        if started.elapsed().as_secs_f64() >= samples.len() as f64 * seconds as f64 / 60.0 { samples.push((cycles, started.elapsed().as_secs_f64(), rss_mib())); }
    }
    assert_eq!(p.files(), before, "no file changed");
    println!("{}", serde_json::json!({"schema": 1, "probe": "canvases_stress", "seconds": started.elapsed().as_secs_f64(), "cycles": cycles, "canvases_drawn": cycles * 32,
        "samples": samples.iter().map(|(cycle, seconds, rss)| serde_json::json!({"cycle": cycle, "seconds": seconds, "rss_mib": rss})).collect::<Vec<_>>(), "memory_kind": "Linux VmRSS of one process with both apps"}));
}
