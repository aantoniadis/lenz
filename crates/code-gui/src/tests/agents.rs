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

const REMOTE: &str = "default = \"router\"\n[agents.router]\nkind = \"openai-compatible\"\nbase_url = \"https://openrouter.ai/api/v1\"\nmodel = \"qwen/qwen3-coder\"\napi_key_env = \"OPENROUTER_API_KEY\"\n";

fn consent_open(v: &mut VisualTestContext, f: &Fixture) -> bool {
    f.view.read_with(v, |r, _| matches!(r.modal, Some(Modal::StatusDetails { kind: Details::Consent, .. })))
}

fn ask(v: &mut VisualTestContext, f: &Fixture) {
    f.view.update(v, |r, _| r.ask_agent_for_test(code_core::session::AiFeature::Lineage, "this method and the code it calls")).unwrap();
}

fn sends(v: &mut VisualTestContext, f: &Fixture) -> Vec<String> {
    f.view.read_with(v, |r, _| r.session().agent_sends_for_test().to_vec())
}

#[gpui::test]
fn gui_ai_first_send_confirmation_holds_every_key_cancel_sends_nothing_and_send_is_remembered(cx: &mut TestAppContext) {
    let (f, paths, _) = agents_fixture(cx, TestAgentsHost::default());
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, REMOTE).unwrap();
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(900.0), px(500.0)));
    draw(&mut v);
    ask(&mut v, &f);
    assert!(consent_open(&mut v, &f));
    let text = f.view.read_with(&v, |r, _| match &r.modal { Some(Modal::StatusDetails { title, text, .. }) => format!("{title}\n{text}"), _ => String::new() });
    assert!(text.starts_with(code_core::session::CONSENT_TITLE) && text.contains("this method and the code it calls") && text.contains("openrouter.ai"), "{text}");
    assert_eq!(f.view.read_with(&v, |r, _| r.details_labels(Details::Consent)), ["Send (Enter)", "Cancel (Esc)"]);
    draw(&mut v);

    // The dialog keeps every key from the editor behind it; a held key never answers.
    v.simulate_keystrokes("x y z backspace ctrl-v");
    assert!(consent_open(&mut v, &f));
    assert!(f.view.read_with(&v, |r, _| !r.session().state().tab_dirty(r.session().state().active().unwrap().id())), "nothing typed reached the document");
    v.simulate_keystrokes("escape");
    assert!(!consent_open(&mut v, &f) && sends(&mut v, &f).is_empty(), "Escape sends nothing");
    assert_eq!(std::fs::read_to_string(&paths.agents).unwrap(), REMOTE, "and remembers nothing");

    // Tiny windows still draw it; C cancels; a click outside dismisses it, sending nothing.
    ask(&mut v, &f);
    for (w, h) in [(180.0, 90.0), (120.0, 40.0), (1.0, 1.0)] {
        v.simulate_resize(size(px(w), px(h)));
        draw(&mut v);
    }
    v.simulate_resize(size(px(900.0), px(500.0)));
    draw(&mut v);
    v.simulate_keystrokes("c");
    assert!(!consent_open(&mut v, &f) && sends(&mut v, &f).is_empty());
    ask(&mut v, &f);
    draw(&mut v);
    v.simulate_click(point(px(2.0), px(2.0)), Modifiers::default());
    assert!(!consent_open(&mut v, &f) && sends(&mut v, &f).is_empty(), "dismissed: nothing is sent");

    // A click on Send sends; in a project folder the answer is remembered.
    ask(&mut v, &f);
    draw(&mut v);
    let send = f.view.read_with(&v, |r, _| r.modal_layout().unwrap().details_buttons(r.char_w, &r.details_labels(Details::Consent))[0].center());
    v.simulate_click(send, Modifiers::default());
    assert!(!consent_open(&mut v, &f));
    assert_eq!(sends(&mut v, &f), ["router"]);
    let project = f.view.read_with(&v, |r, _| r.session().state().project().is_some());
    ask(&mut v, &f);
    assert_eq!(consent_open(&mut v, &f), !project, "a project remembers the answer; a lone file asks each time");
    if !project { v.simulate_keystrokes("enter"); }
    assert_eq!(sends(&mut v, &f), ["router", "router"]);
    assert_eq!(config_files(&paths), ["agents.toml"]);
    let path = f.dir.path().join("main.rs");
    assert_eq!(std::fs::read(path).unwrap(), SOURCE);
}

/// A `claude` in Lenz's terminal, as the installed one connects.
#[cfg(unix)]
#[gpui::test]
fn gui_the_claude_item_opens_the_question(cx: &mut TestAppContext) {
    use code_core::session::{ClaudeFolders, ClaudeStatus, StandInClaude};
    let (f, paths, _) = agents_fixture(cx, TestAgentsHost::default());
    let folders = ClaudeFolders { claude: Some(f.dir.path().join("claude")), runtime: f.dir.path().join("run") };
    for dir in ["claude", "run"] { std::fs::create_dir_all(f.dir.path().join(dir)).unwrap(); }
    let root = f.dir.path().to_owned();
    cx.update(|cx| f.view.update(cx, |r, cx| { r.session.set_claude_folders(folders); r.dispatch(Command::OpenRoot(root), cx); }));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(500.0)));
    draw(&mut v);
    let item = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.claude_button());
    assert_eq!(item(&mut v).map(|(_, status)| status), Some(ClaudeStatus::NotConnected));
    let _claude = StandInClaude::start(&f.view.read_with(&v, |r, _| r.session().claude_env_for_test()), 7).unwrap();
    settle(&mut v, &f, |r| r.session().claude_status() == Some(ClaudeStatus::Asks));
    v.simulate_resize(size(px(700.0), px(500.0)));
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().consent_text().is_none()), "it does not ask by itself");

    let (button, _) = item(&mut v).unwrap();
    v.simulate_click(point(button.left() + px(2.0), button.top() + px(2.0)), Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.modal.is_some() && r.session().consent_text().is_some()));
    v.simulate_keystrokes("enter");
    assert_eq!(item(&mut v).map(|(_, status)| status), Some(ClaudeStatus::Ready));
    assert!(std::fs::read_to_string(&paths.agents).unwrap().contains("send_to = [\"claude-code\"]"));

    // Connected, a click goes to the terminal; in a narrow window the item makes room before any other.
    let (button, _) = item(&mut v).unwrap();
    v.simulate_click(point(button.left() + px(2.0), button.top() + px(2.0)), Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.session().state().terminal().focused()));
    v.simulate_resize(size(px(320.0), px(400.0)));
    draw(&mut v);
    assert_eq!(item(&mut v), None);
    assert!(f.view.read_with(&v, |r, _| r.activity_button().is_some()));
}

/// The place in the next question Lenz puts into Claude's prompt: the file's name and its lines, from 0.
#[cfg(unix)]
pub(super) fn asked_about(claude: &mut code_core::session::StandInClaude) -> Option<(String, Option<u64>, Option<u64>)> {
    loop {
        let note = claude.told(std::time::Duration::from_millis(900))?;
        if note["method"] != "at_mentioned" { continue; }
        let of = &note["params"];
        return Some((of["filePath"].as_str().unwrap().rsplit('/').next().unwrap().to_owned(), of["lineStart"].as_u64(), of["lineEnd"].as_u64()));
    }
}

#[cfg(unix)]
#[gpui::test]
fn gui_ask_claude_by_the_key_and_from_both_menus(cx: &mut TestAppContext) {
    use code_core::session::{ClaudeFolders, ClaudeStatus, StandInClaude};
    let (f, _, _) = agents_fixture(cx, TestAgentsHost::default());
    let (root, run) = (f.dir.path().join("project"), f.dir.path().join("run"));
    for dir in [&root, &run] { std::fs::create_dir_all(dir).unwrap(); }
    let file = root.join("cart.txt");
    std::fs::write(&file, "one\ntwo\nthree\nfour\n").unwrap();
    std::fs::write(root.join("tax.txt"), "rate\n").unwrap();
    let (opened, shown) = (root.clone(), file.clone());
    cx.update(|cx| f.view.update(cx, |r, cx| { r.session.set_claude_folders(ClaudeFolders { claude: None, runtime: run }); r.dispatch(Command::OpenRoot(opened), cx); r.dispatch(Command::OpenRetained(shown), cx); }));
    settle(cx, &f, active_is("cart.txt"));
    settle(cx, &f, scanned);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1000.0), px(700.0)));
    draw(&mut v);
    let mut claude = StandInClaude::start(&f.view.read_with(&v, |r, _| r.session().claude_env_for_test()), 7).unwrap();
    settle(&mut v, &f, |r| r.session().claude_status() == Some(ClaudeStatus::Asks));

    // The key, before the answer: the question first, then the place.
    let text = f.view.read_with(&v, |r, _| r.panes[0].text);
    v.simulate_click(point(text.left() + px(4.0), text.top() + px(line_h() * 1.5)), Modifiers::default());
    v.simulate_keystrokes("shift-down alt-shift-a");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_some() && r.session().consent_text().is_some()));
    v.simulate_keystrokes("enter");
    assert_eq!(asked_about(&mut claude), Some(("cart.txt".into(), Some(1), Some(1))));
    v.simulate_keystrokes("shift-down shift-end alt-shift-a");
    assert_eq!(asked_about(&mut claude), Some(("cart.txt".into(), Some(1), Some(3))));

    // The editor's menu, for the lines that are selected where it opens.
    let press = |v: &mut VisualTestContext, position| v.simulate_event(gpui::MouseDownEvent { button: MouseButton::Right, position, modifiers: Modifiers::default(), click_count: 1, first_mouse: false });
    let choose = |v: &mut VisualTestContext, id: CommandId| {
        let at = f.view.read_with(v, |r, _| r.modal_rows().iter().filter(|row| row.0 != "—").position(|row| row.0 == id.label()).unwrap());
        for _ in 0..at { v.simulate_keystrokes("down"); }
        v.simulate_keystrokes("enter");
    };
    press(&mut v, point(text.left() + px(4.0), text.top() + px(line_h() * 2.5)));
    choose(&mut v, CommandId::AskClaudeAboutThis);
    assert_eq!(asked_about(&mut claude), Some(("cart.txt".into(), Some(1), Some(3))));

    // The explorer's, for the entry under the pointer and not the file in the editor.
    let row = f.view.read_with(&v, |r, _| r.session.state().tree_rows().position(|row| &*row.path == "tax.txt").unwrap() - r.tree_scroll);
    press(&mut v, point(px(90.0), px(toolbar_h() + line_h() * (row as f32 + 1.5))));
    choose(&mut v, CommandId::AskClaudeAboutEntry);
    assert_eq!(asked_about(&mut claude), Some(("tax.txt".into(), None, None)));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "one\ntwo\nthree\nfour\n");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().state().tabs().iter().all(|t| !r.session().state().tab_dirty(t.id()))));
}
