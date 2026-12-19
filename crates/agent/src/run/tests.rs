use std::sync::Mutex;

use super::*;
use crate::endpoint::{Message, ToolCall};
use crate::result::{lineage, tests::{Files, at}, Snapshot as _};
use crate::tools::{Answer, Backend, Request as ToolRequest, Task};

/// A request as the script saw it: its messages, how many tools, its token limit, whether structured.
type Sent = (Vec<Message>, usize, u64, bool);

/// A model that answers from a script, recording what it was sent.
struct Script {
    turns: Mutex<Vec<Result<Turn, Error>>>,
    sent: Mutex<Vec<Sent>>,
}

impl Script {
    fn new(turns: Vec<Result<Turn, Error>>) -> Script { Script { turns: Mutex::new(turns.into_iter().rev().collect()), sent: Mutex::new(vec![]) } }
}

impl Chat for Script {
    fn chat(&self, request: &Request<'_>, cancel: &Cancel, on_text: &mut dyn FnMut(&str)) -> Result<Turn, Error> {
        self.sent.lock().unwrap().push((request.messages.to_vec(), request.tools.len(), request.max_tokens, request.structured.is_some()));
        if cancel.is_cancelled() { return Err(Error { failure: Failure::Cancelled, message: "Cancelled".into() }); }
        let turn = self.turns.lock().unwrap().pop().expect("the script ran out");
        if let Ok(turn) = &turn && !turn.text.is_empty() { on_text(&turn.text); }
        turn
    }
}

pub(crate) struct Reader;
impl Backend for Reader {
    fn answer(&self, request: &ToolRequest, cancel: &Cancel) -> Result<Answer, String> {
        if let ToolRequest::Search { text, .. } = request && text == "stop" { cancel.cancel(); }
        Ok(Answer::Text { file: "shop/shipping.py".into(), start: 1, lines: vec!["def cost(speed):".into()] })
    }
}

pub(crate) const GOOD: &str = r#"{"case": {"subject": "speed", "value": "'pickup'"}, "lines": [{"text": "return 0", "origins": [{"start": 3, "end": 3}]}]}"#;
pub(crate) const BAD: &str = r#"{"case": {"subject": "speed", "value": "'pickup'"}, "lines": [{"text": "return 0", "origins": [{"start": 9, "end": 9}]}]}"#;

/// `draw_canvas`'s arguments.
pub(crate) const DRAWING: &str = r#"{"id": "how-cost", "canvas": {"shape": "steps", "title": "How cost runs", "nodes": [{"id": "cost", "title": "cost", "at": {"file": "shop/shipping.py", "name": "cost", "lines": [1, 3]}}, {"id": "free", "kind": "note", "text": "Pickup is free."}], "edges": [{"from": "cost", "to": "free", "label": "pickup"}]}}"#;

pub(crate) fn files() -> Files { Files::new(&[("shop/shipping.py", "def cost(speed):\n    if speed == 'pickup':\n        return 0\n")]) }
pub(crate) fn task() -> Task { Task::Sketch { unit: at("shop/shipping.py", 1, 3, Some("cost")), case: None, last_attempt: false } }
fn usage(input: u64, output: u64) -> Usage { Usage { input, output, ..Usage::default() } }
fn calls(list: &[(&str, &str)], used: Usage) -> Result<Turn, Error> {
    Ok(Turn { text: String::new(), calls: list.iter().enumerate().map(|(n, (name, args))| ToolCall { id: format!("c{n}"), name: (*name).into(), arguments: (*args).into() }).collect(),
        usage: used, stop: Stop::ToolUse, raw: None })
}
fn says(text: &str, used: Usage) -> Result<Turn, Error> { Ok(Turn { text: text.into(), calls: vec![], usage: used, stop: Stop::EndTurn, raw: None }) }

fn explore_with(script: &Script, limits: Limits, cancel: &Cancel) -> (Outcome, Vec<Progress>) {
    let files = files();
    let mut toolbox = Toolbox::new(task(), &Reader, &files, &lineage::NoEvidence);
    let mut seen = vec![];
    let outcome = explore(script, &mut toolbox, Ask { system: "system", question: "Sketch cost", limits }, cancel, &mut |p| seen.push(p));
    (outcome, seen)
}

#[test]
fn the_tool_loop_reads_then_submits_and_bad_calls_are_answered_so_the_model_can_fix_them() {
    let script = Script::new(vec![
        calls(&[("read", r#"{"file": "shop/shipping.py", "start": 1, "end": 3}"#), ("read", "{not json")], usage(1000, 50)),
        calls(&[("submit_sketch", BAD)], usage(1200, 80)),
        calls(&[("submit_sketch", GOOD)], usage(1400, 90)),
    ]);
    let (outcome, seen) = explore_with(&script, Limits::new(100_000), &Cancel::default());
    assert!(matches!(outcome.ending, Ending::Submitted(crate::tools::Submitted::Sketch(_))), "{outcome:?}");
    assert_eq!((outcome.turns, outcome.usage.total()), (3, 3820));
    let sent = script.sent.lock().unwrap();
    // The second request carries both tool results; the malformed one says what was wrong.
    let second = &sent[1].0;
    assert!(matches!(&second[3], Message::Tool { id, is_error: false, .. } if id == "c0"));
    assert!(matches!(&second[4], Message::Tool { content, is_error: true, .. } if content.contains("arguments")), "{:?}", second[4]);
    // The refused submission goes back with what to fix.
    assert!(matches!(sent[2].0.last(), Some(Message::Tool { is_error: true, .. })));
    assert_eq!(sent[0].1, 20, "19 reading tools and the submit tool");
    assert!(seen.iter().any(|p| matches!(p, Progress::Tool { name, is_error: true, .. } if name == "submit_sketch")));
    assert!(matches!(seen.last(), Some(Progress::Tool { is_error: false, .. })));
    assert!(outcome.report(100_000).starts_with("Done in 3 turns; 3,820 tokens"));
}

#[test]
fn the_question_limit_stops_the_run_keeps_the_partial_result_and_says_so() {
    let script = Script::new(vec![
        calls(&[("submit_sketch", BAD)], usage(6000, 1000)),
        calls(&[("read", r#"{"file": "shop/shipping.py", "start": 1, "end": 3}"#)], usage(2000, 500)),
    ]);
    let (outcome, _) = explore_with(&script, Limits::new(10_000), &Cancel::default());
    assert_eq!(outcome.ending, Ending::Limit);
    assert_eq!(outcome.partial.as_deref(), Some(BAD));
    let sent = script.sent.lock().unwrap();
    assert_eq!(sent.iter().map(|s| s.2).collect::<Vec<_>>(), [10_000, 3_000], "each reply is bounded by what is left");
    assert!(outcome.report(10_000).contains("limit of 10,000 tokens per question; 9,500 tokens"));
}

/// Every turn reads the ones before it again, from the cache: that does not use up the question's limit.
#[test]
fn tokens_read_again_from_the_cache_do_not_use_up_the_limit() {
    let read = r#"{"file": "shop/shipping.py", "start": 1, "end": 3}"#;
    let again = |cached| Usage { input: 1_000, cached, output: 100, cost: None };
    let script = Script::new(vec![calls(&[("read", read)], again(0)), calls(&[("read", read)], again(40_000)), calls(&[("submit_sketch", GOOD)], again(80_000))]);
    let (outcome, _) = explore_with(&script, Limits::new(10_000), &Cancel::default());
    assert!(matches!(outcome.ending, Ending::Submitted(_)), "{outcome:?}");
    assert_eq!((outcome.usage.total(), outcome.usage.cached), (3_300, 120_000));
}

#[test]
fn a_model_that_never_submits_is_nudged_then_given_up_on() {
    let script = Script::new(vec![says("It returns 0 for pickup.", usage(10, 10)), says("Done.", usage(10, 10)), says("Really done.", usage(10, 10))]);
    let (outcome, seen) = explore_with(&script, Limits::new(100_000), &Cancel::default());
    assert_eq!(outcome.ending, Ending::NoResult("the model answered without calling submit_sketch".into()));
    assert!(matches!(&script.sent.lock().unwrap()[1].0.last(), Some(Message::User(nudge)) if nudge.contains("Call submit_sketch")));
    assert_eq!(seen.first(), Some(&Progress::Text("It returns 0 for pickup.".into())));
}

/// A model that only looks things up is told when its turns run out, and its last ones take nothing but the result.
#[test]
fn a_model_that_keeps_reading_is_made_to_finish_with_what_it_found() {
    let read = || calls(&[("read", r#"{"file": "shop/shipping.py", "start": 1, "end": 3}"#)], usage(100, 10));
    let script = Script::new(vec![read(), read(), read(), calls(&[("submit_sketch", BAD)], usage(100, 10)), calls(&[("submit_sketch", GOOD)], usage(100, 10))]);
    let (outcome, _) = explore_with(&script, Limits { tokens: 100_000, turns: 7 }, &Cancel::default());
    assert!(matches!(outcome.ending, Ending::Submitted(_)), "{outcome:?}");
    let sent = script.sent.lock().unwrap();
    let reply = |n: usize| match sent[n].0.last() { Some(Message::Tool { content, is_error, .. }) => (content.clone(), *is_error), other => panic!("{other:?}") };
    let (told, refused) = reply(1);
    assert!(!refused && told.contains("def cost(speed):") && told.contains("6 more turns") && told.contains("submit_sketch"), "{told}");
    assert!(!reply(2).1, "{:?}", reply(2));
    let (told, refused) = reply(3);
    assert!(refused && told.contains("no more lookups") && told.contains("submit_sketch") && !told.contains("def cost"), "{told}");

    // So is one that has used nine tenths of its tokens; with plenty of both nothing is said.
    let dear = calls(&[("read", r#"{"file": "shop/shipping.py", "start": 1, "end": 3}"#)], usage(27_000, 100));
    let script = Script::new(vec![read(), dear, calls(&[("submit_sketch", GOOD)], usage(100, 10))]);
    let (outcome, _) = explore_with(&script, Limits::new(30_000), &Cancel::default());
    assert!(matches!(outcome.ending, Ending::Submitted(_)), "{outcome:?}");
    let sent = script.sent.lock().unwrap();
    assert!(matches!(sent[1].0.last(), Some(Message::Tool { content, .. }) if !content.contains("more turns")), "{:?}", sent[1].0.last());
    assert!(matches!(sent[2].0.last(), Some(Message::Tool { content, is_error: true, .. }) if content.contains("no more lookups")), "{:?}", sent[2].0.last());
}

#[test]
fn cancelling_stops_between_and_during_turns_and_failures_are_reported() {
    let cancel = Cancel::default();
    let script = Script::new(vec![calls(&[("search", r#"{"text": "stop"}"#), ("read", r#"{"file": "shop/shipping.py", "start": 1, "end": 1}"#)], usage(10, 10))]);
    let (outcome, _) = explore_with(&script, Limits::new(100_000), &cancel);
    assert_eq!(outcome.ending, Ending::Cancelled);
    assert_eq!(script.sent.lock().unwrap().len(), 1, "no request after cancelling");
    let failed = Script::new(vec![Err(Error { failure: Failure::Refused(401), message: "The endpoint refused the key (401)".into() })]);
    let (outcome, _) = explore_with(&failed, Limits::new(100_000), &Cancel::default());
    assert_eq!(outcome.report(1), "The endpoint refused the key (401)", "nothing was used, so the report is the reason alone");
    let spent = Outcome { ending: Ending::NoResult("the answer was cut short.".into()), usage: usage(10, 10), turns: 1, partial: None, unsent: 0 };
    assert_eq!(spent.report(1), "No result: the answer was cut short; 20 tokens (10 in, 10 out)");
    let cached = Outcome { ending: Ending::Cancelled, usage: Usage { input: 44_003, cached: 205_001, output: 9_038, cost: Some(0.5737362) }, turns: 6, partial: None, unsent: 0 };
    assert_eq!(cached.report(200_000), "Cancelled; 53,041 tokens, 0.5737 reported cost (44,003 in, 9,038 out, 205,001 re-read from cache)");
    let refusal = Script::new(vec![Ok(Turn { text: String::new(), calls: vec![], usage: usage(1, 1), stop: Stop::Refusal(String::new()), raw: None })]);
    assert!(matches!(explore_with(&refusal, Limits::new(100_000), &Cancel::default()).0.ending, Ending::NoResult(why) if why.contains("declined")));
}

#[test]
fn a_chat_run_reads_then_submits_an_answer_whose_citations_lenz_checks() {
    use crate::tools::Submitted;
    let files = files();
    let chat = Task::Chat { last_attempt: false };
    let names: Vec<&str> = crate::tools::definitions(&chat).into_iter().map(|d| d.name).collect();
    assert!(names.contains(&"submit_answer") && names.contains(&"read") && !names.contains(&"submit_sketch") && !names.contains(&"submit_lineage"), "{names:?}");
    let wrong = r#"{"answer": "Pickup is free.", "cites": [{"file": "shop/shipping.py", "start": 9, "end": 9}]}"#;
    let right = r#"{"answer": "Pickup is free: shop/shipping.py:3.", "cites": [{"file": "shop/shipping.py", "start": 2, "end": 3}]}"#;
    let script = Script::new(vec![
        calls(&[("read", r#"{"file": "shop/shipping.py", "start": 1, "end": 3}"#), ("submit_sketch", GOOD)], usage(900, 40)),
        calls(&[("submit_answer", wrong)], usage(1000, 60)),
        calls(&[("submit_answer", right)], usage(1100, 60)),
    ]);
    let mut toolbox = Toolbox::new(chat.clone(), &Reader, &files, &lineage::NoEvidence);
    let outcome = explore(&script, &mut toolbox, Ask { system: "system", question: "Is pickup free?", limits: Limits::new(100_000) }, &Cancel::default(), &mut |_| {});
    let Ending::Submitted(Submitted::Answer(answer)) = outcome.ending else { panic!("{outcome:?}") };
    assert_eq!(answer.text, "Pickup is free: shop/shipping.py:3.");
    assert_eq!(answer.cites.iter().map(|c| (c.anchor.start, c.anchor.end)).collect::<Vec<_>>(), [(2, 3)]);
    let sent = script.sent.lock().unwrap();
    assert!(matches!(&sent[1].0.last(), Some(Message::Tool { content, is_error: true, .. }) if content.contains("finish this one with submit_answer")), "another feature's submit tool is not offered");
    assert!(matches!(&sent[2].0.last(), Some(Message::Tool { content, is_error: true, .. }) if content.contains("cites[0]: line 9 does not exist")), "{:?}", sent[2].0.last());
    drop(sent);

    // An endpoint without tools answers with the same JSON.
    let script = Script::new(vec![says(right, usage(500, 100))]);
    let mut toolbox = Toolbox::new(chat, &Reader, &files, &lineage::NoEvidence);
    let outcome = guided(&script, &mut toolbox, Ask { system: "system", question: "Is pickup free?", limits: Limits::new(100_000) }, "PACK", &Cancel::default(), &mut |_| {});
    assert!(matches!(&outcome.ending, Ending::Submitted(Submitted::Answer(a)) if a.cites.len() == 1), "{outcome:?}");
    assert!(matches!(&script.sent.lock().unwrap()[0].0[1], Message::User(text) if text.contains("\"answer\"") && text.contains("\"cites\"")), "the schema is in the question");
}

#[test]
fn a_model_behind_an_endpoint_proposes_changes_before_its_answer_and_a_guided_one_has_no_tool_for_it() {
    use crate::tools::Submitted;
    let files = files();
    let chat = Task::Chat { last_attempt: false };
    let change = |old: &str| format!(r#"{{"file": "shop/shipping.py", "old": "{old}", "new": "return 5"}}"#);
    let script = Script::new(vec![
        calls(&[("propose_change", &change("return 9"))], usage(900, 40)),
        calls(&[("propose_change", &change("return 0"))], usage(1000, 60)),
        calls(&[("submit_answer", r#"{"answer": "Pickup costs 5 now.", "cites": [{"file": "shop/shipping.py", "start": 3, "end": 3}]}"#)], usage(1100, 60)),
    ]);
    let mut toolbox = Toolbox::new(chat.clone(), &Reader, &files, &lineage::NoEvidence);
    let ask = || Ask { system: "system", question: "Make pickup cost 5", limits: Limits::new(100_000) };
    let outcome = explore(&script, &mut toolbox, ask(), &Cancel::default(), &mut |_| {});
    assert!(matches!(outcome.ending, Ending::Submitted(Submitted::Answer(_))), "{outcome:?}");
    {
        let sent = script.sent.lock().unwrap();
        assert!(matches!(sent[1].0.last(), Some(Message::Tool { is_error: true, .. })), "text that is not there is refused: {:?}", sent[1].0.last());
        assert!(matches!(sent[2].0.last(), Some(Message::Tool { is_error: false, .. })), "{:?}", sent[2].0.last());
    }
    let text = toolbox.with_changes().text("shop/shipping.py").unwrap();
    assert!(text.contains("return 5") && !text.contains("return 0"), "{text}");
    assert!(files.text("shop/shipping.py").unwrap().contains("return 0"), "the project is as it was");

    let script = Script::new(vec![says(r#"{"answer": "Set it to 5.", "cites": []}"#, usage(500, 100))]);
    let mut toolbox = Toolbox::new(chat, &Reader, &files, &lineage::NoEvidence);
    guided(&script, &mut toolbox, ask(), "PACK", &Cancel::default(), &mut |_| {});
    assert_eq!(script.sent.lock().unwrap()[0].1, 0, "no tools");
}

#[test]
fn a_model_behind_an_endpoint_draws_before_its_answer() {
    use crate::tools::Submitted;
    let (files, drawn) = (files(), Mutex::new(vec![]));
    let script = Script::new(vec![
        calls(&[("draw_canvas", r#"{"id": "how-cost"}"#)], usage(900, 40)),
        calls(&[("draw_canvas", DRAWING)], usage(1000, 60)),
        calls(&[("submit_answer", r#"{"answer": "Look at the second stop."}"#)], usage(1100, 60)),
    ]);
    let mut toolbox = Toolbox::new(Task::Chat { last_attempt: false }, &Reader, &files, &lineage::NoEvidence);
    toolbox.draw_with(|drawing| { drawn.lock().unwrap().push(drawing.id); Ok("Shown to the user.".into()) });
    let mut steps = vec![];
    let outcome = explore(&script, &mut toolbox, Ask { system: "system", question: "Draw how cost runs", limits: Limits::new(100_000) }, &Cancel::default(), &mut |p| steps.extend(p.step()));
    assert!(matches!(outcome.ending, Ending::Submitted(Submitted::Answer(_))), "{outcome:?}");
    assert_eq!(steps, ["Drew a canvas (refused)", "Drew How cost runs", "Lenz accepted the result"]);
    drop(toolbox);
    assert_eq!(drawn.into_inner().unwrap(), ["how-cost"]);
    let sent = script.sent.lock().unwrap();
    assert!(matches!(sent[1].0.last(), Some(Message::Tool { content, is_error: true, .. }) if content.contains("canvas")), "{:?}", sent[1].0.last());
    assert!(matches!(sent[2].0.last(), Some(Message::Tool { content, is_error: false, .. }) if content == "Shown to the user."), "{:?}", sent[2].0.last());
}

#[test]
fn a_chat_answer_given_as_prose_is_taken_as_the_answer_and_cites_nothing() {
    use crate::tools::Submitted;
    let files = files();
    let ask = || Ask { system: "system", question: "Is pickup free?", limits: Limits::new(100_000) };
    // With tools offered, a model that only writes is not asked again: what it wrote is the answer.
    let script = Script::new(vec![says("  Pickup is free.\n", usage(500, 20))]);
    let mut toolbox = Toolbox::new(Task::Chat { last_attempt: false }, &Reader, &files, &lineage::NoEvidence);
    let outcome = explore(&script, &mut toolbox, ask(), &Cancel::default(), &mut |_| {});
    assert!(matches!(&outcome.ending, Ending::Submitted(Submitted::Answer(a)) if a.text == "Pickup is free." && a.cites.is_empty()), "{outcome:?}");
    assert_eq!(script.sent.lock().unwrap().len(), 1);
    // Saying nothing is no answer: the model is asked to submit, as in any run.
    let script = Script::new(vec![says("", usage(500, 0)), says(" ", usage(500, 0)), says("", usage(500, 0))]);
    let mut toolbox = Toolbox::new(Task::Chat { last_attempt: false }, &Reader, &files, &lineage::NoEvidence);
    let outcome = explore(&script, &mut toolbox, ask(), &Cancel::default(), &mut |_| {});
    assert_eq!(outcome.ending, Ending::NoResult("the model answered without calling submit_answer".into()));
    // Without tools, prose where JSON was asked for is the answer too.
    let script = Script::new(vec![says("Pickup is free.", usage(500, 20))]);
    let mut toolbox = Toolbox::new(Task::Chat { last_attempt: false }, &Reader, &files, &lineage::NoEvidence);
    let outcome = guided(&script, &mut toolbox, ask(), "PACK", &Cancel::default(), &mut |_| {});
    assert!(matches!(&outcome.ending, Ending::Submitted(Submitted::Answer(a)) if a.text == "Pickup is free."), "{outcome:?}");
    // A reply cut at its token limit is not an answer: the model is asked again.
    let cut = Ok(Turn { text: "Pickup is".into(), calls: vec![], usage: usage(500, 20), stop: Stop::MaxTokens, raw: None });
    let script = Script::new(vec![cut, says("Pickup is free.", usage(500, 20))]);
    let mut toolbox = Toolbox::new(Task::Chat { last_attempt: false }, &Reader, &files, &lineage::NoEvidence);
    let outcome = explore(&script, &mut toolbox, ask(), &Cancel::default(), &mut |_| {});
    assert!(matches!(&outcome.ending, Ending::Submitted(Submitted::Answer(a)) if a.text == "Pickup is free."), "{outcome:?}");
    assert_eq!(script.sent.lock().unwrap().len(), 2);
    // A Sketch needs its structure: prose is never one.
    let mut toolbox = Toolbox::new(task(), &Reader, &files, &lineage::NoEvidence);
    assert!(toolbox.prose("return 0", &Cancel::default()).is_none());
}

fn guided_with(script: &Script) -> Outcome {
    let files = files();
    let mut toolbox = Toolbox::new(task(), &Reader, &files, &lineage::NoEvidence);
    guided(script, &mut toolbox, Ask { system: "system", question: "Sketch cost", limits: Limits::new(100_000) }, "PACK: shop/shipping.py 1-3", &Cancel::default(), &mut |_| {})
}

#[test]
fn guided_asks_for_structured_json_and_sends_a_refusal_back_once() {
    let script = Script::new(vec![says(&format!("```json\n{BAD}\n```"), usage(500, 100)), says(GOOD, usage(600, 100))]);
    let outcome = guided_with(&script);
    assert!(matches!(outcome.ending, Ending::Submitted(_)), "{outcome:?}");
    let sent = script.sent.lock().unwrap();
    assert!(sent.iter().all(|s| s.1 == 0 && s.3), "no tools; structured both times");
    assert!(matches!(&sent[0].0[1], Message::User(text) if text.starts_with("PACK:") && text.contains("\"case\"")));
    assert!(matches!(sent[1].0.last(), Some(Message::User(text)) if text.starts_with("Lenz could not accept it")));
}

#[test]
fn guided_falls_back_to_plain_json_when_the_endpoint_has_no_structured_answers() {
    let script = Script::new(vec![
        Err(Error { failure: Failure::NoStructured, message: "response_format unsupported".into() }),
        says(&format!("Here it is: {GOOD} Hope it helps."), usage(500, 100)),
    ]);
    let outcome = guided_with(&script);
    assert!(matches!(outcome.ending, Ending::Submitted(_)), "{outcome:?}");
    assert_eq!(script.sent.lock().unwrap().iter().map(|s| s.3).collect::<Vec<_>>(), [true, false]);
    let nothing = Script::new(vec![says("no idea", usage(1, 1)), says("still no idea", usage(1, 1))]);
    assert_eq!(guided_with(&nothing).ending, Ending::NoResult("the model did not answer with JSON".into()));
}
