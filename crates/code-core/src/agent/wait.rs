//! What shows while the user waits for an Agent, the same for a chat question, a Lineage and a Sketch: what it does
//! now, how long it has taken and what it used. The steps it finished are the question's own log. Adapters draw the
//! line with a light that moves over it ([`glow`]), so a long silence still reads as work.
use std::time::{Duration, Instant};

use lenz_agent::run::Progress;
use lenz_content::theme::{self, Palette};

use super::lineage::Status;

/// How often an adapter draws the moving light anew.
pub const TICK: Duration = Duration::from_millis(80);
/// The finished steps shown above the line, the newest last.
pub const STEPS: usize = 4;
/// Columns the light moves in a second, and half its width.
const SPEED: f32 = 22.0;
const REACH: f32 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Doing { Asked, Thinking, Writing, Queued }

/// One question's wait, from when it was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wait {
    since: Instant,
    doing: Doing,
    tokens: u64,
}

impl Default for Wait {
    fn default() -> Wait { Wait { since: Instant::now(), doing: Doing::Asked, tokens: 0 } }
}

impl Wait {
    /// Takes in what the run reported.
    pub fn saw(&mut self, progress: &Progress) {
        match progress {
            Progress::Text(_) => self.doing = Doing::Writing,
            Progress::Tool { .. } => self.doing = Doing::Thinking,
            Progress::Waiting => self.doing = Doing::Queued,
            Progress::Usage(used) => {
                self.tokens = used.total();
                // The question before this one ended: this one is asked now.
                if self.doing == Doing::Queued { self.doing = Doing::Asked; }
            }
        }
    }

    /// The line for a question that is `status`; None once it no longer runs, or while it waits for the user.
    pub fn line(&self, status: &Status) -> Option<String> {
        match status {
            Status::Preparing => Some("Gathering the code…".into()),
            Status::Asking { agent } => Some(match self.doing {
                Doing::Asked => format!("Asking {agent}…"),
                Doing::Thinking => format!("{agent} is thinking…"),
                Doing::Writing => format!("{agent} is writing…"),
                Doing::Queued => "Waiting for the question before this one…".into(),
            }),
            Status::Confirming | Status::Done | Status::Failed(_) | Status::Cancelled => None,
        }
    }

    /// How long it has taken at `now`, and what it used: `1 m 04 s · 12,300 tokens`.
    pub fn meter(&self, now: Instant) -> String {
        let seconds = now.saturating_duration_since(self.since).as_secs();
        let time = if seconds < 60 { format!("{seconds} s") } else { format!("{} m {:02} s", seconds / 60, seconds % 60) };
        if self.tokens == 0 { time } else { format!("{time} · {} tokens", lenz_agent::trial::thousands(self.tokens)) }
    }

    /// When the question was asked: the light's clock.
    pub fn since(&self) -> Instant { self.since }
}

/// How lit column `at` of a line of `cols` columns is, from 0 to 1, `elapsed` after the question was asked: a soft
/// light that crosses the line from its first column to its last, then starts again.
pub fn glow(at: usize, cols: usize, elapsed: Duration) -> f32 {
    let span = cols as f32 + 4.0 * REACH;
    let middle = (elapsed.as_secs_f32() * SPEED) % span - REACH;
    let near = 1.0 - ((at as f32 - middle).abs() / REACH).min(1.0);
    near * near * (3.0 - 2.0 * near)
}

/// The colour of column `at` of a line of `cols` columns on `ground`, with the light where it is after `elapsed`.
pub fn color(p: &Palette, ground: u32, at: usize, cols: usize, elapsed: Duration) -> u32 {
    theme::mix(super::chat::rows::quiet(p, ground), p.fg, glow(at, cols, elapsed))
}

/// Lets through of a run's reports the ones that change what shows: a model's words arrive piece by piece, and only
/// the first says it writes.
#[derive(Default)]
pub struct News { writing: bool }

impl News {
    pub fn is(&mut self, progress: &Progress) -> bool {
        let text = matches!(progress, Progress::Text(_));
        !(std::mem::replace(&mut self.writing, text) && text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lenz_agent::endpoint::Usage;

    fn tool(name: &str, summary: &str, is_error: bool) -> Progress { Progress::Tool { name: name.into(), summary: summary.into(), is_error } }

    #[test]
    fn the_line_says_what_the_agent_does_now_how_long_and_what_it_used() {
        let mut wait = Wait::default();
        let asking = Status::Asking { agent: "local".into() };
        let at = |s| wait.since + Duration::from_secs(s);
        let (soon, late) = (at(7), at(124));
        assert_eq!(wait.line(&Status::Preparing).as_deref(), Some("Gathering the code…"));
        assert_eq!(wait.line(&asking).as_deref(), Some("Asking local…"));
        assert_eq!((wait.meter(soon), wait.meter(late)), ("7 s".into(), "2 m 04 s".into()));
        wait.saw(&Progress::Waiting);
        assert_eq!(wait.line(&asking).as_deref(), Some("Waiting for the question before this one…"));
        wait.saw(&Progress::Usage(Usage { input: 4000, cached: 0, output: 210, cost: None }));
        assert_eq!(wait.line(&asking).as_deref(), Some("Asking local…"));
        assert_eq!(wait.meter(soon), "7 s · 4,210 tokens");
        wait.saw(&tool("read", "a.rb:1–3", false));
        assert_eq!(wait.line(&asking).as_deref(), Some("local is thinking…"));
        wait.saw(&Progress::Text("It".into()));
        assert_eq!(wait.line(&asking).as_deref(), Some("local is writing…"));
        for ended in [Status::Confirming, Status::Done, Status::Cancelled, Status::Failed("no".into())] { assert_eq!(wait.line(&ended), None); }
    }

    #[test]
    fn a_finished_step_reads_as_what_was_done() {
        let step = |name, summary, bad| tool(name, summary, bad).step();
        assert_eq!(step("read", "src/a.rb:1–30", false).as_deref(), Some("Read src/a.rb:1–30"));
        assert_eq!(step("search", "qty in src", false).as_deref(), Some("Searched qty in src"));
        assert_eq!(step("search", "files in src", false).as_deref(), Some("Listed files in src"));
        assert_eq!(step("read", "../x:1–2", true).as_deref(), Some("Read ../x:1–2 (refused)"));
        assert_eq!(step("submit_answer", "", true).as_deref(), Some("Lenz sent the result back to be corrected"));
        assert_eq!(step("read", "{\"end\":400,\"file\":\"a.rb\"}", true).as_deref(), Some("Read refused, trying again"));
        assert_eq!(step("web_search", "rust", false).as_deref(), Some("web_search rust"));
        assert_eq!((Progress::Text("x".into()).step(), Progress::Waiting.step()), (None, None));
        // Every tool an Agent has is put in words, never by its name.
        for tool in lenz_agent::tools::Tool::READING { assert!(!step(tool.name(), "x", false).unwrap().starts_with(tool.name()), "{}", tool.name()); }
    }

    #[test]
    fn the_light_crosses_the_whole_line_and_starts_again() {
        let cols = 30;
        let brightest = |ms| (0..cols).max_by(|a, b| glow(*a, cols, Duration::from_millis(ms)).total_cmp(&glow(*b, cols, Duration::from_millis(ms)))).unwrap();
        assert!(brightest(400) < brightest(800) && brightest(800) < brightest(1400));
        for at in 0..cols { assert!((0..3000).step_by(40).any(|ms| glow(at, cols, Duration::from_millis(ms)) > 0.8), "column {at} is never lit"); }
        assert!((0..9000).step_by(40).all(|ms| (0..cols).all(|at| (0.0..=1.0).contains(&glow(at, cols, Duration::from_millis(ms))))));
        assert!(glow(0, 0, Duration::ZERO) <= 1.0);
    }

    #[test]
    fn a_stream_of_words_is_reported_once_until_something_else_happens() {
        let mut news = News::default();
        let seen: Vec<bool> = [Progress::Text("a".into()), Progress::Text("b".into()), Progress::Waiting, Progress::Waiting, Progress::Text("c".into()), Progress::Text("d".into())].iter().map(|p| news.is(p)).collect();
        assert_eq!(seen, [true, false, true, true, true, false]);
    }
}
