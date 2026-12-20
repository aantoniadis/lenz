//! A Walkthrough through the session: how it arrives while the user types in the editor or in the terminal, how it goes from
//! file to file, and that its marks stay with their code. A stand-in for Claude Code draws over the real port.
use super::companion::{meanwhile, mentioned, paid, steps, type_over, until, F};
use super::*;
use crate::agent::canvas::Step;
use crate::agent_marks::{FileWalk, When};
use crate::keymap::KeyPress;
use crate::session::{CanvasCommand, ClaudeStatus, WalkCommand};
use crate::terminal::Command as T;
use serde_json::json;

/// Into the other file and back, then into the next function.
const FLOW: [(&str, &str, u32); 4] = [("call", "checkout.py", 3), ("price", "pricing.py", 4), ("pay", "checkout.py", 4), ("sure", "checkout.py", 7)];
const TITLE: &str = "How a cart is paid";

fn draws(f: &mut F) { assert!(!f.shows(steps("paid", TITLE, &FLOW)).1); }

/// `shop` with its terminal in front, where Claude Code has the keys, and a file in the editor.
fn in_terminal() -> F {
    let mut f = paid();
    opens(&mut f, "cart.py");
    f.s.dispatch(Command::Terminal(T::New));
    until(&mut f.s, |s| s.state().terminal().active().is_some_and(|t| t.running()));
    assert!(f.s.state().terminal().focused());
    f
}

fn opens(f: &mut F, name: &str) { let path = f.root("shop").join(name); open(&mut f.s, Command::OpenRetained(path), name); }

/// The file in front and the caret's line, from 1.
fn at(s: &Session) -> (String, usize) { (s.state().active().unwrap().title(), caret_line(s) + 1) }

/// Runs a command and waits for the line it goes to.
fn goes(s: &mut Session, command: Command, to: (&str, usize)) {
    s.dispatch(command);
    settle(s, |s| s.state().current_source().is_some() && s.state().loading().is_none() && s.state().selection().is_some() && at(s) == (to.0.to_owned(), to.1));
}

/// A key of the editor, where the caret is.
fn types(s: &mut Session, text: &str) { s.dispatch(Command::InsertText { text: text.into(), kind: crate::text::EditKind::Typing }); }

fn step(step: Step) -> Command { Command::Canvas(CanvasCommand::Step(step)) }

fn head(s: &Session) -> Option<(String, String)> { s.state().walk_head(0).map(|h| (h.title, h.counted)) }

fn counted(s: &Session) -> String { head(s).map(|h| h.1).unwrap_or_default() }

/// What the file in front shows of the Walkthrough.
fn marks(s: &Session) -> FileWalk { s.state().agent_marks(s.state().active().unwrap().id()).walk }

fn lines(s: &Session) -> Vec<(usize, String, When)> { marks(s).stops.into_iter().map(|m| (m.line, m.label, m.when)).collect() }

#[test]
fn next_goes_into_the_other_file_and_back() {
    let mut f = in_terminal();
    draws(&mut f);
    settle(&mut f.s, |s| s.state().loading().is_none());
    assert_eq!(at(&f.s), ("checkout.py".into(), 3), "the first step opens");
    assert_eq!((head(&f.s), f.s.state.messages.last().map(|m| &**m)), (Some((TITLE.into(), "Step 1 of 4".into())), Some("Claude shows \"How a cart is paid\": 4 steps")));
    assert_eq!(lines(&f.s), [(2, "1".into(), When::Now), (3, "3".into(), When::Next), (6, "4".into(), When::Next)]);
    assert_eq!(marks(&f.s).jumps.iter().map(|j| j.label.as_str()).collect::<Vec<_>>(), ["2 in pricing.py"]);
    assert_eq!(f.s.disabled(CommandId::CanvasBack), Some("This is the first step"));
    assert_eq!(f.s.state().walk_head(0).unwrap().buttons().map(|(_, label, on)| (label, on)), [("Previous", false), ("Next", true), ("Show as Canvas", true), ("Close", true)]);
    assert_eq!(f.s.walk_ask(), Some((false, "Ask Agent About This")), "none is connected");

    goes(&mut f.s, step(Step::Next), ("pricing.py", 4));
    assert_eq!((counted(&f.s), lines(&f.s)), ("Step 2 of 4".into(), vec![(3, "2".into(), When::Now)]));
    goes(&mut f.s, step(Step::Next), ("checkout.py", 4));
    goes(&mut f.s, step(Step::Back), ("pricing.py", 4));
    // A click goes to any step, and one on a closed function opens it.
    opens(&mut f, "checkout.py");
    settle(&mut f.s, |s| s.state().view(s.state().active().unwrap().id()).is_some_and(|v| v.folds().is_some()));
    f.s.dispatch(Command::CollapseAll);
    assert!(!shown(&f.s, 20).contains(&6));
    let closed = lines(&f.s);
    assert!(closed.iter().all(|(line, ..)| shown(&f.s, 20).contains(line)), "{closed:?}");
    assert_eq!(closed.iter().map(|(_, label, _)| label.as_str()).collect::<Vec<_>>(), ["1·3", "4"]);
    goes(&mut f.s, Command::Walk(WalkCommand::Select(3)), ("checkout.py", 7));
    assert!(shown(&f.s, 20).contains(&6));
    assert_eq!((f.s.disabled(CommandId::CanvasNext), counted(&f.s)), (Some("This is the last step"), "Step 4 of 4".into()));
    f.s.dispatch(step(Step::Next));
    assert_eq!(at(&f.s), ("checkout.py".into(), 7));

    // The note of the step closes and opens.
    assert!(marks(&f.s).notes.iter().any(|n| n.open));
    f.s.dispatch(Command::Walk(WalkCommand::Toggle));
    assert!(marks(&f.s).notes.iter().all(|n| !n.open));
    f.s.dispatch(Command::Walk(WalkCommand::Select(3)));
    assert!(marks(&f.s).notes.iter().any(|n| n.open && n.row == 3), "a click on a closed one opens it");
}

#[test]
fn a_walkthrough_does_not_take_the_caret() {
    let mut f = paid();
    let long = "# a line\n".repeat(200);
    f.opens("long.py", &long);
    f.s.dispatch(Command::SetTextSize { pane: 0, cols: 80, rows: 10 });
    f.select(900, 900);
    f.s.dispatch(Command::Scroll(95));
    let before = |s: &Session| (s.state().active().unwrap().id(), s.state().selection(), s.state().active().unwrap().top_line(), s.state().tabs().len());
    let was = before(&f.s);
    draws(&mut f);
    assert_eq!(before(&f.s), was);
    f.s.enable_text_input_for_test();
    assert_eq!((head(&f.s), marks(&f.s).is_empty(), f.s.state.messages.last().map(|m| &**m)), (None, true, Some("Claude shows \"How a cart is paid\": 4 steps")));
    types(&mut f.s, "x");
    assert_eq!(f.s.state().current_source().unwrap().copy_range(899..902).as_deref(), Some("\nx#"));

    // Show in Files opens it when the user has the time.
    assert_eq!(f.s.disabled(CommandId::ShowInFiles), None);
    goes(&mut f.s, Command::Walk(WalkCommand::ShowInFiles), ("checkout.py", 3));
    assert_eq!(counted(&f.s), "Step 1 of 4");

    // Another one that arrives now takes nothing away either, and is the one Show in Files means.
    f.shows(steps("rate", "The rate", &[("rate", "pricing.py", 1), ("price", "pricing.py", 4)]));
    assert_eq!((at(&f.s), head(&f.s)), (("checkout.py".into(), 3), Some((TITLE.into(), "Step 1 of 4".into()))));
    goes(&mut f.s, Command::Walk(WalkCommand::ShowInFiles), ("pricing.py", 1));
    assert_eq!(head(&f.s), Some(("The rate".into(), "Step 1 of 2".into())));
}

#[test]
fn what_arrived_waits_in_the_status_bar() {
    let mut f = paid();
    opens(&mut f, "cart.py");
    f.s.enable_text_input_for_test();
    let claude = f.claude(7);
    let says = |s: &Session| (s.claude_status().unwrap().label(), s.claude_click());
    let ready = says(&f.s);
    assert_eq!(ready.0, "Claude: ready");
    draws(&mut f);
    types(&mut f.s, "x");
    let walkthrough = ("Claude: new Walkthrough".to_owned(), Some(CommandId::ShowInFiles));
    assert_eq!((says(&f.s), f.s.state.messages.len()), (walkthrough.clone(), 0), "the message goes with the next key, this stays");
    let claude = meanwhile(&mut f.s, move || { claude.report("UserPromptSubmit", json!({ "prompt": "why?" })).unwrap(); claude });
    assert_eq!(says(&f.s).0, "Claude: working");
    let _claude = meanwhile(&mut f.s, move || { claude.report("Stop", json!({})).unwrap(); claude });
    until(&mut f.s, |s| s.claude_status() != Some(ClaudeStatus::Working("Claude")));
    assert_eq!(says(&f.s), walkthrough);
    goes(&mut f.s, Command::Walk(WalkCommand::ShowInFiles), ("checkout.py", 3));
    assert_eq!(says(&f.s), ready, "seen");

    // One without a place in a file is seen as a canvas.
    let idea = json!({ "id": "idea", "canvas": { "shape": "steps", "title": "An idea", "nodes": [{ "id": "a", "title": "Take the order" }, { "id": "b", "title": "Pay" }], "edges": [{ "from": "a", "to": "b" }] } });
    let (said, refused) = f.shows(idea);
    assert!(!refused, "{said}");
    assert_eq!(says(&f.s), ("Claude: new canvas".to_owned(), Some(CommandId::GoToCanvas)));
    f.s.dispatch(Command::GoToCanvas { next: false });
    assert_eq!(says(&f.s), ready);
}

#[test]
fn the_new_one_opens_over_the_canvas_in_front() {
    let mut f = paid();
    opens(&mut f, "cart.py");
    let _claude = f.claude(7);
    draws(&mut f);
    let front = |s: &Session| s.state().active().unwrap().title();
    // The canvas's own keys are the only difference: Go to Canvas then means the next one.
    for (next, id, title) in [(false, "rate", "The rate"), (true, "price", "The price")] {
        f.s.dispatch(Command::GoToCanvas { next: false });
        let before = front(&f.s);
        assert!(!f.shows(steps(id, title, &[("rate", "pricing.py", 1)])).1);
        assert_eq!((front(&f.s), f.s.claude_status(), f.s.claude_click()), (before, Some(ClaudeStatus::NewCanvas("Claude")), Some(CommandId::GoToCanvas)));
        f.s.dispatch(Command::GoToCanvas { next });
        assert_eq!((&*front(&f.s), f.s.claude_status()), (title, Some(ClaudeStatus::Ready("Claude"))));
    }
}

#[test]
fn a_popup_has_escape_before_the_note() {
    let mut f = paid();
    let call = "SELECT jsonb_build_object('x', ";
    f.opens("query.sql", call);
    f.s.enable_text_input_for_test();
    f.s.dispatch(Command::SetSqlDialect(Some(crate::sql_dialect::Dialect::PostgreSql)));
    f.select(call.len(), call.len());
    assert!(f.s.walk_escapes());
    f.s.dispatch(Command::ParameterInfo);
    settle(&mut f.s, |s| s.state().signature_help().is_some());
    assert!(!f.s.walk_escapes());
    f.s.dispatch(Command::CloseSignature);
    assert!(f.s.walk_escapes());
}

#[test]
fn the_terminal_keeps_its_keys() {
    let mut f = in_terminal();
    let key = |s: &Session, key: &str| s.key_command(&KeyPress::new(key, false, true, true).unwrap());
    assert_eq!(["p", "n", "a"].map(|k| key(&f.s, k)), [Some(CommandId::CanvasBack), Some(CommandId::CanvasNext), Some(CommandId::AskClaudeAboutThis)]);
    let walks = [CommandId::CanvasBack, CommandId::CanvasNext, CommandId::AskClaudeAboutThis];
    assert_eq!(walks.map(|id| f.s.passes_terminal(id)), [false; 3], "without a Walkthrough they are the program's");
    assert!(f.s.passes_terminal(CommandId::FocusEditor));
    draws(&mut f);
    assert_eq!(walks.map(|id| f.s.passes_terminal(id)), [true; 3]);
    assert!([CommandId::CanvasToggleStop, CommandId::CloseWalkthrough, CommandId::Copy].iter().all(|id| !f.s.passes_terminal(*id)));
    f.s.dispatch(Command::Walk(WalkCommand::Close));
    assert_eq!(walks.map(|id| f.s.passes_terminal(id)), [false; 3]);
}

#[test]
fn next_works_from_the_terminal_while_a_walkthrough_is_open() {
    let mut f = in_terminal();
    let mut claude = f.claude(7);
    draws(&mut f);
    goes(&mut f.s, step(Step::Next), ("pricing.py", 4));
    assert!(f.s.state().terminal().focused(), "the keys stay in the terminal");
    // Ask Claude About This means the step, from the terminal and from its note; in the editor it is the caret's line.
    goes(&mut f.s, Command::GoToLine(lenz_content::goto::LineColumn { line: 1, column: None }), ("pricing.py", 1));
    let file = f.root("shop/pricing.py");
    f.s.dispatch(Command::AskClaude { entry: false });
    assert_eq!(mentioned(claude.told(Duration::from_secs(5))), (file.clone(), Some((3, 3))));
    f.s.dispatch(Command::Terminal(T::Focus(false)));
    f.s.dispatch(Command::AskClaude { entry: false });
    assert_eq!(mentioned(claude.told(Duration::from_secs(5))), (file.clone(), Some((0, 0))));
    f.s.dispatch(Command::Terminal(T::Focus(false)));
    f.s.dispatch(Command::Walk(WalkCommand::Ask));
    assert_eq!(mentioned(claude.told(Duration::from_secs(5))), (file, Some((3, 3))));
}

#[test]
fn marks_go_with_their_lines() {
    let mut f = in_terminal();
    draws(&mut f);
    settle(&mut f.s, |s| s.state().loading().is_none());
    let lines = |s: &Session| marks(s).stops.iter().map(|m| (m.line, m.changed)).collect::<Vec<_>>();
    assert_eq!(lines(&f.s), [(2, false), (3, false), (6, false)]);
    type_over(&mut f.s, 0..0, "# one\n# two\n");
    assert_eq!(lines(&f.s), [(4, false), (5, false), (8, false)], "at once");
    let call = f.s.state().current_source().unwrap().copy_range(0..80).unwrap().find("price").unwrap();
    type_over(&mut f.s, call..call + 5, "cost");
    assert_eq!(lines(&f.s), [(4, true), (5, false), (8, false)]);
    let tab = f.s.state().active().unwrap().id();
    for _ in 0..2 { f.s.dispatch(Command::Undo { tab }); }
    assert_eq!(lines(&f.s), [(2, false), (3, false), (6, false)]);
}

#[test]
fn claude_rewrites_a_steps_file_on_disk() {
    let mut f = in_terminal();
    draws(&mut f);
    settle(&mut f.s, |s| s.state().loading().is_none());
    assert!(!f.s.state().tabs().iter().any(Tab::is_canvas), "its canvas has no tab");
    let (file, other) = (f.root("shop/checkout.py"), f.root("shop/pricing.py"));
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("# one\n{text}")).unwrap();
    until(&mut f.s, |s| marks(s).stops.iter().map(|m| (m.line, m.changed)).eq([(3, false), (4, false), (7, false)]));
    std::fs::write(&file, text.replace("price(items)", "cost(items)")).unwrap();
    until(&mut f.s, |s| marks(s).stops.iter().map(|m| (m.line, m.changed)).eq([(2, true), (3, false), (6, false)]));
    // Nor has the other file one.
    std::fs::write(&other, format!("# one\n{}", std::fs::read_to_string(&other).unwrap())).unwrap();
    until(&mut f.s, |s| s.state().canvas().and_then(|v| v.place(1)).is_some_and(|at| at.1 == 5));
    goes(&mut f.s, step(Step::Next), ("pricing.py", 5));
}

#[test]
fn closing_and_coming_back_keeps_the_step() {
    let mut f = in_terminal();
    assert_eq!([CommandId::CloseWalkthrough, CommandId::ShowAsCanvas].map(|id| f.s.disabled(id)), [Some("No Walkthrough is open"); 2]);
    draws(&mut f);
    goes(&mut f.s, step(Step::Next), ("pricing.py", 4));
    assert_eq!([CommandId::CloseWalkthrough, CommandId::ShowAsCanvas, CommandId::ShowInFiles].map(|id| f.s.disabled(id)), [None; 3]);
    f.s.dispatch(Command::Walk(WalkCommand::Close));
    assert!(head(&f.s).is_none() && marks(&f.s).is_empty() && at(&f.s).0 == "pricing.py", "the file stays");

    // Go to Canvas brings the canvas, at the same step; Show in Files the Walkthrough.
    f.s.dispatch(Command::GoToCanvas { next: false });
    let front = |s: &Session| (s.state().active().unwrap().title(), s.state().canvas().map(|v| v.at()));
    assert_eq!((front(&f.s), head(&f.s)), ((TITLE.into(), Some(1)), None));
    goes(&mut f.s, Command::Walk(WalkCommand::ShowInFiles), ("pricing.py", 4));
    assert_eq!(counted(&f.s), "Step 2 of 4");
    goes(&mut f.s, step(Step::Next), ("checkout.py", 4));
    for back in [Command::Walk(WalkCommand::ShowAsCanvas), Command::GoToCanvas { next: false }] {
        f.s.dispatch(back);
        assert_eq!((front(&f.s), f.s.state().walk_head(0)), ((TITLE.into(), Some(2)), None));
        assert!(marks_of(&f.s, "checkout.py").is_empty());
        goes(&mut f.s, Command::Walk(WalkCommand::ShowInFiles), ("checkout.py", 4));
    }

    // Drawn again while the user is in the terminal, the same step opens where it is now.
    let mut more = FLOW.to_vec();
    more.insert(0, ("start", "checkout.py", 1));
    let tab = f.s.state().tabs().iter().find(|t| t.is_canvas()).unwrap().id();
    f.s.dispatch(Command::CloseTab(tab));
    assert_eq!(counted(&f.s), "Step 3 of 4", "a tab that closes takes nothing from the files");
    f.shows(steps("paid", TITLE, &more));
    assert_eq!((at(&f.s), counted(&f.s)), (("checkout.py".into(), 4), "Step 4 of 5".into()));
    // Another project, or no AI Features, has none of it.
    let other = f.root("other");
    f.s.dispatch(Command::OpenRoot(other));
    assert_eq!((f.s.state().walk_head(0), f.s.disabled(CommandId::ShowInFiles)), (None, Some("Open a canvas first")));
}

fn marks_of(s: &Session, name: &str) -> FileWalk { s.state().agent_marks(s.state().tabs().iter().find(|t| t.title() == name).unwrap().id()).walk }

#[test]
fn the_files_show_the_step_and_the_values() {
    let mut f = paid();
    let mut drawing = steps("paid", TITLE, &FLOW);
    for (node, value) in drawing["canvas"]["nodes"].as_array_mut().unwrap().iter_mut().zip(["[3]", "2", "6"]) { node["value"] = json!(value); }
    drawing["canvas"]["nodes"][2]["from_run"] = json!(true);
    f.shows(drawing.clone());
    goes(&mut f.s, Command::Walk(WalkCommand::ShowInFiles), ("checkout.py", 3));
    let marks = f.s.state().agent_marks(f.s.state().active().unwrap().id());
    assert!(marks.walk.mark(2).is_some_and(|m| m.when == When::Now) && marks.step == Some(2));
    assert_eq!(marks.chips.iter().map(|c| (c.line, c.lead, c.text.as_str())).collect::<Vec<_>>(), [(2, "e.g. ", "[3]"), (3, "in a run: ", "6")], "words are no name of a value");
    for (title, text) in [("cart", "cart = [3]"), ("cart[sku]", "cart[sku] = [3]"), ("sku, _, count", "sku, _, count = [3]"), ("return cart", "[3]"), ("wanted > MOST", "[3]"), ("The order becomes a cart", "[3]")] {
        drawing["canvas"]["nodes"][0]["title"] = json!(title);
        f.shows(drawing.clone());
        let marks = f.s.state().agent_marks(f.s.state().active().unwrap().id());
        assert_eq!(marks.chips[0].text, text, "{title}");
    }
}

/// Two items that take more than a line to read, and how they read.
const ITEMS: &str = r#"[{"sku": "tea", "price": 4.5}, {"sku": "cup", "price": 12}]"#;
const IN_FULL: &str = "[\n  {\"sku\": \"tea\", \"price\": 4.5},\n  {\"sku\": \"cup\", \"price\": 12}\n]";

#[test]
fn a_value_opens_in_full() {
    let mut f = paid();
    assert_eq!(f.s.disabled(CommandId::ShowValue), Some("No value on this line"));
    let mut drawing = steps("paid", TITLE, &FLOW);
    let nodes = drawing["canvas"]["nodes"].as_array_mut().unwrap();
    nodes[0]["value"] = json!(ITEMS);
    (nodes[2]["before"], nodes[2]["after"], nodes[2]["from_run"]) = (json!("[]"), json!(ITEMS.replace("cup", "a ``` fence")), json!(true));
    f.shows(drawing);
    goes(&mut f.s, Command::Walk(WalkCommand::ShowInFiles), ("checkout.py", 3));
    let tab = f.s.state().active().unwrap().id();
    let told = |s: &mut Session, command: Command, at: std::ops::Range<usize>| {
        s.dispatch(command);
        settle(s, |s| s.state().documentation().is_some_and(|d| d.at == at));
        let doc = s.state().documentation().unwrap();
        assert_eq!((doc.title, doc.tab, doc.trigger), ("Value", tab, DocTrigger::Caret));
        assert!(doc.preview.syntax.values().any(|spans| !spans.is_empty()), "in the file's colours");
        doc.preview.doc.text.trim_end().to_owned()
    };
    // The command takes the caret's line, a press its own; the popup stands at the end of the line.
    let end = |s: &Session, line: usize| { let end = s.state().current_source().unwrap().line_range(line).unwrap().end; end..end };
    assert_eq!(f.s.disabled(CommandId::ShowValue), None);
    let crate::actions::CatalogAction::Command(show) = f.s.action(CommandId::ShowValue) else { panic!("a command") };
    let (first, third) = (end(&f.s, 2), end(&f.s, 3));
    assert_eq!(told(&mut f.s, show, first.clone()), format!("For example\n{IN_FULL}"));
    let caret = at(&f.s);
    assert_eq!(told(&mut f.s, Command::ShowValue(Some((tab, 3))), third), format!("In a run, the agent says\n[]\n→ {}", IN_FULL.replace("cup", "a ``` fence")));
    assert_eq!(at(&f.s), caret, "the caret stays");
    assert!(!f.s.walk_escapes(), "Escape is the popup's first");
    f.s.dispatch(Command::ShowValue(Some((tab, 3))));
    assert!(f.s.state().documentation().is_none());
    // A line without one says so; an edit closes what is open.
    f.s.dispatch(Command::ShowValue(Some((tab, 0))));
    assert_eq!(f.s.state.messages.last().map(|m| &**m), Some("No value on this line"));
    told(&mut f.s, Command::ShowValue(None), first);
    f.s.enable_text_input_for_test();
    types(&mut f.s, "x");
    assert!(f.s.state().documentation().is_none());
    // Without AI Features there is none.
    f.s.dispatch(Command::SetAiFeatures(false));
    assert!(f.s.disabled(CommandId::ShowValue).is_some());
}

/// It goes with what it tells of: at a step, when the Walkthrough ends, when the agent draws again and with AI Features.
#[test]
fn a_value_closes_when_the_walkthrough_goes_on() {
    let mut f = paid();
    // Both steps are on the screen in one file, so that no change of tab closes it.
    let of = [("call", "checkout.py", 3), ("pay", "checkout.py", 4)];
    let drawing = |value: &str| { let mut d = steps("paid", TITLE, &of); d["canvas"]["nodes"][0]["value"] = json!(value); d };
    f.shows(drawing("3"));
    goes(&mut f.s, Command::Walk(WalkCommand::ShowInFiles), ("checkout.py", 3));
    let tab = f.s.state().active().unwrap().id();
    let open = |s: &mut Session| { s.dispatch(Command::ShowValue(Some((tab, 2)))); settle(s, |s| s.state().documentation().is_some()); };
    open(&mut f.s);
    goes(&mut f.s, Command::Walk(WalkCommand::Step(Step::Next)), ("checkout.py", 4));
    assert!(f.s.state().documentation().is_none(), "the next step");
    // One that is not there yet does not come after the step.
    f.s.dispatch(Command::ShowValue(Some((tab, 2))));
    f.s.dispatch(Command::Walk(WalkCommand::Step(Step::Back)));
    assert!(f.s.pending_doc.is_none() && f.s.state().documentation().is_none());
    open(&mut f.s);
    f.shows(drawing("4"));
    assert!(f.s.state().documentation().is_none(), "drawn again");
    open(&mut f.s);
    assert!(f.s.state().documentation().unwrap().preview.doc.text.contains("\n4"));
    f.s.dispatch(Command::Walk(WalkCommand::Close));
    assert!(f.s.state().documentation().is_none(), "the Walkthrough ends");
    goes(&mut f.s, Command::Walk(WalkCommand::ShowInFiles), ("checkout.py", 3));
    open(&mut f.s);
    f.s.dispatch(Command::SetAiFeatures(false));
    assert!(f.s.state().documentation().is_none(), "AI Features go off");
}

#[test]
fn the_explorer_counts_steps() {
    let mut f = in_terminal();
    let count = |s: &Session| ["checkout.py", "pricing.py", "cart.py", "shop"].map(|file| s.state().walk_steps(file));
    assert_eq!(count(&f.s), [0; 4]);
    draws(&mut f);
    assert_eq!(count(&f.s), [3, 1, 0, 0]);
    goes(&mut f.s, Command::Canvas(CanvasCommand::Hide), ("pricing.py", 4));
    assert_eq!(count(&f.s), [2, 1, 0, 0], "the next step opens in the place of a hidden one");
    f.s.dispatch(Command::Walk(WalkCommand::Close));
    assert_eq!(count(&f.s), [0; 4]);
}

#[test]
fn ends_are_not_steps() {
    let mut f = paid();
    let mut drawing = steps("paid", TITLE, &FLOW);
    drawing["canvas"]["nodes"].as_array_mut().unwrap().push(json!({ "id": "none", "kind": "note", "title": "Nothing is bought" }));
    drawing["canvas"]["edges"].as_array_mut().unwrap().push(json!({ "from": "call", "to": "none" }));
    let (said, refused) = f.shows(drawing);
    assert!(!refused && said.starts_with("Shown in Lenz: 4 steps in 2 files."), "{said}");
    assert_eq!(f.s.state.messages.last().map(|m| &**m), Some("Claude shows \"How a cart is paid\": 4 steps"));
}

#[test]
fn the_other_pane_keeps_its_file_and_its_keys() {
    let mut f = paid();
    opens(&mut f, "cart.py");
    f.s.dispatch(Command::Split(Split::Columns));
    settle(&mut f.s, |s| s.state().loading().is_none() && s.state().shown(0).is_some() && s.state().shown(1).is_some());
    let pane = f.s.state().focused_pane();
    draws(&mut f);
    f.s.dispatch(Command::GoToCanvas { next: false });
    // From a canvas the code goes into the other pane, so that both show.
    f.s.dispatch(Command::Walk(WalkCommand::ShowInFiles));
    let walks = 1 - pane;
    let there = |s: &Session, name: &str, line: usize| s.state().shown(walks).is_some_and(|t| t.title() == name && s.state().view(t.id()).is_some_and(|v| v.tab().selection().is_some_and(|at| v.snapshot().line_of(at.head) + 1 == line)));
    settle(&mut f.s, |s| there(s, "checkout.py", 3));
    assert!(f.s.state().walk_head(walks).is_some() && f.s.state().walk_head(pane).is_none());

    // The user types in the first pane; Next changes only the other one, also when its file has yet to be read.
    f.s.dispatch(Command::FocusPane(pane));
    opens(&mut f, "cart.py");
    f.select(4, 4);
    f.s.enable_text_input_for_test();
    f.s.dispatch(step(Step::Next));
    assert_eq!((f.s.state().focused_pane(), f.s.state().active().unwrap().title()), (pane, "cart.py".into()));
    types(&mut f.s, "x");
    settle(&mut f.s, |s| there(s, "pricing.py", 4));
    assert_eq!((f.s.state().focused_pane(), f.s.state().active().unwrap().title(), f.s.state().selection().map(|at| at.head)), (pane, "cart.py".into(), Some(5)));
    // The same file in the first pane has no marks: they belong to the Walkthrough's.
    opens(&mut f, "pricing.py");
    let tab = |s: &Session, pane: u8| s.state().shown(pane).unwrap().id();
    assert_eq!([pane, walks].map(|p| f.s.state().agent_marks(tab(&f.s, p)).walk.is_empty()), [true, false]);

    // One pane again, it goes on there.
    f.s.dispatch(Command::Unsplit);
    assert!(f.s.state().walk_head(f.s.state().focused_pane()).is_some());
    goes(&mut f.s, step(Step::Next), ("checkout.py", 4));
}

#[test]
fn a_walkthrough_stays_when_others_take_the_places() {
    let mut f = in_terminal();
    draws(&mut f);
    f.s.dispatch(Command::Terminal(T::Focus(false)));
    for n in 0..20 { f.shows(steps(&format!("c{n}"), "Another", &[("rate", "pricing.py", 1)])); }
    assert_eq!(head(&f.s), Some((TITLE.into(), "Step 1 of 4".into())), "sixteen are kept, and the one in use among them");
    f.s.dispatch(Command::SetAiFeatures(false));
    assert_eq!((head(&f.s), marks(&f.s).is_empty()), (None, true));
}

/// What a key costs in a file of 10,000 lines with the twelve steps of a Walkthrough, and without one: the key itself with all
/// that follows from it on the UI thread, then the marks a frame asks for. Prints the median and the 95th percentile in ms.
#[test]
#[ignore = "explicit release probe: typing with a Walkthrough open"]
fn walk_typing_perf() {
    let mut f = paid();
    let text: String = (0..5000).map(|n| format!("def step_{n}(cart):\n    return cart.total({n})\n")).collect();
    f.opens("large.py", &text);
    f.s.enable_text_input_for_test();
    f.s.dispatch(Command::SetTextSize { pane: 0, cols: 120, rows: 50 });
    settle(&mut f.s, |s| s.state().view(s.state().active().unwrap().id()).is_some_and(|v| v.folds().is_some()));
    let names: Vec<String> = (0..12).map(|n| format!("s{n}")).collect();
    let flow: Vec<(&str, &str, u32)> = names.iter().enumerate().map(|(n, id)| (id.as_str(), "large.py", n as u32 * 800 + 101)).collect();
    let round = |f: &mut F, newline: bool| {
        let (mut keys, mut frames) = (Vec::new(), Vec::new());
        for n in 0..200 {
            let now = std::time::Instant::now();
            types(&mut f.s, if newline && n % 2 == 0 { "\n" } else { "x" });
            keys.push(now.elapsed().as_secs_f64() * 1000.0);
            let now = std::time::Instant::now();
            std::hint::black_box(marks(&f.s));
            frames.push(now.elapsed().as_secs_f64() * 1000.0);
            while let Ok(c) = f.s.completions().try_recv() { f.s.dispatch(c); }
        }
        [&mut keys, &mut frames].map(|all| { all.sort_by(f64::total_cmp); (all[all.len() / 2], all[all.len() * 19 / 20]) })
    };
    for walk in [false, true, false, true] {
        if walk { assert!(!f.shows(steps("large", "Twelve", &flow)).1); f.s.dispatch(Command::Walk(WalkCommand::ShowInFiles)); }
        else { f.s.dispatch(Command::Walk(WalkCommand::Close)); }
        settle(&mut f.s, |s| s.state().loading().is_none());
        f.select(0, 0);
        for newline in [false, true] {
            let [key, frame] = round(&mut f, newline);
            eprintln!("{} {}: key {:.3} / {:.3} ms, marks {:.3} / {:.3} ms, {} steps", if walk { "walkthrough" } else { "none       " }, if newline { "lines" } else { "keys " }, key.0, key.1, frame.0, frame.1, marks(&f.s).stops.len());
        }
    }
}
