//! Per-connection query history: the last [`LIMIT`] statements with when they ran, their client time, row count and
//! outcome, one JSON line each in Lenz SQL's state folder. Never result values or passwords.
use std::{collections::VecDeque, io::Write, path::{Path, PathBuf}};

pub const LIMIT: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Outcome {
    Done,
    Failed,
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    /// Seconds since the Unix epoch.
    pub at: u64,
    pub sql: String,
    /// Client time until it finished or its first page arrived, in milliseconds.
    pub millis: u64,
    /// Rows fetched with the first page, or rows changed.
    pub rows: Option<u64>,
    pub outcome: Outcome,
    /// The agent that ran it, by its name; none: the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

/// A row of the history lists: a statement on one line and, newest run first told, when, how long, how many rows, how it
/// ended and how many times it ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub sql: String,
    pub detail: String,
    pub failed: bool,
}

impl Entry {
    /// Its row, `now` in seconds since the Unix epoch, for a statement run `runs` times.
    pub fn row(&self, now: u64, runs: usize) -> Row {
        let when = ago(now.saturating_sub(self.at));
        let rows = self.rows.map_or(String::new(), |n| format!(" · {n} {}", if n == 1 { "row" } else { "rows" }));
        let outcome = match self.outcome { Outcome::Done => "done", Outcome::Failed => "failed", Outcome::Stopped => "stopped" };
        let by = self.by.as_ref().map_or(String::new(), |who| format!(" · {who}"));
        let runs = if runs > 1 { format!(" · run {runs} times") } else { String::new() };
        Row { sql: self.sql.split_whitespace().collect::<Vec<_>>().join(" "), detail: format!("{when} · {} ms{rows} · {outcome}{runs}{by}", self.millis), failed: self.outcome == Outcome::Failed }
    }
}

/// How long ago `age` seconds were, in words.
pub(crate) fn ago(age: u64) -> String {
    match age {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", age / 60),
        3600..86400 => format!("{} h ago", age / 3600),
        _ => format!("{} d ago", age / 86400),
    }
}

/// One connection's history, oldest first, and the file it is kept in (none: memory only).
#[derive(Debug, Default)]
pub struct History {
    file: Option<PathBuf>,
    entries: VecDeque<Entry>,
    /// Lines in the file; past [`LIMIT`] plus a margin it is rewritten with the kept entries.
    lines: usize,
}

/// A file name for `connection` that any name maps to safely and distinctly.
fn file_name(connection: &str) -> String {
    let readable: String = connection.chars().take(40).map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    // FNV-1a: stable across builds, unlike the standard hasher.
    let hash = connection.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    format!("{readable}-{hash:016x}.jsonl")
}

impl History {
    /// `connection`'s history from folder `dir`.
    pub fn open(dir: Option<&Path>, connection: &str) -> Self {
        let file = dir.map(|d| d.join(file_name(connection)));
        let text = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        let mut entries: VecDeque<Entry> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
        let lines = text.lines().count();
        while entries.len() > LIMIT { entries.pop_front(); }
        Self { file, entries, lines }
    }

    /// Each statement's newest run, newest first, and how many of the kept runs are of it; `matches` picks statements.
    pub fn statements(&self, matches: impl Fn(&str) -> bool) -> Vec<(&Entry, usize)> {
        let mut at: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        let mut rows: Vec<(&Entry, usize)> = Vec::new();
        for entry in self.entries().filter(|e| matches(&e.sql)) {
            match at.entry(entry.sql.as_str()) {
                std::collections::hash_map::Entry::Occupied(row) => if let Some(row) = rows.get_mut(*row.get()) { row.1 += 1; },
                std::collections::hash_map::Entry::Vacant(row) => { row.insert(rows.len()); rows.push((entry, 1)); }
            }
        }
        rows
    }

    /// Newest first.
    pub fn entries(&self) -> impl ExactSizeIterator<Item = &Entry> + DoubleEndedIterator {
        self.entries.iter().rev()
    }

    pub fn len(&self) -> usize { self.entries.len() }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }

    /// Keeps `entry`, dropping the oldest past [`LIMIT`]; a file that cannot be written leaves it in memory alone.
    pub fn add(&mut self, entry: Entry) -> Result<(), String> {
        let line = serde_json::to_string(&entry).map_err(|e| e.to_string())?;
        self.entries.push_back(entry);
        if self.entries.len() > LIMIT { self.entries.pop_front(); }
        let Some(file) = &self.file else { return Ok(()) };
        if let Some(dir) = file.parent() { lenz_content::write::private_dir_builder().recursive(true).create(dir).map_err(|e| e.to_string())?; }
        if self.lines >= LIMIT + LIMIT / 10 {
            // Rewritten whole, the newest kept, by a rename: a crash meanwhile leaves the old file.
            let text: String = self.entries.iter().filter_map(|e| serde_json::to_string(e).ok()).map(|l| l + "\n").collect();
            lenz_content::write::put(file, &lenz_content::write::Entry::File { bytes: text.into_bytes(), mode: Some(0o600) }).map_err(|e| e.to_string())?;
            self.lines = self.entries.len();
        } else {
            let mut out = lenz_content::write::private_file_options().append(true).create(true).open(file).map_err(|e| e.to_string())?;
            out.write_all(format!("{line}\n").as_bytes()).map_err(|e| e.to_string())?;
            self.lines += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(n: u64) -> Entry { Entry { at: n, sql: format!("select {n}"), millis: n, rows: Some(1), outcome: Outcome::Done, by: None } }

    #[test]
    fn an_entry_shows_its_statement_on_one_line_with_when_time_rows_and_outcome() {
        let entry = Entry { at: 1_000, sql: "select *\r\n  from t".into(), millis: 12, rows: Some(3), outcome: Outcome::Done, by: None };
        assert_eq!(entry.row(1_000 + 7_300, 1), Row { sql: "select * from t".into(), detail: "2 h ago · 12 ms · 3 rows · done".into(), failed: false });
        assert_eq!(entry.row(1_010, 3).detail, "just now · 12 ms · 3 rows · done · run 3 times");
        let entry = Entry { rows: None, outcome: Outcome::Stopped, ..entry };
        assert_eq!(entry.row(1_010, 1).detail, "just now · 12 ms · stopped");
    }

    #[test]
    fn a_statement_run_again_is_one_row_with_its_newest_run() {
        let mut history = History::default();
        for (at, sql) in [(1, "select 1"), (2, "select 2"), (3, "select 1"), (4, "select 1")] { history.add(Entry { sql: sql.into(), ..entry(at) }).unwrap(); }
        let rows = |history: &History, text: &str| history.statements(|sql| sql.contains(text)).into_iter().map(|(e, runs)| (e.at, e.sql.clone(), runs)).collect::<Vec<_>>();
        assert_eq!(rows(&history, "select"), [(4, "select 1".into(), 3), (2, "select 2".into(), 1)]);
        assert_eq!(rows(&history, "2"), [(2, "select 2".into(), 1)]);
        assert_eq!(history.len(), 4, "every run is kept");
    }

    #[test]
    fn history_keeps_the_newest_thousand_across_restarts_in_a_private_file() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("history");
        let mut history = History::open(Some(&folder), "Orders / prod");
        for n in 1..=1001 { history.add(entry(n)).unwrap(); }
        assert_eq!(history.len(), LIMIT);
        assert_eq!(history.entries().next().unwrap().sql, "select 1001", "newest first");
        assert_eq!(history.entries().last().unwrap().sql, "select 2", "the 1,001st entry dropped the oldest");
        for n in 1002..=1200 { history.add(entry(n)).unwrap(); }
        let again = History::open(Some(&folder), "Orders / prod");
        assert_eq!(again.entries().map(|e| e.at).collect::<Vec<_>>(), (201..=1200).rev().collect::<Vec<_>>());
        let files: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(files.len(), 1);
        assert!(files[0].starts_with("Orders___prod-") && files[0].ends_with(".jsonl"), "{files:?}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(folder.join(&files[0])).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(History::open(Some(&folder), "Orders _ prod").is_empty(), "a similar name is another file");
    }
}
