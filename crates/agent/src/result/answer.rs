//! A chat answer: what the Agent says about the code, in Markdown, and the lines it cites. The model claims, Lenz
//! checks: every citation must name real lines of the project, so the user can open each one.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Anchor, Pinned, Problems, Refusal, Snapshot, mentions, pin, project_relative, short_name};

/// The longest answer, in characters.
pub const MAX_CHARS: usize = 24_000;
/// The most citations one answer names.
pub const MAX_CITES: usize = 30;
const WHAT: &str = "answer";

/// An answer to the user's question.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct Submission {
    /// The answer, in Markdown: plain sentences first, code in fenced blocks. Name code by its path and line, like
    /// `src/cart.ts:12`.
    pub answer: String,
    /// The lines the answer rests on, most important first; each must exist. Empty when the answer is about no
    /// particular code.
    #[serde(default)]
    pub cites: Vec<Anchor>,
}

/// A checked answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub text: String,
    /// The cited lines, each resolved against the project when the answer was accepted.
    pub cites: Vec<Pinned>,
}

pub fn schema() -> serde_json::Value { super::schema_of::<Submission>() }

/// Reads and checks an agent's `submit_answer` JSON. Normally a citation that does not resolve refuses the answer, so
/// the agent can fix it; on the `last_attempt` such a citation is dropped and the answer kept.
pub fn submit(json: &str, snapshot: &dyn Snapshot, last_attempt: bool) -> Result<Answer, Refusal> {
    let submission: Submission = super::parse(json, WHAT)?;
    let mut problems = Problems::default();
    problems.text("answer", &submission.answer, MAX_CHARS, true);
    if submission.cites.len() > MAX_CITES { problems.add("cites", format!("{} citations; keep the {MAX_CITES} that matter most", submission.cites.len())); }
    let mut lenient = Problems::default();
    let mut cites: Vec<Pinned> = Vec::new();
    for (i, cite) in submission.cites.iter().take(MAX_CITES).enumerate() {
        // A name the file does not have is the agent's own words for right lines; one it has elsewhere doubts the lines.
        let has = |name: &String| project_relative(&cite.file) && snapshot.text(&cite.file).is_some_and(|text| text.lines().any(|line| mentions(line, short_name(name))));
        let cite = &Anchor { symbol: cite.symbol.clone().filter(has), ..cite.clone() };
        let Some(pinned) = pin(cite, &format!("cites[{i}]"), snapshot, &mut lenient) else { continue };
        if !cites.iter().any(|c| c.anchor == pinned.anchor) { cites.push(pinned); }
    }
    if !last_attempt { problems.0.append(&mut lenient.0); }
    problems.finish(WHAT, Answer { text: submission.answer.trim().to_owned(), cites })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::tests::Files;

    const CART: &str = "class Cart\n  def add(item, qty)\n    count = qty.to_i\n  end\nend\n";

    fn json(answer: &str, cites: &str) -> String { format!(r#"{{"answer": {answer:?}, "cites": [{cites}]}}"#) }

    #[test]
    fn an_answer_keeps_its_text_and_the_citations_that_resolve() {
        let files = Files::new(&[("cart.rb", CART)]);
        let cite = r#"{"file": "cart.rb", "start": 2, "end": 3, "symbol": "qty"}"#;
        let answer = submit(&json("  `qty` is cast in cart.rb:3.\n", &format!("{cite}, {cite}")), &files, false).unwrap();
        assert_eq!(answer.text, "`qty` is cast in cart.rb:3.");
        assert_eq!(answer.cites.iter().map(|c| (c.anchor.file.as_str(), c.anchor.start, c.anchor.end)).collect::<Vec<_>>(), [("cart.rb", 2, 3)], "a repeated citation is kept once");
        assert!(submit(r#"{"answer": "No code needed."}"#, &files, false).unwrap().cites.is_empty());
    }

    #[test]
    fn a_citation_that_does_not_resolve_refuses_the_answer_until_the_last_attempt() {
        let files = Files::new(&[("cart.rb", CART)]);
        let cites = r#"{"file": "cart.rb", "start": 3, "end": 3}, {"file": "cart.rb", "start": 40, "end": 41}, {"file": "../etc/passwd", "start": 1, "end": 1}, {"file": "gone.rb", "start": 1, "end": 1}"#;
        let refused = submit(&json("See the cast.", cites), &files, false).unwrap_err().to_string();
        assert!(refused.starts_with("Lenz did not accept this answer."), "{refused}");
        for said in ["cites[1]: lines 40–41 do not exist: cart.rb has 5 lines", "cites[2].file: \"../etc/passwd\" is not a path inside the project", "cites[3].file: gone.rb is not in the project"] {
            assert!(refused.contains(said), "{said}: {refused}");
        }
        let kept = submit(&json("See the cast.", cites), &files, true).unwrap();
        assert_eq!(kept.cites.len(), 1, "the last attempt keeps the answer and the one real citation");
    }

    #[test]
    fn a_citation_named_by_words_the_file_does_not_have_keeps_its_lines() {
        let files = Files::new(&[("cart.rb", CART)]);
        let cite = |symbol: &str| format!(r#"{{"file": "cart.rb", "start": 3, "end": 3, "symbol": "{symbol}"}}"#);
        let kept = submit(&json("See the cast.", &cite("the cast to a number")), &files, false).unwrap();
        assert_eq!(kept.cites.iter().map(|c| (c.anchor.start, c.anchor.symbol.as_deref())).collect::<Vec<_>>(), [(3, None)]);
        let refused = submit(&json("See the cast.", &cite("Cart")), &files, false).unwrap_err().to_string();
        assert!(refused.contains("Cart is not written on lines 3–3; cart.rb has it on line 1"), "the name is elsewhere, so the lines are in doubt: {refused}");
        let outside = r#"{"file": "../etc/passwd", "start": 1, "end": 1, "symbol": "root"}"#;
        assert!(submit(&json("See it.", outside), &files, false).unwrap_err().to_string().contains("not a path inside the project"));
    }

    #[test]
    fn an_empty_oversized_or_malformed_answer_is_refused_even_on_the_last_attempt() {
        let files = Files::new(&[("cart.rb", CART)]);
        assert!(submit(&json("  ", ""), &files, true).unwrap_err().to_string().contains("answer: must not be empty"));
        let long = "x".repeat(MAX_CHARS + 1);
        assert!(submit(&json(&long, ""), &files, true).unwrap_err().to_string().contains("keep it to 24000"));
        assert!(submit("{}", &files, true).unwrap_err().to_string().contains("does not match the schema"));
        let many = vec![r#"{"file": "cart.rb", "start": 1, "end": 1}"#; MAX_CITES + 1].join(", ");
        assert!(submit(&json("Too many.", &many), &files, false).unwrap_err().to_string().contains("31 citations"));
    }
}
