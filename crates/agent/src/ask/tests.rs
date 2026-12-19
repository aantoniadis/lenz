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
    let outcome = Agents::default().run(&agent, None, &mut toolbox, ask, &Given::default(), place, &Cancel::default(), &mut |_| {});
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

/// What an Agent that keeps no conversation is sent, and how many turns were left out.
fn replayed(earlier: &[Said<'_>], attached: &[String], message: &str, budget: usize) -> (String, usize) {
    let given = chat_given(0, 9, earlier, budget);
    (given.replayed(&chat_question(attached, message)), given.left_out.len())
}

#[test]
fn a_chat_question_replays_the_newest_turns_that_fit_and_says_what_is_attached() {
    let earlier = [
        Said::Turn { number: 1, question: "What is a cart?", answer: Some("A list of items."), drew: vec![] },
        Said::Turn { number: 2, question: "Who adds to it?", answer: None, drew: vec![] },
        Said::Turn { number: 3, question: "  And who empties it? ", answer: Some("Checkout does.\n"), drew: vec![] },
    ];
    let (text, dropped) = replayed(&earlier, &["cart.rb lines 2–5".into(), "the folder app/ (3 files): a.rb, b.rb, c.rb".into()], " Why twice? ", 1_000);
    assert_eq!(dropped, 0);
    assert_eq!(text, "The conversation so far, oldest first:\n\nUser: What is a cart?\nYou: A list of items.\n\nUser: Who adds to it?\nYou: (no answer)\n\n\
User: And who empties it?\nYou: Checkout does.\n\nThe user attached:\n- cart.rb lines 2–5\n- the folder app/ (3 files): a.rb, b.rb, c.rb\n\nThe user asks:\nWhy twice?");

    // A small budget keeps the newest turn only; none at all still asks the question.
    let (text, dropped) = replayed(&earlier, &[], "Why twice?", 20);
    assert_eq!(dropped, 2);
    assert!(text.starts_with("The latest turns of the conversation so far, oldest first:\n\nUser: And who empties it?") && !text.contains("What is a cart?"), "{text}");
    assert_eq!(replayed(&earlier, &[], "Why twice?", 0), ("The user asks:\nWhy twice?".into(), 3));
    assert_eq!(replayed(&[], &[], "Why twice?", 1_000), ("The user asks:\nWhy twice?".into(), 0));
}

#[test]
fn a_replayed_turn_says_what_it_drew() {
    let drew = vec!["[You drew the canvas \"how-run\": How a question runs, 15 stops.]".to_owned()];
    let earlier = [Said::Turn { number: 1, question: "Draw it", answer: Some("Look at stop 3."), drew: drew.clone() }, Said::Turn { number: 2, question: "Again", answer: None, drew }];
    let (text, _) = replayed(&earlier, &[], "Why?", 1_000);
    assert!(text.contains("You: Look at stop 3.\n[You drew the canvas \"how-run\": How a question runs, 15 stops.]\n\nUser: Again\nYou: (no answer)\n[You drew the canvas \"how-run\": How a question runs, 15 stops.]\n\n"), "{text}");
}

#[test]
fn a_chat_question_replays_what_lenz_showed_whole_or_with_its_first_rows() {
    let steps: String = (1..=30).map(|n| format!("\n{n}. cart.rb:{n} `count` = {n} (transform, verified): Counted once more.")).collect();
    let earlier = [Said::Turn { number: 1, question: "What is a cart?", answer: Some("A list."), drew: vec![] }, Said::Shown(format!("Lineage: Where did count come from?{steps}"))];
    let (text, dropped) = replayed(&earlier, &[], "Why 3?", 5_000);
    assert_eq!(dropped, 0);
    assert!(text.contains("You: A list.\n\nLenz showed the user a Lineage: Where did count come from?\n1. cart.rb:1 `count` = 1") && text.contains("\n30. cart.rb:30"), "{text}");
    // Too long for its share: the first steps go, with how many did not, and nothing older.
    let (text, dropped) = replayed(&earlier, &[], "Why 3?", 200);
    assert_eq!(dropped, 1);
    assert!(text.contains("\n3. cart.rb:3 ") && !text.contains("\n30. ") && text.contains(" more rows did not fit)\n\nThe user asks:\nWhy 3?"), "{text}");
    let told = text.split("The user asks:").next().unwrap();
    assert!(crate::context::tokens(told) <= 200 + 20, "its share, with the heading: {}", crate::context::tokens(told));
    // Not even one step: it counts as left out.
    assert_eq!(replayed(&earlier, &[], "Why 3?", 20), ("The user asks:\nWhy 3?".into(), 2));
}

#[test]
fn a_turn_keeps_its_key_and_what_lenz_showed_gets_a_new_one_once_it_says_something_else() {
    let keys = |answer: &str, shown: &str| -> Vec<u64> {
        chat_given(0, 3, &[Said::Turn { number: 1, question: "Why?", answer: Some(answer), drew: vec![] }, Said::Shown(shown.into())], 1_000).earlier.iter().map(|e| e.key).collect()
    };
    let (first, same, moved) = (keys("Because.", "Lineage, step 1"), keys("Because.", "Lineage, step 1"), keys("Because!", "Lineage, step 2"));
    assert_eq!(first, same);
    assert!(first[0] == moved[0] && first[1] != moved[1], "{first:?} {moved:?}");
}
