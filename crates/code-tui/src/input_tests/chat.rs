//! The chat pane through the terminal's real keys, pastes, clicks, drags and the wheel: opened from the command
//! palette beside the files, a question typed and sent, the answer's rows, its cited lines and Copy, the references'
//! chips, the pane's edge and its width, who has the keys, a dialog over it, narrow and tiny terminals, text that is
//! not Lenz's own, a window with no project, and AI Features off. A scripted Agent answers; no file changes.
use super::*;
use code_core::agent::chat::rows::{HINT_SEND as HINT, PLACEHOLDER};
use code_core::agent::chat::Status;
use code_core::session::lineage_demo::{CART, LOCAL, ORDERS};
use code_core::session::{AgentsPaths, ChatHit, ChipKind, CommandId, ScriptedAgent, TestAgentsHost};
use lenz_content::goto::LineColumn;
use std::sync::atomic::Ordering;

const ANSWER: &str = "## Why\n\n`qty` is **cast** with `to_i` in the cart.\n\n- one\n- two\n\n```ruby\ncount = qty.to_i\n```";
const REMOTE: &str = "default = \"router\"\n[agents.router]\nkind = \"openai-compatible\"\nbase_url = \"https://openrouter.ai/api/v1\"\nmodel = \"m\"\napi_key_env = \"OPENROUTER_API_KEY\"\n";

fn answer(text: &str, cites: &[(&str, u32, u32)]) -> String {
    let cites: Vec<_> = cites.iter().map(|(file, start, end)| serde_json::json!({"file": file, "start": start, "end": end})).collect();
    serde_json::json!({"answer": text, "cites": cites}).to_string()
}

pub(super) fn scripted(answers: Vec<String>) -> Arc<ScriptedAgent> { Arc::new(ScriptedAgent { answers, ..Default::default() }) }

/// A project with cart.rb open and an Agent from `config` whose run tries the script's answers in turn.
pub(super) fn chat_app(dir: &Path, config: &str, agent: Arc<ScriptedAgent>) -> (App, std::path::PathBuf) {
    let root = dir.join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("cart.rb"), CART).unwrap();
    std::fs::write(root.join("orders.rb"), ORDERS).unwrap();
    let mut a = app(dir);
    let paths = AgentsPaths { agents: dir.join("config/lenz/agents.toml"), secrets: dir.join("config/lenz/secrets.toml") };
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, config).unwrap();
    a.session.set_agents_env(paths, Arc::new(TestAgentsHost::default()));
    a.session.set_chat_env(agent);
    a.dispatch(Command::OpenRoot(root.clone()));
    // The whole scan, so what an `@word` lists is complete.
    settle(&mut a, |a| a.session.state().project().is_some_and(|p| !matches!(p.coverage(), code_core::project::Coverage::Scanning(_))));
    a.dispatch(Command::OpenRetained(root.join("cart.rb")));
    opened(&mut a, "cart.rb");
    (a, root)
}

pub(super) fn opened(a: &mut App, name: &str) {
    settle(a, |a| a.session.state().loading().is_none() && a.session.state().current_source().is_some_and(|d| d.source().ends_with(name)));
}

pub(super) fn palette(a: &mut App, label: &str) {
    key(a, KeyCode::F(10), KeyModifiers::NONE);
    a.handle(Event::Paste(label.into()));
    key(a, KeyCode::Enter, KeyModifiers::NONE);
}

fn press(a: &mut App, code: KeyCode) { key(a, code, KeyModifiers::NONE); }

pub(super) fn typed(a: &mut App, text: &str) { for c in text.chars() { press(a, KeyCode::Char(c)); } }

pub(super) fn lines(screen: &str, width: usize) -> Vec<String> { screen.chars().collect::<Vec<_>>().chunks(width).map(|r| r.iter().collect()).collect() }

pub(super) fn draft(a: &App) -> String { a.session.state().chat().map(|c| c.draft.clone()).unwrap_or_default() }

fn chips(a: &App) -> Vec<(String, ChipKind)> { a.session.state().chat_chips().iter().map(|c| (c.label(80), c.kind)).collect() }

fn status(a: &App) -> Option<Status> { a.session.state().chat().and_then(|c| c.turns.last()).map(|t| t.status.clone()) }

fn has(a: &App, hit: ChatHit) -> bool { a.layout.chat.controls.iter().any(|(_, h)| *h == hit) }

/// A cell of the drawn control: its second, which for a chip's `×` part is the `×` and for the chip is its name.
fn control(a: &App, hit: ChatHit) -> (u16, u16) {
    let (rect, _) = a.layout.chat.controls.iter().find(|(_, h)| *h == hit).unwrap_or_else(|| panic!("no {hit:?} control in {:?}", a.layout.chat.controls));
    (rect.x + u16::from(rect.width > 1), rect.y)
}

pub(super) fn press_control(a: &mut App, hit: ChatHit) {
    draw(a, 120, 30);
    let (x, y) = control(a, hit);
    click(a, x, y);
}

pub(super) fn mouse(a: &mut App, kind: MouseEventKind, x: u16, y: u16) {
    a.handle(Event::Mouse(MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE }));
}

/// Pastes and sends a question, then waits for how it ends.
fn ask(a: &mut App, question: &str) {
    a.handle(Event::Paste(question.into()));
    press(a, KeyCode::Enter);
    settle(a, |a| a.session.state().chat().is_some_and(|c| !c.turns.is_empty() && c.running().is_none()));
}

fn shot(a: &mut App, width: u16, height: u16, name: &str) { shot_of(a, width, height, name, |a| a.layout.chat.area); }

/// `area` as drawn in a dark and a light theme: every text cell is at least 4.5:1 on its ground, a canvas's marks and the
/// turns of its lines 3:1 (the borders, the rules and the scrollbar's thumb are not text). With `LENZ_SHOT_DIR` set, each screen is also written there as
/// `name`-theme.html (cells, colours, weights), to look at.
pub(super) fn shot_of(a: &mut App, width: u16, height: u16, name: &str, area: impl Fn(&App) -> ratatui::layout::Rect) {
    use lenz_content::theme::{contrast, ThemeCommand, ThemeSelection};
    use ratatui::style::{Color, Modifier};
    let rgb = |c: Color| if let Color::Rgb(r, g, b) = c { Some(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)) } else { None };
    for theme in ["github-light", "darcula"] {
        a.dispatch(Command::Theme(ThemeCommand::Select(ThemeSelection::from_id(theme).unwrap())));
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| a.draw(f)).unwrap();
        let (buffer, area) = (terminal.backend().buffer(), area(a));
        assert!(!area.is_empty(), "{name}: it is drawn");
        let mut text = 0;
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                let cell = &buffer[(x, y)];
                if cell.symbol().trim().is_empty() || ["─", "┃", "│"].contains(&cell.symbol()) { continue; }
                let (Some(fg), Some(bg)) = (rgb(cell.fg), rgb(cell.bg)) else { panic!("{name} in {theme}: {:?} at {x},{y} has no theme colour", cell.symbol()) };
                let least = if "◉○□●■━┊┼┤├┴┬╯╮╰╭╴↺".contains(cell.symbol()) { 3.0 } else { 4.5 };
                assert!(contrast(fg, bg) >= least, "{name} in {theme}: {:?} at {x},{y} is {:.2}:1 (#{fg:06x} on #{bg:06x})", cell.symbol(), contrast(fg, bg));
                text += 1;
            }
        }
        assert!(text > 20, "{name} in {theme}: its text was looked at");
        let Some(dir) = std::env::var_os("LENZ_SHOT_DIR") else { continue };
        let mut html = String::from("<meta charset=utf-8><pre style=\"font:16px/1.25 'JetBrains Mono',monospace;margin:0;display:inline-block\">");
        for (n, cell) in buffer.content.iter().enumerate() {
            let m = cell.modifier;
            let more = format!("{}{}{}", if m.contains(Modifier::BOLD) { ";font-weight:bold" } else { "" }, if m.contains(Modifier::ITALIC) { ";font-style:italic" } else { "" }, if m.contains(Modifier::UNDERLINED) { ";text-decoration:underline" } else { "" });
            let symbol = cell.symbol().replace('&', "&amp;").replace('<', "&lt;");
            html.push_str(&format!("<span style=\"color:#{:06x};background:#{:06x}{more}\">{symbol}</span>", rgb(cell.fg).unwrap_or(0xcccccc), rgb(cell.bg).unwrap_or(0x222222)));
            if (n + 1) % usize::from(width) == 0 { html.push('\n'); }
        }
        std::fs::write(Path::new(&dir).join(format!("{name}-{theme}.html")), html).unwrap();
    }
}

pub(super) fn unchanged(a: &mut App, root: &Path) {
    settle(a, |a| a.session.state().loading().is_none());
    assert_eq!(std::fs::read_to_string(root.join("cart.rb")).unwrap(), CART);
    assert_eq!(std::fs::read_to_string(root.join("orders.rb")).unwrap(), ORDERS);
    let d = a.session.state().current_source().expect("a document is open");
    let text = d.copy_range(0..d.len_bytes()).unwrap();
    assert!(text == CART || text == ORDERS, "the open document is unedited: {text:?}");
    assert!(a.session.state().tabs().iter().all(|t| !a.session.state().tab_dirty(t.id())), "no tab was edited");
}

#[test]
fn tui_chat_opens_beside_the_files_asks_and_shows_the_answer_its_cited_lines_and_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = chat_app(dir.path(), LOCAL, scripted(vec![answer(ANSWER, &[("cart.rb", 3, 3), ("orders.rb", 3, 4)])]));
    let screen = draw_screen(&mut a, 120, 30);
    let files = a.layout.reading;
    assert!(a.layout.chat.area.is_empty() && !screen.contains(PLACEHOLDER) && files.right() == 120, "nothing shows before AI Chat:\n{screen}");

    palette(&mut a, "AI Chat");
    assert_eq!(a.focus, Focus::Chat, "the pane takes the keys");
    let screen = draw_screen(&mut a, 120, 30);
    let pane = a.layout.chat.area;
    assert_eq!((pane.width, pane.right(), pane.y, pane.height), (40, 120, files.y, files.height), "the pane is the right column beside the files");
    assert_eq!((a.layout.reading.x, a.layout.reading.right()), (files.x, pane.x), "the files end where the pane starts");
    assert!(a.layout.panes.iter().all(|pane_geometry| pane_geometry.text.right() <= pane.x), "no file pane draws under it");
    let field = a.layout.chat.field;
    assert!(pane.contains(ratatui::layout::Position::new(field.x, field.y)) && field.bottom() < pane.bottom(), "the composer sits at the pane's foot: {field:?} in {pane:?}");
    for shown in [" Chat", "Chats", "×", PLACEHOLDER, HINT, "cart.rb ×", "Ask about this project."] { assert!(screen.contains(shown), "{shown} is missing:\n{screen}"); }
    assert_eq!(chips(&a), [("cart.rb ×".to_owned(), ChipKind::Follows)], "the editor's file goes with the question");

    // A question typed and sent with Enter; the answer is laid out from its Markdown.
    typed(&mut a, "Why ");
    ask(&mut a, "to_i?");
    assert_eq!(draft(&a), "");
    let screen = draw_screen(&mut a, 120, 30);
    if std::env::var_os("LENZ_SHOW").is_some() { for row in lines(&screen, 120) { eprintln!("{row}"); } }
    shot(&mut a, 120, 30, "chat-answer");
    for shown in ["Why to_i?", "with cart.rb", "local · qwen", " Copy ", "qty is cast with to_i in the cart.", "• one", "• two", "count = qty.to_i", "cart.rb:3  orders.rb:3–4", "Done in 1 turn"] {
        assert!(screen.contains(shown), "{shown} is missing:\n{screen}");
    }
    assert!(!screen.contains("##") && !screen.contains("**") && !screen.contains("```"), "the Markdown is laid out, not shown:\n{screen}");
    assert!(lines(&screen, 120).iter().all(|row| row.chars().count() == 120));
    assert_eq!(a.chat_scroll, 0, "the newest rows show");

    // Copy gives the answer as the Agent wrote it.
    press_control(&mut a, ChatHit::Copy(0));
    assert_eq!(a.copy.take().as_deref(), Some(ANSWER));
    assert_eq!(a.focus, Focus::Chat);
    // A cited line opens its file; the text takes the keys to read it, and the chat follows the file.
    press_control(&mut a, ChatHit::Cite { turn: 0, cite: 1 });
    opened(&mut a, "orders.rb");
    assert_eq!(a.focus, Focus::Text);
    assert_eq!(chips(&a), [("orders.rb ×".to_owned(), ChipKind::Follows)]);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Why to_i?") && !screen.contains(HINT), "the conversation stays, without the keys' hint:\n{screen}");
    unchanged(&mut a, &root);
}

#[test]
fn tui_chat_keys_go_to_the_composer_and_a_dismissed_menu_gives_them_back() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = chat_app(dir.path(), LOCAL, scripted(vec![answer("ok", &[])]));
    palette(&mut a, "AI Chat");
    draw(&mut a, 120, 30);
    // Typed and pasted text goes to the composer; a paste's line breaks are spaces.
    typed(&mut a, "ab:q");
    a.handle(Event::Paste(" one\ntwo".into()));
    assert_eq!(draft(&a), "ab:q one two");
    // The field's own keys edit it; Tab does nothing, and nothing reaches the document.
    press(&mut a, KeyCode::Home);
    press(&mut a, KeyCode::Delete);
    press(&mut a, KeyCode::End);
    press(&mut a, KeyCode::Backspace);
    press(&mut a, KeyCode::Left);
    typed(&mut a, "X");
    press(&mut a, KeyCode::Tab);
    press(&mut a, KeyCode::BackTab);
    press(&mut a, KeyCode::F(5));
    assert_eq!((draft(&a), a.focus), ("b:q one tXw".to_owned(), Focus::Chat));
    // Ctrl+A then a letter replaces it all.
    key(&mut a, KeyCode::Char('a'), KeyModifiers::CONTROL);
    typed(&mut a, "hi");
    assert_eq!(draft(&a), "hi");
    shot(&mut a, 120, 30, "chat-typed");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("hi") && !screen.contains(PLACEHOLDER), "{screen}");

    // The command menu opens over the pane and takes every key; dismissed, the composer has them again.
    press(&mut a, KeyCode::F(10));
    assert!(a.modal.is_some());
    typed(&mut a, "zz");
    a.handle(Event::Paste("pasted".into()));
    assert_eq!((draft(&a), a.modal.as_ref().map(|m| m.input.clone())), ("hi".to_owned(), Some("zzpasted".to_owned())));
    // A click on the pane under the dialog does nothing to it.
    draw(&mut a, 120, 30);
    let pane = a.layout.chat.area;
    click(&mut a, pane.right() - 2, pane.y);
    assert!(a.session.state().chat().is_some_and(|c| c.shown), "the close button under the dialog was not pressed");
    while a.modal.is_some() { press(&mut a, KeyCode::Esc); }
    typed(&mut a, "!");
    assert_eq!((draft(&a), a.focus), ("hi!".to_owned(), Focus::Chat));
    // Chosen from that menu, one of the chat's own commands leaves the keys in the composer; any other takes them.
    draw(&mut a, 120, 30);
    let width = a.layout.chat.area.width;
    palette(&mut a, CommandId::WidenChat.label());
    draw(&mut a, 120, 30);
    assert!(a.focus == Focus::Chat && a.layout.chat.area.width > width);
    palette(&mut a, CommandId::RelativeLineNumbers.label());
    assert_eq!(a.focus, Focus::Text);
    palette(&mut a, "AI Chat");
    assert!(a.focus == Focus::Chat && a.session.state().chat().is_some_and(|c| c.shown), "shown, the pane takes the keys");

    // Escape gives the keys back to the text; AI Chat takes them again, and from the pane hides it.
    press(&mut a, KeyCode::Esc);
    assert_eq!(a.focus, Focus::Text);
    shot(&mut a, 120, 30, "chat-without-the-keys");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("hi!") && !screen.contains(HINT), "{screen}");
    palette(&mut a, "AI Chat");
    assert!(a.focus == Focus::Chat && a.session.state().chat().is_some_and(|c| c.shown));
    palette(&mut a, "AI Chat");
    draw(&mut a, 120, 30);
    assert!(a.focus == Focus::Text && a.layout.chat.area.is_empty() && a.session.state().chat().is_some_and(|c| !c.shown && c.draft == "hi!"), "hidden, with what was typed kept");
    unchanged(&mut a, &root);
}

#[test]
fn tui_chat_has_the_keys_alone_and_hands_them_to_the_explorer_the_logs_the_terminal_and_the_text() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = chat_app(dir.path(), LOCAL, scripted(vec![]));
    palette(&mut a, "AI Chat");
    draw(&mut a, 120, 30);
    typed(&mut a, "a");
    assert_eq!(draft(&a), "a");
    // A press past the text's end: the caret goes after it.
    let composer = |a: &mut App| { draw(a, 120, 30); let field = a.layout.chat.field; click(a, field.right() - 2, field.y); draw(a, 120, 30); };
    // The explorer takes them with a click; AI Chat takes them back.
    settle(&mut a, |a| a.session.state().tree_rows().count() >= 2);
    draw(&mut a, 120, 30);
    let tree = a.layout.tree;
    click(&mut a, tree.x + 2, tree.y + 1);
    opened(&mut a, "orders.rb");
    press(&mut a, KeyCode::Up);
    assert_eq!((a.focus, draft(&a)), (Focus::Tree, "a".to_owned()), "keys in the explorer do not type in the chat");
    palette(&mut a, "AI Chat");
    assert!(a.chat_has_keys() && a.session.state().chat().is_some_and(|c| c.shown), "shown but without the keys, AI Chat gives them");
    // A press on Logs gives the log the keys; closed, the text has them and the composer does not take them back.
    draw(&mut a, 120, 30);
    let logs = a.layout.controls.iter().find(|(id, _)| *id == CommandId::ToggleActivityLog).expect("the status bar's Logs").1;
    click(&mut a, logs.x, logs.y);
    draw(&mut a, 120, 30);
    assert!(a.session.state().activity_log_shown() && a.log_focus && !a.chat_has_keys());
    typed(&mut a, "x");
    a.handle(Event::Paste("y".into()));
    assert_eq!(draft(&a), "a", "keys in the log do not type in the chat");
    press(&mut a, KeyCode::Esc);
    draw(&mut a, 120, 30);
    assert!(!a.log_focus && a.focus == Focus::Text && !a.chat_has_keys(), "the log let go: the keys are the text's");
    // A click in the composer takes them from the log's panel too.
    click(&mut a, logs.x, logs.y);
    draw(&mut a, 120, 30);
    if !a.session.state().activity_log_shown() { click(&mut a, logs.x, logs.y); }
    composer(&mut a);
    typed(&mut a, "b");
    assert_eq!((draft(&a), a.chat_has_keys(), a.log_focus), ("ab".to_owned(), true, false));
    let panel = a.layout.activity;
    click(&mut a, panel.x + 2, panel.y + 1);
    draw(&mut a, 120, 30);
    assert!(a.log_focus && a.focus == Focus::Text && !a.chat_has_keys(), "a press in the log's panel takes the keys for good");
    // The terminal takes them; a click in the composer takes them from it; a press in the terminal takes them again.
    composer(&mut a);
    a.dispatch(Command::Terminal(code_core::terminal::Command::Show));
    draw(&mut a, 120, 30);
    assert!(a.session.state().terminal().focused() && a.focus == Focus::Text && !a.chat_has_keys());
    composer(&mut a);
    typed(&mut a, "c");
    assert_eq!((draft(&a), a.chat_has_keys(), a.session.state().terminal().focused()), ("abc".to_owned(), true, false));
    let shell = a.layout.terminal.area;
    click(&mut a, shell.x + 2, shell.bottom() - 1);
    draw(&mut a, 120, 30);
    assert!(a.session.state().terminal().focused() && a.focus == Focus::Text && !a.chat_has_keys());
    // A click in the text gives them to the text; its keys never reach the composer.
    composer(&mut a);
    let text = a.layout.panes[0].text;
    click(&mut a, text.x + 8, text.y + 1);
    assert_eq!(a.focus, Focus::Text);
    press(&mut a, KeyCode::Down);
    assert_eq!(draft(&a), "abc");
    unchanged(&mut a, &root);
}

#[test]
fn tui_chat_references_are_kept_taken_off_and_offered_by_clicks_and_backspace() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = chat_app(dir.path(), LOCAL, scripted(vec![answer("ok", &[])]));
    std::fs::write(root.join("a_file_with_a_very_long_name_that_does_not_fit_the_pane_at_all.rb"), "x = 1\n").unwrap();
    palette(&mut a, "AI Chat");
    assert_eq!(chips(&a), [("cart.rb ×".to_owned(), ChipKind::Follows)]);
    // A click on the chip that follows the editor keeps the file; its × takes it off, and the chat follows again.
    press_control(&mut a, ChatHit::Pin);
    assert_eq!(chips(&a), [("cart.rb ×".to_owned(), ChipKind::Pinned)]);
    press_control(&mut a, ChatHit::Remove(0));
    assert_eq!(chips(&a), [("cart.rb ×".to_owned(), ChipKind::Follows)]);
    // Taken off while it follows, the file is offered; a click attaches it.
    press_control(&mut a, ChatHit::Remove(0));
    assert_eq!(chips(&a), [("+ cart.rb".to_owned(), ChipKind::Offered)]);
    shot(&mut a, 120, 30, "chat-offered");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("+ cart.rb") && !screen.contains("cart.rb ×"), "{screen}");
    press_control(&mut a, ChatHit::Pin);
    assert_eq!(chips(&a), [("cart.rb ×".to_owned(), ChipKind::Pinned)]);
    assert_eq!(a.focus, Focus::Chat, "the chips leave the keys in the composer");
    // Backspace in an empty composer takes the last reference off; with text it edits the text.
    typed(&mut a, "q");
    press(&mut a, KeyCode::Backspace);
    assert_eq!((draft(&a), chips(&a).len()), (String::new(), 1));
    press(&mut a, KeyCode::Backspace);
    assert_eq!(chips(&a), [("+ cart.rb".to_owned(), ChipKind::Offered)]);
    press(&mut a, KeyCode::Backspace);
    assert_eq!(chips(&a), [("+ cart.rb".to_owned(), ChipKind::Offered)], "nothing left to take off");

    // A name longer than the pane is cut and keeps its ×, inside the pane.
    a.dispatch(Command::OpenRetained(root.join("a_file_with_a_very_long_name_that_does_not_fit_the_pane_at_all.rb")));
    opened(&mut a, "a_file_with_a_very_long_name_that_does_not_fit_the_pane_at_all.rb");
    palette(&mut a, "Add Selection to Chat");
    let screen = draw_screen(&mut a, 120, 30);
    let pane = a.layout.chat.area;
    let in_pane = |row: &String| row.chars().skip(usize::from(pane.x)).collect::<String>();
    let chip = lines(&screen, 120).iter().map(in_pane).find(|row| row.contains("… ×")).unwrap_or_else(|| panic!("the long file's chip:\n{screen}"));
    assert!(chip.contains("a_file_with_a_very_long_name") && chips(&a).iter().any(|(_, kind)| *kind == ChipKind::Pinned), "{chip}");
    let (rect, _) = a.layout.chat.controls.iter().find(|(_, hit)| *hit == ChatHit::Remove(0)).unwrap();
    assert!(rect.right() < pane.right() && rect.x > pane.x, "{rect:?} in {pane:?}");
    assert_eq!(std::fs::read_to_string(root.join("cart.rb")).unwrap(), CART);
}

#[test]
fn tui_chat_edge_drags_its_width_and_widen_and_narrow_step_it_within_the_files_room() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = chat_app(dir.path(), LOCAL, scripted(vec![answer("ok", &[])]));
    palette(&mut a, "AI Chat");
    draw(&mut a, 120, 30);
    let pane = a.layout.chat.area;
    let room = pane.width + a.layout.reading.width;
    assert_eq!((pane.width, a.session.state().layout().chat_columns), (40, None));
    // A press on the edge without a drag changes nothing.
    mouse(&mut a, MouseEventKind::Down(MouseButton::Left), pane.x, pane.y + 3);
    mouse(&mut a, MouseEventKind::Up(MouseButton::Left), pane.x, pane.y + 3);
    assert_eq!(a.session.state().layout().chat_columns, None);
    // Dragged left it widens, and the files follow as it moves; the width is remembered at release.
    mouse(&mut a, MouseEventKind::Down(MouseButton::Left), pane.x, pane.y + 3);
    mouse(&mut a, MouseEventKind::Drag(MouseButton::Left), pane.x - 10, pane.y + 5);
    draw(&mut a, 120, 30);
    assert_eq!((a.layout.chat.area.width, a.layout.reading.right()), (50, pane.x - 10));
    mouse(&mut a, MouseEventKind::Up(MouseButton::Left), pane.x - 10, pane.y + 5);
    assert_eq!((a.session.state().layout().chat_columns, a.focus), (Some(50), Focus::Chat), "the edge leaves the keys where they were");
    // Past either end it stops where the files, and the pane, keep their columns.
    for (to, width) in [(0, room - 24), (119, 24)] {
        draw(&mut a, 120, 30);
        let at = a.layout.chat.area.x;
        mouse(&mut a, MouseEventKind::Down(MouseButton::Left), at, pane.y + 3);
        mouse(&mut a, MouseEventKind::Drag(MouseButton::Left), to, pane.y + 3);
        mouse(&mut a, MouseEventKind::Up(MouseButton::Left), to, pane.y + 3);
        draw(&mut a, 120, 30);
        assert_eq!((a.layout.chat.area.width, a.session.state().layout().chat_columns), (width, Some(u32::from(width))));
    }
    // Widen Chat and Narrow Chat step it, from the pane's composer too, and stop at the same ends.
    palette(&mut a, "Widen Chat");
    palette(&mut a, "Widen Chat");
    draw(&mut a, 120, 30);
    assert_eq!((a.layout.chat.area.width, a.focus), (28, Focus::Chat));
    palette(&mut a, "Narrow Chat");
    for _ in 0..4 { palette(&mut a, "Narrow Chat"); }
    draw(&mut a, 120, 30);
    assert_eq!(a.layout.chat.area.width, 24);
    for _ in 0..40 { a.run(CommandId::WidenChat); draw(&mut a, 120, 30); }
    assert_eq!((a.layout.chat.area.width, a.layout.reading.width), (room - 24, 24));
    // A smaller terminal keeps the files their columns whatever was remembered.
    draw(&mut a, 90, 20);
    assert!(a.layout.reading.width >= 24 && a.layout.chat.area.width >= 24, "{:?} {:?}", a.layout.reading, a.layout.chat.area);
    // A dialog opened in the middle of a drag ends it with the width from before.
    draw(&mut a, 120, 30);
    let (at, before) = (a.layout.chat.area.x, a.session.state().layout().chat_columns);
    mouse(&mut a, MouseEventKind::Down(MouseButton::Left), at, pane.y + 3);
    mouse(&mut a, MouseEventKind::Drag(MouseButton::Left), at + 6, pane.y + 3);
    press(&mut a, KeyCode::F(10));
    mouse(&mut a, MouseEventKind::Drag(MouseButton::Left), at + 12, pane.y + 3);
    mouse(&mut a, MouseEventKind::Up(MouseButton::Left), at + 12, pane.y + 3);
    press(&mut a, KeyCode::Esc);
    draw(&mut a, 120, 30);
    assert_eq!((a.session.state().layout().chat_columns, a.layout.chat.area.x), (before, at));
    unchanged(&mut a, &root);
}

#[test]
fn tui_chat_scrolls_by_keys_and_the_wheel_within_its_rows_and_a_sent_question_shows_the_newest() {
    let dir = tempfile::tempdir().unwrap();
    let long = (1..=40).map(|n| format!("Paragraph {n} of the answer.")).collect::<Vec<_>>().join("\n\n");
    let (mut a, root) = chat_app(dir.path(), LOCAL, scripted(vec![answer(&long, &[])]));
    palette(&mut a, "AI Chat");
    ask(&mut a, "Tell me");
    let screen = draw_screen(&mut a, 120, 30);
    let most = a.layout.chat.most;
    assert!(most > 40 && screen.contains("Paragraph 40") && !screen.contains("Paragraph 1 of"), "the newest rows show, {most} above them:\n{screen}");
    // End moves the composer's caret, Up scrolls the conversation.
    typed(&mut a, "next");
    press(&mut a, KeyCode::End);
    press(&mut a, KeyCode::Up);
    assert_eq!((a.chat_scroll, draft(&a)), (1, "next".to_owned()));
    press(&mut a, KeyCode::PageUp);
    let page = usize::from(a.layout.chat.body.height) - 1;
    assert_eq!(a.chat_scroll, 1 + page);
    for _ in 0..200 { press(&mut a, KeyCode::Up); }
    assert_eq!(a.chat_scroll, most, "Up stops at the first row");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Tell me") && screen.contains("with cart.rb") && screen.contains("Paragraph 1 of") && !screen.contains("Paragraph 40"), "{screen}");
    // A shorter terminal shows fewer rows: the scroll stays within them, and grows back no further than they go.
    draw(&mut a, 120, 12);
    assert!(a.chat_scroll <= a.layout.chat.most && a.layout.chat.most > most);
    draw(&mut a, 120, 30);
    assert!(a.chat_scroll <= a.layout.chat.most);
    for _ in 0..200 { press(&mut a, KeyCode::PageDown); }
    assert_eq!(a.chat_scroll, 0);
    // The wheel over the pane scrolls it, and nothing else.
    let (body, top) = (a.layout.chat.body, a.session.state().active().unwrap().top_line());
    mouse(&mut a, MouseEventKind::ScrollUp, body.x + 2, body.y + 2);
    assert_eq!((a.chat_scroll, a.session.state().active().unwrap().top_line()), (3, top));
    for _ in 0..200 { mouse(&mut a, MouseEventKind::ScrollUp, body.x + 2, body.y + 2); }
    assert_eq!(a.chat_scroll, most);
    mouse(&mut a, MouseEventKind::ScrollDown, body.x + 2, body.y + 2);
    assert_eq!(a.chat_scroll, most - 3);
    // A question sent from a scrolled view shows at the newest rows; Escape from a scrolled pane leaves it drawn.
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.chat_scroll, 0);
    settle(&mut a, |a| a.session.state().chat().is_some_and(|c| c.turns.len() == 2 && c.running().is_none()));
    draw(&mut a, 120, 30);
    assert_eq!(a.chat_scroll, 0, "the answer arrives under the question");
    for _ in 0..5 { press(&mut a, KeyCode::Up); }
    press(&mut a, KeyCode::Esc);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(a.focus == Focus::Text && a.chat_scroll == 5 && screen.contains("Chats"), "{screen}");
    // × closes a scrolled pane; shown again it draws within its rows.
    press_control(&mut a, ChatHit::Close);
    draw(&mut a, 120, 30);
    assert!(a.layout.chat.area.is_empty() && a.session.state().chat().is_some_and(|c| !c.shown));
    palette(&mut a, "AI Chat");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(a.focus == Focus::Chat && a.chat_scroll <= a.layout.chat.most && screen.contains("Chats"), "{screen}");
    unchanged(&mut a, &root);
}

#[test]
fn tui_chat_cancels_a_running_answer_shows_a_failed_one_and_closes_by_clicks() {
    // The Agent's run has nothing Lenz accepts: released, the question fails.
    let agent = Arc::new(ScriptedAgent::default());
    agent.hold.store(true, Ordering::Relaxed);
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = chat_app(dir.path(), LOCAL, agent.clone());
    palette(&mut a, "AI Chat");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(!has(&a, ChatHit::Cancel) && screen.contains(HINT), "idle: no Cancel, and the keys' hint:\n{screen}");
    a.handle(Event::Paste("Why?".into()));
    press(&mut a, KeyCode::Enter);
    let asked = agent.clone();
    settle(&mut a, move |_| asked.asked.lock().unwrap().len() == 1);
    shot(&mut a, 120, 30, "chat-running");
    assert!(a.next_deadline().is_some_and(|at| at <= std::time::Instant::now() + code_core::agent::wait::TICK), "a light moves over what it does now");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(has(&a, ChatHit::Cancel) && screen.contains(" Cancel ") && !screen.contains(HINT) && !screen.contains(" Copy "), "running: Cancel shows, no answer yet:\n{screen}");
    // Enter while it runs sends nothing more and keeps what is typed.
    typed(&mut a, "And then?");
    press(&mut a, KeyCode::Enter);
    assert_eq!((draft(&a), a.session.state().chat().map(|c| c.turns.len())), ("And then?".to_owned(), Some(1)));
    key(&mut a, KeyCode::Char('a'), KeyModifiers::CONTROL);
    press(&mut a, KeyCode::Backspace);
    // Cancel stops it, the question returns to the composer, and the late answer changes nothing.
    press_control(&mut a, ChatHit::Cancel);
    assert_eq!((status(&a), draft(&a), a.focus), (Some(Status::Cancelled), "Why?".to_owned(), Focus::Chat));
    agent.hold.store(false, Ordering::Relaxed);
    settle(&mut a, |a| a.session.state().loading().is_none());
    draw(&mut a, 120, 30);
    assert!(status(&a) == Some(Status::Cancelled) && !has(&a, ChatHit::Cancel), "nothing runs, nothing to cancel");
    shot(&mut a, 120, 30, "chat-cancelled");
    assert!(a.agent_light.is_none(), "nothing runs: nothing is drawn again and again");
    // Sent again and not held, it fails: the pane says why and offers no Copy for it.
    press(&mut a, KeyCode::Enter);
    settle(&mut a, |a| a.session.state().chat().is_some_and(|c| c.turns.len() == 2 && c.running().is_none()));
    assert!(matches!(status(&a), Some(Status::Failed(_))), "{:?}", status(&a));
    shot(&mut a, 120, 30, "chat-failed");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("No result") && !has(&a, ChatHit::Copy(1)) && !screen.contains(" Copy "), "{screen}");
    // New Chat starts over; × hides the pane and gives the keys back to the text.
    press_control(&mut a, ChatHit::New);
    assert!(a.session.state().chat().is_some_and(|c| c.turns.is_empty()) && a.focus == Focus::Chat);
    draw(&mut a, 120, 30);
    assert!(!has(&a, ChatHit::New), "an empty chat has nothing to start over");
    press_control(&mut a, ChatHit::Close);
    draw(&mut a, 120, 30);
    assert!(a.focus == Focus::Text && a.layout.chat.area.is_empty() && a.layout.reading.right() == 120 && a.session.state().chat().is_some_and(|c| !c.shown));
    unchanged(&mut a, &root);
}

#[test]
fn tui_chat_first_send_confirmation_takes_the_keys_and_gives_them_back_to_the_composer() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = chat_app(dir.path(), REMOTE, scripted(vec![answer("ok then", &[])]));
    palette(&mut a, "AI Chat");
    a.handle(Event::Paste("Why?".into()));
    press(&mut a, KeyCode::Enter);
    settle(&mut a, |a| a.session.consent_text().is_some());
    let screen = draw_screen(&mut a, 120, 30);
    assert!(a.modal.is_some() && screen.contains(code_core::session::CONSENT_TITLE), "{screen}");
    // The dialog holds every key: nothing reaches the composer or the document.
    typed(&mut a, "xyz");
    a.handle(Event::Paste("pasted".into()));
    assert_eq!(draft(&a), "");
    press(&mut a, KeyCode::Esc);
    settle(&mut a, |a| a.session.state().chat().is_some_and(|c| c.running().is_none()));
    assert!(a.session.chat_sent_for_test().is_empty(), "Escape sends nothing");
    assert_eq!((status(&a), draft(&a), a.focus), (Some(Status::Cancelled), "Why?".to_owned(), Focus::Chat), "the question is back in the composer, which has the keys");
    // Sent again and confirmed, it is answered; what is typed next goes to the composer.
    press(&mut a, KeyCode::Enter);
    settle(&mut a, |a| a.session.consent_text().is_some());
    draw(&mut a, 120, 30);
    press(&mut a, KeyCode::Enter);
    settle(&mut a, |a| a.session.state().chat().is_some_and(|c| c.turns.len() == 2 && c.running().is_none()));
    assert_eq!(a.session.chat_sent_for_test().len(), 1);
    typed(&mut a, "more");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(a.modal.is_none() && draft(&a) == "more" && a.focus == Focus::Chat && screen.contains("ok then"), "{screen}");
    unchanged(&mut a, &root);
}

#[test]
fn tui_chat_survives_tiny_terminals_and_shows_alone_where_the_files_have_no_room() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = chat_app(dir.path(), LOCAL, scripted(vec![answer(ANSWER, &[("cart.rb", 3, 3)])]));
    palette(&mut a, "AI Chat");
    ask(&mut a, "Why to_i?");
    typed(&mut a, "a draft long enough to wrap in a narrow composer, more than once");
    for (w, h) in [(120u16, 30u16), (90, 24), (80, 10), (72, 8), (60, 6), (48, 5), (40, 12), (30, 8), (20, 6), (16, 4), (12, 4), (8, 3), (3, 2), (1, 1)] {
        for keys in [true, false] {
            if keys { a.focus = Focus::Chat; } else { a.focus = Focus::Text; }
            let screen = draw_screen(&mut a, w, h);
            let (pane, files, field, body) = (a.layout.chat.area, a.layout.reading, a.layout.chat.field, a.layout.chat.body);
            assert!(pane.right() <= w && pane.bottom() <= h, "{w}x{h}: {pane:?}");
            if pane.is_empty() {
                assert!(a.focus == Focus::Text && !screen.contains(PLACEHOLDER) && !screen.contains("Chats"), "{w}x{h}: a pane that is not drawn has no keys");
                continue;
            }
            assert!(pane.width >= 12 && pane.height >= 4 && body.height >= 1 && field.height >= 1, "{w}x{h}: {pane:?} {body:?} {field:?}");
            assert!(field.x > pane.x && field.right() < pane.right() && field.y >= body.bottom() && field.bottom() < pane.bottom(), "{w}x{h}: {field:?} in {pane:?} under {body:?}");
            assert!(a.layout.chat.controls.iter().all(|(rect, _)| rect.x > pane.x && rect.right() <= pane.right() && rect.y >= pane.y && rect.bottom() <= pane.bottom()), "{w}x{h}: {:?}", a.layout.chat.controls);
            assert!(has(&a, ChatHit::Close), "{w}x{h}: the pane can always be closed");
            // Beside the files both keep their columns; without room for both the pane shows alone, with the keys.
            if files.width > 0 { assert!(files.width >= 24 && pane.width >= 24, "{w}x{h}: {files:?} {pane:?}"); } else { assert!(keys, "{w}x{h}"); }
            assert!(a.chat_scroll <= a.layout.chat.most);
        }
    }
    // Where it shows alone, Escape gives the files their columns back and AI Chat brings the pane again.
    a.focus = Focus::Chat;
    draw(&mut a, 40, 12);
    assert!(a.layout.reading.width == 0 && !a.layout.chat.area.is_empty());
    press(&mut a, KeyCode::Up);
    press(&mut a, KeyCode::Esc);
    draw(&mut a, 40, 12);
    assert!(a.focus == Focus::Text && a.layout.chat.area.is_empty() && a.layout.reading.width > 0 && a.session.state().chat().is_some_and(|c| c.shown));
    palette(&mut a, "AI Chat");
    draw(&mut a, 40, 12);
    assert!(a.focus == Focus::Chat && !a.layout.chat.area.is_empty());
    // A click in the composer puts the caret there.
    draw(&mut a, 120, 30);
    let field = a.layout.chat.field;
    click(&mut a, field.x + 3, field.y);
    typed(&mut a, "|");
    assert!(draft(&a).starts_with("a |draft"), "{}", draft(&a));
    unchanged(&mut a, &root);
}

#[test]
fn tui_chat_draws_no_control_or_reordering_character_from_an_answer_or_a_file_name() {
    let dir = tempfile::tempdir().unwrap();
    // An answer that would set the clipboard, clear the screen and reorder a line, citing a file named to mislead.
    let hostile = "Run \u{1b}]52;c;ZXZpbA==\u{7} now\u{1b}[2J.\n\n`safe\u{202e}txt.exe` is \u{9b}31m**fine**\r\n\n```\nrm -rf\u{1b}[1A /\n```";
    let name = "a\u{202e}br.rb";
    let (mut a, root) = chat_app(dir.path(), LOCAL, scripted(vec![answer(hostile, &[(name, 1, 1)])]));
    std::fs::write(root.join(name), "x = 1\n").unwrap();
    a.dispatch(Command::OpenRetained(root.join(name)));
    opened(&mut a, name);
    palette(&mut a, "AI Chat");
    press_control(&mut a, ChatHit::Pin);
    ask(&mut a, "Is it safe?");
    assert!(a.session.state().chat().is_some_and(|c| c.turns[0].answer.as_deref() == Some(hostile) && c.turns[0].cites.len() == 1), "{:?}", status(&a));
    // What a run reports also shows in the status bar and in Logs: an endpoint's error is not Lenz's own text either.
    a.dispatch(Command::Notice("Chat: the endpoint said \u{1b}]0;title\u{7}no\u{202e}".into()));
    a.run(CommandId::ToggleActivityLog);
    for (w, h) in [(120u16, 30u16), (60, 20), (40, 12)] {
        a.focus = Focus::Chat;
        a.log_focus = false;
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| a.draw(f)).unwrap();
        let pane = a.layout.chat.area;
        assert!(!pane.is_empty(), "{w}x{h}");
        let buffer = terminal.backend().buffer();
        // Nothing on the whole screen: the pane, the tabs and the explorer with the file's name, the status bar, Logs.
        let screen: String = buffer.content.iter().map(|c| c.symbol()).collect();
        assert!(!screen.chars().any(lenz_content::display::hides_text), "{w}x{h}: a hidden character reached the terminal: {:?}", screen.chars().filter(|c| lenz_content::display::hides_text(*c)).collect::<String>());
        if h == 30 { assert!(screen.contains("the endpoint said") && a.session.state().activity_log_shown(), "the report shows in Logs: {screen}"); }
        let mut shown = String::new();
        for y in pane.y..pane.bottom() { for x in pane.x..pane.right() { shown.push_str(buffer[(x, y)].symbol()); } }
        assert!(shown.contains("a\u{fffd}br.rb ×"), "{w}x{h}: what was hidden shows as a mark: {shown}");
        if h == 30 { assert!(shown.contains("\u{fffd}]52;c;ZXZpbA==\u{fffd} now\u{fffd}[2J.") && shown.contains("safe\u{fffd}txt.exe") && shown.contains("rm -rf\u{fffd}[1A /"), "the answer's text shows beside the marks: {shown}"); }
    }
    // Copy still gives the answer as the Agent wrote it.
    press_control(&mut a, ChatHit::Copy(0));
    assert_eq!(a.copy.take().as_deref(), Some(hostile));
    assert_eq!(std::fs::read_to_string(root.join("cart.rb")).unwrap(), CART);
}

#[test]
fn tui_chat_in_a_window_with_no_project_takes_the_keys_from_the_welcome_screen() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = App::with_text_input(config(dir.path()), None, false);
    let paths = AgentsPaths { agents: dir.path().join("config/lenz/agents.toml"), secrets: dir.path().join("config/lenz/secrets.toml") };
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    a.session.set_agents_env(paths, Arc::new(TestAgentsHost::default()));
    a.session.set_chat_env(scripted(vec![answer("ok", &[])]));
    draw(&mut a, 100, 24);
    assert!(a.session.state().active().is_none() && a.session.state().project().is_none() && !a.session.state().start_items().is_empty(), "the welcome screen");
    palette(&mut a, "AI Chat");
    let screen = draw_screen(&mut a, 100, 24);
    assert!(a.focus == Focus::Chat && !a.layout.chat.area.is_empty() && screen.contains(PLACEHOLDER) && chips(&a).is_empty(), "{screen}");
    // Up, Down and Enter are the pane's: no start item is chosen or run.
    let selected = a.session.state().start_selected();
    typed(&mut a, "hi");
    press(&mut a, KeyCode::Down);
    press(&mut a, KeyCode::Down);
    press(&mut a, KeyCode::Up);
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.session.state().start_selected(), selected);
    assert!(a.modal.is_none() && a.session.state().active().is_none(), "Enter ran no start item");
    assert!(a.session.state().chat().is_some_and(|c| c.turns.is_empty() && c.draft == "hi") && a.session.chat_sent_for_test().is_empty(), "a question needs a project folder: nothing was sent");
    let screen = draw_screen(&mut a, 100, 24);
    assert!(screen.contains(code_core::session::LINEAGE_NO_PROJECT), "the status line says why:\n{screen}");
    for (w, h) in [(20, 6), (8, 3), (1, 1)] { draw(&mut a, w, h); }
    press(&mut a, KeyCode::Esc);
    press_control(&mut a, ChatHit::Close);
    draw(&mut a, 100, 24);
    assert!(a.focus == Focus::Text && a.layout.chat.area.is_empty());
}

#[test]
fn tui_ai_features_off_takes_the_chat_pane_and_its_commands_away() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = chat_app(dir.path(), LOCAL, scripted(vec![answer(ANSWER, &[])]));
    palette(&mut a, "AI Chat");
    ask(&mut a, "Why to_i?");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Why to_i?") && a.focus == Focus::Chat, "{screen}");
    // From the composer the palette still reads the setting.
    palette(&mut a, "AI Features");
    assert!(!a.session.state().ai_on() && a.session.state().chat().is_none());
    let screen = draw_screen(&mut a, 120, 30);
    assert!(a.focus == Focus::Text && a.layout.chat.area.is_empty() && a.layout.reading.right() == 120, "the files have the pane's columns back");
    for gone in ["Why to_i?", "Chats", PLACEHOLDER, HINT] { assert!(!screen.contains(gone), "{gone} still shows:\n{screen}"); }
    press(&mut a, KeyCode::F(10));
    let labels: Vec<String> = a.choices().into_iter().map(|c| c.label).collect();
    for id in [CommandId::AiChat, CommandId::ChatNew, CommandId::ChatAddSelection, CommandId::ChatCopyAnswer, CommandId::ChatCopySelection, CommandId::WidenChat, CommandId::NarrowChat] {
        assert!(!labels.iter().any(|l| l.ends_with(id.label())), "{} is offered while AI is off", id.label());
    }
    press(&mut a, KeyCode::Esc);
    palette(&mut a, "AI Chat");
    assert!(a.session.state().chat().is_none() && a.focus == Focus::Text, "a typed AI command finds nothing to run");
    while a.modal.is_some() { press(&mut a, KeyCode::Esc); }
    // On again, the conversation is gone and nothing shows by itself.
    palette(&mut a, "AI Features");
    draw(&mut a, 120, 30);
    assert!(a.session.state().ai_on() && a.session.state().chat().is_none() && a.layout.chat.area.is_empty());
    palette(&mut a, "AI Chat");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(a.focus == Focus::Chat && screen.contains(PLACEHOLDER) && !screen.contains("Why to_i?"), "{screen}");
    unchanged(&mut a, &root);
}

/// A frame's cost with the pane hidden, then open on a long answer, and a typed key and a scrolled row there.
/// Run with `cargo test --release -p code-tui tui_chat_pane_perf -- --ignored --nocapture`.
#[test]
#[ignore = "release-mode performance probe; prints its medians"]
fn tui_chat_pane_perf() {
    let dir = tempfile::tempdir().unwrap();
    let long: String = (0..120).map(|n| format!("## Part {n}\n\n`qty` is **cast** with `to_i` in part {n} of the cart, and the total follows from it.\n\n- one\n- two\n\n```ruby\ncount = qty.to_i\n```\n\n")).collect();
    let agent = scripted(vec![answer(&long, &[("cart.rb", 3, 3)])]);
    let (mut a, _root) = chat_app(dir.path(), LOCAL, agent.clone());
    let timed = |a: &mut App, each: &mut dyn FnMut(&mut App)| {
        let mut ms: Vec<f64> = (0..400).map(|_| { let at = Instant::now(); each(a); draw(a, 160, 48); at.elapsed().as_secs_f64() * 1e3 }).collect();
        ms.sort_by(f64::total_cmp);
        (ms[200], ms[380])
    };
    let hidden = timed(&mut a, &mut |_| {});
    palette(&mut a, "AI Chat");
    typed(&mut a, "Why?");
    press(&mut a, KeyCode::Enter);
    settle(&mut a, |a| a.session.state().chat().is_some_and(|c| c.turns.last().is_some_and(|t| t.answer.is_some())));
    draw(&mut a, 160, 48);
    let rows = a.layout.chat.most;
    let open = timed(&mut a, &mut |_| {});
    let key = timed(&mut a, &mut |a| press(a, KeyCode::Char('x')));
    let scroll = timed(&mut a, &mut |a| press(a, KeyCode::Up));
    eprintln!("chat pane, 160x48, {rows} rows to scroll (median, p95 ms): hidden frame {hidden:.3?}, open frame {open:.3?}, typed key and frame {key:.3?}, scrolled row and frame {scroll:.3?}");
    // What a frame adds for a card: the stamp reads the open view. Each call, with and without one.
    let stamp = |a: &App| {
        let at = Instant::now();
        for _ in 0..200_000 { std::hint::black_box(a.session.state().chat_stamp()); }
        at.elapsed().as_secs_f64() * 1e9 / 200_000.0
    };
    let plain = stamp(&a);
    a.session.set_lineage_env(scripted(vec![code_core::session::lineage_demo::answer()]), None);
    a.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    a.run(CommandId::LineageCameFrom);
    settle(&mut a, |a| a.session.state().lineage().is_some_and(|v| v.status == Status::Done));
    let carded = stamp(&a);
    let lineage = timed(&mut a, &mut |_| {});
    let step = timed(&mut a, &mut |a| { let up = a.session.disabled(CommandId::CanvasNext).is_some(); a.run(if up { CommandId::CanvasFirst } else { CommandId::CanvasNext }); });
    eprintln!("a step of the trace's canvas and its frame (median, p95 ms): {step:.3?}");
    // Canvases the Agent draws: one of a usual size, and the largest there can be, still and while the wheel turns.
    use code_core::session::canvas_demo;
    *agent.draws.lock().unwrap() = vec![canvas_demo::canvas("usual", "How an item is added", 15, 18), canvas_demo::canvas("most", "All there can be", 120, 240)];
    for command in [code_core::session::ChatCommand::Edit(lenz_content::field_edit::Command::Insert("Draw it".into())), code_core::session::ChatCommand::Send] { a.dispatch(Command::Chat(command)); }
    settle(&mut a, |a| a.session.state().chat().is_some_and(|c| c.canvases.len() == 2 && c.running().is_none()));
    let show = |a: &mut App, name: &str, stops: usize| {
        let id = code_core::agent::canvas::CanvasId { owner: code_core::agent::canvas::Owner::Chat(a.session.state().chat().unwrap().id), name: name.into() };
        a.dispatch(Command::ShowCanvas(id));
        draw(a, 160, 48);
        assert_eq!(a.session.state().canvas().map(|c| c.rows()), Some(stops), "{:?}", agent.replies.lock().unwrap());
    };
    show(&mut a, "usual", 15);
    let usual = timed(&mut a, &mut |_| {});
    show(&mut a, "most", 120);
    let most = timed(&mut a, &mut |_| {});
    let (x, y) = { let body = a.layout.canvases[0].body; (body.x + body.width / 2, body.y + body.height / 2) };
    let mut n = 0;
    let turned = timed(&mut a, &mut |a| { n += 1; mouse(a, if n / 60 % 2 == 0 { MouseEventKind::ScrollDown } else { MouseEventKind::ScrollUp }, x, y); });
    eprintln!("a frame with a canvas in front (median, p95 ms): 15 stops {usual:.3?}, 120 stops and 240 ways {most:.3?}, and one turn of the wheel there {turned:.3?}");
    a.dispatch(Command::Chat(code_core::session::ChatCommand::New));
    let bare = timed(&mut a, &mut |_| {});
    eprintln!("the stamp: {plain:.0} ns with no card, {carded:.0} ns reading an open Lineage; a frame with the Lineage open (median, p95 ms): its card in the long chat {lineage:.3?}, an empty chat {bare:.3?}");
    // And reading a finished Sketch, whose status counts its faded lines.
    use code_core::session::sketch_demo::{express, SHIPPING};
    std::fs::write(_root.join("shipping.rb"), SHIPPING).unwrap();
    a.session.set_sketch_env(scripted(vec![express()]), None);
    a.dispatch(Command::OpenRetained(_root.join("shipping.rb")));
    opened(&mut a, "shipping.rb");
    a.dispatch(Command::GoToLine(LineColumn { line: 3, column: Some(5) }));
    settle(&mut a, |a| a.session.disabled(CommandId::SketchCase).is_none());
    let case = code_core::agent::sketch::Case { subject: "speed".into(), value: ":express".into() };
    a.dispatch(Command::Sketch(code_core::session::SketchCommand::Ask { case, compare: false }));
    settle(&mut a, |a| a.session.state().sketch().is_some_and(|v| v.runs[0].status == Status::Done));
    assert!(a.session.state().chat().is_some_and(|c| c.has_cards()));
    let sketched = stamp(&a);
    let sketch = timed(&mut a, &mut |_| {});
    eprintln!("the stamp reading a finished Sketch: {sketched:.0} ns; a frame with the Sketch open and its card (median, p95 ms): {sketch:.3?}");
}

#[test]
fn tui_chat_asks_a_lineage_and_a_sketch_about_the_caret_and_keeps_their_cards() {
    use code_core::agent::chat::CardKind;
    use code_core::session::lineage_demo;
    use code_core::session::sketch_demo::{express, SHIPPING};
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = chat_app(dir.path(), LOCAL, scripted(vec![answer("It is cast.", &[])]));
    std::fs::write(root.join("shipping.rb"), SHIPPING).unwrap();
    let tracer = scripted(vec![lineage_demo::answer()]);
    a.session.set_lineage_env(tracer.clone(), None);
    let sketcher = scripted(vec![express()]);
    a.session.set_sketch_env(sketcher.clone(), None);
    let (came_from, sketch) = (ChatHit::Ask(CommandId::LineageCameFrom), ChatHit::Ask(CommandId::SketchCase));
    let tracing = |a: &App| a.session.state().lineage().map(|v| v.status.clone());
    palette(&mut a, "AI Chat");

    // The asks sit under the composer in the core's order and words, each a control; the empty chat says what
    // they ask about.
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("← Trace back  Trace forward →  Sketch") && screen.contains("Trace back finds where"), "{screen}");
    let asks: Vec<_> = ChatHit::ASKS.iter().map(|hit| control(&a, *hit)).collect();
    assert!(asks.windows(2).all(|w| w[0].1 == w[1].1 && w[0].0 < w[1].0) && asks[0].1 == a.layout.chat.field.bottom() + 1, "{asks:?}");

    // Over them is the name they would ask about; the pointer on one says what it finds in the pane's last row.
    a.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    assert!(draw_screen(&mut a, 120, 30).contains("count, line 4"));
    let point = |a: &mut App, (column, row)| a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column, row, modifiers: KeyModifiers::NONE }));
    for (hit, at) in ChatHit::ASKS.into_iter().zip(&asks) {
        assert!(point(&mut a, *at) && !point(&mut a, *at), "it repaints as the pointer comes, not as it rests");
        let screen = draw_screen(&mut a, 120, 30);
        assert!(screen.contains(hit.tip().unwrap()) && !screen.contains(HINT), "{screen}");
    }
    assert!(point(&mut a, (0, 0)) && draw_screen(&mut a, 120, 30).contains(HINT));

    // With the caret on no name the ask says why, nothing opens and the composer keeps the keys.
    a.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(12) }));
    assert!(draw_screen(&mut a, 120, 30).contains("Put the caret on a name"));
    press_control(&mut a, came_from);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(a.session.state().lineage().is_none() && a.chat_has_keys(), "nothing opened");
    assert!(screen.contains("Put the caret on a variable"), "{screen}");

    // On a name the Lineage opens in its tab with the keys, and its card says what the tab says. The press ends the
    // pointer's explanation: the asks move under it.
    a.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    tracer.hold.store(true, Ordering::Relaxed);
    draw(&mut a, 120, 30);
    let at = control(&a, came_from);
    point(&mut a, at);
    press_control(&mut a, came_from);
    assert!(!draw_screen(&mut a, 120, 30).contains(came_from.tip().unwrap()));
    settle(&mut a, |a| matches!(tracing(a), Some(Status::Asking { .. })));
    let screen = draw_screen(&mut a, 120, 30);
    assert!(a.result_keys() && !a.chat_has_keys(), "the Lineage has the keys");
    let pane = |a: &App, screen: &str| lines(screen, 120).iter().map(|l| l.chars().skip(usize::from(a.layout.chat.area.x)).collect::<String>()).collect::<Vec<_>>().join("\n");
    let shown = pane(&a, &screen);
    assert!(shown.contains("Lineage  Where did count come from?") && shown.contains("Asking local…") && shown.contains("Open Lineage"), "{shown}");
    let lineage_card = a.session.state().card_control_for_test(CardKind::Lineage);
    assert!(has(&a, lineage_card));
    shot(&mut a, 120, 30, "card-running");
    tracer.hold.store(false, Ordering::Relaxed);
    settle(&mut a, |a| tracing(a) == Some(Status::Done));
    let screen = draw_screen(&mut a, 120, 30);
    assert!(pane(&a, &screen).contains("4 steps") && !pane(&a, &screen).contains("Asking local…"), "{}", pane(&a, &screen));
    shot(&mut a, 120, 30, "card-done");

    // Its file takes the keys by its tab; the card's control gives them to the Lineage again.
    let reopen = |a: &mut App| {
        press_control(a, lineage_card);
        draw(a, 120, 30);
        assert!(a.result_keys() && !a.log_focus && !a.chat_has_keys() && !a.session.state().terminal().focused() && !a.layout.canvases.is_empty());
    };
    back(&mut a, "cart.rb");
    draw(&mut a, 120, 30);
    assert!(!a.result_keys() && a.session.state().lineage().is_some());
    reopen(&mut a);
    // With Logs in front, and then the terminal: the control takes the keys from each, to a Lineage on screen.
    a.run(CommandId::ToggleActivityLog);
    draw(&mut a, 120, 30);
    assert!(a.log_focus && !a.result_keys());
    reopen(&mut a);
    a.run(CommandId::ToggleActivityLog);
    a.dispatch(Command::Terminal(code_core::terminal::Command::Show));
    draw(&mut a, 120, 30);
    assert!(a.session.state().terminal().focused() && !a.result_keys());
    reopen(&mut a);
    a.dispatch(Command::Terminal(code_core::terminal::Command::Hide));
    draw(&mut a, 120, 30);

    // Sketch opens beside the Lineage and gives its chips the keys; a Case picked there is sketched, and the Lineage's
    // card still says what that shows.
    a.dispatch(Command::OpenRetained(root.join("shipping.rb")));
    opened(&mut a, "shipping.rb");
    a.dispatch(Command::GoToLine(LineColumn { line: 3, column: Some(5) }));
    settle(&mut a, |a| a.session.disabled(CommandId::SketchCase).is_none());
    press_control(&mut a, sketch);
    assert!(a.modal.is_none() && a.result_keys() && !a.chat_has_keys() && a.session.state().lineage().is_some());
    settle(&mut a, |a| a.session.state().sketch().is_some_and(|v| !v.cases.loading));
    let screen = draw_screen(&mut a, 120, 30);
    assert!(!pane(&a, &screen).contains("Open Sketch"), "no card before a Case is picked");
    // The chip of the Case the scripted Agent answers, by the Sketch's own keys.
    let express = a.session.state().sketch().unwrap().cases.proposals.iter().position(|p| p.case.value == ":express").expect("express is proposed");
    for _ in 0..express { press(&mut a, KeyCode::Right); }
    press(&mut a, KeyCode::Enter);
    settle(&mut a, |a| a.session.state().sketch().is_some_and(|v| v.runs[0].status == Status::Done));
    let screen = draw_screen(&mut a, 120, 30);
    assert!(a.result_keys() && !a.chat_has_keys() && a.session.state().lineage().is_some());
    let shown = pane(&a, &screen);
    assert!(shown.contains("4 steps") && shown.contains("Sketch  cost for") && shown.contains("Open Sketch") && shown.contains("Open Lineage"), "{shown}");

    // The Lineage's card brings it to the front with the keys, and the Sketch's card the Sketch; no Agent runs. With both
    // tabs closed, Go to Canvas or Sketch brings the last one back.
    let sketch_card = a.session.state().card_control_for_test(CardKind::Sketch);
    let panels = |a: &mut App, height: u16| { draw(a, 120, height); (a.layout.canvases.iter().any(|c| c.sketch.is_none()), a.layout.canvases.iter().any(|c| c.sketch.is_some()), a.result_keys(), a.chat_has_keys()) };
    let asked = (tracer.asked.lock().unwrap().len(), sketcher.asked.lock().unwrap().len());
    press_control(&mut a, lineage_card);
    assert_eq!(panels(&mut a, 30), (true, false, true, false));
    press_control(&mut a, sketch_card);
    assert_eq!(panels(&mut a, 30), (false, true, true, false));
    a.run(CommandId::CloseSketch);
    a.run(CommandId::CloseLineage);
    assert_eq!(panels(&mut a, 30), (false, false, false, false));
    a.run(CommandId::FocusAgentPanel);
    assert_eq!(panels(&mut a, 30), (true, false, true, false));
    assert_eq!((tracer.asked.lock().unwrap().len(), sketcher.asked.lock().unwrap().len()), asked);

    // Behind a file, which the chat follows: a pane at its narrowest wraps the asks; a short one drops them before the references and keeps the composer.
    back(&mut a, "cart.rb");
    a.dispatch(Command::SetLayout(code_core::session::Layout { chat_columns: Some(24), ..a.session.state().layout() }));
    draw(&mut a, 120, 30);
    let asks: Vec<_> = ChatHit::ASKS.iter().map(|hit| control(&a, *hit)).collect();
    assert!(asks.windows(2).all(|w| w[1].1 == w[0].1 + 1), "{asks:?}");
    let mut dropped = false;
    for height in (3..=14).rev() {
        draw(&mut a, 120, height);
        let (any, all) = (ChatHit::ASKS.iter().any(|hit| has(&a, *hit)), ChatHit::ASKS.iter().all(|hit| has(&a, *hit)));
        if a.layout.chat.area.width == 0 { continue; }
        assert!(a.layout.chat.field.height >= 1 && a.layout.chat.body.height >= 1, "the composer and a row of the conversation stay at {height} rows");
        if !all { dropped = true; assert!(!any || a.layout.chat.controls.iter().any(|(_, hit)| matches!(hit, ChatHit::Remove(_) | ChatHit::Pin)), "asks go before the references at {height} rows"); }
    }
    assert!(dropped, "a short pane drops the asks");
    assert_eq!(std::fs::read_to_string(root.join("cart.rb")).unwrap(), CART);
}

/// What the composer's `@word` offers, once it is ranked, from the drawn controls: each row's hit and its text.
fn offered(a: &mut App, width: u16, height: u16) -> Vec<(usize, String)> {
    settle(a, |a| a.session.state().chat().is_some_and(|c| c.mention().is_none_or(|m| m.ready)));
    let screen = lines(&draw_screen(a, width, height), usize::from(width));
    let mut rows: Vec<_> = a.layout.chat.controls.iter().filter_map(|(rect, hit)| {
        let ChatHit::Mention(n) = hit else { return None };
        Some((*n, screen[usize::from(rect.y)].chars().skip(usize::from(rect.x)).take(usize::from(rect.width)).collect::<String>().trim().to_owned()))
    }).collect();
    rows.sort_unstable();
    rows
}

#[test]
fn tui_chat_an_at_sign_lists_the_projects_files_for_keys_and_clicks_in_any_size() {
    let d = tempfile::tempdir().unwrap();
    let (mut a, root) = chat_app(d.path(), LOCAL, scripted(Vec::new()));
    palette(&mut a, "AI Chat");
    typed(&mut a, "compare @r");
    assert_eq!(offered(&mut a, 100, 30), [(0, "cart.rb".to_owned()), (1, "orders.rb".into())]);
    press(&mut a, KeyCode::Down);
    press(&mut a, KeyCode::Enter);
    assert_eq!(draft(&a), "compare orders.rb ");
    assert_eq!(chips(&a), [("cart.rb ×".to_owned(), ChipKind::Follows), ("orders.rb ×".into(), ChipKind::Pinned)]);
    // A click picks the row it is on, and Escape closes the list before it leaves the pane.
    typed(&mut a, "with @cart");
    assert_eq!(offered(&mut a, 100, 30).len(), 1);
    press_control(&mut a, ChatHit::Mention(0));
    assert_eq!(draft(&a), "compare orders.rb with cart.rb ");
    typed(&mut a, "@r");
    // A short pane shows as many rows as it has room for, the highlighted one among them; a tiny one draws none.
    assert_eq!(offered(&mut a, 100, 30).len(), 2);
    press(&mut a, KeyCode::Down);
    for height in (1..14).rev() {
        for width in [1, 12, 30, 100] {
            a.focus = Focus::Chat;
            let rows = offered(&mut a, width, height);
            assert!(!a.chat_has_keys() || rows.iter().any(|(n, _)| *n == 1), "{width}x{height}: the keys are the list's, so it shows: {rows:?}");
        }
    }
    a.focus = Focus::Chat;
    assert_eq!(offered(&mut a, 100, 30).len(), 2, "still there once it has room");
    press(&mut a, KeyCode::Esc);
    assert!(offered(&mut a, 100, 30).is_empty() && a.chat_has_keys());
    press(&mut a, KeyCode::Esc);
    assert!(!a.chat_has_keys());
    unchanged(&mut a, &root);
}

/// The cell of the `col`th column of the row in view that has `text`.
fn place(a: &mut App, text: &str, col: u16) -> (u16, u16) {
    let screen = draw_screen(a, 120, 40);
    let area = a.layout.chat.area;
    let y = lines(&screen, 120).iter().position(|l| l.chars().skip(usize::from(area.x)).collect::<String>().contains(text)).unwrap_or_else(|| panic!("no row with {text}: {screen}"));
    (a.layout.chat.body.x + 1 + col, y as u16)
}

#[test]
fn tui_chat_text_is_selected_by_drags_and_double_presses_and_copied() {
    let d = tempfile::tempdir().unwrap();
    let (mut a, root) = chat_app(d.path(), LOCAL, scripted(vec![answer(ANSWER, &[("cart.rb", 2, 4)])]));
    palette(&mut a, "ai chat");
    ask(&mut a, "Why the cast?");
    // A drag from one row to another, then Copy with the keys.
    let ((x, y), (to_x, to_y)) = (place(&mut a, "qty is cast", 4), place(&mut a, "• two", 5));
    mouse(&mut a, MouseEventKind::Down(MouseButton::Left), x, y);
    mouse(&mut a, MouseEventKind::Drag(MouseButton::Left), to_x, to_y);
    mouse(&mut a, MouseEventKind::Up(MouseButton::Left), to_x, to_y);
    // Released, the pointer selects no further.
    mouse(&mut a, MouseEventKind::Moved, x, y - 3);
    key(&mut a, KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(a.copy.take().as_deref(), Some("is cast with to_i in the cart.\n\n  • one\n  • t"));
    shot(&mut a, 120, 40, "chat-selected");
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    terminal.draw(|f| a.draw(f)).unwrap();
    let ground = |x: u16, y: u16| terminal.backend().buffer()[(x, y)].bg;
    assert!(ground(x, y) != ground(x - 1, y) && ground(x, y) == ground(to_x - 1, to_y) && ground(to_x, to_y) == ground(x - 1, y), "only what is selected is on its ground");
    // Two presses take a word, and the palette copies it.
    let (x, y) = place(&mut a, "count = qty", 2);
    for _ in 0..2 { mouse(&mut a, MouseEventKind::Down(MouseButton::Left), x, y); mouse(&mut a, MouseEventKind::Up(MouseButton::Left), x, y); }
    palette(&mut a, "copy chat selection");
    assert_eq!(a.copy.take().as_deref(), Some("count"));
    // A pane of another width lays the rows out anew: what no longer looks selected is not copied.
    palette(&mut a, "narrow chat");
    draw(&mut a, 120, 40);
    assert_eq!(a.session.disabled(CommandId::ChatCopySelection), Some("Select text of the chat with the mouse first"));
    // A drag past the top scrolls on, and the selection goes with it.
    draw(&mut a, 120, 14);
    let (body, most) = (a.layout.chat.body, a.layout.chat.most);
    assert!(most > 2, "{most} rows above");
    mouse(&mut a, MouseEventKind::Down(MouseButton::Left), body.x + 3, body.y + 1);
    for n in 0..most as u16 + 2 { mouse(&mut a, MouseEventKind::Drag(MouseButton::Left), body.x + 1 + n % 2, body.y - 1); }
    mouse(&mut a, MouseEventKind::Up(MouseButton::Left), body.x + 1, body.y - 1);
    assert_eq!(a.chat_scroll, most);
    assert!(a.session.state().chat_selected_text().is_some_and(|t| t.contains("y the cast?")), "{:?}", a.session.state().chat_selected_text());
    // A press in the composer takes it off.
    let field = a.layout.chat.field;
    click(&mut a, field.x + 1, field.y);
    assert_eq!(a.session.disabled(CommandId::ChatCopySelection), Some("Select text of the chat with the mouse first"));
    unchanged(&mut a, &root);
}

#[test]
fn tui_chats_are_listed_in_the_pane_filtered_scrolled_opened_and_deleted() {
    use code_core::agent::chat::list::Target;
    use code_core::session::ChatCommand;
    let dir = tempfile::tempdir().unwrap();
    let agent = scripted(vec![answer("It is cast.", &[])]);
    let (mut a, root) = chat_app(dir.path(), LOCAL, agent.clone());
    palette(&mut a, "AI Chat");
    let mut ids = Vec::new();
    for n in 0..30 {
        ask(&mut a, &format!("Question {n}?"));
        ids.push(a.session.state().chat().unwrap().id);
        a.dispatch(Command::Chat(ChatCommand::New));
    }
    // One more goes on while the list shows.
    agent.hold.store(true, Ordering::Relaxed);
    typed(&mut a, "And this?");
    press(&mut a, KeyCode::Enter);
    settle(&mut a, |a| a.session.state().agent_works(true));
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains(" And this?") && screen.contains(" Chats  New  × "), "the conversation's name is the title:\n{screen}");
    press_control(&mut a, ChatHit::Chats);
    let screen = draw_screen(&mut a, 120, 30);
    for shown in [" Back  New  × ", "And this?", "Question 29?", "now  ×", "Filter chats", "Enter open"] { assert!(screen.contains(shown), "{shown} is missing:\n{screen}"); }
    for gone in [PLACEHOLDER, HINT, "cart.rb ×", ChatHit::ASKS[0].label()] { assert!(!screen.contains(gone), "{gone} belongs to the conversation:\n{screen}"); }
    shot(&mut a, 120, 30, "chats");

    // The wheel moves the highlight and stops at the last row, which is in view.
    let body = a.layout.chat.body;
    for _ in 0..40 { mouse(&mut a, MouseEventKind::ScrollDown, body.x + 2, body.y + 2); }
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Delete all chats of this") && screen.contains("Question 0?") && !screen.contains("Question 29?"), "{screen}");
    // Typing filters; the arrows and Enter open one, with the keys still the pane's.
    typed(&mut a, "question 12");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Question 12?") && !screen.contains("Question 11?") && draft(&a).is_empty(), "{screen}");
    press(&mut a, KeyCode::Enter);
    draw(&mut a, 120, 30);
    assert!(a.session.state().chat().unwrap().id == ids[12] && a.focus == Focus::Chat && status(&a) == Some(Status::Done));

    // A press on a row opens it; its × asks first, and Keep keeps it.
    palette(&mut a, "Chats…");
    settle(&mut a, |a| a.session.state().chats_read_for_test());
    press_control(&mut a, ChatHit::Delete(Target::Chat(ids[28])));
    assert!(draw_screen(&mut a, 120, 30).contains("Delete this chat?"));
    shot(&mut a, 120, 30, "chats-delete");
    press_control(&mut a, ChatHit::Keep);
    assert!(!draw_screen(&mut a, 120, 30).contains("Delete this chat?") && has(&a, ChatHit::Show(ids[28])));
    press_control(&mut a, ChatHit::Delete(Target::Chat(ids[28])));
    press_control(&mut a, ChatHit::DeleteNow);
    draw(&mut a, 120, 30);
    assert!(!has(&a, ChatHit::Show(ids[28])) && has(&a, ChatHit::Show(ids[27])));
    // Any size: nothing is drawn outside the pane, and a pane that is too small has no keys.
    for (w, h) in [(120u16, 30u16), (80, 10), (72, 8), (60, 6), (48, 5), (40, 12), (30, 8), (20, 6), (16, 4), (8, 3), (1, 1)] {
        a.focus = Focus::Chat;
        a.dispatch(Command::Chat(ChatCommand::Delete(Some(Target::All))));
        draw(&mut a, w, h);
        let pane = a.layout.chat.area;
        assert!(a.layout.chat.controls.iter().all(|(rect, _)| pane.contains(ratatui::layout::Position::new(rect.x, rect.y)) && rect.right() <= pane.right()), "{w}x{h}: {:?}", a.layout.chat.controls);
    }
    draw(&mut a, 120, 30);
    // The smallest pane gave its keys away; with them back, Esc keeps the chats.
    a.focus = Focus::Chat;
    press(&mut a, KeyCode::Esc);
    // The highlight stays on the last row, which deletes them all: PageUp goes back to the newest.
    assert!(!has(&a, ChatHit::Show(ids[27])));
    for _ in 0..3 { press(&mut a, KeyCode::PageUp); }
    press_control(&mut a, ChatHit::Show(ids[27]));
    draw(&mut a, 120, 30);
    assert!(a.session.state().chat().unwrap().id == ids[27] && !a.session.state().chat_listed() && a.focus == Focus::Chat);
    agent.hold.store(false, Ordering::Relaxed);
    settle(&mut a, |a| a.session.state().chats_news() == 1);
    assert!(draw_screen(&mut a, 120, 30).contains("Chats (1)"));
    unchanged(&mut a, &root);
}

#[test]
fn tui_a_chat_of_an_earlier_run_is_read_when_the_list_opens_and_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = chat_app(dir.path(), LOCAL, scripted(vec![answer("It is cast.", &[("cart.rb", 3, 3)])]));
    palette(&mut a, "AI Chat");
    ask(&mut a, "Why to_i?");
    drop(a);
    // Lenz started again over the same folders.
    let (mut a, root) = chat_app(dir.path(), LOCAL, scripted(vec![answer("It is cast.", &[])]));
    palette(&mut a, "AI Chat");
    assert!(!draw_screen(&mut a, 120, 30).contains("Why to_i?"));
    press_control(&mut a, ChatHit::Chats);
    settle(&mut a, |a| a.session.state().chats_read_for_test());
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Why to_i?") && screen.contains("Delete all chats of this"), "{screen}");
    press(&mut a, KeyCode::Enter);
    settle(&mut a, |a| !a.session.state().chat_listed());
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("It is cast.") && screen.contains("cart.rb:3") && a.focus == Focus::Chat, "{screen}");
    ask(&mut a, "And then?");
    assert_eq!(a.session.state().chat().unwrap().turns.len(), 2);
    unchanged(&mut a, &root);
}

#[test]
fn tui_chat_changes_are_applied_undone_opened_and_folded_by_clicks_and_the_mode_is_switched() {
    let dir = tempfile::tempdir().unwrap();
    let long: String = (0..30).map(|n| format!("  # line {n}\n")).collect();
    let changes = vec![serde_json::json!({"file": "cart.rb", "old": "qty.to_i", "new": "Integer(qty)"}), serde_json::json!({"file": "orders.rb", "old": "class Orders\n", "new": format!("class Orders\n{long}")})];
    let agent = Arc::new(ScriptedAgent { answers: vec![answer("Done.", &[])], changes: std::sync::Mutex::new(changes), ..Default::default() });
    let (mut a, root) = chat_app(dir.path(), LOCAL, agent);
    a.enable_draft_input_for_test();
    palette(&mut a, "AI Chat");
    ask(&mut a, "Make qty strict");
    let screen = draw_screen(&mut a, 120, 30);
    for shown in ["2 changes in 2 files", "Apply All", "cart.rb:3  Proposed", "- count = qty.to_i", "+ count = Integer(qty)", "▸ orders.rb:2  Proposed", "Enter send · Esc done", "Edits: ask me"] { assert!(screen.contains(shown), "{shown} is missing:\n{screen}"); }
    assert!(!screen.contains("line 7"), "a long change starts folded:\n{screen}");
    let text = |a: &App| { let d = a.session.state().current_source().unwrap(); d.copy_range(0..d.len_bytes()).unwrap() };

    press_control(&mut a, ChatHit::Change { turn: 0, change: Some(0), undo: false });
    settle(&mut a, |a| a.session.chat_changes_for_test()[0].1.label() == "Applied");
    assert_eq!((text(&a), a.focus), (CART.replace("qty.to_i", "Integer(qty)"), Focus::Chat));
    shot(&mut a, 120, 30, "chat-changes");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("cart.rb:3  Applied") && screen.contains("Undo All"), "{screen}");
    press_control(&mut a, ChatHit::Change { turn: 0, change: Some(0), undo: true });
    settle(&mut a, |a| a.session.chat_changes_for_test()[0].1.label() == "Undone");
    assert_eq!(text(&a), CART);
    press_control(&mut a, ChatHit::Fold { turn: 0, change: 1 });
    a.chat_scroll = 0;
    assert!(draw_screen(&mut a, 120, 30).contains("line 7") || draw_screen(&mut a, 120, 30).contains("line 2"), "its lines show");
    draw(&mut a, 120, 60);
    let (x, y) = control(&a, ChatHit::Place { turn: 0, change: 1 });
    click(&mut a, x, y);
    opened(&mut a, "orders.rb");
    assert_eq!(a.focus, Focus::Text);

    // Who applies the changes: a press switches it, and says why it stays where the folder is restricted.
    let trusted = |a: &App| a.session.folder_trust() == Some(code_core::semantics::provider::Trust::Trusted);
    a.dispatch(Command::SetProjectToolsTrusted(false));
    settle(&mut a, |a| !trusted(a) && a.session.disabled(CommandId::ServerRuntime).is_none_or(|why| !why.contains("finish saving")));
    press_control(&mut a, ChatHit::Edits { at_once: false });
    let said = a.session.state().activity_log().back().cloned();
    assert!(!a.session.state().chat_at_once() && said.as_ref().is_some_and(|m| m.contains("Trust this folder first")), "{said:?}");
    a.dispatch(Command::SetProjectToolsTrusted(true));
    settle(&mut a, trusted);
    press_control(&mut a, ChatHit::Edits { at_once: false });
    draw(&mut a, 120, 30);
    assert!(a.session.state().chat_at_once() && has(&a, ChatHit::Edits { at_once: true }));
    for width in [80, 40, 20, 12] { draw(&mut a, width, 12); }
    unchanged(&mut a, &root);
}
