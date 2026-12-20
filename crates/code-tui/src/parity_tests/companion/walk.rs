//! A Claude Code in the terminal, from its first word to its last, with the same keys and the same command-menu choices in both
//! adapters: it connects, the user selects, asks, gets a Walkthrough, follows it to its end, edits a step, looks
//! at it as a canvas, closes it. After each both sessions hold the same state, both stand-ins hear the same, both projects end
//! with the same bytes.
use super::*;
use code_core::agent_marks::AgentMarks;
use code_core::session::WalkHead;

const CHECKOUT: &str = "\
def checkout(cart):
    if not cart.items:
        return None
    total = price(cart.items)
    paid = charge(cart.card, total)
    save(cart, paid)
    return paid

def save(cart, paid):
    cart.paid = paid
";
const PRICING: &str = "RATE = 2\n\ndef price(items):\n    return len(items) * RATE\n";
const TITLE: &str = "How checkout works";

/// What a Walkthrough shows and what can be done with it, in the terms both adapters present.
#[derive(Debug, PartialEq)]
struct WalkShown {
    front: String,
    caret: usize,
    head: Option<WalkHead>,
    marks: AgentMarks,
    /// The steps the explorer counts in each file.
    counts: Vec<(String, usize)>,
    off: Vec<Option<&'static str>>,
    unsaved: bool,
}

fn walk(s: &Session) -> WalkShown {
    use CommandId::*;
    let (state, tab) = (s.state(), s.state().active().unwrap());
    WalkShown {
        front: tab.title(),
        caret: state.selection().zip(state.view(tab.id())).map_or(0, |(selection, view)| view.snapshot().line_of(selection.head) + 1),
        head: state.walk_head(state.focused_pane()), marks: state.agent_marks(tab.id()),
        counts: state.tree_rows().map(|r| (r.name.to_string(), state.walk_steps(&r.path))).collect(),
        off: [ShowInFiles, ShowAsCanvas, CloseWalkthrough, CanvasBack, CanvasNext, AskClaudeAboutThis].map(|id| s.disabled(id)).to_vec(),
        unsaved: state.tab_dirty(tab.id()),
    }
}

impl Pair {
    fn step(&mut self, gui: &str, letter: char, file: &'static str) -> WalkShown {
        self.key(gui, KeyCode::Char(letter), KeyModifiers::ALT | KeyModifiers::SHIFT);
        self.settle("the step's file", |s| s.state().loading().is_none() && s.state().current_source().is_some_and(|d| d.source().ends_with(file)));
        self.both(walk)
    }
}

#[gpui::test]
fn a_claude_in_the_terminal_shows_a_walkthrough_alike_in_both_adapters(cx: &mut TestAppContext) {
    let mut p = pair(cx, &[("checkout.py", CHECKOUT), ("pricing.py", PRICING)], "checkout.py");
    p.gui.update(&mut p.visual, |v, _| v.enable_draft_input_for_test());
    p.tui.enable_draft_input_for_test();
    let before = p.files();
    let status = |p: &Pair| p.both(|s| s.claude_status());

    assert_eq!(status(&p), Some(ClaudeStatus::NotConnected));
    let mut claudes = p.connect();

    // The selected line goes to it; a prompt sets it to work, and it has no errors to read yet.
    for _ in 0..3 { p.key("down", KeyCode::Down, KeyModifiers::NONE); }
    p.key("shift-end", KeyCode::End, KeyModifiers::SHIFT);
    let told = p.claudes(&mut claudes, |claude, _| claude.told(Duration::from_secs(5)).unwrap_or_default());
    assert_eq!((told["method"].as_str(), told["params"]["text"].as_str(), told["params"]["filePath"].as_str()), (Some("selection_changed"), Some("    total = price(cart.items)"), Some("ROOT/checkout.py")));
    let heard = p.claudes(&mut claudes, |claude, _| json!([claude.report("UserPromptSubmit", json!({ "prompt": "how does checkout work? show me" })).unwrap(), claude.problems(None).unwrap()]));
    assert_eq!((heard, status(&p)), (json!([{}, []]), Some(ClaudeStatus::Working("Claude"))));

    // Six steps. The user is in the file, so nothing moves until they ask for it.
    let was = p.both(walk);
    let shown = p.claudes(&mut claudes, |claude, _| {
        let step = |(n, (title, file, line)): (usize, (&str, &str, u32))| json!({ "id": format!("s{n}"), "title": title, "text": "What happens here.", "at": { "file": file, "lines": [line, line] } });
        let nodes: Vec<Value> = [("An empty cart leaves here", "checkout.py", 2), ("The cart is priced", "checkout.py", 4), ("Each item costs the rate", "pricing.py", 4), ("The card is charged", "checkout.py", 5), ("The order is saved", "checkout.py", 6), ("The cart knows it is paid", "checkout.py", 10)]
            .into_iter().enumerate().map(step).collect();
        let edges: Vec<Value> = (1..nodes.len()).map(|n| json!({ "from": format!("s{}", n - 1), "to": format!("s{n}") })).collect();
        let (said, refused) = claude.show(&json!({ "id": "checkout", "canvas": { "shape": "steps", "title": TITLE, "nodes": nodes, "edges": edges } })).unwrap();
        json!([said, refused])
    });
    assert_eq!(shown[1], false, "{shown}");
    assert_eq!(p.both(walk), WalkShown { off: p.both(walk).off, ..was });
    p.command(CommandId::ShowInFiles);
    let first = p.both(walk);
    assert_eq!((first.front.as_str(), first.caret, first.head), ("checkout.py", 2, Some(WalkHead { title: TITLE.into(), counted: "Step 1 of 6".into(), back: false, next: true })));
    assert_eq!(first.counts, [("checkout.py".to_owned(), 5), ("pricing.py".into(), 1)]);

    // To the end, over the other file, and no further.
    for (n, file, line) in [(2, "checkout.py", 4), (3, "pricing.py", 4), (4, "checkout.py", 5), (5, "checkout.py", 6), (6, "checkout.py", 10), (6, "checkout.py", 10)] {
        let now = p.step("alt-shift-n", 'N', file);
        assert_eq!((now.caret, now.head.map(|h| (h.counted, h.next))), (line, Some((format!("Step {n} of 6"), n < 6))));
    }
    for (file, line) in [("checkout.py", 6), ("checkout.py", 5), ("pricing.py", 4), ("checkout.py", 4)] { assert_eq!(p.step("alt-shift-p", 'P', file).caret, line); }

    // An edit there breaks the code: the step says so, all go down with their lines, and Claude reads the error.
    p.key("enter", KeyCode::Enter, KeyModifiers::NONE);
    p.typed("=");
    p.settle("the step to change", |s| s.state().agent_marks(s.state().active().unwrap().id()).walk.stops.iter().any(|m| m.changed));
    let edited = p.both(walk);
    assert_eq!(edited.marks.walk.stops.iter().map(|m| (m.label.as_str(), m.line + 1, m.changed)).collect::<Vec<_>>(), [("1", 2, false), ("2", 5, true), ("4", 6, false), ("5", 7, false), ("6", 11, false)]);
    assert!(edited.unsaved && p.files() == before);
    let heard = p.claudes(&mut claudes, |claude, _| claude.report("UserPromptSubmit", json!({ "prompt": "fix it" })).unwrap());
    assert!(heard["hookSpecificOutput"]["additionalContext"].as_str().is_some_and(|told| told.contains("unsaved edits in Lenz") && told.contains("checkout.py")), "{heard}");
    p.command(CommandId::Save);
    p.settle("saved", |s| !s.state().tab_dirty(s.state().active().unwrap().id()));
    let saved = p.files();
    assert_ne!(saved, before);
    let errors = p.claudes(&mut claudes, |claude, root| claude.problems(root.join("checkout.py").to_str()).unwrap());
    assert!(errors[0]["uri"] == "file://ROOT/checkout.py" && errors[0]["diagnostics"].as_array().is_some_and(|e| !e.is_empty()), "{errors}");

    // As a canvas and back, at the same step; then it is closed.
    p.command(CommandId::ShowAsCanvas);
    let drawn = p.both(canvas).unwrap();
    assert_eq!((drawn.front.as_str(), drawn.at.0.as_str()), (TITLE, "Stop 2 of 6"));
    p.command(CommandId::ShowInFiles);
    p.settle("the file again", |s| s.state().current_source().is_some());
    let back = p.both(walk);
    assert_eq!((back.front.as_str(), back.head.map(|h| h.counted)), ("checkout.py", Some("Step 2 of 6".into())));
    p.command(CommandId::CloseWalkthrough);
    let closed = p.both(walk);
    assert!(closed.head.is_none() && closed.marks.walk.is_empty() && closed.counts.iter().all(|c| c.1 == 0), "{closed:?}");

    // It rests, then goes.
    p.claudes(&mut claudes, |claude, _| claude.report("Stop", json!({})).unwrap());
    p.settle("the rest", |s| s.claude_status() == Some(ClaudeStatus::Ready("Claude")));
    drop(claudes);
    p.settle("the end", |s| s.claude_status() == Some(ClaudeStatus::NotConnected));
    assert_eq!(p.files(), saved, "only the edit changed a file");
}

/// A pi that Lenz started, from its button's command to its end: its model on its tab, what it hears and what it shows.
#[gpui::test]
fn pi_works_with_lenz_alike_in_both_adapters(cx: &mut TestAppContext) {
    let mut p = pair(cx, &[("checkout.py", CHECKOUT), ("pricing.py", PRICING)], "checkout.py");
    let before = p.files();
    let pids = p.roots.clone().map(|root| root.with_file_name("pid"));
    for (root, pid) in p.roots.iter().zip(&pids) {
        // It says its process by a name that is there only when it is whole.
        std::fs::write(root.with_file_name("my-claude"), format!("#!/bin/sh\nprintf '%s' $$ > '{0}.new'; mv '{0}.new' '{0}'\nexec cat\n", pid.display())).unwrap();
    }
    p.command(CommandId::StartPi);
    let written = pids.clone();
    p.settle("pi", move |s| written.iter().all(|pid| pid.exists()) && s.state().terminal().tabs().first().is_some_and(|t| t.running()));
    let envs = [p.gui.read_with(&p.visual, |v, _| v.session().claude_env_for_test()), p.tui.session.claude_env_for_test()];
    let mut n = 0;
    let mut pis = envs.map(|env| { n += 1; StandInClaude::start_pi(&env, std::fs::read_to_string(&pids[n - 1]).unwrap().parse().unwrap(), ("inkling", "localhost")).unwrap() });
    let said = |p: &Pair| p.both(|s| (s.claude_status(), s.status_message().to_owned(), s.state().terminal().tabs().iter().map(|t| t.title().into_owned()).collect::<Vec<_>>()));
    p.settle("its model", |s| s.state().terminal().tabs()[0].title() == "pi · inkling");
    assert_eq!(said(&p), (Some(ClaudeStatus::Ready("pi")), "pi uses inkling on this machine".into(), vec!["pi · inkling".to_owned()]));

    // It has the keys; from the file, Ask puts the line into its prompt and goes back to it.
    p.run(CommandId::ShowTerminal);
    p.run(CommandId::ShowTerminal);
    p.key("down", KeyCode::Down, KeyModifiers::NONE);
    p.run(CommandId::AskClaudeAboutThis);
    let asked = p.claudes(&mut pis, |pi, _| loop { let told = pi.told(Duration::from_secs(5)).unwrap(); if told["method"] == "at_mentioned" { break told; } });
    assert_eq!((asked["params"]["filePath"].as_str(), asked["params"]["lineStart"].as_u64()), (Some("ROOT/checkout.py"), Some(1)), "{asked}");

    let step = |n: u32, line: u32| json!({ "id": format!("s{n}"), "title": format!("Step {n}"), "text": "What happens here.", "at": { "file": "checkout.py", "lines": [line, line] } });
    let canvas = json!({ "id": "checkout", "canvas": { "shape": "steps", "title": TITLE, "nodes": [step(1, 4), step(2, 5)], "edges": [{ "from": "s1", "to": "s2" }] } });
    let shown = p.claudes(&mut pis, |pi, _| pi.call("show", canvas.clone()).unwrap()["result"]["isError"].clone());
    assert_eq!(shown, false);
    p.run(CommandId::ShowInFiles);
    assert_eq!(p.both(|s| s.walk_ask()), Some((true, "Ask pi About This")));
    assert_eq!(said(&p).1, format!("pi shows \"{TITLE}\": 2 steps"));

    drop(pis);
    p.settle("its end", |s| s.claude_status() == Some(ClaudeStatus::NotConnected));
    assert_eq!(p.both(|s| s.walk_ask().map(|(on, _)| on)), Some(false));
    assert_eq!(p.files(), before, "no file changed");
}
