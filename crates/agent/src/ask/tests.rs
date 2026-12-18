use super::*;
use crate::config::Kind;
use crate::result::Anchor;

fn question(direction: Direction) -> Question {
    Question { direction, at: Anchor { file: "src/cart.ts".into(), start: 4, end: 4, symbol: Some("capped".into()) } }
}

#[test]
fn questions_name_the_value_its_line_and_the_filter() {
    let came = lineage_question(&question(Direction::CameFrom), "capped", None);
    assert!(came.starts_with("Where did the value of `capped` at line 4 of src/cart.ts come from?"), "{came}");
    let goes = lineage_question(&question(Direction::GoesTo), "capped", Some(Filter::WritesBefore));
    assert!(goes.starts_with("Where does the value of `capped`"), "{goes}");
    assert!(goes.ends_with("leave out reads and later writes."), "{goes}");
    assert!(lineage_question(&question(Direction::CameFrom), "capped", Some(Filter::WhyNil)).contains("nil, null, None or undefined"));
}

#[test]
fn a_sketch_question_names_the_method_its_lines_and_the_case() {
    let unit = Anchor { file: "shop/shipping.py".into(), start: 3, end: 12, symbol: Some("cost".into()) };
    let case = Case { subject: "speed".into(), value: "Speed.EXPRESS".into() };
    let text = sketch_question(&unit, "cost", &case);
    assert!(text.starts_with("Sketch `cost`, lines 3–12 of shop/shipping.py, for the Case `speed = Speed.EXPRESS`"), "{text}");
    assert!(text.ends_with("within lines 3–12."), "{text}");
    assert!(SKETCH_SYSTEM.contains("submit_sketch"));
}

#[test]
fn budgets_follow_the_agent_and_a_command_line_holds_less() {
    let mut endpoint = Agent::new("local", Kind::OpenAiCompatible);
    endpoint.context = Some(200_000);
    endpoint.max_question_tokens = 1_000_000;
    assert_eq!(budget(&endpoint), 100_000);
    endpoint.max_question_tokens = 40_000;
    assert_eq!(budget(&endpoint), 20_000, "half the per-question limit");
    let mut claude = Agent::new("claude", Kind::ClaudeCode);
    claude.context = Some(1_000_000);
    claude.max_question_tokens = 10_000_000;
    assert_eq!(budget(&claude), CLI_BUDGET);
    assert_eq!(limits(&claude).tokens, 10_000_000);
}

#[test]
fn an_endpoint_without_a_url_fails_before_sending_anything() {
    struct Nothing;
    impl crate::result::Snapshot for Nothing { fn text(&self, _: &str) -> Option<std::sync::Arc<str>> { None } }
    impl crate::tools::Backend for Nothing {
        fn answer(&self, _: &crate::tools::Request, _: &Cancel) -> Result<crate::tools::Answer, String> { Err("none".into()) }
    }
    let agent = Agent::new("local", Kind::OpenAiCompatible);
    let mut toolbox = Toolbox::new(crate::tools::Task::Lineage(question(Direction::CameFrom)), &Nothing, &Nothing, &crate::result::lineage::NoEvidence);
    let ask = Ask { system: LINEAGE_SYSTEM, question: "q", limits: limits(&agent) };
    let place = Place { root: Path::new("/nowhere"), relay: Path::new("/nowhere/lenz") };
    let outcome = Agents.run(&agent, None, &mut toolbox, ask, "pack", place, &Cancel::default(), &mut |_| {});
    let Ending::Failed(e) = outcome.ending else { panic!("{outcome:?}") };
    assert!(e.message.starts_with("local: give the endpoint's base URL"), "{}", e.message);
    assert_eq!(outcome.turns, 0);
}

#[test]
fn a_recording_question_names_the_command_the_recipe_and_each_step() {
    let steps = [RecordingStep { file: "cart.rb".into(), line: 3, name: "qty".into(), example: Some("3".into()) },
        RecordingStep { file: "orders.rb".into(), line: 9, name: "count".into(), example: None }];
    let text = recording_question("Ruby", "bundle exec ruby driver.rb", "Use TracePoint.", &steps);
    assert!(text.starts_with("Write a Ruby Recording driver. Lenz runs it as `bundle exec ruby driver.rb`"), "{text}");
    assert!(text.contains("Recipe:\nUse TracePoint.") && text.contains("1. cart.rb:3 `qty` (the Lineage's example: 3)\n2. orders.rb:9 `count`\n"), "{text}");
    assert!(RECORDING_SYSTEM.contains("LENZ_PROBE_FILE") && RECORDING_SYSTEM.contains("submit_recording"));
}
