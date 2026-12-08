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
}

impl Entry {
    /// The row both history lists show, `now` in seconds since the Unix epoch: the statement on one line, then
    /// when, how long, how many rows and how it ended.
    pub fn label(&self, now: u64) -> String {
        let age = now.saturating_sub(self.at);
        let when = match age {
            0..60 => "just now".to_owned(),
            60..3600 => format!("{} min ago", age / 60),
            3600..86400 => format!("{} h ago", age / 3600),
            _ => format!("{} d ago", age / 86400),
        };
        let rows = self.rows.map_or(String::new(), |n| format!(" · {n} {}", if n == 1 { "row" } else { "rows" }));
        let outcome = match self.outcome { Outcome::Done => "done", Outcome::Failed => "failed", Outcome::Stopped => "stopped" };
        format!("{} · {when} · {} ms{rows} · {outcome}", self.sql.split_whitespace().collect::<Vec<_>>().join(" "), self.millis)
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

    fn entry(n: u64) -> Entry { Entry { at: n, sql: format!("select {n}"), millis: n, rows: Some(1), outcome: Outcome::Done } }

    #[test]
    fn an_entry_shows_its_statement_on_one_line_with_when_time_rows_and_outcome() {
        let entry = Entry { at: 1_000, sql: "select *\r\n  from t".into(), millis: 12, rows: Some(3), outcome: Outcome::Done };
        assert_eq!(entry.label(1_000 + 7_300), "select * from t · 2 h ago · 12 ms · 3 rows · done");
        let entry = Entry { rows: None, outcome: Outcome::Stopped, ..entry };
        assert_eq!(entry.label(1_010), "select * from t · just now · 12 ms · stopped");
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
