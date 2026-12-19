//! The chat pane through real keys, clicks, drags and the wheel: opened from the command menu beside the files, a
//! question typed and sent, the answer's rows, its cited lines and Copy, the references' chips, the pane's edge and
//! its width, who has the keys, a dialog over it, narrow and tiny windows in both theme kinds, and AI Features off.
//! A scripted Agent answers; no file changes.
use super::*;
use crate::chat::{ChatHit, ChipKind};
use code_core::agent::chat::rows::RowKind;
use code_core::session::lineage_demo::{CART, LOCAL, ORDERS};
use code_core::session::{AgentsPaths, ScriptedAgent, TestAgentsHost};

const ANSWER: &str = "## Why\n\n`qty` is **cast** with `to_i` in the cart.\n\n- one\n- two\n\n```ruby\ncount = qty.to_i\n```";

fn answer(text: &str, cites: &[(&str, u32, u32)]) -> String {
    let cites: Vec<_> = cites.iter().map(|(file, start, end)| serde_json::json!({"file": file, "start": start, "end": end})).collect();
    serde_json::json!({"answer": text, "cites": cites}).to_string()
}

const REMOTE: &str = "default = \"router\"\n[agents.router]\nkind = \"openai-compatible\"\nbase_url = \"https://openrouter.ai/api/v1\"\nmodel = \"m\"\napi_key_env = \"OPENROUTER_API_KEY\"\n";

/// A project with cart.rb open and a local Agent whose run tries `answers` in turn.
fn chat_fixture(cx: &mut TestAppContext, answers: Vec<String>) -> (Fixture, std::path::PathBuf) {
    chat_fixture_with(cx, LOCAL, std::sync::Arc::new(ScriptedAgent { answers, ..Default::default() }))
}

pub(super) fn chat_fixture_with(cx: &mut TestAppContext, config: &str, agent: std::sync::Arc<ScriptedAgent>) -> (Fixture, std::path::PathBuf) {
    let f = fixture(cx, None);
    let root = chat_project(cx, &f, config, agent);
    (f, root)
}

/// Opens the project in the window of `f`.
pub(super) fn chat_project(cx: &mut TestAppContext, f: &Fixture, config: &str, agent: std::sync::Arc<ScriptedAgent>) -> std::path::PathBuf {
    let root = f.dir.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("cart.rb"), CART).unwrap();
    std::fs::write(root.join("orders.rb"), ORDERS).unwrap();
    let paths = AgentsPaths { agents: f.dir.path().join("config/lenz/agents.toml"), secrets: f.dir.path().join("config/lenz/secrets.toml") };
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, config).unwrap();
    let r = root.clone();
    cx.update(|cx| f.view.update(cx, |v, cx| {
        v.session.set_agents_env(paths, std::sync::Arc::new(TestAgentsHost::default()));
        v.session.set_chat_env(agent);
        v.dispatch(Command::OpenRoot(r.clone()), cx);
    }));
    // The whole scan, so what an `@word` lists is complete.
    settle(cx, f, |v| v.session().state().project().is_some_and(|p| !matches!(p.coverage(), code_core::project::Coverage::Scanning(_))));
    let cart = root.join("cart.rb");
    f.view.update(cx, |v, cx| v.dispatch(Command::Open(cart), cx));
    settle(cx, f, active_is("cart.rb"));
    root
}

pub(super) fn unchanged(cx: &mut TestAppContext, f: &Fixture, root: &Path) {
    settle(cx, f, |v| v.session().state().loading().is_none());
    assert_eq!(std::fs::read_to_string(root.join("cart.rb")).unwrap(), CART);
    assert_eq!(std::fs::read_to_string(root.join("orders.rb")).unwrap(), ORDERS);
    let text = f.view.read_with(cx, |r, _| { let s = r.session().state().current_source().unwrap(); s.copy_range(0..s.len_bytes()).unwrap() });
    assert!(text == CART || text == ORDERS, "the open document is unedited: {text:?}");
}

pub(super) fn draft(v: &mut VisualTestContext, f: &Fixture) -> String { f.view.read_with(v, |r, _| r.session().state().chat().map(|c| c.draft.clone()).unwrap_or_default()) }

fn chips(v: &mut VisualTestContext, f: &Fixture) -> Vec<(String, ChipKind)> {
    draw(v);
    f.view.update(v, |r, _| r.chat_layout().map(|l| l.chips.iter().map(|c| (c.label.clone(), c.chip.kind)).collect()).unwrap_or_default())
}

/// The middle of the control that does `hit`.
pub(super) fn control(v: &mut VisualTestContext, f: &Fixture, hit: ChatHit) -> gpui::Point<Pixels> {
    draw(v);
    f.view.update(v, |r, _| { let w = r.char_w; r.chat_layout().and_then(|l| l.point_of(hit, w)) }).unwrap_or_else(|| panic!("no {hit:?} control"))
}

fn rows(v: &mut VisualTestContext, f: &Fixture) -> Vec<(RowKind, String)> {
    draw(v);
    f.view.update(v, |r, _| r.chat_layout().map(|l| l.rows.iter().map(|row| (row.kind, row.text.clone())).collect()).unwrap_or_default())
}

/// Types `text` in the focused composer, sends it and waits for the turn's answer.
fn ask(cx: &mut TestAppContext, v: &mut VisualTestContext, f: &Fixture, text: &str) {
    let turns = f.view.read_with(v, |r, _| r.session().state().chat().map_or(0, |c| c.turns.len()));
    v.simulate_input(text);
    assert_eq!(draft(v, f), text);
    v.simulate_keystrokes("enter");
    settle(cx, f, move |r| r.session().state().chat().is_some_and(|c| c.turns.len() > turns && c.running().is_none()));
    draw(v);
}

pub(super) fn open_chat(v: &mut VisualTestContext, f: &Fixture) {
    choose_menu_command(v, f, CommandId::AiChat);
    draw(v);
    assert!(f.view.read_with(v, |r, _| r.chat_focus && r.modal.is_none()), "AI Chat shows the pane and gives it the keys");
}

/// A pane's tab bar, text and scrollbar strip.
type PaneEdges = ((f32, f32, f32), Bounds<Pixels>, Bounds<Pixels>);

fn panes(v: &mut VisualTestContext, f: &Fixture) -> Vec<PaneEdges> {
    draw(v);
    f.view.read_with(v, |r, _| r.panes.iter().map(|g| (g.bar, g.text, g.bar_strip)).collect())
}

#[gpui::test]
fn gui_chat_opens_beside_the_files_asks_by_keys_and_shows_the_answer_its_cites_and_copy(cx: &mut TestAppContext) {
    let (f, root) = chat_fixture(cx, vec![answer(ANSWER, &[("cart.rb", 3, 3), ("orders.rb", 3, 4)])]);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    let before = panes(&mut v, &f);
    assert!(f.view.update(&mut v, |r, _| r.chat_layout().is_none() && r.chat_w == 0.0), "nothing shows before AI Chat");
    assert!(before.iter().all(|(bar, _, strip)| bar.1 == 1100.0 && strip.right() == px(1100.0)), "{before:?}");

    open_chat(&mut v, &f);
    let (bounds, field, focused) = f.view.update(&mut v, |r, _| { let l = r.chat_layout().unwrap(); (l.bounds, l.field, l.focused) });
    assert!(focused);
    assert_eq!((bounds.right(), bounds.top()), (px(1100.0), px(toolbar_h())), "the pane is the window's right column, beside the tabs");
    assert!(bounds.left() >= px(1100.0 - 440.0) && bounds.size.width >= px(280.0), "{bounds:?}");
    assert!(bounds.contains(&field.origin) && field.bottom() < bounds.bottom(), "the composer sits at the pane's foot: {field:?} in {bounds:?}");
    // The files panel ends where the pane starts: its tabs, its text and its scrollbar.
    for (bar, text, strip) in panes(&mut v, &f) {
        assert!(px(bar.1) <= bounds.left() && text.right() <= bounds.left() && strip.right() <= bounds.left(), "{bar:?} {text:?} {strip:?} against {bounds:?}");
    }
    assert_eq!(chips(&mut v, &f), [("cart.rb ×".to_owned(), ChipKind::Follows)], "the editor's file goes with the question");
    assert_eq!(rows(&mut v, &f).first().map(|(kind, _)| *kind), Some(RowKind::Note), "an empty chat says what it is for");

    // A question typed and sent with Enter; the answer is laid out from its Markdown.
    ask(cx, &mut v, &f, "Why to_i?");
    assert_eq!(draft(&mut v, &f), "");
    let shown = rows(&mut v, &f);
    let texts: Vec<(RowKind, &str)> = shown.iter().map(|(kind, text)| (*kind, text.as_str())).collect();
    assert_eq!(&texts[..3], [(RowKind::Question, "Why to_i?"), (RowKind::Sent, "with cart.rb"), (RowKind::Blank, "")], "{texts:#?}");
    assert_eq!(texts[3].0, RowKind::Agent, "{texts:#?}");
    assert!(texts.contains(&(RowKind::Heading, "Why")) && texts.contains(&(RowKind::Code, "count = qty.to_i")) && texts.contains(&(RowKind::Text, "  • one")), "{texts:#?}");
    assert!(texts.contains(&(RowKind::Cites, "cart.rb:3  orders.rb:3–4")), "{texts:#?}");
    assert!(f.view.update(&mut v, |r, _| { let l = r.chat_layout().unwrap(); l.first + l.visible >= l.rows.len() }), "the newest rows show");

    // Copy puts the answer on the clipboard as the Agent wrote it.
    let copy = control(&mut v, &f, ChatHit::Copy(0));
    v.simulate_click(copy, Modifiers::default());
    assert_eq!(v.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some(ANSWER));
    assert!(f.view.read_with(&v, |r, _| r.chat_focus));

    // A cited line opens in the text, which takes the keys; the chat then follows that file.
    let cite = control(&mut v, &f, ChatHit::Cite { turn: 0, cite: 1 });
    v.simulate_mouse_move(cite, None, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.chat_hover.is_some() && r.pointer() == Some(gpui::CursorStyle::PointingHand)), "a control under the pointer is raised");
    v.simulate_click(cite, Modifiers::default());
    settle(cx, &f, active_is("orders.rb"));
    assert!(f.view.read_with(&v, |r, _| !r.chat_focus));
    assert_eq!(chips(&mut v, &f), [("orders.rb ×".to_owned(), ChipKind::Follows)]);

    // Escape gives the keys back; the pane stays. AI Chat from the pane hides it, and the files take the width back.
    let composer = f.view.update(&mut v, |r, _| r.chat_layout().unwrap().field.center());
    v.simulate_click(composer, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.chat_focus));
    v.simulate_keystrokes("escape");
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| !r.chat_focus && r.chat_layout().is_some()));
    v.simulate_click(composer, Modifiers::default());
    choose_menu_command(&mut v, &f, CommandId::AiChat);
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.chat_layout().is_none() && !r.chat_focus && !r.chat_return && r.chat_w == 0.0), "chosen from the menu the composer opened, AI Chat hides the pane");
    let after = panes(&mut v, &f);
    assert_eq!(after.iter().map(|(bar, text, strip)| (bar.1, text.right(), strip.right())).collect::<Vec<_>>(), before.iter().map(|(bar, text, strip)| (bar.1, text.right(), strip.right())).collect::<Vec<_>>(), "hidden, the files panel is as wide as before");
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_chat_references_are_pinned_removed_and_offered_by_clicks_and_backspace(cx: &mut TestAppContext) {
    let (f, root) = chat_fixture(cx, vec![]);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    open_chat(&mut v, &f);
    assert_eq!(chips(&mut v, &f), [("cart.rb ×".to_owned(), ChipKind::Follows)]);
    // A click on the followed chip keeps it; its × takes it off, and the editor's file is followed again.
    let pin = control(&mut v, &f, ChatHit::Pin);
    v.simulate_click(pin, Modifiers::default());
    assert_eq!(chips(&mut v, &f), [("cart.rb ×".to_owned(), ChipKind::Pinned)]);
    let remove = control(&mut v, &f, ChatHit::Remove(0));
    v.simulate_click(remove, Modifiers::default());
    assert_eq!(chips(&mut v, &f), [("cart.rb ×".to_owned(), ChipKind::Follows)]);
    // The followed chip's × stops following: the file is offered, and a click attaches it.
    let remove = control(&mut v, &f, ChatHit::Remove(0));
    v.simulate_click(remove, Modifiers::default());
    assert_eq!(chips(&mut v, &f), [("+ cart.rb".to_owned(), ChipKind::Offered)]);
    let offered = control(&mut v, &f, ChatHit::Pin);
    v.simulate_click(offered, Modifiers::default());
    assert_eq!(chips(&mut v, &f), [("cart.rb ×".to_owned(), ChipKind::Pinned)]);
    // Backspace in the empty composer takes the last reference off; with text it edits the text.
    v.simulate_input("ab");
    v.simulate_keystrokes("backspace");
    assert_eq!((draft(&mut v, &f), chips(&mut v, &f).len()), ("a".to_owned(), 1));
    v.simulate_keystrokes("backspace backspace");
    assert_eq!(chips(&mut v, &f), [("+ cart.rb".to_owned(), ChipKind::Offered)]);
    v.simulate_keystrokes("backspace");
    assert_eq!(chips(&mut v, &f), [("+ cart.rb".to_owned(), ChipKind::Offered)], "nothing left to take off");
    // A name longer than the pane is cut short and keeps its ×, inside the pane.
    let long = root.join("a_file_with_a_name_much_longer_than_the_chat_pane_is_wide_by_a_good_margin_indeed.rb");
    std::fs::write(&long, "x = 1\n").unwrap();
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Open(long.clone()), cx));
    settle(cx, &f, active_is("a_file_with_a_name_much_longer_than_the_chat_pane_is_wide_by_a_good_margin_indeed.rb"));
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Chat(code_core::session::ChatCommand::AddSelection), cx));
    draw(&mut v);
    f.view.update(&mut v, |r, _| {
        let l = r.chat_layout().unwrap();
        let chip = l.chips.iter().find(|c| c.label.starts_with("a_file")).expect("the long file's chip");
        assert!(chip.chip.kind == ChipKind::Pinned && chip.label.ends_with("… ×") && chip.bounds.right() <= l.bounds.right() && chip.bounds.left() >= l.bounds.left(), "{:?} at {:?} in {:?}", chip.label, chip.bounds, l.bounds);
    });
    let cart = root.join("cart.rb");
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Open(cart), cx));
    settle(cx, &f, active_is("cart.rb"));
    // The composer takes a paste, and a click puts the caret where it was pressed.
    v.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("pasted words".into())));
    v.simulate_keystrokes("ctrl-v");
    assert_eq!(draft(&mut v, &f), "pasted words");
    draw(&mut v);
    let start = f.view.update(&mut v, |r, _| { let l = r.chat_layout().unwrap(); l.composer_rows().next().unwrap().0.origin + gpui::point(px(1.0), px(line_h() / 2.0)) });
    v.simulate_click(start, Modifiers::default());
    v.simulate_input("X");
    assert_eq!(draft(&mut v, &f), "Xpasted words");
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_chat_edge_drags_and_steps_within_its_limits_and_leaves_the_text_under_it_alone(cx: &mut TestAppContext) {
    let (f, root) = chat_fixture(cx, vec![]);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    let old_strip = f.view.read_with(&v, |r, _| r.panes[0].bar_strip);
    open_chat(&mut v, &f);
    let (left, mid) = f.view.update(&mut v, |r, _| { let b = r.chat_layout().unwrap().bounds; (f32::from(b.left()), f32::from(b.center().y)) });
    v.simulate_mouse_move(point(px(left), px(mid)), None, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| (r.hover_divider, r.pointer())), (Some(Drag::Chat), Some(gpui::CursorStyle::ResizeLeftRight)));
    drag(&mut v, (left, mid), (left - 100.0, mid));
    let (width, kept, saved, dragging) = f.view.read_with(&v, |r, _| (r.chat_w, r.layout.chat_width, r.session().state().layout().chat_width, r.drag.is_some()));
    assert!(!dragging && (width - (1100.0 - left + 100.0)).abs() <= 1.0, "{width}");
    assert!(kept.is_some() && kept == saved, "remembered in the shared layout: {kept:?} {saved:?}");
    assert!(f.view.read_with(&v, |r, _| r.chat_focus), "a drag of the edge leaves the keys where they were");
    // Far left keeps the files their width; far right keeps the pane its least.
    drag(&mut v, (1100.0 - width, mid), (0.0, mid));
    let (width, sidebar) = f.view.read_with(&v, |r, _| (r.chat_w, r.sidebar_w));
    assert!((1100.0 - sidebar - width - CHAT_FILES_MIN).abs() <= 1.0, "{width} beside {sidebar}");
    drag(&mut v, (1100.0 - width, mid), (1099.0, mid));
    assert_eq!(f.view.read_with(&v, |r, _| r.chat_w), CHAT_MIN);
    // The menu steps: two wider, one narrower, 20 px each.
    for id in [CommandId::WidenChat, CommandId::WidenChat, CommandId::NarrowChat] { choose_menu_command(&mut v, &f, id); draw(&mut v); }
    assert_eq!(f.view.read_with(&v, |r, _| (r.chat_w, r.session().state().layout().chat_width)), (CHAT_MIN + 20.0, Some(CHAT_MIN as u32 + 20)));
    // Where the text's scrollbar was is the pane's now: a press and a drag there scroll and select nothing.
    let (scroll, selection) = f.view.read_with(&v, |r, _| (r.session().state().active().unwrap().top_line(), r.session().state().selection()));
    let at = (f32::from(old_strip.center().x), f32::from(old_strip.center().y));
    drag(&mut v, at, (at.0, at.1 + 80.0));
    assert_eq!(f.view.read_with(&v, |r, _| (r.session().state().active().unwrap().top_line(), r.session().state().selection())), (scroll, selection));
    assert!(f.view.read_with(&v, |r, _| r.panes[0].bar_strip.right() <= px(1100.0 - r.chat_w)));
    // Hidden, the steps say why they cannot run.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Chat(code_core::session::ChatCommand::Close), cx));
    assert_eq!(f.view.read_with(&v, |r, _| r.session().disabled(CommandId::WidenChat)), Some("The chat is not shown"));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_chat_has_the_keys_alone_and_hands_them_to_the_tree_the_terminal_and_the_text(cx: &mut TestAppContext) {
    let (f, root) = chat_fixture(cx, vec![]);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    open_chat(&mut v, &f);
    v.simulate_input("a");
    assert_eq!(draft(&mut v, &f), "a");
    // The explorer takes them with a click; AI Chat takes them back.
    let body = f.view.read_with(&v, |r, _| r.text_bounds.unwrap());
    v.simulate_click(point(px(20.0), body.origin.y + px(line_h() / 2.0)), Modifiers::default());
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.tree_focus && !r.chat_focus));
    v.simulate_input("b");
    assert_eq!(draft(&mut v, &f), "a", "keys in the explorer do not type in the chat");
    f.view.update_in(&mut v, |r, window, cx| r.run(CommandId::AiChat, window, cx));
    assert!(f.view.read_with(&v, |r, _| r.chat_focus && !r.tree_focus && r.session().state().chat().is_some_and(|c| c.shown)), "shown but without the keys, AI Chat gives them");
    // The terminal takes them; a click in the pane takes them from it.
    choose_menu_command(&mut v, &f, CommandId::FocusTerminal);
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.session().state().terminal().focused() && r.chat_layout().is_some_and(|l| !l.focused) && !r.chat_focus));
    v.simulate_input("c");
    assert_eq!(draft(&mut v, &f), "a", "keys in the terminal do not type in the chat");
    let composer = f.view.update(&mut v, |r, _| r.chat_layout().unwrap().field.center());
    v.simulate_click(composer, Modifiers::default());
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.chat_focus && !r.session().state().terminal().focused()));
    v.simulate_input("d");
    assert_eq!(draft(&mut v, &f), "ad");
    // A click in the text gives them to the text; the document's keys never reach the composer, nor its the document.
    let text = f.view.read_with(&v, |r, _| r.panes[0].text.center());
    v.simulate_click(text, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| !r.chat_focus));
    v.simulate_keystrokes("down");
    assert_eq!(draft(&mut v, &f), "ad");
    v.simulate_click(composer, Modifiers::default());
    v.simulate_keystrokes("ctrl-a ctrl-x delete ctrl-z ctrl-s ctrl-d");
    assert_eq!(draft(&mut v, &f), "", "Select All and Cut are the composer's");
    // A press on Logs gives the log the keys; closed, the text has them and the composer does not take them back.
    let logs = f.view.read_with(&v, |r, _| r.activity_button().expect("the status bar's Logs").0.center());
    v.simulate_click(logs, Modifiers::default());
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.log_focus && !r.chat_focus && r.chat_layout().is_some_and(|l| !l.focused)));
    v.simulate_input("z");
    assert_eq!(draft(&mut v, &f), "", "keys in the log do not type in the chat");
    v.simulate_keystrokes("escape");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| !r.log_focus && !r.chat_focus), "the log let go: the keys are the text's");
    v.simulate_click(composer, Modifiers::default());
    // Find Action leaves the pane for the menu; the terminal's own focus key is the pane's while it has the keys.
    v.simulate_input("e");
    v.simulate_keystrokes("ctrl-alt-t");
    assert!(f.view.read_with(&v, |r, _| r.chat_focus && !r.session().state().terminal().focused()));
    v.simulate_keystrokes("f10");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_some() && !r.chat_focus));
    v.simulate_keystrokes("escape");
    assert_eq!(draft(&mut v, &f), "e");
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_chat_under_a_dialog_keeps_its_text_references_and_scroll(cx: &mut TestAppContext) {
    let long = format!("Steps:\n\n{}", (1..=60).map(|n| format!("- step {n}\n")).collect::<String>());
    let (f, root) = chat_fixture(cx, vec![answer(&long, &[("cart.rb", 3, 3)])]);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    open_chat(&mut v, &f);
    ask(cx, &mut v, &f, "How?");
    v.simulate_input("kept");
    v.simulate_keystrokes("pageup");
    draw(&mut v);
    let state = |v: &mut VisualTestContext| (draft(v, &f), chips(v, &f), f.view.read_with(v, |r, _| (r.chat_scroll, r.session().state().chat().map(|c| c.turns.len()))));
    let before = state(&mut v);
    assert!(before.2.0 > 0, "Page Up scrolled the transcript: {before:?}");
    let (composer, body, remove, new) = f.view.update(&mut v, |r, _| {
        let (l, w) = (r.chat_layout().unwrap(), r.char_w);
        (l.field.center(), l.body.center(), l.point_of(ChatHit::Remove(0), w).unwrap(), l.point_of(ChatHit::New, w).unwrap())
    });
    // Go to Line is open over the pane: its keys, the wheel and clicks are the dialog's.
    f.view.update_in(&mut v, |r, window, cx| r.run(CommandId::GoToLine, window, cx));
    assert!(f.view.read_with(&v, |r, _| r.modal.is_some()));
    v.simulate_input("2");
    v.simulate_keystrokes("backspace");
    v.simulate_event(gpui::ScrollEvent { position: body, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, 3.0)), ..Default::default() });
    assert_eq!(state(&mut v), before);
    for at in [remove, new, composer] {
        f.view.update_in(&mut v, |r, window, cx| if r.modal.is_none() { r.run(CommandId::GoToLine, window, cx) });
        v.simulate_click(at, Modifiers::default());
        assert_eq!(state(&mut v), before, "a click at {at:?} only dismisses the dialog");
    }
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none()));
    // Dismissed, the wheel is the pane's again: it stops at the oldest row and at the newest.
    let most = f.view.update(&mut v, |r, _| { let l = r.chat_layout().unwrap(); l.rows.len() - l.visible });
    for _ in 0..40 { v.simulate_event(gpui::ScrollEvent { position: body, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, 3.0)), ..Default::default() }); }
    assert_eq!(f.view.read_with(&v, |r, _| r.chat_scroll), most);
    draw(&mut v);
    assert_eq!(f.view.update(&mut v, |r, _| r.chat_layout().unwrap().first), 0);
    for _ in 0..40 { v.simulate_event(gpui::ScrollEvent { position: body, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, -3.0)), ..Default::default() }); }
    assert_eq!(f.view.read_with(&v, |r, _| r.chat_scroll), 0);
    // New Chat starts over and keeps what is typed.
    let new = control(&mut v, &f, ChatHit::New);
    v.simulate_click(new, Modifiers::default());
    assert_eq!((draft(&mut v, &f), f.view.read_with(&v, |r, _| r.session().state().chat().map(|c| c.turns.len()))), ("kept".to_owned(), Some(0)));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_chat_fits_narrow_and_tiny_windows_in_both_themes_and_clamps_its_scroll(cx: &mut TestAppContext) {
    let long = format!("Steps:\n\n{}", (1..=60).map(|n| format!("- step {n} with words enough to wrap in a narrow pane\n")).collect::<String>());
    let (f, root) = chat_fixture(cx, vec![answer(&long, &[("cart.rb", 3, 3)])]);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    open_chat(&mut v, &f);
    ask(cx, &mut v, &f, "How?");
    v.simulate_input("a question long enough to wrap in the composer of a narrow pane, twice over if it must");
    for theme in ["darcula", "github-light"] {
        f.view.update(&mut v, |r, cx| r.dispatch(Command::Theme(ThemeCommand::Select(ThemeSelection::from_id(theme).unwrap())), cx));
        for (w, h) in [(1100.0, 640.0), (420.0, 420.0), (300.0, 200.0), (180.0, 140.0), (1.0, 1.0), (900.0, 500.0)] {
            v.simulate_resize(size(px(w), px(h)));
            draw(&mut v);
            f.view.update_in(&mut v, |r, window, cx| if !r.chat_focus { r.run(CommandId::AiChat, window, cx) });
            draw(&mut v);
            v.simulate_keystrokes("pageup pageup up down");
            draw(&mut v);
            f.view.update(&mut v, |r, _| {
                let (files, chat_w) = (r.panes.iter().map(|g| g.text.right()).max(), r.chat_w);
                let Some(l) = r.chat_layout() else { return assert!(chat_w == 0.0 && !r.chat_focus, "{w}x{h}: no room, no pane and no keys") };
                assert!(l.bounds.bottom() <= px(h) && l.bounds.right() <= px(w) && l.bounds.left() >= px(0.0), "{w}x{h}: {:?}", l.bounds);
                assert!(l.first + l.visible <= l.rows.len().max(l.visible) && r.chat_scroll <= l.rows.len().saturating_sub(l.visible), "{w}x{h}: scroll {} of {}", r.chat_scroll, l.rows.len());
                assert!(l.field.top() >= l.body.bottom() && l.field.bottom() <= l.bounds.bottom() && l.visible >= 1, "{w}x{h}: {:?} under {:?}", l.field, l.body);
                assert!(l.composer_rows().count() >= 1 && l.composer_rows().all(|(b, _)| l.field.contains(&b.origin)), "{w}x{h}");
                assert!(l.chips.iter().all(|c| c.bounds.right() <= l.bounds.right() && c.bounds.top() >= l.body.bottom()), "{w}x{h}");
                assert!(l.buttons.iter().all(|(b, ..)| b.left() >= l.bounds.left() && b.right() <= l.bounds.right()), "{w}x{h}");
                assert!(files.is_none_or(|right| right <= l.bounds.left()), "{w}x{h}: the text ends at the pane");
                // Too narrow for both, the pane has the files' place while it has the keys.
                if w - r.sidebar_w < 380.0 { assert!(l.focused && l.bounds.left() == px(r.sidebar_w), "{w}x{h}: {:?} beside {}", l.bounds, r.sidebar_w); }
            });
        }
    }
    // Without the keys a narrow window shows the files, not the pane; the keys bring it back.
    v.simulate_resize(size(px(420.0), px(420.0)));
    draw(&mut v);
    f.view.update_in(&mut v, |r, window, cx| if !r.chat_focus { r.run(CommandId::AiChat, window, cx) });
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.chat_layout().is_some()));
    v.simulate_keystrokes("escape");
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.chat_layout().is_none() && r.chat_w == 0.0 && r.session().state().chat().is_some_and(|c| c.shown)));
    // Closed at a tiny size by its command.
    v.simulate_resize(size(px(1.0), px(1.0)));
    draw(&mut v);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Chat(code_core::session::ChatCommand::Close), cx));
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.session().state().chat().is_some_and(|c| !c.shown)));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_ai_features_off_takes_the_chat_pane_away_and_gives_the_files_its_width(cx: &mut TestAppContext) {
    let (f, root) = chat_fixture(cx, vec![answer("It is cast.", &[])]);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    let before = panes(&mut v, &f);
    open_chat(&mut v, &f);
    ask(cx, &mut v, &f, "Why?");
    assert!(f.view.update(&mut v, |r, _| r.chat_layout().is_some() && r.chat_w > 0.0));
    f.view.update(&mut v, |r, cx| r.dispatch(Command::SetAiFeatures(false), cx));
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.chat_layout().is_none() && r.chat_w == 0.0 && !r.chat_focus && r.chat_rows.is_none() && r.session().state().chat().is_none()));
    assert_eq!(panes(&mut v, &f).iter().map(|(bar, text, _)| (bar.1, text.right())).collect::<Vec<_>>(), before.iter().map(|(bar, text, _)| (bar.1, text.right())).collect::<Vec<_>>());
    v.simulate_keystrokes("f10");
    let rows: Vec<String> = f.view.read_with(&v, |r, _| r.modal_rows().into_iter().map(|row| row.0).collect());
    for id in [CommandId::AiChat, CommandId::ChatNew, CommandId::ChatCopyAnswer, CommandId::ChatCopySelection, CommandId::WidenChat, CommandId::NarrowChat] {
        assert!(!rows.iter().any(|l| l.starts_with(id.label())), "{} is offered while AI is off", id.label());
    }
    v.simulate_keystrokes("escape");
    // On again, nothing comes back by itself; AI Chat opens an empty conversation.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::SetAiFeatures(true), cx));
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.chat_layout().is_none()));
    open_chat(&mut v, &f);
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().chat().map(|c| c.turns.len())), Some(0));
    unchanged(cx, &f, &root);
}

fn text(v: &VisualTestContext, f: &Fixture) -> String {
    f.view.read_with(v, |r, _| { let s = r.session().state().current_source().unwrap(); s.copy_range(0..s.len_bytes()).unwrap() })
}

fn status(v: &VisualTestContext, f: &Fixture) -> Option<code_core::agent::chat::Status> {
    f.view.read_with(v, |r, _| r.session().state().chat().and_then(|c| c.turns.last()).map(|t| t.status.clone()))
}

#[gpui::test]
fn gui_chat_cancels_a_running_answer_shows_a_failed_one_and_closes_by_clicks(cx: &mut TestAppContext) {
    use code_core::agent::chat::Status;
    use std::sync::atomic::Ordering;
    // The Agent's run has nothing Lenz accepts: released, the question fails.
    let agent = std::sync::Arc::new(ScriptedAgent::default());
    agent.hold.store(true, Ordering::Relaxed);
    let (f, root) = chat_fixture_with(cx, LOCAL, agent.clone());
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    open_chat(&mut v, &f);
    assert!(f.view.update(&mut v, |r, _| { let (l, w) = (r.chat_layout().unwrap(), r.char_w); l.point_of(ChatHit::Cancel, w).is_none() && !l.hint_text.is_empty() }), "idle: no Cancel, and the keys' hint");
    v.simulate_input("Why?");
    v.simulate_keystrokes("enter");
    let asked = agent.clone();
    settle(cx, &f, move |_| asked.asked.lock().unwrap().len() == 1);
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| { let l = r.chat_layout().unwrap(); l.hint_text.is_empty() && l.rows.iter().any(|row| row.kind == RowKind::Note && !row.text.is_empty()) && !l.rows.iter().any(|row| row.kind == RowKind::Agent) }), "running: how it is going, no answer yet and no send hint");
    assert!(f.view.read_with(&v, |r, _| r.agent_light.is_some()) && f.view.update(&mut v, |r, _| r.chat_layout().unwrap().waits.len() == 1), "a light moves over what it does now, with its clock");
    // Enter while it runs sends nothing more and keeps what is typed.
    v.simulate_input("And then?");
    v.simulate_keystrokes("enter");
    assert_eq!((draft(&mut v, &f), f.view.read_with(&v, |r, _| r.session().state().chat().map(|c| c.turns.len()))), ("And then?".to_owned(), Some(1)));
    v.simulate_keystrokes("ctrl-a backspace");
    // Cancel stops it, the question returns to the composer, and the late answer changes nothing.
    let cancel = control(&mut v, &f, ChatHit::Cancel);
    v.simulate_mouse_move(cancel, None, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.chat_hover.is_some()));
    v.simulate_click(cancel, Modifiers::default());
    assert_eq!((status(&v, &f), draft(&mut v, &f)), (Some(Status::Cancelled), "Why?".to_owned()));
    assert!(f.view.read_with(&v, |r, _| r.chat_focus), "Cancel leaves the keys in the composer");
    agent.hold.store(false, Ordering::Relaxed);
    settle(cx, &f, |r| r.session().state().loading().is_none());
    assert_eq!(status(&v, &f), Some(Status::Cancelled));
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.agent_light.is_none()), "nothing runs: nothing is drawn again and again");
    assert!(f.view.update(&mut v, |r, _| { let (l, w) = (r.chat_layout().unwrap(), r.char_w); l.point_of(ChatHit::Cancel, w).is_none() }), "nothing runs, nothing to cancel");
    // Sent again and not held, it fails: the pane says why in its own row and offers no Copy for it.
    v.simulate_keystrokes("enter");
    settle(cx, &f, |r| r.session().state().chat().is_some_and(|c| c.turns.len() == 2 && c.running().is_none()));
    assert!(matches!(status(&v, &f), Some(Status::Failed(_))), "{:?}", status(&v, &f));
    let shown = rows(&mut v, &f);
    assert!(shown.iter().any(|(kind, text)| *kind == RowKind::Failed && !text.is_empty()), "{shown:#?}");
    assert!(f.view.update(&mut v, |r, _| { let (l, w) = (r.chat_layout().unwrap(), r.char_w); l.point_of(ChatHit::Copy(1), w).is_none() }), "a failed turn has no answer to copy");
    // × hides the pane and gives the keys back to the text.
    let close = control(&mut v, &f, ChatHit::Close);
    v.simulate_click(close, Modifiers::default());
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.chat_layout().is_none() && !r.chat_focus && !r.panel_focus() && r.chat_w == 0.0 && r.session().state().chat().is_some_and(|c| !c.shown && c.turns.len() == 2)));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_chat_has_the_keys_again_after_a_dismissed_menu_tab_and_its_own_confirmation(cx: &mut TestAppContext) {
    let (f, root) = chat_fixture_with(cx, REMOTE, std::sync::Arc::new(ScriptedAgent { answers: vec![answer("It is cast.", &[])], ..Default::default() }));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    open_chat(&mut v, &f);
    // A menu opened from the composer and dismissed: the next keys are still the composer's, not the document's.
    for (menu, typed) in [("f10", "a"), ("ctrl-shift-p", "b")] {
        v.simulate_keystrokes(menu);
        assert!(f.view.read_with(&v, |r, _| r.modal.is_some()), "{menu} opens its menu from the chat");
        v.simulate_input("zz");
        v.simulate_keystrokes("escape");
        assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.chat_focus), "{menu}, dismissed, returns the keys");
        v.simulate_input(typed);
    }
    assert_eq!((draft(&mut v, &f), text(&v, &f).as_str()), ("ab".to_owned(), CART));
    // Tab moves nothing and indents nothing.
    v.simulate_keystrokes("tab");
    v.simulate_input("c");
    assert_eq!((draft(&mut v, &f), text(&v, &f).as_str(), f.view.read_with(&v, |r, _| r.chat_focus)), ("abc".to_owned(), CART, true));
    // One of the chat's own commands chosen from the menu leaves the keys in the composer.
    let width = f.view.update(&mut v, |r, _| r.chat_layout().unwrap().bounds.size.width);
    choose_menu_command(&mut v, &f, CommandId::WidenChat);
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.modal.is_none() && r.chat_focus && !r.chat_return && r.chat_layout().unwrap().bounds.size.width > width));
    v.simulate_input("d");
    v.simulate_keystrokes("backspace");
    assert_eq!((draft(&mut v, &f), text(&v, &f).as_str()), ("abc".to_owned(), CART));
    // A press outside the menu ends it where the press landed: AI Chat then gives the shown pane the keys (it
    // would hide a pane that still had them).
    v.simulate_keystrokes("f10");
    let outside = panes(&mut v, &f)[0].1.bottom_left() + point(px(6.0), px(-6.0));
    v.simulate_click(outside, Modifiers::default());
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && !r.chat_focus && !r.chat_return));
    choose_menu_command(&mut v, &f, CommandId::AiChat);
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.chat_focus && r.chat_layout().is_some()), "shown, the pane takes the keys");
    // A right press ends the composer's menu too: the menu it opens, dismissed, leaves the keys in the text.
    v.simulate_keystrokes("f10");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_some() && r.chat_return));
    let over_text = f.view.read_with(&v, |r, _| r.panes[0].text.center());
    v.simulate_event(gpui::MouseDownEvent { button: MouseButton::Right, position: over_text, modifiers: Modifiers::default(), click_count: 1, first_mouse: false });
    v.simulate_keystrokes("escape");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && !r.chat_focus && !r.chat_return));
    choose_menu_command(&mut v, &f, CommandId::AiChat);
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.chat_focus && r.chat_layout().is_some()), "AI Chat gives the shown pane the keys: it was not owed them");
    // A command chosen from the menu that is not the chat's takes the keys with it.
    choose_menu_command(&mut v, &f, CommandId::FocusTerminal);
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| !r.chat_focus && r.session().state().terminal().focused()));
    v.simulate_keystrokes("ctrl-alt-0");
    let composer = f.view.update(&mut v, |r, _| r.chat_layout().unwrap().field.center());
    v.simulate_click(composer, Modifiers::default());
    // Enter raises the first-send confirmation over the pane; answered or dismissed, the composer has the keys.
    v.simulate_keystrokes("enter");
    settle(cx, &f, |r| matches!(r.modal, Some(Modal::StatusDetails { kind: Details::Consent, .. })));
    v.simulate_input("x");
    assert_eq!(draft(&mut v, &f), "", "the dialog has the keys");
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.chat_focus));
    assert_eq!(draft(&mut v, &f), "abc", "declined, the question is back in the composer");
    v.simulate_input("d");
    assert_eq!((draft(&mut v, &f), text(&v, &f).as_str()), ("abcd".to_owned(), CART));
    v.simulate_keystrokes("enter");
    settle(cx, &f, |r| matches!(r.modal, Some(Modal::StatusDetails { kind: Details::Consent, .. })));
    v.simulate_keystrokes("enter");
    settle(cx, &f, |r| r.session().state().chat().is_some_and(|c| c.turns.last().is_some_and(|t| t.answer.is_some())));
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.chat_focus));
    v.simulate_input("next");
    assert_eq!((draft(&mut v, &f), text(&v, &f).as_str()), ("next".to_owned(), CART));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_chat_open_keeps_a_split_and_the_find_widget_left_of_it(cx: &mut TestAppContext) {
    let (f, root) = chat_fixture(cx, vec![]);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    open_chat(&mut v, &f);
    let left = f.view.update(&mut v, |r, _| r.chat_layout().unwrap().bounds.left());
    let text_at = f.view.read_with(&v, |r, _| r.panes[0].text.center());
    v.simulate_click(text_at, Modifiers::default());
    choose_menu_command(&mut v, &f, CommandId::SplitRight);
    let split = panes(&mut v, &f);
    assert_eq!(split.len(), 2, "{split:?}");
    assert!(split.iter().all(|(bar, text, strip)| px(bar.1) <= left && text.right() <= left && strip.right() <= left && text.size.width > px(60.0)), "{split:?} left of {left:?}");
    assert_eq!(f.view.update(&mut v, |r, _| r.chat_layout().unwrap().bounds.left()), left, "a split takes the files' room, not the chat's");
    // The split's divider drags within the files; the chat's edge is its own.
    let (x, y) = (f32::from(split[1].1.left()) - 1.0, f32::from(split[1].1.center().y));
    drag(&mut v, (x, y), (f32::from(left) - 20.0, y));
    assert!(panes(&mut v, &f).iter().all(|(_, text, _)| text.right() <= left), "dragged to the chat, the second pane still ends there");
    v.simulate_keystrokes("ctrl-f");
    v.simulate_input("qty");
    settle(cx, &f, find_settled);
    draw(&mut v);
    let boxes: Vec<Bounds<Pixels>> = f.view.read_with(&v, |r, _| r.panes.iter().filter_map(|g| r.find_box(g)).map(|b| b.bounds).collect());
    assert!(!boxes.is_empty() && boxes.iter().all(|b| b.right() <= left && b.left() >= px(0.0)), "{boxes:?} left of {left:?}");
    assert_eq!(draft(&mut v, &f), "", "Find's keys are not the chat's");
    v.simulate_keystrokes("escape");
    choose_menu_command(&mut v, &f, CommandId::SplitDown);
    assert!(panes(&mut v, &f).iter().all(|(bar, text, strip)| px(bar.1) <= left && text.right() <= left && strip.right() <= left));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_chat_in_a_window_with_no_project_takes_the_keys_from_the_welcome_screen(cx: &mut TestAppContext) {
    let f = fixture(cx, None);
    let paths = AgentsPaths { agents: f.dir.path().join("config/lenz/agents.toml"), secrets: f.dir.path().join("config/lenz/secrets.toml") };
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    cx.update(|cx| f.view.update(cx, |v, _| {
        v.session.set_agents_env(paths, std::sync::Arc::new(TestAgentsHost::default()));
        v.session.set_chat_env(std::sync::Arc::new(ScriptedAgent { answers: vec![answer("ok", &[])], ..Default::default() }));
    }));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1000.0), px(640.0)));
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| { let s = r.session().state(); s.active().is_none() && s.project().is_none() && !s.start_items().is_empty() }), "the welcome screen");
    open_chat(&mut v, &f);
    assert!(chips(&mut v, &f).is_empty(), "no file to follow");
    // Up, Down and Enter are the pane's: no start item is chosen or run.
    let selected = f.view.read_with(&v, |r, _| r.session().state().start_selected());
    v.simulate_input("hi");
    v.simulate_keystrokes("down down up enter");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().start_selected()), selected);
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.chat_focus && r.session().state().active().is_none()), "Enter ran no start item");
    assert!(f.view.read_with(&v, |r, _| r.session().state().chat().is_some_and(|c| c.turns.is_empty() && c.draft == "hi") && r.session().chat_sent_for_test().is_empty()), "a question needs a project folder: nothing was sent");
    assert!(f.view.read_with(&v, |r, _| r.status_cells_for_test()[1].contains(code_core::session::LINEAGE_NO_PROJECT)), "the status bar says why");
    for (w, h) in [(700.0, 400.0), (360.0, 200.0), (120.0, 90.0)] {
        v.simulate_resize(size(px(w), px(h)));
        draw(&mut v);
    }
    v.simulate_resize(size(px(1000.0), px(640.0)));
    draw(&mut v);
    let close = control(&mut v, &f, ChatHit::Close);
    v.simulate_click(close, Modifiers::default());
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.chat_layout().is_none() && !r.chat_focus && r.session().state().chat().is_some_and(|c| !c.shown)));
}

#[gpui::test]
fn gui_chat_lays_out_no_control_or_reordering_character_from_an_answer_or_a_file_name(cx: &mut TestAppContext) {
    // An answer that would reorder a line and carries terminal controls, citing a file named to mislead.
    let hostile = "Run \u{1b}]52;c;ZXZpbA==\u{7} now\u{1b}[2J.\n\n`safe\u{202e}txt.exe` is \u{9b}31m**fine**\r\n\n```\nrm -rf\u{1b}[1A /\n```";
    let name = "a\u{202e}br.rb";
    let (f, root) = chat_fixture(cx, vec![answer(hostile, &[(name, 1, 1)])]);
    std::fs::write(root.join(name), "x = 1\n").unwrap();
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Open(root.join(name)), cx));
    settle(cx, &f, |r| active_is(name)(r));
    open_chat(&mut v, &f);
    ask(cx, &mut v, &f, "Is it safe?");
    assert!(f.view.read_with(&v, |r, _| r.session().state().chat().is_some_and(|c| c.turns[0].answer.as_deref() == Some(hostile) && c.turns[0].cites.len() == 1)));
    let mut shown: Vec<String> = rows(&mut v, &f).into_iter().map(|(_, text)| text).collect();
    shown.extend(chips(&mut v, &f).into_iter().map(|(label, _)| label));
    let shown = shown.join("\n");
    assert!(!shown.chars().any(|c| c != '\n' && lenz_content::display::hides_text(c)), "a hidden character was laid out: {shown:?}");
    assert!(shown.contains("a\u{fffd}br.rb ×") && shown.contains("\u{fffd}]52;c;ZXZpbA==\u{fffd} now\u{fffd}[2J.") && shown.contains("safe\u{fffd}txt.exe") && shown.contains("rm -rf\u{fffd}[1A /"), "what was hidden shows as a mark: {shown}");
    // Copy still gives the answer as the Agent wrote it.
    let copy = control(&mut v, &f, ChatHit::Copy(0));
    v.simulate_click(copy, Modifiers::default());
    assert_eq!(v.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text())).as_deref(), Some(hostile));
    assert_eq!(std::fs::read_to_string(root.join("cart.rb")).unwrap(), CART);
}

#[gpui::test]
fn gui_chat_asks_a_lineage_and_a_sketch_about_the_caret_and_keeps_their_cards(cx: &mut TestAppContext) {
    use code_core::agent::chat::{CardKind, Status};
    use code_core::session::lineage_demo;
    use code_core::session::sketch_demo::{express, SHIPPING};
    use lenz_content::goto::LineColumn;
    use std::sync::atomic::Ordering::Relaxed;
    let (f, root) = chat_fixture(cx, vec![answer("It is cast.", &[])]);
    std::fs::write(root.join("shipping.rb"), SHIPPING).unwrap();
    let sketcher = std::sync::Arc::new(ScriptedAgent { answers: vec![express()], ..Default::default() });
    let sketch_env = sketcher.clone();
    let tracer = std::sync::Arc::new(ScriptedAgent { answers: vec![lineage_demo::answer()], ..Default::default() });
    let held = tracer.clone();
    f.view.update(cx, |r, _| {
        r.session.set_lineage_env(held, None);
        r.session.set_sketch_env(sketch_env, None);
    });
    let (came_from, sketch) = (ChatHit::Ask(CommandId::LineageCameFrom), ChatHit::Ask(CommandId::SketchCase));
    let row = |kind: RowKind, text: &str| (kind, text.to_owned());
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    open_chat(&mut v, &f);

    // The asks sit in a row under the composer and above the hint, in the core's order; the empty chat says what
    // they ask about.
    let asks: Vec<_> = ChatHit::ASKS.iter().map(|hit| control(&mut v, &f, *hit)).collect();
    let (field, hint) = f.view.update(&mut v, |r, _| { let l = r.chat_layout().unwrap(); (l.field, l.hint) });
    assert!(asks.windows(2).all(|w| w[0].y == w[1].y && w[0].x < w[1].x) && asks[0].y > field.bottom() && asks[0].y < hint.top(), "{asks:?} {field:?} {hint:?}");
    assert!(rows(&mut v, &f).iter().any(|(kind, text)| *kind == RowKind::Note && text.starts_with("Trace back finds where")));

    // Over them is the name they would ask about; the pointer on one says what it finds, and off it nothing.
    let target = |v: &mut VisualTestContext, column| {
        f.view.update(v, |r, cx| r.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(column) }), cx));
        draw(v);
        f.view.update(v, |r, _| r.chat_layout().unwrap().target.unwrap())
    };
    let (bounds, text) = target(&mut v, 14);
    assert!(text == "count, line 4" && bounds.top() >= field.bottom() && bounds.bottom() <= asks[0].y, "{text} {bounds:?} {asks:?}");
    let tip = |v: &mut VisualTestContext, at| {
        v.simulate_mouse_move(at, None, Modifiers::default());
        draw(v);
        f.view.update(v, |r, _| r.chat_layout().unwrap().tip.map(|(b, tip)| { assert!(b.left() >= px(0.0) && b.right() <= px(r.width)); tip }))
    };
    for (hit, at) in ChatHit::ASKS.into_iter().zip(&asks) { assert_eq!(tip(&mut v, *at), hit.tip(), "{hit:?}"); }
    assert_eq!(tip(&mut v, field.center()), None);

    // With the caret on no name the ask says why, nothing opens and the composer keeps the keys.
    assert_eq!(target(&mut v, 12).1, "Put the caret on a name");
    v.simulate_click(asks[0], Modifiers::default());
    draw(&mut v);
    f.view.read_with(&v, |r, _| {
        assert!(r.session().state().lineage().is_none() && r.chat_focus && !r.session().state().tabs().iter().any(|t| t.is_result()), "nothing opened");
        assert!(r.session().state().notices().last().is_some_and(|n| n.contains("Put the caret on a variable")), "{:?}", r.session().state().notices());
    });

    // On a name the Lineage opens in its tab with the keys, and its card says what the tab says.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }), cx));
    tracer.hold.store(true, Relaxed);
    let at = control(&mut v, &f, came_from);
    v.simulate_click(at, Modifiers::default());
    settle(cx, &f, |r| matches!(r.session().state().lineage().map(|l| &l.status), Some(Status::Asking { .. })));
    let shown = rows(&mut v, &f);
    assert!(f.view.read_with(&v, |r, _| r.result_keys() && !r.chat_focus), "the Lineage has the keys");
    assert_eq!(shown, [row(RowKind::Question, "Lineage  Where did count come from?"), row(RowKind::Sent, "Asking local…"), row(RowKind::Blank, ""), row(RowKind::Cites, "Open Lineage")]);
    tracer.hold.store(false, Relaxed);
    settle(cx, &f, |r| r.session().state().lineage().is_some_and(|l| l.status == Status::Done));
    assert_eq!(rows(&mut v, &f)[1..], [row(RowKind::Sent, "4 steps"), row(RowKind::Blank, ""), row(RowKind::Cites, "Open Lineage")]);

    // Its file takes the keys by its tab; the card's control gives them to the Lineage again. Both themes draw it.
    back(cx, &f, "cart.rb");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| !r.result_keys() && !r.chat_focus && r.session().state().lineage().is_some()));
    let lineage_card = f.view.read_with(&v, |r, _| r.session().state().card_control_for_test(CardKind::Lineage));
    let reopen = |v: &mut VisualTestContext| {
        let open = control(v, &f, lineage_card);
        v.simulate_click(open, Modifiers::default());
        draw(v);
        assert!(f.view.update(v, |r, cx| r.result_keys() && !r.log_focus && !r.chat_focus && !r.session().state().terminal().focused() && r.canvas_layouts(cx).len() == 1));
    };
    reopen(&mut v);
    for theme in ["github-light", "darcula"] {
        f.view.update(&mut v, |r, cx| r.dispatch(Command::Theme(ThemeCommand::Select(ThemeSelection::from_id(theme).unwrap())), cx));
        draw(&mut v);
    }
    // With Logs in front, and then the terminal: the control takes the keys from each, to a Lineage on screen.
    let logs = f.view.read_with(&v, |r, _| r.activity_button().expect("the status bar's Logs").0.center());
    v.simulate_click(logs, Modifiers::default());
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.log_focus && !r.result_keys()));
    reopen(&mut v);
    v.simulate_click(logs, Modifiers::default());
    choose_menu_command(&mut v, &f, CommandId::FocusTerminal);
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.session().state().terminal().focused() && !r.result_keys()));
    reopen(&mut v);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Terminal(code_core::terminal::Command::Hide), cx));
    draw(&mut v);
    // Over its tab the asks say where to ask.
    assert_eq!(f.view.update(&mut v, |r, _| r.chat_layout().unwrap().target.unwrap().1), code_core::session::LINEAGE_IN_RESULT);

    // Sketch opens beside the Lineage and gives its chips the keys; a Case picked there is sketched, and the Lineage's
    // card still says what that shows.
    let shipping = root.join("shipping.rb");
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Open(shipping), cx));
    settle(cx, &f, active_is("shipping.rb"));
    f.view.update(&mut v, |r, cx| r.dispatch(Command::GoToLine(LineColumn { line: 3, column: Some(5) }), cx));
    settle(cx, &f, |r| r.session.disabled(CommandId::SketchCase).is_none());
    let at = control(&mut v, &f, sketch);
    v.simulate_click(at, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.result_keys() && !r.chat_focus && r.session().state().lineage().is_some()));
    settle(cx, &f, |r| r.session().state().sketch().is_some_and(|s| !s.cases.loading));
    draw(&mut v);
    assert!(!rows(&mut v, &f).iter().any(|r| r.1.starts_with("Sketch")), "no card before a Case is picked");
    // The chip of the Case the scripted Agent answers, by the Sketch's own keys.
    let express = f.view.read_with(&v, |r, _| r.session().state().sketch().unwrap().cases.proposals.iter().position(|c| c.case.value == ":express").expect("express is proposed"));
    for _ in 0..express { v.simulate_keystrokes("right"); }
    v.simulate_keystrokes("enter");
    settle(cx, &f, |r| r.session().state().sketch().is_some_and(|s| s.runs[0].status == Status::Done));
    let shown = rows(&mut v, &f);
    assert!(f.view.read_with(&v, |r, _| r.result_keys() && !r.chat_focus && r.session().state().lineage().is_some()));
    assert_eq!(shown[..4], [row(RowKind::Question, "Lineage  Where did count come from?"), row(RowKind::Sent, "4 steps"), row(RowKind::Blank, ""), row(RowKind::Cites, "Open Lineage")]);
    assert!(shown[4..].starts_with(&[row(RowKind::Blank, ""), row(RowKind::Question, "Sketch  cost for speed = :express")]) && shown.ends_with(&[row(RowKind::Cites, "Open Sketch")]), "{shown:?}");

    // The Lineage's card brings it to the front with the keys, and the Sketch's card the Sketch; no Agent runs. With both
    // tabs closed, Go to Canvas or Sketch brings the last one back.
    let sketch_card = f.view.read_with(&v, |r, _| r.session().state().card_control_for_test(CardKind::Sketch));
    let panels = |v: &mut VisualTestContext| { draw(v); f.view.update(v, |r, cx| { let shown = r.canvas_layouts(cx); (shown.iter().any(|l| l.sketch.is_none()), shown.iter().any(|l| l.sketch.is_some()), r.result_keys(), r.chat_focus) }) };
    let asked = (tracer.asked.lock().unwrap().len(), sketcher.asked.lock().unwrap().len());
    let at = control(&mut v, &f, lineage_card);
    v.simulate_click(at, Modifiers::default());
    assert_eq!(panels(&mut v), (true, false, true, false));
    let at = control(&mut v, &f, sketch_card);
    v.simulate_click(at, Modifiers::default());
    assert_eq!(panels(&mut v), (false, true, true, false));
    choose_menu_command(&mut v, &f, CommandId::CloseSketch);
    choose_menu_command(&mut v, &f, CommandId::CloseLineage);
    assert_eq!(panels(&mut v), (false, false, false, false));
    choose_menu_command(&mut v, &f, CommandId::FocusAgentPanel);
    assert_eq!(panels(&mut v), (true, false, true, false));
    assert_eq!((tracer.asked.lock().unwrap().len(), sketcher.asked.lock().unwrap().len()), asked);

    // A short window drops the asks before the references and keeps the composer and a row of the conversation.
    let mut dropped = false;
    for h in [640.0, 300.0, 260.0, 230.0, 210.0, 190.0, 170.0] {
        v.simulate_resize(size(px(1100.0), px(h)));
        draw(&mut v);
        f.view.update(&mut v, |r, _| {
            let Some(l) = r.chat_layout() else { return };
            let asks = l.buttons.iter().filter(|(_, hit, _)| matches!(hit, ChatHit::Ask(_))).count();
            assert!(asks == 0 || asks == 3, "{h}: {asks} asks");
            assert!(l.visible >= 1 && l.field.size.height >= px(line_h()), "{h}: the composer and a row stay");
            assert!(l.buttons.iter().all(|(b, ..)| b.bottom() <= l.bounds.bottom() && b.top() >= l.bounds.top()), "{h}: a control outside the pane");
            if asks == 0 { dropped = true; } else { assert!(h > 200.0 || !l.chips.is_empty(), "{h}"); }
        });
    }
    assert!(dropped, "a short pane drops the asks");
    assert_eq!(std::fs::read_to_string(root.join("cart.rb")).unwrap(), CART);
}

/// What the composer's `@word` offers, as it is drawn, once it is ranked.
fn offered(cx: &mut TestAppContext, v: &mut VisualTestContext, f: &Fixture) -> Vec<(String, bool)> {
    settle(cx, f, |r| r.session().state().chat().is_some_and(|c| c.mention().is_none_or(|m| m.ready)));
    draw(v);
    f.view.update(v, |r, _| r.chat_layout().and_then(|l| l.mention).map(|(_, rows)| rows.into_iter().map(|r| (r.text, r.selected)).collect()).unwrap_or_default())
}

#[gpui::test]
fn gui_chat_an_at_sign_lists_the_projects_files_for_keys_and_clicks(cx: &mut TestAppContext) {
    let (f, root) = chat_fixture(cx, vec![answer("ok", &[])]);
    let mut v = visual(cx, &f);
    open_chat(&mut v, &f);
    v.simulate_input("compare @");
    assert_eq!(offered(cx, &mut v, &f), [("cart.rb".to_owned(), true)], "the open files first");
    v.simulate_input("r");
    let rows = offered(cx, &mut v, &f);
    assert_eq!(rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["cart.rb", "orders.rb"]);
    v.simulate_keystrokes("down enter");
    assert_eq!(draft(&mut v, &f), "compare orders.rb ");
    assert_eq!(chips(&mut v, &f), [("cart.rb ×".to_owned(), ChipKind::Follows), ("orders.rb ×".into(), ChipKind::Pinned)]);
    // A click picks the row it is on, over whatever the list covers, and the composer keeps the keys.
    v.simulate_input("with @cart");
    offered(cx, &mut v, &f);
    let at = control(&mut v, &f, ChatHit::Mention(0));
    v.simulate_click(at, gpui::Modifiers::default());
    assert_eq!(draft(&mut v, &f), "compare orders.rb with cart.rb ");
    assert!(f.view.read_with(&v, |r, _| r.chat_has_keys_for_test()));
    // Whatever the window's size and theme, a pane with the keys shows the highlighted row, inside the pane.
    v.simulate_input("@r");
    assert_eq!(offered(cx, &mut v, &f).len(), 2);
    v.simulate_keystrokes("down");
    for theme in ["darcula", "github-light"] {
        f.view.update(&mut v, |r, cx| r.dispatch(Command::Theme(ThemeCommand::Select(ThemeSelection::from_id(theme).unwrap())), cx));
        for (w, h) in [(1100.0, 640.0), (420.0, 420.0), (300.0, 200.0), (900.0, 150.0), (180.0, 140.0), (1.0, 1.0), (1100.0, 640.0)] {
            v.simulate_resize(size(px(w), px(h)));
            draw(&mut v);
            f.view.update_in(&mut v, |r, window, cx| if !r.chat_focus { r.run(CommandId::AiChat, window, cx) });
            draw(&mut v);
            f.view.update(&mut v, |r, _| {
                let Some(l) = r.chat_layout() else { return assert!(!r.chat_focus, "{w}x{h}") };
                let (list, rows) = l.mention.as_ref().unwrap_or_else(|| panic!("{w}x{h}: the keys are the list's, so it shows"));
                assert!(rows.iter().any(|row| row.selected), "{w}x{h}: {rows:?}");
                assert!(list.top() >= l.bounds.top() && list.bottom() <= l.field.top() && list.left() >= l.bounds.left() && list.right() <= l.bounds.right(), "{w}x{h}: {list:?} in {:?}", l.bounds);
            });
        }
    }
    v.simulate_keystrokes("backspace backspace");
    // Escape closes the list only; the second one leaves the pane.
    v.simulate_input("@ord");
    assert!(!offered(cx, &mut v, &f).is_empty());
    v.simulate_keystrokes("escape");
    assert!(offered(cx, &mut v, &f).is_empty() && f.view.read_with(&v, |r, _| r.chat_has_keys_for_test()));
    v.simulate_keystrokes("escape");
    assert!(!f.view.read_with(&v, |r, _| r.chat_has_keys_for_test()));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_chat_takes_files_dragged_from_the_explorer_a_tab_and_outside_right_after_typing(cx: &mut TestAppContext) {
    use gpui::InputEvent;
    let (f, root) = chat_fixture(cx, Vec::new());
    let mut v = visual(cx, &f);
    open_chat(&mut v, &f);
    settle(cx, &f, |r| r.session().state().tree_rows().any(|row| &*row.path == "orders.rb"));
    draw(&mut v);
    let pane = f.view.update(&mut v, |r, _| r.chat_layout().unwrap().body.center());
    let drag = |v: &mut VisualTestContext, from: gpui::Point<Pixels>, to: gpui::Point<Pixels>| {
        v.simulate_mouse_down(from, MouseButton::Left, gpui::Modifiers::default());
        v.simulate_mouse_move(from + gpui::point(px(20.0), px(0.0)), MouseButton::Left, gpui::Modifiers::default());
        v.simulate_mouse_move(to, MouseButton::Left, gpui::Modifiers::default());
        draw(v);
        assert!(f.view.update(v, |r, _| r.chat_layout().unwrap().dropping), "the pane shows that it takes them");
        v.simulate_mouse_up(to, MouseButton::Left, gpui::Modifiers::default());
    };
    let pinned = |v: &mut VisualTestContext| chips(v, &f).into_iter().filter(|c| c.1 == ChipKind::Pinned).map(|c| c.0).collect::<Vec<_>>();
    let row = f.view.read_with(&v, |r, _| {
        let n = r.session().state().tree_rows().position(|row| &*row.path == "orders.rb").unwrap();
        gpui::point(px(r.sidebar_w / 2.0), px(toolbar_h() + line_h() * (n as f32 + 1.5)))
    });
    drag(&mut v, row, pane);
    settle(cx, &f, active_is("orders.rb"));
    assert_eq!(pinned(&mut v), ["orders.rb ×"]);
    assert!(f.view.read_with(&v, |r, _| r.chat_has_keys_for_test() && !r.chat_drop));
    // A tab.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Open(root.join("cart.rb")), cx));
    settle(cx, &f, active_is("cart.rb"));
    draw(&mut v);
    let tab = f.view.read_with(&v, |r, _| {
        let id = r.session().state().active().unwrap().id();
        let hit = r.tab_hits.iter().find(|t| t.2 == id).unwrap();
        gpui::point(px((hit.0 + hit.1) / 2.0), px(r.panes[0].bar.2 + line_h() / 2.0))
    });
    drag(&mut v, tab, pane);
    assert_eq!(pinned(&mut v), ["orders.rb ×", "cart.rb ×"]);
    // From a file manager, right after typing in the composer: GPUI's own drop does not fire then.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Chat(code_core::session::ChatCommand::New), cx));
    for typed in [false, true] {
        f.view.update(&mut v, |r, cx| r.dispatch(Command::Chat(code_core::session::ChatCommand::New), cx));
        if typed { v.simulate_keystrokes("a"); }
        draw(&mut v);
        let path = root.join("orders.rb");
        v.update(|w, cx| {
            w.dispatch_event(gpui::FileDropEvent::Entered { position: pane, paths: gpui::ExternalPaths([path].into_iter().collect()) }.to_platform_input(), cx);
            w.dispatch_event(gpui::FileDropEvent::Pending { position: pane }.to_platform_input(), cx);
            w.dispatch_event(gpui::FileDropEvent::Submit { position: pane }.to_platform_input(), cx);
        });
        assert_eq!(pinned(&mut v), ["orders.rb ×"], "typed: {typed}");
    }
    unchanged(cx, &f, &root);
}

/// The middle of the `col`th column of the row in view that has `text`.
fn place(v: &mut VisualTestContext, f: &Fixture, text: &str, col: f32) -> gpui::Point<Pixels> {
    draw(v);
    f.view.update(v, |r, _| {
        let w = r.char_w;
        let l = r.chat_layout().unwrap();
        let n = l.rows.iter().skip(l.first).take(l.visible).position(|row| row.text.contains(text)).unwrap_or_else(|| panic!("no row with {text}"));
        gpui::point(l.body.left() + px(10.0 + (col + 0.2) * w), l.body.top() + px((n as f32 + 0.5) * line_h()))
    })
}

#[gpui::test]
fn gui_chat_text_is_selected_by_drags_and_double_presses_and_copied(cx: &mut TestAppContext) {
    let (f, root) = chat_fixture(cx, vec![answer(ANSWER, &[("cart.rb", 2, 4)])]);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    open_chat(&mut v, &f);
    ask(cx, &mut v, &f, "Why the cast?");
    let copied = |v: &mut VisualTestContext| { let text = v.read_from_clipboard().and_then(|c| c.text()); v.write_to_clipboard(ClipboardItem::new_string("before".into())); text };
    copied(&mut v);
    // A drag from one row to another, then Copy with the keys.
    let (from, to) = (place(&mut v, &f, "qty is cast", 4.0), place(&mut v, &f, "• two", 5.0));
    v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    v.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    assert!(f.view.update(&mut v, |r, _| r.chat_layout().unwrap().picked.is_some()), "shown while it is dragged");
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    // Released, the pointer selects no further.
    let away = place(&mut v, &f, "Why the cast?", 0.0);
    v.simulate_mouse_move(away, None, Modifiers::default());
    v.simulate_keystrokes("ctrl-c");
    assert_eq!(copied(&mut v).as_deref(), Some("is cast with to_i in the cart.\n\n  • one\n  • t"));
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    assert_eq!(cx.update(|cx| cx.read_from_primary()).and_then(|c| c.text()).as_deref(), Some("is cast with to_i in the cart.\n\n  • one\n  • t"));
    // Two presses take a word, and the menu copies it.
    let word = place(&mut v, &f, "count = qty", 2.0);
    v.simulate_event(gpui::MouseDownEvent { button: MouseButton::Left, position: word, modifiers: Modifiers::default(), click_count: 2, first_mouse: false });
    v.simulate_event(gpui::MouseUpEvent { button: MouseButton::Left, position: word, modifiers: Modifiers::default(), click_count: 2 });
    assert_eq!(f.view.read_with(&v, |r, _| r.session().disabled(CommandId::ChatCopySelection)), None);
    v.update(|window, cx| f.view.update(cx, |r, cx| r.run(CommandId::ChatCopySelection, window, cx)));
    assert_eq!(copied(&mut v).as_deref(), Some("count"));
    // A pane of another width lays the rows out anew: what no longer looks selected is not copied.
    v.update(|window, cx| f.view.update(cx, |r, cx| r.run(CommandId::NarrowChat, window, cx)));
    draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| r.session().disabled(CommandId::ChatCopySelection)), Some("Select text of the chat with the mouse first"));
    // A drag held past the top scrolls on, and the selection goes with it.
    v.simulate_resize(gpui::size(px(900.0), px(330.0)));
    draw(&mut v);
    let top = f.view.update(&mut v, |r, _| { let l = r.chat_layout().unwrap(); assert!(l.first > 2, "{} rows above", l.first); gpui::point(l.body.left() + px(12.0), l.body.top() - px(40.0)) });
    let start = place(&mut v, &f, "count = qty", 3.0);
    v.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    v.simulate_mouse_move(top, MouseButton::Left, Modifiers::default());
    for _ in 0..60 { v.executor().advance_clock(lenz_gpui::scroll::DRAG_TICK); v.run_until_parked(); }
    draw(&mut v);
    let (first, picked) = f.view.update(&mut v, |r, _| { let l = r.chat_layout().unwrap(); (l.first, l.picked) });
    assert!(first == 0 && picked.is_some_and(|(from, _)| from.row == 0), "{first} {picked:?}");
    v.simulate_mouse_up(top, MouseButton::Left, Modifiers::default());
    // A press in the composer takes it off, and its own text is what Copy takes.
    let field = f.view.update(&mut v, |r, _| r.chat_layout().unwrap().field.center());
    v.simulate_click(field, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.session().disabled(CommandId::ChatCopySelection)), Some("Select text of the chat with the mouse first"));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_chats_are_listed_in_the_pane_filtered_scrolled_opened_and_deleted(cx: &mut TestAppContext) {
    use code_core::agent::chat::list::Target;
    use code_core::session::ChatCommand;
    let (f, root) = chat_fixture(cx, vec![answer("It is cast.", &[])]);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    open_chat(&mut v, &f);
    let mut ids = Vec::new();
    for n in 0..40 {
        ask(cx, &mut v, &f, &format!("Question {n}?"));
        ids.push(f.view.read_with(&v, |r, _| r.session().state().chat().unwrap().id));
        if n < 39 { f.view.update(&mut v, |r, cx| r.dispatch(Command::Chat(ChatCommand::New), cx)); }
    }
    let layout = |v: &mut VisualTestContext| { draw(v); f.view.update(v, |r, _| r.chat_layout().unwrap()) };
    let l = layout(&mut v);
    assert_eq!((l.title.as_str(), &*l.chats, l.listed), ("Question 39?", "Chats", false));
    let chats = control(&mut v, &f, ChatHit::Chats);
    v.simulate_click(chats, Modifiers::default());
    let l = layout(&mut v);
    assert_eq!((l.title.as_str(), &*l.chats, l.listed, l.placeholder, l.chips.len(), l.first), ("Chats", "Back", true, "Filter chats", 0, 0));
    assert!(l.focused && l.target.is_none() && l.rows[0].kind == RowKind::Chat { at: true } && l.rows[0].text.starts_with("Question 39?") && l.rows[0].text.ends_with("now  ×"), "{:?}", l.rows[0]);

    // A press on the list's own text selects nothing, and the wheel moves the highlight, which stays in view.
    for _ in 0..40 { v.simulate_event(gpui::ScrollEvent { position: l.body.center(), delta: gpui::ScrollDelta::Lines(gpui::point(0.0, -3.0)), ..Default::default() }); }
    let l = layout(&mut v);
    assert!(l.first + l.visible >= l.rows.len() && l.rows.last().unwrap().kind == RowKind::Chat { at: true }, "the last row deletes them all");
    // Typing filters; Enter opens the one left.
    v.simulate_input("question 12");
    assert_eq!(rows(&mut v, &f).len(), 1);
    v.simulate_keystrokes("enter");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.chat_has_keys_for_test() && r.session().state().chat().unwrap().id == ids[12] && !r.session().state().chat_listed()));

    // A press anywhere on a row opens it; its × raises under the pointer and asks first.
    choose_menu_command(&mut v, &f, CommandId::ChatList);
    // The list opens on the conversation that shows, wherever that is in it; the wheel goes back to the newest.
    let l = layout(&mut v);
    assert!(l.rows[l.first..].iter().take(l.visible).any(|r| r.kind == RowKind::Chat { at: true } && r.text.starts_with("Question 12?")), "{} of {:?}", l.first, l.rows.len());
    for _ in 0..40 { v.simulate_event(gpui::ScrollEvent { position: l.body.center(), delta: gpui::ScrollDelta::Lines(gpui::point(0.0, 3.0)), ..Default::default() }); }
    settle(cx, &f, |r| r.session().state().chats_read_for_test());
    let cross = control(&mut v, &f, ChatHit::Delete(Target::Chat(ids[38])));
    v.simulate_mouse_move(cross, None, Modifiers::default());
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.chat_hover.is_some_and(|b| b.contains(&cross) && b.size.width < px(60.0))));
    v.simulate_click(cross, Modifiers::default());
    assert!(rows(&mut v, &f).iter().any(|(kind, text)| *kind == RowKind::Failed && text.starts_with("Delete this chat?")));
    let now = control(&mut v, &f, ChatHit::DeleteNow);
    v.simulate_click(now, Modifiers::default());
    assert!(!rows(&mut v, &f).iter().any(|(_, text)| text.starts_with("Question 38?")));
    let l = layout(&mut v);
    let at = l.rows.iter().position(|r| r.text.starts_with("Question 37?")).unwrap() - l.first;
    let between = gpui::point(l.body.center().x, l.body.top() + px((at as f32 + 0.5) * line_h()));
    v.simulate_click(between, Modifiers::default());
    draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().chat().unwrap().id), ids[37]);
    // Narrow and tiny windows.
    choose_menu_command(&mut v, &f, CommandId::ChatDeleteAll);
    for (w, h) in [(1100.0, 640.0), (640.0, 300.0), (420.0, 200.0), (300.0, 160.0), (200.0, 90.0)] {
        v.simulate_resize(size(px(w), px(h)));
        draw(&mut v);
        f.view.update(&mut v, |r, _| {
            let Some(l) = r.chat_layout() else { return };
            assert!(l.buttons.iter().all(|(b, ..)| b.left() >= l.bounds.left() && b.right() <= l.bounds.right()), "{w}x{h}");
        });
    }
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_a_chat_of_an_earlier_run_is_read_when_the_list_opens_and_goes_on(cx: &mut TestAppContext) {
    let (f, root) = chat_fixture(cx, vec![answer("It is cast.", &[("cart.rb", 3, 3)])]);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    open_chat(&mut v, &f);
    ask(cx, &mut v, &f, "Why to_i?");
    // Another folder forgets the conversation, as the end of Lenz does: what is left of it is on disk.
    let other = f.dir.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    for folder in [other, root.clone()] { f.view.update(&mut v, |r, cx| r.dispatch(Command::OpenRoot(folder), cx)); }
    draw(&mut v);
    assert!(!rows(&mut v, &f).iter().any(|(_, text)| text.contains("to_i")));
    let chats = control(&mut v, &f, ChatHit::Chats);
    v.simulate_click(chats, Modifiers::default());
    settle(cx, &f, |r| r.session().state().chats_read_for_test());
    let listed = rows(&mut v, &f);
    assert!(listed.len() == 2 && listed[0].1.starts_with("Why to_i?"), "{listed:?}");
    v.simulate_keystrokes("enter");
    settle(cx, &f, |r| !r.session().state().chat_listed());
    assert!(rows(&mut v, &f).iter().any(|(_, text)| text == "It is cast."));
    v.simulate_keystrokes("escape");
    open_chat(&mut v, &f);
    ask(cx, &mut v, &f, "And then?");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().chat().unwrap().turns.len()), 2);
    unchanged(cx, &f, &root);
}

/// The ground a row's text is drawn on is the layout's: these rows say what they are.
#[gpui::test]
fn gui_chat_changes_are_applied_undone_opened_and_folded_by_clicks_in_both_themes(cx: &mut TestAppContext) {
    let long: String = (0..30).map(|n| format!("  # line {n}\n")).collect();
    let changes = vec![serde_json::json!({"file": "cart.rb", "old": "qty.to_i", "new": "Integer(qty)"}), serde_json::json!({"file": "orders.rb", "old": "class Orders\n", "new": format!("class Orders\n{long}")})];
    let (f, root) = chat_fixture_with(cx, LOCAL, std::sync::Arc::new(ScriptedAgent { answers: vec![answer("Done.", &[])], changes: std::sync::Mutex::new(changes), ..Default::default() }));
    f.view.update(cx, |v, _| v.enable_draft_input_for_test());
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    open_chat(&mut v, &f);
    ask(cx, &mut v, &f, "Make qty strict");
    let shown = rows(&mut v, &f);
    let has = |shown: &[(RowKind, String)], start: &str, end: &str| shown.iter().any(|(kind, text)| *kind == RowKind::Change && text.starts_with(start) && text.ends_with(end));
    assert!(has(&shown, "2 changes in 2 files", "Apply All") && has(&shown, "cart.rb:3  Proposed", "Apply") && has(&shown, "▸ orders.rb:2  Proposed", "Apply"), "{shown:#?}");
    assert!(shown.iter().any(|(kind, text)| matches!(kind, RowKind::Line(_)) && text == "+ count = Integer(qty)") && !shown.iter().any(|(_, text)| text.contains("line 7")), "{shown:#?}");
    let text = |v: &mut VisualTestContext, f: &Fixture| f.view.read_with(v, |r, _| { let s = r.session().state().current_source().unwrap(); s.copy_range(0..s.len_bytes()).unwrap() });

    // Apply under the pointer is raised and edits the draft; the composer keeps the keys.
    let apply = control(&mut v, &f, ChatHit::Change { turn: 0, change: Some(0), undo: false });
    v.simulate_mouse_move(apply, None, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.chat_hover.is_some() && r.pointer() == Some(gpui::CursorStyle::PointingHand)));
    v.simulate_click(apply, Modifiers::default());
    settle(cx, &f, |v| v.session().chat_changes_for_test()[0].1.label() == "Applied");
    assert_eq!(text(&mut v, &f), CART.replace("qty.to_i", "Integer(qty)"));
    assert!(f.view.read_with(&v, |r, _| r.chat_focus));
    let shown = rows(&mut v, &f);
    assert!(has(&shown, "2 changes ", "Undo All  Apply All") && has(&shown, "cart.rb:3  Applied", "Undo"), "{shown:#?}");
    // A light and a dark theme draw every row of it.
    for theme in ["github-light", "darcula"] {
        f.view.update(&mut v, |r, cx| r.dispatch(Command::Theme(lenz_content::theme::ThemeCommand::Select(lenz_content::theme::ThemeSelection::from_id(theme).unwrap())), cx));
        draw(&mut v);
    }
    // The fold opens the long one; its place opens the file, whose text takes the keys.
    let fold = control(&mut v, &f, ChatHit::Fold { turn: 0, change: 1 });
    v.simulate_click(fold, Modifiers::default());
    assert!(rows(&mut v, &f).iter().any(|(_, text)| text.contains("line 7")));
    f.view.update(&mut v, |r, cx| { r.chat_scroll = 0; cx.notify(); });
    v.simulate_resize(size(px(1100.0), px(1400.0)));
    let undo = control(&mut v, &f, ChatHit::Change { turn: 0, change: Some(0), undo: true });
    v.simulate_click(undo, Modifiers::default());
    settle(cx, &f, |v| v.session().chat_changes_for_test()[0].1.label() == "Undone");
    assert_eq!(text(&mut v, &f), CART);
    let place = control(&mut v, &f, ChatHit::Place { turn: 0, change: 1 });
    v.simulate_click(place, Modifiers::default());
    settle(cx, &f, active_is("orders.rb"));
    assert!(f.view.read_with(&v, |r, _| !r.chat_focus));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_chat_says_who_applies_the_changes_and_a_press_switches_it(cx: &mut TestAppContext) {
    let (f, root) = chat_fixture(cx, vec![answer("ok", &[])]);
    f.view.update(cx, |v, _| v.enable_draft_input_for_test());
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    open_chat(&mut v, &f);
    // Restricted: the press says why it stays.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::SetProjectToolsTrusted(false), cx));
    settle(cx, &f, |v| v.session().folder_trust() != Some(code_core::semantics::provider::Trust::Trusted));
    let edits = control(&mut v, &f, ChatHit::Edits { at_once: false });
    v.simulate_click(edits, Modifiers::default());
    draw(&mut v);
    let (on, said) = f.view.read_with(&v, |r, _| (r.session().state().chat_at_once(), r.session().state().activity_log().back().cloned()));
    assert!(!on && said.as_ref().is_some_and(|m| m.contains("Trust this folder first")), "{on} {said:?}");
    f.view.update(&mut v, |r, cx| r.dispatch(Command::SetProjectToolsTrusted(true), cx));
    settle(cx, &f, |v| v.session().folder_trust() == Some(code_core::semantics::provider::Trust::Trusted));
    let edits = control(&mut v, &f, ChatHit::Edits { at_once: false });
    v.simulate_click(edits, Modifiers::default());
    control(&mut v, &f, ChatHit::Edits { at_once: true });
    assert!(f.view.read_with(&v, |r, _| r.session().state().chat_at_once() && r.chat_focus));
    // The hint keeps to the room that is left, and in a pane with none the control goes.
    for width in [1100.0, 700.0, 420.0, 300.0] {
        v.simulate_resize(size(px(width), px(640.0)));
        draw(&mut v);
        f.view.update(&mut v, |r, _| {
            let Some(l) = r.chat_layout() else { return };
            for (b, hit, _) in l.buttons.iter().filter(|(_, hit, _)| matches!(hit, ChatHit::Edits { .. })) { assert!(b.left() >= l.hint.right() && b.right() <= l.bounds.right(), "{width}: {hit:?} at {b:?} beside {:?}", l.hint); }
        });
    }
    unchanged(cx, &f, &root);
}
