//! AI Agents… through real keys, clicks, the wheel and resizes: the core's dialog and form, the status bar's Agent,
//! tiny windows and dismissal from a scrolled dialog. Only `agents.toml` and the test's in-memory keyring change.
use super::*;
use code_core::chrome::agents::{Entry, field_view};
use code_core::session::{AgentsPaths, TestAgentsHost};

const SOURCE: &[u8] = b"fn main() {}\n";

fn agents_fixture(cx: &mut TestAppContext, host: TestAgentsHost) -> (Fixture, AgentsPaths, std::sync::Arc<TestAgentsHost>) {
    let f = fixture(cx, Some(("main.rs", SOURCE)));
    settle(cx, &f, |r| r.session().state().current_source().is_some());
    let paths = AgentsPaths { agents: f.dir.path().join("config/lenz/agents.toml"), secrets: f.dir.path().join("config/lenz/secrets.toml") };
    let host = std::sync::Arc::new(host);
    let (p, h) = (paths.clone(), host.clone());
    cx.update(|cx| f.view.update(cx, |r, _| r.session.set_agents_env(p, h)));
    (f, paths, host)
}

fn title(v: &mut VisualTestContext, f: &Fixture) -> Option<&'static str> {
    f.view.read_with(v, |r, _| r.session().state().agents().map(|d| d.title()))
}

fn config_files(paths: &AgentsPaths) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(paths.agents.parent().unwrap()).map(|d| d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    names
}

fn focused_field(v: &mut VisualTestContext, f: &Fixture) -> Option<String> {
    f.view.read_with(v, |r, _| r.session().state().agents_sheet().and_then(|s| s.focus.map(|i| s.lines[i].label.clone())))
}

/// Tab until the form's focused field is `label`.
fn tab_to(v: &mut VisualTestContext, f: &Fixture, label: &str) {
    for _ in 0..16 {
        if focused_field(v, f).as_deref() == Some(label) { return; }
        v.simulate_keystrokes("tab");
    }
    panic!("no {label} field: {:?}", focused_field(v, f));
}

#[gpui::test]
fn gui_ai_agents_sets_up_a_detected_agent_by_keys_and_the_status_bar_names_it(cx: &mut TestAppContext) {
    let (f, paths, _) = agents_fixture(cx, TestAgentsHost { programs: vec!["claude"], ..Default::default() });
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(900.0), px(500.0)));
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.agent_button().is_none()), "nothing is read before an AI command");
    choose_menu_command(&mut v, &f, CommandId::AiAgents);
    assert!(f.view.read_with(&v, |r, _| matches!(r.modal, Some(Modal::Agents))));
    assert_eq!(title(&mut v, &f), Some("Choose an Agent"));
    draw(&mut v);
    v.simulate_keystrokes("enter");
    assert_eq!(title(&mut v, &f), Some("Add Agent"));
    v.simulate_keystrokes("enter");
    assert_eq!(title(&mut v, &f), Some("AI Agents"));
    let notice = f.view.read_with(&v, |r, _| r.session().state().agents().and_then(|d| d.notice().map(|n| n.text.clone())));
    assert_eq!(notice.as_deref(), Some("Saved claude; it is the default Agent"));
    draw(&mut v);
    let (button, label) = f.view.read_with(&v, |r, _| r.agent_button().map(|(b, label, _)| (b, label)).unwrap());
    assert_eq!(label, "AI: claude · remote");
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().state().agents().is_none()), "Escape on the list closes");
    // The status bar's Agent opens the dialog again.
    v.simulate_click(point(button.left() + px(2.0), button.top() + px(2.0)), Modifiers::default());
    assert_eq!(title(&mut v, &f), Some("AI Agents"));
    assert_eq!(config_files(&paths), ["agents.toml"]);
    assert_eq!(std::fs::read(f.dir.path().join("main.rs")).unwrap(), SOURCE);
}

#[gpui::test]
fn gui_ai_agents_form_masks_a_key_never_copies_it_and_survives_tiny_windows(cx: &mut TestAppContext) {
    let (f, paths, host) = agents_fixture(cx, TestAgentsHost::default());
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(900.0), px(500.0)));
    choose_menu_command(&mut v, &f, CommandId::AiAgents);
    v.simulate_keystrokes("m");
    assert_eq!(title(&mut v, &f), Some("Add Agent"));
    tab_to(&mut v, &f, "Kind");
    v.simulate_keystrokes("right right right");
    tab_to(&mut v, &f, "API key");
    for _ in 0..4 {
        if f.view.read_with(&v, |r, _| r.session().state().agents_sheet().is_some_and(|s| s.lines.iter().any(|l| l.label == "Key"))) { break; }
        v.simulate_keystrokes("right");
    }
    tab_to(&mut v, &f, "Key");
    v.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into())));
    type_text(&mut v, "sk-ant-secret");
    v.simulate_keystrokes("ctrl-a ctrl-c ctrl-x");
    assert_eq!(v.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text())).as_deref(), Some("before"), "a key is never copied");
    let (shown, line) = f.view.read_with(&v, |r, _| {
        let state = r.session().state();
        let sheet = state.agents_sheet().unwrap();
        let line = sheet.lines[sheet.focus.unwrap()].clone();
        (field_view(state.agents().unwrap(), state.agents_cursor()).unwrap().0, line)
    });
    assert_eq!((line.entry, line.value.chars().count()), (Entry::Secret, "sk-ant-secret".len()));
    assert!(shown.chars().all(|c| c == '•') && !shown.is_empty());

    for (w, h) in [(180.0, 90.0), (1.0, 1.0), (320.0, 200.0), (900.0, 500.0)] {
        v.simulate_resize(size(px(w), px(h)));
        v.simulate_keystrokes("end up");
        draw(&mut v);
        let ok = f.view.read_with(&v, |r, _| r.agents_layout().is_some_and(|l| l.first + l.visible <= l.sheet.lines.len()));
        assert!(ok, "the dialog lays out at {w}×{h}");
    }
    // Scrolled in a short window, Escape still steps back and then closes; nothing was saved.
    v.simulate_resize(size(px(500.0), px(150.0)));
    draw(&mut v);
    v.simulate_event(ScrollEvent { position: point(px(250.0), px(75.0)), delta: ScrollDelta::Lines(point(0.0, -10.0)), ..Default::default() });
    draw(&mut v);
    v.simulate_keystrokes("escape");
    assert_eq!(title(&mut v, &f), Some("Choose an Agent"));
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().state().agents().is_none()));
    assert!(config_files(&paths).is_empty(), "nothing was saved");
    assert!(host.keys.lock().unwrap().is_empty());
    assert_eq!(std::fs::read(f.dir.path().join("main.rs")).unwrap(), SOURCE);
}

#[gpui::test]
fn gui_ai_agents_buttons_run_through_the_core_and_a_disabled_one_says_why(cx: &mut TestAppContext) {
    let (f, paths, _) = agents_fixture(cx, TestAgentsHost::default());
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    let local = "default = \"local\"\n[agents.local]\nkind = \"openai-compatible\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"qwen\"\n";
    std::fs::write(&paths.agents, local).unwrap();
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(900.0), px(500.0)));
    choose_menu_command(&mut v, &f, CommandId::AiAgents);
    assert_eq!(title(&mut v, &f), Some("AI Agents"));
    draw(&mut v);
    let click = |v: &mut VisualTestContext, label: &str| {
        let b = f.view.read_with(v, |r, _| { let l = r.agents_layout().unwrap(); l.buttons.iter().find(|(_, i)| l.sheet.buttons[*i].label == label).map(|(b, _)| *b) })
            .unwrap_or_else(|| panic!("no {label} button"));
        v.simulate_click(point(b.left() + px(4.0), b.top() + px(4.0)), Modifiers::default());
        draw(v);
    };
    click(&mut v, "Set Default");
    let notice = f.view.read_with(&v, |r, _| r.session().state().agents().and_then(|d| d.notice().map(|n| (n.text.clone(), n.error))));
    assert_eq!(notice, Some(("local is the default already".into(), true)));
    click(&mut v, "Edit…");
    assert_eq!(title(&mut v, &f), Some("Edit Agent"));
    click(&mut v, "Cancel");
    assert_eq!(title(&mut v, &f), Some("AI Agents"));
    // A click outside keeps the dialog: a form never loses what was typed to a stray click.
    v.simulate_click(point(px(2.0), px(2.0)), Modifiers::default());
    assert_eq!(title(&mut v, &f), Some("AI Agents"));
    click(&mut v, "Close");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().state().agents().is_none()));
    assert_eq!(std::fs::read_to_string(&paths.agents).unwrap(), local);
}
