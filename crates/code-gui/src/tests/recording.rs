//! Recording through real keys and clicks: Record from the Lineage's tab, the plan's dialog (keys, held keys, Enter
//! running nothing, tiny windows in both theme kinds, Escape and a click outside cancelling), the run in a terminal
//! tab, recorded values in the chips, the hit buttons, and the files a run adds (kept by K, removed by Escape or the
//! Remove button). A scripted Agent writes a shell driver; the project is a disposable Git repository.
use super::*;
use code_core::agent::recording::{Driver, Recipe};
use code_core::session::lineage_demo::{answer, CART, LOCAL, ORDERS};
use code_core::session::recording_demo::{answer as recording, DRIVER, RECIPE};
use code_core::session::{AgentsPaths, ScriptedAgent, TestAgentsHost};

fn git(root: &Path, args: &[&str]) {
    let out = std::process::Command::new("git").current_dir(root).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// The Lineage demo in a trusted Git project, asked and shown; the Agent then writes `driver` to `recipe`.
fn recording_fixture(cx: &mut TestAppContext, recipe: Recipe, driver: String) -> (Fixture, std::path::PathBuf) {
    let f = fixture(cx, None);
    let root = f.dir.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("cart.rb"), CART).unwrap();
    std::fs::write(root.join("orders.rb"), ORDERS).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["-c", "user.name=t", "-c", "user.email=t@example.com", "add", "."]);
    git(&root, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "demo"]);
    let paths = AgentsPaths { agents: f.dir.path().join("config/lenz/agents.toml"), secrets: f.dir.path().join("config/lenz/secrets.toml") };
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    let r = root.clone();
    cx.update(|cx| f.view.update(cx, |v, cx| {
        let agent = std::sync::Arc::new(ScriptedAgent { answers: vec![answer(), driver], ..Default::default() });
        v.session.set_agents_env(paths, std::sync::Arc::new(TestAgentsHost::default()));
        v.session.set_lineage_env(agent.clone(), None);
        v.session.set_recording_env(agent, vec![recipe]);
        v.dispatch(Command::OpenRoot(r.clone()), cx);
    }));
    settle(cx, &f, |v| v.session().state().project().is_some());
    f.view.update(cx, |v, cx| v.dispatch(Command::SetProjectToolsTrusted(true), cx));
    settle(cx, &f, |v| v.session().disabled(CommandId::UntrustProjectTools).is_none());
    let cart = root.join("cart.rb");
    f.view.update(cx, |v, cx| v.dispatch(Command::Open(cart), cx));
    settle(cx, &f, |v| v.session().state().loading().is_none() && v.session().state().current_source().is_some_and(|d| d.source().ends_with("cart.rb")));
    f.view.update(cx, |v, cx| v.dispatch(Command::GoToLine(lenz_content::goto::LineColumn { line: 4, column: Some(14) }), cx));
    (f, root)
}

fn button(v: &mut VisualTestContext, f: &Fixture, id: CommandId) -> Option<gpui::Point<Pixels>> {
    f.view.update(v, |r, _| r.lineage_layout().and_then(|l| l.buttons.iter().find(|(_, c, ..)| *c == id).map(|(b, ..)| b.center())))
}

fn dialog(v: &mut VisualTestContext, f: &Fixture) -> Option<(&'static str, String)> {
    f.view.read_with(v, |r, _| match &r.modal { Some(Modal::StatusDetails { kind: Details::Recording, title, text, .. }) => Some((*title, text.clone())), _ => None })
}

/// Asks the Lineage or goes to it, clicks its Record button and waits for the plan.
fn record(cx: &mut TestAppContext, v: &mut VisualTestContext, f: &Fixture) {
    if f.view.read_with(v, |r, _| r.session().state().lineage().is_none()) {
        choose_menu_command(v, f, CommandId::LineageCameFrom);
        settle(cx, f, |r| r.session().state().lineage().is_some_and(|l| l.graph.is_some()));
    } else {
        choose_menu_command(v, f, CommandId::FocusAgentPanel);
    }
    draw(v);
    let at = button(v, f, CommandId::RecordValues).expect("the tab offers Record");
    v.simulate_click(at, Modifiers::default());
    settle(cx, f, |r| r.session().recording_prompt().is_some() || !r.session().recording());
    draw(v);
    assert_eq!(dialog(v, f).map(|d| d.0), Some(code_core::session::RECORDING_PLAN_TITLE));
}

/// The value chips in cart.rb, with its tab in front.
fn chips(cx: &mut TestAppContext, v: &mut VisualTestContext, f: &Fixture) -> Vec<(usize, String)> {
    back(cx, f, "cart.rb");
    for _ in 0..2 { draw(v); }
    f.view.read_with(v, |r, _| r.lineage_painted().0.into_iter().map(|(line, text, _)| (line, text)).collect())
}

fn finished(cx: &mut TestAppContext, f: &Fixture) {
    settle_for(cx, f, 60, &|r| !r.session().recording() && !r.session().recording_cleaning_for_test());
}

#[gpui::test]
fn gui_recording_confirms_its_plan_by_key_runs_and_shows_the_recorded_values(cx: &mut TestAppContext) {
    let (f, root) = recording_fixture(cx, RECIPE, recording(DRIVER, &[], &[]));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    record(cx, &mut v, &f);
    let (_, text) = dialog(&mut v, &f).unwrap();
    assert!(text.starts_with("Record the values of count in one real run"), "{text}");
    assert_eq!(f.view.read_with(&v, |r, _| r.details_labels(Details::Recording)), ["Run (R)", "Cancel (Esc)"]);

    // The dialog keeps every key; Enter runs nothing.
    v.simulate_keystrokes("x enter tab ctrl-v");
    assert!(dialog(&mut v, &f).is_some());
    assert!(f.view.read_with(&v, |r, _| r.session().state().terminal().tabs().is_empty()), "nothing runs before R");
    assert!(f.view.read_with(&v, |r, _| !r.session().state().tabs().iter().any(|t| r.session().state().tab_dirty(t.id()))), "nothing typed reached the document");
    // Tiny windows in both theme kinds still draw it.
    for theme in ["darcula", "github-light"] {
        f.view.update(&mut v, |r, cx| r.dispatch(Command::Theme(ThemeCommand::Select(ThemeSelection::from_id(theme).unwrap())), cx));
        for (w, h) in [(180.0, 90.0), (120.0, 40.0), (1.0, 1.0), (1100.0, 640.0)] {
            v.simulate_resize(size(px(w), px(h)));
            draw(&mut v);
        }
    }
    v.simulate_keystrokes("end up");
    assert!(dialog(&mut v, &f).is_some());

    v.simulate_keystrokes("r");
    assert!(dialog(&mut v, &f).is_none());
    finished(cx, &f);
    draw(&mut v);
    let shown = chips(cx, &mut v, &f);
    assert!(shown.iter().any(|(_, t)| t.contains("count = 5")), "{shown:?}");
    assert!(shown.iter().any(|(_, t)| t.contains("not reached in this run")), "{shown:?}");
    assert_eq!(std::fs::read_to_string(root.join("cart.rb")).unwrap(), CART);

    // The hit buttons walk count's two hits.
    choose_menu_command(&mut v, &f, CommandId::FocusAgentPanel);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Lineage(code_core::session::LineageCommand::Select(2)), cx));
    draw(&mut v);
    let next = button(&mut v, &f, CommandId::RecordingNextHit).expect("the hit buttons");
    v.simulate_click(next, Modifiers::default());
    draw(&mut v);
    let shown = chips(cx, &mut v, &f);
    assert!(shown.iter().any(|(_, t)| t.contains("count = 7")), "{shown:?}");

    // Escape, and a click outside, cancel the next plans: nothing runs again.
    for dismiss in [false, true] {
        record(cx, &mut v, &f);
        if dismiss { v.simulate_click(point(px(2.0), px(2.0)), Modifiers::default()); } else { v.simulate_keystrokes("escape"); }
        assert!(dialog(&mut v, &f).is_none() && f.view.read_with(&v, |r, _| !r.session().recording()));
    }
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().terminal().tabs().len()), 1, "only the first run's tab");
}

#[gpui::test]
fn gui_files_a_run_adds_are_kept_by_k_and_removed_by_escape_or_the_remove_button(cx: &mut TestAppContext) {
    let recipe = Recipe { driver: Driver::Project { folder: "spec", suffix: "_spec.sh" }, create: true, ..RECIPE };
    let (f, root) = recording_fixture(cx, recipe, recording(DRIVER, &[("spec/helper.sh", "# helper\n"), ("spec/other.sh", "# other\n")], &[]));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    record(cx, &mut v, &f);
    let run = f.view.read_with(&v, |r, _| r.modal_layout().unwrap().details_buttons(r.char_w, &r.details_labels(Details::Recording))[0].center());
    v.simulate_click(run, Modifiers::default());
    finished(cx, &f);
    draw(&mut v);
    let (title, text) = dialog(&mut v, &f).expect("the first added file");
    assert_eq!(title, code_core::session::RECORDING_REVIEW_TITLE);
    assert!(text.starts_with("The Recording added spec/lenz_recording_spec.sh (2 more after it)"), "{text}");
    assert_eq!(f.view.read_with(&v, |r, _| r.details_labels(Details::Recording)), ["Keep (K)", "Remove (Esc)"]);
    v.simulate_keystrokes("enter");
    assert!(dialog(&mut v, &f).is_some_and(|d| d.1.starts_with("The Recording added spec/lenz_recording_spec.sh")), "Enter answers nothing");
    v.simulate_keystrokes("k");
    assert!(dialog(&mut v, &f).is_some_and(|d| d.1.starts_with("The Recording added spec/helper.sh (1 more after it)")));
    v.simulate_keystrokes("escape");
    draw(&mut v);
    assert!(dialog(&mut v, &f).is_some_and(|d| d.1.starts_with("The Recording added spec/other.sh.")));
    let remove = f.view.read_with(&v, |r, _| r.modal_layout().unwrap().details_buttons(r.char_w, &r.details_labels(Details::Recording))[1].center());
    v.simulate_click(remove, Modifiers::default());
    assert!(dialog(&mut v, &f).is_none());
    let mut files: Vec<String> = ["cart.rb", "orders.rb", "spec", "spec/helper.sh", "spec/other.sh", "spec/lenz_recording_spec.sh"].into_iter()
        .filter(|p| root.join(p).exists()).map(str::to_owned).collect();
    files.sort();
    assert_eq!(files, ["cart.rb", "orders.rb", "spec", "spec/lenz_recording_spec.sh"]);
}
