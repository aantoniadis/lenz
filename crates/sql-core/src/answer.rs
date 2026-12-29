//! What sets an agent's result apart from one the user ran: who made it, what it is called, what it takes for granted, and
//! the queries the agent ran before it.
use std::time::Duration;

use crate::{Page, highlight::Lang, history::Outcome, statement::seconds};

/// Why an agent's result does not reach its table, count its rows or run again: its session is the agent's.
pub(crate) const ANSWERED: &str = "An agent's answer: run the statement yourself first";
/// The queries listed with an answer at most, the last ones.
#[cfg(all(feature = "ai", unix))]
pub(crate) const CHECKS: usize = 50;

#[derive(Clone, Debug)]
#[cfg_attr(not(all(feature = "ai", unix)), allow(dead_code, reason = "nothing makes one without agents"))]
pub struct Answer {
    /// What the agent calls it: another one of the same id takes its place.
    pub(crate) id: String,
    /// The agent's session its rows come from.
    pub(crate) session: u64,
    /// The agent's mark (`✻`, `π`) and name.
    pub mark: char,
    pub by: &'static str,
    pub title: String,
    pub assumptions: Vec<String>,
    /// What the agent ran since the user's last prompt, or since its answer before this one.
    pub checks: Vec<Check>,
}

/// A query an agent ran before its answer.
#[derive(Clone, Debug)]
pub struct Check {
    pub sql: String,
    pub elapsed: Duration,
    pub rows: Option<u64>,
    pub outcome: Outcome,
}

#[cfg_attr(not(all(feature = "ai", unix)), allow(dead_code, reason = "nothing makes one without agents"))]
impl Answer {
    /// The line under the result tabs: whose it is, what it assumes, and what was run before it.
    pub fn line(&self) -> String {
        let mut line = format!("{} {}", self.mark, self.by);
        if !self.assumptions.is_empty() { line += &format!(" assumes: {}", self.assumptions.join("; ")); }
        match self.checks.len() { 0 => {}, 1 => line += " · 1 query before this answer", n => line += &format!(" · {n} queries before this answer") }
        line
    }

    /// The answer in full, as About This Answer shows it.
    pub(crate) fn pages(&self, sql: &str) -> Vec<Page> {
        let mut about = format!("{}\n\n{} wrote this query. Lenz has not checked that it answers your question.\n", self.title, self.by);
        about += &if self.assumptions.is_empty() { "\nIt named no assumptions.\n".to_owned() }
            else { format!("\nIt assumes:\n{}", self.assumptions.iter().map(|a| format!("  • {a}\n")).collect::<String>()) };
        let mut pages = vec![Page { label: "Answer".into(), text: about, lang: Lang::Plain }, Page { label: "SQL".into(), text: format!("{sql}\n"), lang: Lang::Sql }];
        if !self.checks.is_empty() {
            let each = self.checks.iter().enumerate().map(|(n, c)| {
                let rows = c.rows.map_or(String::new(), |r| format!(" · {r} {}", if r == 1 { "row" } else { "rows" }));
                let ended = match c.outcome { Outcome::Done => "", Outcome::Failed => " · failed", Outcome::Stopped => " · stopped" };
                format!("-- {} · {}{rows}{ended}\n{};\n", n + 1, seconds(c.elapsed), c.sql)
            }).collect::<Vec<_>>().join("\n");
            pages.push(Page { label: format!("Queries Before It ({})", self.checks.len()), text: each, lang: Lang::Sql });
        }
        pages
    }
}
