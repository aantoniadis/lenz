use super::*;
use lenz_agent::result::sketch::{Fade, Line, Summary};
use lenz_agent::result::{Pinned, Value as Shown};
use lenz_content::highlight::cases::Arm;

fn value(text: &str) -> Value { Value { text: text.into(), constant: true } }

fn arm(test: Test, lines: Option<(u32, u32)>, jumps: bool) -> Arm { Arm { test, lines, jumps } }

fn case(subject: &str, value: &str) -> Case { Case { subject: subject.into(), value: value.into() } }

fn lines(list: &[(u32, u32)]) -> Vec<Lines> { list.iter().map(|&(start, end)| Lines { start, end }).collect() }

/// `if speed == PICKUP … elif speed in (A, B) … else …`, then a C switch on `speed` with a fall-through.
fn branches() -> Vec<Branch> {
    vec![
        Branch { subject: "speed".into(), line: 1, falls_through: false, arms: vec![
            arm(Test::Is(vec![value("Speed.PICKUP")]), Some((2, 2)), true),
            arm(Test::Is(vec![value("Speed.A"), value("Speed.B")]), Some((4, 4)), false),
            arm(Test::Otherwise, Some((6, 6)), false),
        ] },
        Branch { subject: "speed".into(), line: 8, falls_through: true, arms: vec![
            arm(Test::Is(vec![value("PICKUP")]), Some((10, 10)), false),
            arm(Test::Is(vec![value("A")]), Some((12, 13)), true),
            arm(Test::Otherwise, Some((15, 15)), false),
        ] },
        Branch { subject: "fast".into(), line: 17, falls_through: false, arms: vec![arm(Test::Falsy, Some((18, 18)), false)] },
        Branch { subject: "mode".into(), line: 20, falls_through: false, arms: vec![
            arm(Test::Other, Some((21, 21)), false),
            arm(Test::Is(vec![Value { text: "other".into(), constant: false }]), Some((23, 23)), false),
            arm(Test::Is(vec![value("'b'")]), Some((25, 25)), false),
        ] },
    ]
}

#[test]
fn proven_fades_follow_the_first_arm_that_surely_runs_and_switches_fall_through() {
    // PICKUP: the first arm runs, so the rest of the if-chain cannot; the switch enters PICKUP and falls into A,
    // which jumps, so only the default cannot run.
    assert_eq!(proven(&branches(), "speed", "Speed.PICKUP", false), lines(&[(5, 5), (7, 7), (16, 16)]));
    // A: PICKUP's arm cannot run; the switch enters at A.
    assert_eq!(proven(&branches(), "speed", "Speed.A", false), lines(&[(3, 3), (7, 7), (11, 11), (16, 16)]));
    // An unlisted constant takes the else and the default.
    assert_eq!(proven(&branches(), "speed", "Speed.SLOW", false), lines(&[(3, 3), (5, 5), (11, 11), (13, 14)]));
    // A variable could hold anything: nothing is proven.
    assert!(proven(&branches(), "speed", "chosen", false).is_empty());
    // Booleans and the subject as written: `!fast` cannot run when fast is true.
    assert_eq!(proven(&branches(), "self.fast", "true", false), lines(&[(19, 19)]));
    assert!(proven(&branches(), "fast", "maybe", false).is_empty());
    // An unknown arm proves nothing for later arms selected by a variable; a different constant still cannot run.
    assert_eq!(proven(&branches(), "mode", "'a'", false), lines(&[(26, 26)]));
    assert!(proven(&branches(), "mode", "'b'", false).is_empty(), "an earlier unknown arm may run instead, so nothing is proven");
}

#[test]
fn values_compare_by_name_and_bash_words_are_strings() {
    assert_eq!(norm("Speed.EXPRESS"), "EXPRESS");
    assert_eq!(norm("Speed::Express"), "Express");
    assert_eq!(norm("'a'"), "a");
    assert_eq!(norm(":a"), ":a", "a Ruby symbol is not the string");
    let bash = vec![Branch { subject: "1".into(), line: 0, falls_through: false, arms: vec![
        arm(Test::Is(vec![value("\"fast\"")]), Some((1, 1)), false),
        arm(Test::Otherwise, Some((3, 3)), false),
    ] }];
    assert_eq!(proven(&bash, "$1", "slow", true), lines(&[(2, 2)]));
    assert_eq!(proven(&bash, "$1", "fast", true), lines(&[(4, 4)]));
    assert!(proven(&bash, "$1", "slow", false).is_empty(), "outside Bash a bare word may be a variable");
}

#[test]
fn proposals_list_declared_and_tested_values_then_what_callers_pass() {
    let unit = Unit {
        parameters: vec![
            Typed { name: "order".into(), ty: Some("Order".into()), choices: vec![] },
            Typed { name: "speed".into(), ty: Some("Speed".into()), choices: vec![] },
            Typed { name: "fast".into(), ty: None, choices: vec!["true".into(), "false".into()] },
        ],
        branches: vec![Branch { subject: "speed".into(), line: 1, falls_through: false, arms: vec![arm(Test::Is(vec![value("Speed.SLOW")]), Some((2, 2)), false)] }],
    };
    let variants = HashMap::from([("Speed".to_owned(), vec!["Speed.PICKUP".to_owned(), "Speed.EXPRESS".to_owned()])]);
    let call = |speed: &str, fast: &str| vec![("order".to_owned(), "o".to_owned()), ("speed".to_owned(), speed.to_owned()), ("fast".to_owned(), fast.to_owned())];
    let calls = Calls { calls: vec![call("Speed.EXPRESS", "true"), call("EXPRESS", "false"), call("Speed.FREIGHT", "true"), call("chosen", "flag")], unread: 0 };
    let shown: Vec<String> = propose(&unit, &variants, &calls, false).iter().map(Proposal::label).collect();
    assert_eq!(shown, [
        "speed = Speed.PICKUP · no caller passes it",
        "speed = Speed.EXPRESS · 2 callers",
        "speed = Speed.SLOW · no caller passes it",
        "speed = Speed.FREIGHT · 1 caller",
        "fast = true · 2 callers",
        "fast = false · 1 caller",
    ], "the tested parameter first; a variable passed is no Case; `order` has no values");
}

#[test]
fn a_typed_case_names_its_subject_or_takes_the_first_parameter() {
    let mut picker = Picker::new(1, Anchor { file: "a.rb".into(), start: 1, end: 3, symbol: Some("cost".into()) }, "cost".into(), false);
    picker.subjects = vec!["speed".into(), "fast".into()];
    assert_eq!(picker.typed_case(), Err(NO_CASE));
    picker.typed = " fast = true ".into();
    assert_eq!(picker.typed_case(), Ok(case("fast", "true")));
    picker.typed = ":freight".into();
    assert_eq!(picker.typed_case(), Ok(case("speed", ":freight")));
    picker.typed = "speed == :a".into();
    assert_eq!(picker.typed_case(), Ok(case("speed", "speed == :a")), "`==` is part of a value, not the separator");
    picker.typed = "speed =".into();
    assert_eq!(picker.typed_case(), Err(NO_CASE));
    picker.proposals = vec![Proposal { case: case("speed", ":a"), callers: 0, declared: true }];
    assert_eq!(picker.chosen(), Ok(case("speed", ":a")));
    picker.selected = picker.typed_row();
    assert_eq!(picker.chosen(), Err(NO_CASE));
    assert_eq!(picker.title(), "Sketch cost for Case…");
}

fn sketch(texts: &[(&str, &str, (u32, u32))], faded: &[(u32, u32, FadeBy)]) -> Sketch {
    let pin = |start: u32, end: u32| Pinned { anchor: Anchor { file: "a.rb".into(), start, end, symbol: None }, hash: String::new(), first: None };
    Sketch {
        format: lenz_agent::result::FORMAT,
        unit: pin(1, 20),
        case: case("speed", ":a"),
        lines: texts.iter().map(|(text, value, (start, end))| Line { text: (*text).into(), origins: vec![pin(*start, *end)], value: Some(Shown::illustrative(*value)), support: Support::Verified }).collect(),
        faded: faded.iter().map(|(start, end, by)| Fade { lines: Lines { start: *start, end: *end }, by: *by }).collect(),
        summary: Summary { unit: 20, retold: 0, faded: 0 },
    }
}

#[test]
fn compare_lines_the_sketches_up_and_marks_shared_lines_whose_values_differ() {
    let left = sketch(&[("base = weight", "8", (3, 3)), ("base = base * 2", "16", (5, 5)), ("tax", "1", (6, 6)), ("return base", "16", (9, 9))], &[]);
    let right = sketch(&[("base = weight", "4", (3, 3)), ("return base", "4", (9, 9))], &[]);
    let found = compare(&left, &right);
    assert_eq!(found.blocks, [lenz_engine::ChangeBlock { left: 1..3, right: 1..1, ignored: false, inline: None }]);
    assert_eq!(found.differing, [(0, 0), (3, 1)]);
    assert_eq!(found.rows(4, 2), [
        Row::Shared { left: 0, right: 0, values_differ: true },
        Row::Left(1),
        Row::Left(2),
        Row::Shared { left: 3, right: 1, values_differ: true },
    ]);
    let same = compare(&left, &left);
    assert!(same.blocks.is_empty() && same.differing.is_empty());
}

#[test]
fn faded_lines_keep_proven_and_model_fades_apart_within_the_unit() {
    let mut run = Run::new(1, case("speed", ":a"));
    run.sketch = Some(sketch(&[("x", "1", (3, 3))], &[(9, 11, FadeBy::Model), (30, 31, FadeBy::Model)]));
    run.proven = lines(&[(3, 3), (10, 10), (5, 5)]);
    run.status = Status::Done;
    let unit = Anchor { file: "a.rb".into(), start: 1, end: 20, symbol: None };
    assert_eq!(run.faded_lines(&unit), [(5, FadeBy::Proven), (9, FadeBy::Model), (10, FadeBy::Proven), (11, FadeBy::Model)],
        "a retold line is never faded; lines outside the unit are dropped");
    assert_eq!(run.status_text(), "1 line · 4 of 20 do not run");
    let mut view = SketchView::new(unit, "cost".into(), run);
    assert_eq!(view.title(), "cost for speed = :a");
    assert!(!view.select(0, 1));
    assert!(view.select(0, 0));
    assert_eq!(view.origins(), lines(&[(3, 3)]));
}

#[test]
fn the_list_shows_one_case_or_what_both_of_a_compare_run() {
    let unit = Anchor { file: "a.rb".into(), start: 1, end: 20, symbol: None };
    let mut first = Run::new(1, case("speed", ":express"));
    first.sketch = Some(sketch(&[("base = weight", "8", (3, 3)), ("base = base * 2", "16", (5, 6)), ("return base", "16", (9, 9))], &[]));
    first.status = Status::Done;
    let mut view = SketchView::new(unit, "cost".into(), first);
    let rows = view.list();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[1].first().map(|c| (c.run, c.line, c.origins.as_str())), Some((0, 1, "L5–6")));
    assert_eq!(view.summary(), "3 lines · 0 of 20 do not run");
    assert_eq!(view.controls().iter().map(|(_, l)| *l).collect::<Vec<_>>(), ["Go to Code"]);
    assert!(view.waiting().is_none());

    // The second Case asks: the list keeps the first Case until both are shown.
    let mut second = Run::new(2, case("speed", ":pickup"));
    second.note("Asking local".into());
    second.status = Status::Asking { agent: "local".into() };
    view.runs.push(second);
    assert_eq!(view.list().len(), 3);
    assert_eq!(view.controls().iter().map(|(_, l)| *l).collect::<Vec<_>>(), ["Go to Code", "Cancel"]);
    assert_eq!(view.waiting().map(|w| (w.status, w.failed)), Some(("Asking local…".to_owned(), false)));
    assert_eq!(view.status_lines()[1], ("speed = :pickup: Asking local…".to_owned(), false));

    let second = &mut view.runs[1];
    second.sketch = Some(sketch(&[("base = weight", "4", (3, 3)), ("return base", "4", (9, 9))], &[]));
    second.sketch.as_mut().unwrap().lines[1].support = Support::Claimed;
    second.status = Status::Done;
    view.compare();
    let rows = view.list();
    assert_eq!(rows.len(), 3);
    assert!(rows[0].differs && rows[0].left.is_some() && rows[0].right.is_some());
    let cell = |c: &Option<Cell>| c.as_ref().map(|c| (c.text.clone(), c.value.clone().unwrap_or_default(), c.origins.clone()));
    let has = |text: &str, value: &str, origins: &str| Some((text.to_owned(), value.to_owned(), origins.to_owned()));
    assert_eq!((cell(&rows[0].left), cell(&rows[0].right)), (has("base = weight", "8", "L3"), has("base = weight", "4", "L3")));
    assert_eq!((cell(&rows[1].left), cell(&rows[1].right)), (has("base = base * 2", "16", "L5–6"), None));
    assert!(rows[2].right.as_ref().is_some_and(|c| c.claimed));

    // The selection finds its row from either side.
    assert!(view.select(1, 1));
    assert_eq!(view.selected_row(&rows), Some(2));
    assert!(view.select(0, 1));
    assert_eq!(view.selected_row(&rows), Some(1));
}

#[test]
fn the_picker_heading_says_what_proposals_rest_on() {
    let unit = Anchor { file: "a.rb".into(), start: 1, end: 20, symbol: None };
    let mut picker = Picker::new(1, unit, "cost".into(), false);
    assert_eq!(picker.heading(), "Reading the parameters and the callers…");
    picker.loading = false;
    assert_eq!(picker.heading(), "No Case proposed: type one below");
    picker.note = Some("3 calls read".into());
    assert_eq!(picker.heading(), "No Case proposed (3 calls read): type one below");
    assert_eq!(picker.choose(), ("Sketch", Err(NO_CASE)));
    picker.proposals.push(Proposal { case: case("speed", ":express"), callers: 2, declared: false });
    assert_eq!(picker.heading(), "Proposed from 3 calls read");
    assert_eq!(picker.rows(), ["speed = :express · 2 callers"]);
    assert_eq!(picker.choose(), ("Sketch", Ok(())));
    picker.compare = true;
    assert_eq!(picker.choose().0, "Compare");
}

#[test]
fn the_strip_lists_the_cases_marks_the_shown_one_and_while_comparing_picks_the_second() {
    let unit = Anchor { file: "a.rb".into(), start: 1, end: 20, symbol: None };
    let mut view = SketchView::chooser(unit, "cost".into(), Scope::Method);
    let chips = |v: &SketchView| v.strip().chips.iter().map(|c| (c.text(), c.state)).collect::<Vec<_>>();
    use ChipState::{Off, Plain, Shown as On};
    // Before the read ends, and when it proposes nothing: a Case can still be typed.
    view.cases.loading = true;
    assert_eq!(view.strip().lead, "Reading the parameters and the callers…");
    assert_eq!(chips(&view), [("Other…".to_owned(), Plain), ("Compare".to_owned(), Off)]);
    assert_eq!(view.controls().iter().map(|(_, l)| *l).collect::<Vec<_>>(), ["Go to Code", "Cancel"], "the read can be cancelled");
    view.cases.loading = false;
    view.cases.note = Some("3 calls read".into());
    assert_eq!(view.strip().lead, "No Case proposed (3 calls read)");
    assert_eq!((view.title(), view.pick_hint()), ("Sketch of cost".to_owned(), "Pick a Case above: the method is retold for that Case only.".to_owned()));
    assert!(view.list().is_empty() && view.summary().is_empty() && view.waiting().is_none());

    // One subject leads its values.
    let proposal = |subject: &str, value: &str, callers: usize| Proposal { case: case(subject, value), callers, declared: true };
    view.cases.proposals = vec![proposal("speed", ":express", 2), proposal("speed", ":pickup", 0)];
    assert_eq!(view.strip().lead, "speed =");
    assert_eq!(chips(&view), [(":express · 2 callers".to_owned(), Plain), (":pickup · no caller passes it".to_owned(), Plain), ("Other…".to_owned(), Plain), ("Compare".to_owned(), Off)]);

    // The shown Case is marked; Compare waits for its Sketch.
    let mut first = Run::new(1, case("speed", ":express"));
    first.status = Status::Asking { agent: "local".into() };
    view.runs.push(first);
    assert_eq!(chips(&view)[0].1, On);
    assert_eq!(chips(&view)[3].1, Off);
    view.runs[0].sketch = Some(sketch(&[("base = weight", "8", (3, 3)), ("return base", "16", (9, 9))], &[]));
    view.runs[0].status = Status::Done;
    assert_eq!(chips(&view)[3].1, Plain);

    // Comparing: the first Case stays, the other chips pick the second.
    view.comparing = true;
    assert_eq!(view.strip().lead, "speed =");
    assert_eq!(chips(&view), [(":express".to_owned(), ChipState::First), (":pickup · no caller passes it".to_owned(), Plain), ("Other…".to_owned(), Plain), ("One Case".to_owned(), Plain)]);
    assert_eq!(view.strip().chips[1].pick, Pick::Case(1), "a chip names its proposal, wherever it stands");
    let mut second = Run::new(2, case("speed", ":freight"));
    second.sketch = Some(sketch(&[("base = weight", "4", (3, 3)), ("base = 40", "40", (5, 5)), ("return base", "16", (9, 9))], &[]));
    second.status = Status::Done;
    view.runs.push(second);
    view.compare();
    assert_eq!(chips(&view)[2], (":freight · typed".to_owned(), On), "a typed Case is shown though nothing proposed it");
    assert_eq!(view.summary(), "2 shared · 1 differ");

    // Several subjects: each chip names its own.
    view.runs.clear();
    view.comparing = false;
    view.cases.proposals.push(proposal("fast", "true", 1));
    assert_eq!(view.strip().lead, "Case");
    assert_eq!(chips(&view)[2].0, "fast = true · 1 caller");
    // A class's chips count the places that write the state.
    view.scope = Scope::Class;
    assert_eq!((view.strip().lead.as_str(), chips(&view)[1].0.as_str()), ("State", "speed = :pickup · never written"));
}

#[test]
fn values_and_lit_rows_read_in_every_bundled_theme() {
    use crate::agent::chat::rows::{lit, pointer, Value};
    use lenz_content::theme::{builtin_entries, contrast};
    for entry in builtin_entries() {
        let p = &entry.palette;
        let grounds = [p.bg, lit(p, p.bg), p.sidebar_bg, lit(p, p.sidebar_bg), p.selected_bg, p.fold_bg];
        assert!(grounds[..4].chunks(2).all(|g| contrast(g[0], g[1]) >= 1.1), "{}: a lit line shows", entry.id);
        for on in grounds {
            for value in [Value::Plain, Value::Changed, Value::Wrong] {
                let (fill, fg) = value.chip(p, on);
                assert!(contrast(fg, fill) >= 4.5, "{}: {value:?} at {:.2}", entry.id, contrast(fg, fill));
                assert!(contrast(fill, on) >= 1.1, "{}: {value:?}'s chip shows at {:.2}", entry.id, contrast(fill, on));
            }
            assert_ne!(Value::Plain.chip(p, on), Value::Changed.chip(p, on), "{}", entry.id);
            assert!(contrast(pointer(p, on), on) >= 3.0, "{}: the step's arrow shows", entry.id);
        }
    }
}
