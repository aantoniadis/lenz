//! Recording through the terminal's real keys and clicks: Record from the Lineage panel, the plan's dialog (keys,
//! scrolling, tiny terminals, Enter running nothing, Escape cancelling), the run in a terminal tab, recorded values at
//! the ends of lines, the hit controls, and the files a run adds (kept by K, removed by Escape or a click). A scripted
//! Agent writes a shell driver; the project is a disposable Git repository.
use super::*;
use code_core::agent::recording::{Driver, Recipe};
use code_core::session::lineage_demo::{answer, CART, LOCAL, ORDERS};
use code_core::session::recording_demo::{answer as recording, DRIVER, RECIPE};
use code_core::session::{AgentsPaths, CommandId, ScriptedAgent, TestAgentsHost};
use lenz_content::goto::LineColumn;

fn git(root: &Path, args: &[&str]) {
    let out = std::process::Command::new("git").current_dir(root).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// The Lineage demo in a trusted Git project, asked and shown; the Agent then writes `driver` to `recipe`.
fn recording_app(dir: &Path, recipe: Recipe, driver: String) -> (App, std::path::PathBuf) {
    let root = dir.join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("cart.rb"), CART).unwrap();
    std::fs::write(root.join("orders.rb"), ORDERS).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["-c", "user.name=t", "-c", "user.email=t@example.com", "add", "."]);
    git(&root, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "demo"]);
    let mut a = app(dir);
    let paths = AgentsPaths { agents: dir.join("config/lenz/agents.toml"), secrets: dir.join("config/lenz/secrets.toml") };
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    a.session.set_agents_env(paths, Arc::new(TestAgentsHost::default()));
    let agent = Arc::new(ScriptedAgent { answers: vec![answer(), driver], ..Default::default() });
    a.session.set_lineage_env(agent.clone(), None);
    a.session.set_recording_env(agent, vec![recipe]);
    a.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut a, |a| a.session.state().project().is_some());
    a.dispatch(Command::OpenRetained(root.join("cart.rb")));
    settle(&mut a, |a| a.session.state().loading().is_none() && a.session.state().current_source().is_some_and(|d| d.source().ends_with("cart.rb")));
    a.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    key(&mut a, KeyCode::F(10), KeyModifiers::NONE);
    a.handle(Event::Paste("Where Did This Come From".into()));
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut a, |a| a.session.state().lineage().is_some_and(|v| v.graph.is_some()));
    (a, root)
}

fn control(a: &App, id: CommandId) -> Option<ratatui::layout::Rect> {
    a.layout.controls.iter().find(|(c, _)| *c == id).map(|(_, r)| *r)
}

/// Clicks the panel's Record control, then waits for the plan's dialog.
fn record(a: &mut App) {
    draw(a, 120, 30);
    let rect = control(a, CommandId::RecordValues).expect("the panel offers Record");
    click(a, rect.x + 1, rect.y);
    settle(a, |a| a.modal_title() == code_core::session::RECORDING_PLAN_TITLE || !a.session.recording());
    assert_eq!(a.modal_title(), code_core::session::RECORDING_PLAN_TITLE);
}

fn finished(a: &mut App) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while a.session.recording() || a.session.recording_cleaning_for_test() {
        assert!(Instant::now() < deadline, "the Recording did not finish: {}", a.modal_title());
        if let Ok(c) = a.session.completions().try_recv() { a.apply(c); } else { std::thread::sleep(Duration::from_millis(2)); }
    }
}

fn files(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = walkdir(root).into_iter().filter(|p| !p.starts_with(".git")).collect();
    out.sort();
    out
}

fn walkdir(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            let rel = path.strip_prefix(root).unwrap().display().to_string();
            if path.is_dir() { stack.push(path); out.push(format!("{rel}/")); } else { out.push(rel); }
        }
    }
    out
}

#[test]
fn tui_recording_confirms_its_plan_by_key_runs_and_shows_the_recorded_values() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = recording_app(dir.path(), RECIPE, recording(DRIVER, &[], &[]));
    record(&mut a);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Record the values of count in one real run"), "{screen}");
    assert!(screen.contains("[Run r]") && screen.contains("[Cancel Esc]"), "{screen}");

    // The dialog keeps every other key: Enter runs nothing, typing and pastes reach nothing behind it.
    for k in [KeyCode::Enter, KeyCode::Char('x'), KeyCode::Tab] { key(&mut a, k, KeyModifiers::NONE); }
    a.handle(Event::Paste("must not reach the document".into()));
    assert_eq!(a.modal_title(), code_core::session::RECORDING_PLAN_TITLE);
    assert!(a.session.state().terminal().tabs().is_empty(), "nothing runs before R");
    assert_eq!(std::fs::read_to_string(root.join("cart.rb")).unwrap(), CART);
    // Scrolling: End then Up, in a tiny terminal too, keeps the dialog.
    key(&mut a, KeyCode::End, KeyModifiers::NONE);
    key(&mut a, KeyCode::Up, KeyModifiers::NONE);
    for (w, h) in [(120, 30), (24, 8), (10, 4), (1, 1)] { draw(&mut a, w, h); }
    assert_eq!(a.modal_title(), code_core::session::RECORDING_PLAN_TITLE);

    key(&mut a, KeyCode::Char('r'), KeyModifiers::NONE);
    assert!(a.modal.is_none());
    finished(&mut a);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Recorded 3 of 4 steps"), "{screen}");
    a.run(CommandId::CanvasBack);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("count  5  hit 1 of 2"), "the recorded value at its stop:\n{}", screen.chars().collect::<Vec<_>>().chunks(120).map(|r| r.iter().collect::<String>()).collect::<Vec<_>>().join("\n"));
    back(&mut a, "cart.rb");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("count = 5"), "and at the end of cart.rb's line:\n{screen}");
    a.run(CommandId::FocusAgentPanel);
    assert_eq!(files(&root), ["cart.rb", "orders.rb"], "nothing written into the project");

    // The hit controls walk count's two hits.
    a.dispatch(Command::Lineage(code_core::session::LineageCommand::Select(2)));
    draw(&mut a, 120, 30);
    let next = control(&a, CommandId::RecordingNextHit).expect("the hit controls");
    click(&mut a, next.x + 1, next.y);
    assert_eq!(a.session.state().lineage().and_then(|v| v.recorded(2)).map(|r| r.hit), Some(1));
    assert!(draw_screen(&mut a, 120, 30).contains("count  7  hit 2 of 2"));

    // Escape cancels the next plan: nothing runs again.
    record(&mut a);
    key(&mut a, KeyCode::End, KeyModifiers::NONE);
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.modal.is_none() && !a.session.recording());
    assert_eq!(a.session.state().terminal().tabs().len(), 1, "only the first run's tab");
}

#[test]
fn tui_files_a_run_adds_are_kept_by_k_and_removed_by_escape_or_a_click() {
    let dir = tempfile::tempdir().unwrap();
    let recipe = Recipe { driver: Driver::Project { folder: "spec", suffix: "_spec.sh" }, create: true, ..RECIPE };
    let (mut a, root) = recording_app(dir.path(), recipe, recording(DRIVER, &[("spec/helper.sh", "# helper\n"), ("spec/other.sh", "# other\n")], &[]));
    record(&mut a);
    key(&mut a, KeyCode::Char('r'), KeyModifiers::NONE);
    finished(&mut a);
    draw(&mut a, 120, 30);
    assert_eq!(a.modal_title(), code_core::session::RECORDING_REVIEW_TITLE);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("The Recording added spec/lenz_recording_spec.sh (2 more after it)"), "{screen}");
    assert!(screen.contains("[Keep k]") && screen.contains("[Remove Esc]"), "{screen}");
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(a.modal_title(), code_core::session::RECORDING_REVIEW_TITLE, "Enter answers nothing");
    key(&mut a, KeyCode::Char('k'), KeyModifiers::NONE);
    draw(&mut a, 120, 30);
    assert!(draw_screen(&mut a, 120, 30).contains("The Recording added spec/helper.sh (1 more after it)"));
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("The Recording added spec/other.sh."), "{screen}");
    let remove = a.layout.details_choices.get(1).copied().expect("Remove");
    click(&mut a, remove.x + 1, remove.y);
    draw(&mut a, 120, 30);
    assert!(a.modal.is_none());
    assert_eq!(files(&root), ["cart.rb", "orders.rb", "spec/", "spec/lenz_recording_spec.sh"]);
}
