//! A Sketch of a method as long as real ones, with Cases, lines and values that do not fit in a row.
use super::*;
use crate::session::sketch_demo::{priced, CHECKOUT, GOLD, PRICING, SILVER};

/// pricing.ts open in `quote`, whose callers are in checkout.ts.
fn pricing(d: &Path, answers: Vec<String>) -> Fixture { project(d, &[("pricing.ts", PRICING), ("checkout.ts", CHECKOUT)], 12, answers) }

/// The Case of `rule` asked and its Sketch there.
fn sketched(s: &mut Session, rule: &str, compare: bool) {
    s.set_sketch_env(scripted(vec![priced(rule)]), None);
    sketch(s, SketchCommand::Ask { case: case("rule", rule), compare });
    settle(s, |s| !view(s).running());
    assert_eq!(view(s).runs.last().map(|r| r.status.clone()), Some(Status::Done), "{:?}", view(s).runs.last().map(|r| &r.log));
}

#[test]
fn cases_that_differ_only_after_eighty_characters_stay_two_and_can_be_sketched() {
    let d = tempfile::tempdir().unwrap();
    let mut f = pricing(d.path(), vec![priced(GOLD)]);
    let s = &mut f.s;
    assert_eq!(proposals(s, false)[..2], [GOLD, SILVER].map(|value| format!("{value} · 1 caller")));
    choose(s, GOLD);
    settle(s, |s| !view(s).running());
    let run = &view(s).runs[0];
    assert_eq!((&run.status, run.sketch.as_ref().map(|k| k.lines.len())), (&Status::Done, Some(25)), "{:?}", run.log);
    assert!(run.proven.contains(&lenz_agent::result::Lines { start: 35, end: 36 }), "the silver arm cannot run: {:?}", run.proven);
    // Each retold line comes from lines that follow the one before.
    let starts: Vec<u32> = run.sketch.iter().flat_map(|k| &k.lines).flat_map(|l| &l.origins).map(|o| { assert!(o.anchor.start <= o.anchor.end); o.anchor.start }).collect();
    assert!(starts.is_sorted(), "{starts:?}");
    sketched(s, SILVER, true);
    assert_eq!((view(s).runs.len(), view(s).comparison.is_some()), (2, true));
}
