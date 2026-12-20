//! AI Agents… through the terminal's real keys, pastes, clicks, the wheel and resizes: the core's dialog and form, the
//! status bar's Agent, tiny terminals and dismissal from a scrolled dialog. Only `agents.toml` and the test's in-memory
//! keyring change.
use super::*;
use crate::app::Prompt;
use code_core::session::{AgentsPaths, CommandId, TestAgentsHost};

const SOURCE: &str = "fn main() {}\n";

fn agents_app(dir: &Path, host: TestAgentsHost) -> (App, AgentsPaths, Arc<TestAgentsHost>, std::path::PathBuf) {
    let root = dir.join("project");
    std::fs::create_dir_all(&root).unwrap();
    let main = root.join("main.rs");
    std::fs::write(&main, SOURCE).unwrap();
    let mut a = app(dir);
    a.dispatch(Command::OpenRoot(root));
    settle(&mut a, |a| a.session.state().project().is_some());
    a.dispatch(Command::OpenRetained(main.clone()));
    settle(&mut a, |a| a.session.state().current_source().is_some());
    let paths = AgentsPaths { agents: dir.join("config/lenz/agents.toml"), secrets: dir.join("config/lenz/secrets.toml") };
    let host = Arc::new(host);
    a.session.set_agents_env(paths.clone(), host.clone());
    (a, paths, host, main)
}

fn title(a: &App) -> Option<&'static str> {
    a.session.state().agents().map(|d| d.title())
}

fn open(a: &App) -> bool {
    a.modal.as_ref().is_some_and(|m| m.kind == Prompt::Agents)
}

/// AI Agents… from the command palette, as typed.
fn palette(a: &mut App) {
    key(a, KeyCode::F(10), KeyModifiers::NONE);
    a.handle(Event::Paste("AI Agents".into()));
    key(a, KeyCode::Enter, KeyModifiers::NONE);
}

fn press(a: &mut App, code: KeyCode) {
    key(a, code, KeyModifiers::NONE);
}

fn typed(a: &mut App, text: &str) {
    for c in text.chars() { key(a, KeyCode::Char(c), if c.is_uppercase() { KeyModifiers::SHIFT } else { KeyModifiers::NONE }); }
}

fn config_files(paths: &AgentsPaths) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(paths.agents.parent().unwrap()).map(|d| d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    names
}

fn focused_field(a: &App) -> Option<String> {
    a.session.state().agents_sheet().and_then(|s| s.focus.map(|i| s.lines[i].label.clone()))
}

fn tab_to(a: &mut App, label: &str) {
    for _ in 0..16 {
        if focused_field(a).as_deref() == Some(label) { return; }
        press(a, KeyCode::Tab);
    }
    panic!("no {label} field: {:?}", focused_field(a));
}

fn wheel(a: &mut App, down: bool, x: u16, y: u16) {
    a.handle(Event::Mouse(MouseEvent { kind: if down { MouseEventKind::ScrollDown } else { MouseEventKind::ScrollUp }, column: x, row: y, modifiers: KeyModifiers::NONE }));
}

fn button(a: &App, label: &str) -> ratatui::layout::Rect {
    let sheet = a.session.state().agents_sheet().unwrap();
    a.layout.agents_buttons.iter().find(|(_, i)| sheet.buttons[*i].label == label).map(|(r, _)| *r).unwrap_or_else(|| panic!("no {label} button"))
}

#[test]
fn tui_ai_agents_sets_up_a_detected_agent_by_keys_and_the_status_bar_names_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, paths, _, main) = agents_app(dir.path(), TestAgentsHost { programs: vec!["claude"], ..Default::default() });
    let screen = draw_screen(&mut a, 120, 24);
    assert!(!screen.contains("AI:"), "nothing is read before an AI command:\n{screen}");
    palette(&mut a);
    assert!(open(&a));
    assert_eq!(title(&a), Some("Choose an Agent"));
    let screen = draw_screen(&mut a, 120, 24);
    assert!(screen.contains("Choose an Agent") && screen.contains("Claude Code"), "{screen}");
    press(&mut a, KeyCode::Enter);
    assert_eq!(title(&a), Some("Add Agent"));
    press(&mut a, KeyCode::Enter);
    assert_eq!(title(&a), Some("AI Agents"));
    let notice = a.session.state().agents().and_then(|d| d.notice().map(|n| n.text.clone()));
    assert_eq!(notice.as_deref(), Some("Saved claude; it is the default Agent"));
    let screen = draw_screen(&mut a, 120, 24);
    assert!(screen.contains("AI: claude · remote"), "{screen}");
    press(&mut a, KeyCode::Esc);
    assert!(!open(&a) && a.session.state().agents().is_none(), "Escape on the list closes");
    // The status bar's Agent opens the dialog again.
    draw_screen(&mut a, 120, 24);
    let rect = a.layout.controls.iter().find(|(id, _)| *id == CommandId::AiAgents).map(|(_, r)| *r).expect("the Agent in the status bar");
    click(&mut a, rect.x + 1, rect.y);
    assert!(open(&a));
    assert_eq!(title(&a), Some("AI Agents"));
    assert_eq!(config_files(&paths), ["agents.toml"]);
    assert_eq!(std::fs::read_to_string(main).unwrap(), SOURCE);
}

#[test]
fn tui_ai_agents_form_masks_a_key_never_copies_it_and_survives_tiny_terminals() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, paths, host, main) = agents_app(dir.path(), TestAgentsHost::default());
    palette(&mut a);
    typed(&mut a, "m");
    assert_eq!(title(&a), Some("Add Agent"));
    // A paste lands in the focused field (the Name), never in the document behind the dialog.
    a.handle(Event::Paste("pasted".into()));
    let name = a.session.state().agents_sheet().and_then(|s| s.focus.map(|i| (s.lines[i].label.clone(), s.lines[i].value.clone())));
    assert!(name.as_ref().is_some_and(|(label, value)| label == "Name" && value.ends_with("pasted")), "{name:?}");
    tab_to(&mut a, "Kind");
    for _ in 0..3 { press(&mut a, KeyCode::Right); }
    tab_to(&mut a, "API key");
    for _ in 0..4 {
        if a.session.state().agents_sheet().is_some_and(|s| s.lines.iter().any(|l| l.label == "Key")) { break; }
        press(&mut a, KeyCode::Right);
    }
    tab_to(&mut a, "Key");
    typed(&mut a, "sk-ant-secret");
    a.copy = None;
    for c in ['a', 'c', 'x'] { key(&mut a, KeyCode::Char(c), KeyModifiers::CONTROL); }
    assert!(a.copy.is_none(), "a key is never copied");
    let sheet = a.session.state().agents_sheet().unwrap();
    let line = sheet.lines[sheet.focus.unwrap()].clone();
    assert_eq!(line.value.chars().count(), "sk-ant-secret".len(), "nor cut");
    assert!(line.value.chars().all(|c| c == '•'));
    let screen = draw_screen(&mut a, 120, 30);
    assert!(!screen.contains("sk-ant") && screen.contains("•••••"), "{screen}");

    for (w, h) in [(20, 6), (1, 1), (40, 10), (8, 3), (120, 30)] {
        draw_screen(&mut a, w, h);
        press(&mut a, KeyCode::End);
        press(&mut a, KeyCode::Up);
        let screen = draw_screen(&mut a, w, h);
        let m = a.modal.as_ref().unwrap();
        assert!(m.top <= a.layout.agents_max_scroll, "the dialog clamps its scroll at {w}×{h}");
        assert!(!screen.contains("sk-ant"));
    }
    // Scrolled in a short terminal, Escape still steps back and then closes; nothing was saved.
    draw_screen(&mut a, 60, 10);
    for _ in 0..5 { wheel(&mut a, true, 30, 5); }
    draw_screen(&mut a, 60, 10);
    assert!(a.modal.as_ref().unwrap().top > 0, "the wheel scrolls the dialog");
    press(&mut a, KeyCode::Esc);
    assert_eq!(title(&a), Some("Choose an Agent"));
    press(&mut a, KeyCode::Esc);
    assert!(!open(&a) && a.session.state().agents().is_none());
    assert!(config_files(&paths).is_empty(), "nothing was saved");
    assert!(host.keys.lock().unwrap().is_empty());
    assert_eq!(std::fs::read_to_string(main).unwrap(), SOURCE);
}

#[test]
fn tui_ai_agents_buttons_run_through_the_core_and_a_disabled_one_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, paths, _, main) = agents_app(dir.path(), TestAgentsHost::default());
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    let local = "default = \"local\"\n[agents.local]\nkind = \"openai-compatible\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"qwen\"\n";
    std::fs::write(&paths.agents, local).unwrap();
    palette(&mut a);
    assert_eq!(title(&a), Some("AI Agents"));
    let press_button = |a: &mut App, label: &str| {
        draw_screen(a, 120, 30);
        let r = button(a, label);
        click(a, r.x + 1, r.y);
    };
    press_button(&mut a, "Set Default");
    let notice = a.session.state().agents().and_then(|d| d.notice().map(|n| (n.text.clone(), n.error)));
    assert_eq!(notice, Some(("local is the default already".into(), true)));
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("local is the default already"), "{screen}");
    press_button(&mut a, "Edit…");
    assert_eq!(title(&a), Some("Edit Agent"));
    press_button(&mut a, "Cancel");
    assert_eq!(title(&a), Some("AI Agents"));
    // A click outside keeps the dialog; one on the selected Agent opens it, as a double click does in the GUI.
    click(&mut a, 0, 0);
    assert_eq!(title(&a), Some("AI Agents"));
    draw_screen(&mut a, 120, 30);
    let sheet = a.session.state().agents_sheet().unwrap();
    let row = a.layout.agents_lines.iter().find(|(_, i)| sheet.lines[*i].selected).map(|(r, _)| *r).unwrap();
    click(&mut a, row.x + 1, row.y);
    assert_eq!(title(&a), Some("Edit Agent"));
    press(&mut a, KeyCode::Esc);
    press_button(&mut a, "Close");
    assert!(!open(&a) && a.session.state().agents().is_none());
    assert_eq!(std::fs::read_to_string(&paths.agents).unwrap(), local);
    assert_eq!(std::fs::read_to_string(main).unwrap(), SOURCE);
}

const REMOTE: &str = "default = \"router\"\n[agents.router]\nkind = \"openai-compatible\"\nbase_url = \"https://openrouter.ai/api/v1\"\nmodel = \"qwen/qwen3-coder\"\napi_key_env = \"OPENROUTER_API_KEY\"\n";

fn consent_open(a: &App) -> bool {
    matches!(a.modal.as_ref().map(|m| &m.kind), Some(Prompt::Details { kind: crate::app::Details::Consent, .. }))
}

/// An AI command as the core runs it; the adapter shows its confirmation as it would after any dispatch.
fn ask(a: &mut App) {
    a.session.ask_agent_for_test(code_core::session::AiFeature::Lineage, "this method and the code it calls").unwrap();
    a.show_documentation();
}

#[test]
fn tui_ai_first_send_confirmation_holds_every_key_cancel_sends_nothing_and_send_is_remembered() {
    let d = tempfile::tempdir().unwrap();
    let (mut a, paths, _, main) = agents_app(d.path(), TestAgentsHost::default());
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, REMOTE).unwrap();
    ask(&mut a);
    assert!(consent_open(&a));
    let screen = draw_screen(&mut a, 100, 26);
    assert!(screen.contains(code_core::session::CONSENT_TITLE) && screen.contains("[Send Enter]") && screen.contains("[Cancel Esc]"), "{screen}");

    // The dialog keeps every key from the editor behind it.
    typed(&mut a, "xyz");
    key(&mut a, KeyCode::Char('v'), KeyModifiers::CONTROL);
    press(&mut a, KeyCode::Backspace);
    assert!(consent_open(&a));
    assert!(!a.session.state().tab_dirty(a.session.state().active().unwrap().id()), "nothing typed reached the document");
    press(&mut a, KeyCode::Esc);
    assert!(!consent_open(&a) && a.session.consent_text().is_none());
    assert!(a.session.agent_sends_for_test().is_empty(), "Escape sends nothing");
    assert_eq!(std::fs::read_to_string(&paths.agents).unwrap(), REMOTE, "and remembers nothing");

    // C cancels as well; tiny terminals still draw it and keep the buttons reachable.
    ask(&mut a);
    for (w, h) in [(20, 6), (8, 3), (1, 1)] { draw_screen(&mut a, w, h); }
    press(&mut a, KeyCode::Char('c'));
    assert!(!consent_open(&a) && a.session.agent_sends_for_test().is_empty());

    // A click on Send sends and remembers the destination for this project: the next command does not ask.
    ask(&mut a);
    draw_screen(&mut a, 100, 26);
    let send = a.layout.details_choices[0];
    click(&mut a, send.x + 1, send.y);
    assert!(!consent_open(&a));
    assert_eq!(a.session.agent_sends_for_test(), ["router"]);
    assert!(std::fs::read_to_string(&paths.agents).unwrap().contains("send_to = [\"openrouter.ai\"]"));
    ask(&mut a);
    assert!(!consent_open(&a), "the project agreed already");
    assert_eq!(a.session.agent_sends_for_test(), ["router", "router"]);
    assert_eq!(config_files(&paths), ["agents.toml"]);
    assert_eq!(std::fs::read_to_string(main).unwrap(), SOURCE);
}

/// A `claude` in Lenz's terminal, as the installed one connects.
#[cfg(unix)]
#[test]
fn the_claude_item_opens_the_question() {
    use code_core::session::{ClaudeFolders, ClaudeStatus, StandInClaude};
    let d = tempfile::tempdir().unwrap();
    let (mut a, paths, _, _) = agents_app(d.path(), TestAgentsHost::default());
    let folders = ClaudeFolders { claude: Some(d.path().join("claude")), runtime: d.path().join("run") };
    for dir in ["claude", "run"] { std::fs::create_dir_all(d.path().join(dir)).unwrap(); }
    a.session.set_claude_folders(folders);
    a.dispatch(Command::OpenRoot(d.path().join("project")));
    let item = |a: &mut App, width| {
        let screen = draw_screen(a, width, 26);
        let label = a.session.claude_status().unwrap().label();
        let at = a.session.claude_click().and_then(|id| a.layout.controls.iter().rfind(|(c, _)| *c == id).map(|(_, r)| *r));
        assert_eq!(at.is_some(), screen.contains(label), "{screen}");
        at
    };
    assert!(item(&mut a, 120).is_some());
    let _claude = StandInClaude::start(&a.session.claude_env_for_test(), 7).unwrap();
    settle(&mut a, |a| a.session.claude_status() == Some(ClaudeStatus::Asks));
    assert!(!consent_open(&a) && a.session.consent_text().is_none(), "it does not ask by itself");

    let rect = item(&mut a, 80).unwrap();
    click(&mut a, rect.x + 1, rect.y);
    draw_screen(&mut a, 80, 26);
    assert!(consent_open(&a));
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.session.claude_status(), Some(ClaudeStatus::Ready));
    assert!(std::fs::read_to_string(&paths.agents).unwrap().contains("send_to = [\"claude-code\"]"));

    // Connected, a click goes to the terminal; in a narrow one the item makes room before any other.
    let rect = item(&mut a, 120).unwrap();
    click(&mut a, rect.x + 1, rect.y);
    assert!(a.session.state().terminal().focused());
    for (width, shown) in [(100, true), (40, false)] { assert_eq!(item(&mut a, width).is_some(), shown, "{width}"); }
    for (w, h) in [(20, 6), (8, 3), (1, 1)] { draw_screen(&mut a, w, h); }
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
#[test]
fn ask_claude_by_the_key_and_from_both_menus() {
    use code_core::session::{ClaudeFolders, ClaudeStatus, StandInClaude};
    let d = tempfile::tempdir().unwrap();
    let (mut a, _, _, main) = agents_app(d.path(), TestAgentsHost::default());
    let (root, run) = (main.parent().unwrap().to_owned(), d.path().join("run"));
    std::fs::create_dir_all(&run).unwrap();
    let file = root.join("cart.txt");
    std::fs::write(&file, "one\ntwo\nthree\nfour\n").unwrap();
    std::fs::write(root.join("tax.txt"), "rate\n").unwrap();
    a.session.set_claude_folders(ClaudeFolders { claude: None, runtime: run });
    a.dispatch(Command::OpenRoot(root));
    a.dispatch(Command::OpenRetained(file.clone()));
    settle(&mut a, |a| a.session.state().current_source().is_some_and(|s| s.source().ends_with("cart.txt")) && a.session.state().project().is_some_and(|p| !p.refreshing() && p.rows().iter().any(|r| &*r.name == "tax.txt")));
    let mut claude = StandInClaude::start(&a.session.claude_env_for_test(), 7).unwrap();
    settle(&mut a, |a| a.session.claude_status() == Some(ClaudeStatus::Asks));
    draw_screen(&mut a, 110, 30);

    // The key, before the answer: the question first, then the place.
    let text = a.layout.panes[0].text;
    click(&mut a, text.x, text.y + 1);
    key(&mut a, KeyCode::Down, KeyModifiers::SHIFT);
    let ask = |a: &mut App| { key(a, KeyCode::Char('A'), KeyModifiers::ALT | KeyModifiers::SHIFT); draw_screen(a, 110, 30); };
    ask(&mut a);
    assert!(consent_open(&a));
    press(&mut a, KeyCode::Enter);
    assert_eq!(asked_about(&mut claude), Some(("cart.txt".into(), Some(1), Some(1))));
    key(&mut a, KeyCode::Down, KeyModifiers::SHIFT);
    key(&mut a, KeyCode::End, KeyModifiers::SHIFT);
    ask(&mut a);
    assert_eq!(asked_about(&mut claude), Some(("cart.txt".into(), Some(1), Some(3))));

    // The editor's menu, for the lines that are selected where it opens.
    let choose = |a: &mut App, id: CommandId| {
        let at = a.choices().iter().position(|c| c.label == id.label()).unwrap();
        for _ in 0..at { press(a, KeyCode::Down); }
        press(a, KeyCode::Enter);
        draw_screen(a, 110, 30);
    };
    mouse(&mut a, MouseButton::Right, text.x, text.y + 2);
    choose(&mut a, CommandId::AskClaudeAboutThis);
    assert_eq!(asked_about(&mut claude), Some(("cart.txt".into(), Some(1), Some(3))));

    // The explorer's, for the entry under the pointer and not the file in the editor.
    if a.layout.tree.width == 0 { a.run(CommandId::ToggleExplorer); draw_screen(&mut a, 110, 30); }
    let (row, area) = (a.session.state().tree_rows().position(|r| &*r.path == "tax.txt").unwrap() - a.tree_top, a.layout.tree);
    mouse(&mut a, MouseButton::Right, area.x + 1, area.y + row as u16);
    choose(&mut a, CommandId::AskClaudeAboutEntry);
    assert_eq!(asked_about(&mut claude), Some(("tax.txt".into(), None, None)));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "one\ntwo\nthree\nfour\n");
    assert!(a.modal.is_none() && a.session.state().tabs().iter().all(|t| !a.session.state().tab_dirty(t.id())));
}
