//! Sketch: a short, read-only retelling of one unit of code (a method first) for one **Case**, a chosen value
//! of a parameter or state. Each line names its **Origins**, the unit's lines it retells; lines that cannot run for
//! the Case are faded. Lenz knows the unit from its own index: the agent only retells it.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Anchor, Check, FORMAT, Fresh, Lines, Pinned, Problems, Refusal, Snapshot, Support, Value, pin};

const MAX_LINES: usize = 80;
const MAX_ORIGINS: usize = 10;
const MAX_FADED: usize = 40;
const TEXT: usize = 160;
const CASE: usize = 80;
const VALUE: usize = 200;
const WHAT: &str = "Sketch";

/// A Sketch: the unit retold in a few plain lines for one Case, each line naming the unit's lines it retells.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct Submission {
    /// The Case this Sketch is for.
    pub case: CaseIn,
    /// The retelling, in order: at most 80 short lines of plain code or pseudo-code, keeping only what runs for
    /// this Case.
    pub lines: Vec<LineIn>,
    /// The unit's lines that cannot run for this Case.
    #[serde(default)]
    pub faded: Vec<Lines>,
}

/// The value a Case fixes.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct CaseIn {
    /// The parameter, field or state the Case fixes: `speed`.
    pub subject: String,
    /// Its value for this Case, as the code writes it: `Speed.EXPRESS`.
    pub value: String,
}

/// One line of the retelling.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct LineIn {
    /// The line, plain and short.
    pub text: String,
    /// The unit's lines this line retells, as line numbers of the unit's file; at least one, at most 10.
    pub origins: Vec<Lines>,
    /// The value this line produces for one illustrative example of the Case, as the language would print it.
    #[serde(default)]
    pub value: Option<String>,
}

/// A checked Sketch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sketch {
    pub format: u32,
    pub unit: Pinned,
    pub case: Case,
    pub lines: Vec<Line>,
    pub faded: Vec<Fade>,
    pub summary: Summary,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Case {
    pub subject: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub text: String,
    pub origins: Vec<Pinned>,
    pub value: Option<Value>,
    /// Verified: every Origin resolved to the unit's lines. Claimed: kept from a final attempt without them.
    pub support: Support,
}

/// Lines of the unit that cannot run for the Case.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fade {
    pub lines: Lines,
    pub by: FadeBy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FadeBy {
    /// The model proposed it.
    Model,
    /// Lenz proved it, from a branch on the Case's subject.
    Proven,
}

/// How much of the unit the Sketch keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    /// The unit's lines.
    pub unit: u32,
    /// The unit's lines some Sketch line retells.
    pub retold: u32,
    /// The unit's lines faded for the Case.
    pub faded: u32,
}

/// Which parts of a Sketch an edit has moved or made stale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Freshness {
    /// Any edit inside the unit changes it.
    pub unit: Fresh,
    /// Each line is as fresh as its least fresh Origin.
    pub lines: Vec<Fresh>,
}

/// `submit_sketch`'s input schema.
pub fn schema() -> serde_json::Value { super::schema_of::<Submission>() }

/// Reads and checks an agent's `submit_sketch` JSON for `unit`, the method Lenz asked about, and `case`, the Case it
/// asked for (none when it named none).
pub fn submit(json: &str, unit: &Anchor, case: Option<&Case>, snapshot: &dyn Snapshot, last_attempt: bool) -> Result<Sketch, Refusal> {
    check(&super::parse(json, WHAT)?, unit, case, snapshot, last_attempt)
}

/// Checks `submission` against `unit`, the method Lenz asked about, and `asked`, the Case it asked for. Normally every
/// problem refuses it, so the agent can fix it; on the `last_attempt` a line whose Origins do not resolve is kept as
/// Claimed without them, and a fade that does not fit is dropped. A Sketch of another Case is refused even then: it
/// would be shown, and cached, as the asked one's.
pub fn check(submission: &Submission, unit: &Anchor, asked: Option<&Case>, snapshot: &dyn Snapshot, last_attempt: bool) -> Result<Sketch, Refusal> {
    let mut problems = Problems::default();
    let Some(pinned_unit) = pin(unit, "unit", snapshot, &mut problems) else { return Err(Refusal { what: WHAT, problems: problems.0 }) };
    // The asked Case is as long as the code that passes it.
    if !asked.is_some_and(|a| same_case(a, &submission.case)) {
        problems.text("case.subject", &submission.case.subject, CASE, false);
        problems.text("case.value", &submission.case.value, CASE, false);
    }
    if let Some(asked) = asked.filter(|a| !same_case(a, &submission.case)) {
        problems.add("case", format!("this retells `{} = {}`; Lenz asked for `{} = {}`: sketch that Case",
            submission.case.subject.trim(), submission.case.value.trim(), asked.subject, asked.value));
    }
    if submission.lines.is_empty() { problems.add("lines", "a Sketch has at least one line"); }
    if submission.lines.len() > MAX_LINES { problems.add("lines", format!("{} lines; keep it to {MAX_LINES}", submission.lines.len())); }
    if submission.faded.len() > MAX_FADED { problems.add("faded", format!("{} ranges; join neighbours to keep it to {MAX_FADED}", submission.faded.len())); }
    let within = |l: &Lines| l.start >= unit.start && l.end <= unit.end && l.start <= l.end;
    let outside = |l: &Lines| format!("lines {}–{} are outside the unit, lines {}–{} of {}", l.start, l.end, unit.start, unit.end, unit.file);
    // a line can be both retold and faded only by mistake
    let retold: Vec<Lines> = submission.lines.iter().flat_map(|l| &l.origins).copied().filter(within).collect();
    let mut lines = vec![];
    let mut lenient = Problems::default();
    for (i, l) in submission.lines.iter().enumerate() {
        let place = format!("lines[{i}]");
        problems.text(&format!("{place}.text"), &l.text, TEXT, false);
        if let Some(value) = &l.value { problems.text(&format!("{place}.value"), value, VALUE, false); }
        if l.origins.len() > MAX_ORIGINS { problems.add(&format!("{place}.origins"), format!("{} ranges; keep it to {MAX_ORIGINS}", l.origins.len())); }
        // origin problems are the ones a last attempt can live without
        let mut found = Problems::default();
        if l.origins.is_empty() { found.add(&format!("{place}.origins"), "name the unit's lines this line retells"); }
        let origins: Vec<Pinned> = l.origins.iter().enumerate().filter_map(|(j, o)| {
            let place = format!("{place}.origins[{j}]");
            if !within(o) { found.add(&place, outside(o)); return None; }
            pin(&Anchor { file: unit.file.clone(), start: o.start, end: o.end, symbol: None }, &place, snapshot, &mut found)
        }).collect();
        let support = if found.0.is_empty() { Support::Verified } else { Support::Claimed };
        lenient.0.append(&mut found.0);
        lines.push(Line { text: l.text.clone(), origins, value: l.value.clone().map(Value::illustrative), support });
    }
    let mut faded = vec![];
    for (i, f) in submission.faded.iter().enumerate() {
        let place = format!("faded[{i}]");
        if !within(f) { lenient.add(&place, outside(f)); }
        else if let Some(o) = retold.iter().find(|o| o.start <= f.end && f.start <= o.end) {
            lenient.add(&place, format!("lines {}–{} are retold (lines {}–{}), so they run for this Case; fade only lines that cannot", f.start, f.end, o.start, o.end));
        } else { faded.push(Fade { lines: *f, by: FadeBy::Model }); }
    }
    if !last_attempt { problems.0.append(&mut lenient.0); }
    let summary = Summary { unit: unit.end.saturating_sub(unit.start) + 1, retold: covered(unit, &retold), faded: covered(unit, &faded.iter().map(|f| f.lines).collect::<Vec<_>>()) };
    let case = Case { subject: submission.case.subject.clone(), value: submission.case.value.clone() };
    problems.finish(WHAT, Sketch { format: FORMAT, unit: pinned_unit, case, lines, faded, summary })
}

/// Whether a submitted Case is `asked`, whatever its spacing: `:pickup` and ` :pickup`, `Speed.PICKUP` and
/// `Speed . PICKUP`.
fn same_case(asked: &Case, submitted: &CaseIn) -> bool {
    let bare = |s: &str| s.split_whitespace().collect::<String>();
    bare(&asked.subject) == bare(&submitted.subject) && bare(&asked.value) == bare(&submitted.value)
}

/// How many of `unit`'s lines `ranges` cover.
fn covered(unit: &Anchor, ranges: &[Lines]) -> u32 {
    (unit.start..=unit.end).filter(|n| ranges.iter().any(|r| r.start <= *n && *n <= r.end)).fold(0, |count, _| count + 1)
}

impl Sketch {
    /// Which parts an edit has moved or made stale.
    pub fn freshness(&self, snapshot: &dyn Snapshot) -> Freshness {
        let mut check = Check::new(snapshot);
        let lines = self.lines.iter().map(|l| l.origins.iter().map(|o| check.of(o)).max().unwrap_or(Fresh::Current)).collect();
        Freshness { unit: check.of(&self.unit), lines }
    }

    /// A saved Sketch, refused unless its format is this one.
    pub fn load(json: &str) -> Result<Sketch, String> {
        let sketch: Sketch = serde_json::from_str(json).map_err(|e| format!("This Sketch cannot be read: {e}"))?;
        if sketch.format == FORMAT { Ok(sketch) } else { Err(format!("This Sketch was saved in format {}; this Lenz reads format {FORMAT}", sketch.format)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::tests::{Files, at};

    const PYTHON: &str = "\
def shipping_cost(order, speed):
    base = order.weight * 0.5
    if speed == Speed.PICKUP:
        return 0
    if speed == Speed.EXPRESS:
        base = base * 2 + 5
    if order.total > 100:
        base = max(base - 10, 0)
    return round(base, 2)
";

    fn files() -> Files { Files::new(&[("shop/shipping.py", PYTHON)]) }

    fn unit() -> Anchor { at("shop/shipping.py", 1, 9, Some("shipping_cost")) }

    fn express() -> serde_json::Value {
        serde_json::json!({
            "case": {"subject": "speed", "value": "Speed.EXPRESS"},
            "lines": [
                {"text": "base = weight × 0.5", "origins": [{"start": 2, "end": 2}], "value": "2.0"},
                {"text": "base = base × 2 + 5", "origins": [{"start": 5, "end": 6}], "value": "9.0", "support": "verified"},
                {"text": "over 100: base − 10, at least 0", "origins": [{"start": 7, "end": 8}]},
                {"text": "return base rounded", "origins": [{"start": 9, "end": 9}], "value": "9.0"}
            ],
            "faded": [{"start": 3, "end": 4}]
        })
    }

    fn submit_value(json: &serde_json::Value, last: bool) -> Result<Sketch, Refusal> { submit(&json.to_string(), &unit(), None, &files(), last) }

    #[test]
    fn a_valid_sketch_is_accepted_with_its_summary() {
        let sketch = submit_value(&express(), false).unwrap();
        assert_eq!(sketch.case, Case { subject: "speed".into(), value: "Speed.EXPRESS".into() });
        assert_eq!(sketch.summary, Summary { unit: 9, retold: 6, faded: 2 });
        assert!(sketch.lines.iter().all(|l| l.support == Support::Verified));
        assert_eq!(sketch.lines[1].origins[0].anchor, at("shop/shipping.py", 5, 6, None));
        assert_eq!(sketch.faded, [Fade { lines: Lines { start: 3, end: 4 }, by: FadeBy::Model }]);
        let saved = serde_json::to_string(&sketch).unwrap();
        assert_eq!(Sketch::load(&saved), Ok(sketch));
        assert!(Sketch::load(&saved.replacen("\"format\":1", "\"format\":7", 1)).unwrap_err().contains("format 7"));
    }

    #[test]
    fn origins_outside_the_unit_are_refused_and_a_last_attempt_keeps_the_line_as_claimed() {
        let mut json = express();
        json["lines"][2]["origins"] = serde_json::json!([{"start": 7, "end": 8}, {"start": 12, "end": 12}]);
        json["lines"][3]["origins"] = serde_json::json!([]);
        json["faded"] = serde_json::json!([{"start": 3, "end": 5}]);
        json["case"]["value"] = "".into();
        let refusal = submit_value(&json, false).unwrap_err();
        assert_eq!(refusal.problems, [
            "case.value: must not be empty",
            "lines[2].origins[1]: lines 12–12 are outside the unit, lines 1–9 of shop/shipping.py",
            "lines[3].origins: name the unit's lines this line retells",
            "faded[0]: lines 3–5 are retold (lines 5–6), so they run for this Case; fade only lines that cannot",
        ]);
        json["case"]["value"] = "Speed.EXPRESS".into();
        let last = submit_value(&json, true).unwrap();
        let lines: Vec<_> = last.lines.iter().map(|l| (l.origins.len(), l.support)).collect();
        assert_eq!(lines, [(1, Support::Verified), (1, Support::Verified), (1, Support::Claimed), (0, Support::Claimed)]);
        assert!(last.faded.is_empty(), "a fade over retold lines is dropped");
        let gone = submit(&express().to_string(), &at("shop/gone.py", 1, 9, None), None, &files(), true).unwrap_err();
        assert_eq!(gone.problems, ["unit.file: shop/gone.py is not in the project; check the path with the project's search tools"],
            "a unit Lenz cannot find is refused even on the last attempt");
    }

    #[test]
    fn a_sketch_of_another_case_is_refused_even_on_the_last_attempt() {
        let asked = |value: &str| Case { subject: "speed".into(), value: value.into() };
        let pickup = asked("Speed.PICKUP");
        for last in [false, true] {
            let refusal = submit(&express().to_string(), &unit(), Some(&pickup), &files(), last).unwrap_err();
            assert_eq!(refusal.problems, ["case: this retells `speed = Speed.EXPRESS`; Lenz asked for `speed = Speed.PICKUP`: sketch that Case"]);
        }
        let mut spaced = express();
        spaced["case"] = serde_json::json!({"subject": " speed", "value": "Speed . EXPRESS "});
        assert!(submit(&spaced.to_string(), &unit(), Some(&asked("Speed.EXPRESS")), &files(), false).is_ok(), "spacing is not another Case");
        // A caller may pass a whole sentence or query: the Case Lenz asked for may be as long as it is.
        let long = format!("\"{}\"", "weight over 30 and ".repeat(8));
        spaced["case"] = serde_json::json!({"subject": "speed", "value": long});
        let sketch = submit(&spaced.to_string(), &unit(), Some(&asked(&long)), &files(), false).expect("the asked Case, whole");
        assert_eq!(sketch.case.value, long);
        assert!(submit(&spaced.to_string(), &unit(), None, &files(), false).is_err(), "an Agent's own stays short");
        let mut other_subject = express();
        other_subject["case"]["subject"] = "order".into();
        assert!(submit(&other_subject.to_string(), &unit(), Some(&asked("Speed.EXPRESS")), &files(), false).is_err());
    }

    #[test]
    fn editing_one_retold_line_makes_only_its_sketch_line_stale() {
        let mut files = files();
        let sketch = submit(&express().to_string(), &unit(), None, &files, false).unwrap();
        files.edit("shop/shipping.py", "base * 2 + 5", "base * 3 + 5");
        let fresh = sketch.freshness(&files);
        assert_eq!(fresh.lines, [Fresh::Current, Fresh::Stale, Fresh::Current, Fresh::Current]);
        assert_eq!(fresh.unit, Fresh::Stale, "the unit as a whole changed");
    }

    #[test]
    fn sketches_check_the_same_way_in_other_languages() {
        let java = "class Shipping {\n  double cost(Order o, Speed s) {\n    switch (s) {\n      case PICKUP: return 0;\n      default: return o.weight() * 0.5;\n    }\n  }\n}\n";
        let rust = "fn cost(order: &Order, speed: Speed) -> f64 {\n    match speed {\n        Speed::Pickup => 0.0,\n        _ => order.weight * 0.5,\n    }\n}\n";
        let files = Files::new(&[("src/main/java/Shipping.java", java), ("src/cost.rs", rust)]);
        let pickup = |start: u32, end: u32| serde_json::json!({"case": {"subject": "s", "value": "PICKUP"},
            "lines": [{"text": "return 0", "origins": [{"start": start, "end": end}], "value": "0"}], "faded": []}).to_string();
        let java_sketch = submit(&pickup(4, 4), &at("src/main/java/Shipping.java", 2, 7, Some("cost")), None, &files, false).unwrap();
        assert_eq!(java_sketch.summary, Summary { unit: 6, retold: 1, faded: 0 });
        assert!(submit(&pickup(3, 3), &at("src/cost.rs", 1, 6, Some("cost")), None, &files, false).is_ok());
        assert!(submit(&pickup(7, 7), &at("src/cost.rs", 1, 6, Some("cost")), None, &files, false).is_err());
        assert!(submit(&pickup(3, 3), &at("src/cost.rs", 1, 6, Some("price")), None, &files, false).unwrap_err().problems[0].starts_with("unit.symbol"));
    }

    #[test]
    fn the_schema_offers_no_unit_or_support_to_the_agent() {
        let schema = schema();
        assert_eq!(schema["required"], serde_json::json!(["case", "lines"]));
        let text = schema.to_string();
        assert!(!text.contains("$ref") && !text.contains("support") && !text.contains("\"unit\""), "{text}");
        assert!(schema["properties"]["lines"]["items"]["properties"]["origins"]["description"].as_str().unwrap().contains("at least one"));
    }
}
