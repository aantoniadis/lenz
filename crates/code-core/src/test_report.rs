//! Test results: the reporters Lenz loads into a run of RSpec, Minitest, pytest or unittest, and the reader for what they write.
//!
//! A run gets `RUBYOPT="<existing> -r<installed reporter>"` and `LENZ_TEST_REPORT=<private file>`. The reporter
//! appends one JSON object per line to that file: a start event, one event per example (where it is defined, its
//! status and, when two values differed, both of them ready to diff) and a finish event. It is inert without
//! `LENZ_TEST_REPORT`, requires no gem, and never changes the run's output or exit status; see the reporter itself.
//! pytest loads its own through `PYTHONPATH` and `PYTEST_PLUGINS`, unittest and Django through a `sitecustomize`; Vitest, Jest, Node's own runner and Bats are given theirs by an option.
//! These also say when a test begins.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::test_results::Extent;

mod blood;
#[cfg(all(test, unix))]
mod bats;
mod bun;
pub(crate) mod cpp;
mod dbt;
pub(crate) mod cargo;
pub(crate) mod go;
pub(crate) mod java;
mod rattle;
#[cfg(test)]
mod javascript;
#[cfg(test)]
mod pytest;
#[cfg(test)]
mod unittest;

pub use blood::BloodTap;
pub use bun::BunTap;
pub use cpp::{CppCase, CppTap};
pub use dbt::DbtTap;
pub use java::{JavaResults, JavaTap};
pub use rattle::RattleTap;

/// A test run whose results Lenz reads itself, on the terminal's thread, and turns into the lines of the run's report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tap {
    Go(GoTap),
    Java(JavaTap),
    Bun(BunTap),
    Blood(BloodTap),
    Rattle(RattleTap),
    Cargo(Box<CargoTap>),
    Cpp(CppTap),
    Dbt(DbtTap),
}

/// What reads them.
pub(crate) enum Tapped {
    Go(Box<go::GoText>),
    Java(Box<java::JavaText>),
    /// Written once, when it is over.
    Bun(BunTap),
    /// The same.
    Blood(BloodTap),
    Rattle(Box<rattle::RattleText>),
    Cargo(Box<cargo::CargoText>),
    Cpp(Box<cpp::CppText>),
    Dbt(Box<dbt::DbtText>),
}

impl Tapped {
    pub(crate) fn new(tap: &Tap) -> std::io::Result<Self> {
        Ok(match tap { Tap::Dbt(tap) => Self::Dbt(Box::new(dbt::DbtText::new(tap)?)), Tap::Go(tap) => Self::Go(Box::new(go::GoText::new(tap)?)), Tap::Java(tap) => Self::Java(Box::new(java::JavaText::new(tap)?)), Tap::Bun(tap) => Self::Bun(tap.clone()), Tap::Blood(tap) => Self::Blood(tap.clone()), Tap::Rattle(tap) => Self::Rattle(Box::new(rattle::RattleText::new(tap)?)), Tap::Cpp(tap) => Self::Cpp(Box::new(cpp::CppText::new(tap)?)), Tap::Cargo(tap) => Self::Cargo(Box::new(cargo::CargoText::new(tap)?)) })
    }

    /// The next of what the program printed. An error is the report's: nothing more can be written there.
    pub(crate) fn read(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        match self { Self::Go(text) => text.read(bytes), Self::Java(text) => { text.printed(); Ok(()) }, Self::Dbt(text) => { text.printed(); Ok(()) }, Self::Bun(_) | Self::Blood(_) => Ok(()), Self::Rattle(text) => text.read(bytes), Self::Cargo(text) => text.read(bytes), Self::Cpp(text) => text.read(bytes) }
    }

    /// When to [`Self::look`] next, from now, if at all.
    pub(crate) fn due(&self) -> Option<std::time::Duration> {
        match self { Self::Go(_) | Self::Bun(_) | Self::Blood(_) | Self::Rattle(_) | Self::Cargo(_) | Self::Cpp(_) => None, Self::Java(text) => text.due(), Self::Dbt(text) => text.due() }
    }

    pub(crate) fn look(&mut self) -> std::io::Result<bool> {
        match self { Self::Go(_) | Self::Bun(_) | Self::Blood(_) | Self::Rattle(_) | Self::Cargo(_) | Self::Cpp(_) => Ok(false), Self::Java(text) => text.look(), Self::Dbt(text) => text.look() }
    }

    /// The program ended.
    pub(crate) fn end(&mut self) -> std::io::Result<()> {
        match self { Self::Go(text) => text.end(), Self::Java(text) => text.look().map(drop), Self::Dbt(text) => text.end(), Self::Bun(tap) => tap.end(), Self::Blood(tap) => tap.end(), Self::Rattle(text) => text.end(), Self::Cargo(text) => text.end(), Self::Cpp(text) => text.end() }
    }
}

/// A run whose own text says its results ([`go::GoText`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoTap {
    pub file: PathBuf,
    /// The folder the run starts in.
    pub cwd: PathBuf,
    /// Its module's folder and name.
    pub home: PathBuf,
    pub module: String,
    /// The folder of the only package it tests; else each package's results wait for the line that names it.
    pub package: Option<PathBuf>,
}

/// A run of `cargo test` ([`cargo::CargoText`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CargoTap {
    pub file: PathBuf,
    /// The packages it may test.
    pub workspace: crate::run_config::rust::manifest::Workspace,
    /// The only package and program it tests, by their places in `workspace`.
    pub only: Option<(usize, usize)>,
    /// The test programs keep what the tests print until they end.
    pub captured: bool,
}

/// Ruby's reporter: the name it is loaded by, and its text.
pub(crate) const RUBY: (&str, &str) = ("lenz_test_reporter.rb", include_str!("test_report/lenz_test_reporter.rb"));
/// pytest's and unittest's, each after what both of them use, and what loads the latter.
pub(crate) const PYTEST: (&str, &str) = ("lenz_pytest.py", concat!(include_str!("test_report/lenz_python.py"), include_str!("test_report/lenz_pytest.py")));
pub(crate) const UNITTEST: (&str, &str) = ("lenz_unittest.py", concat!(include_str!("test_report/lenz_python.py"), include_str!("test_report/lenz_unittest.py")));
pub(crate) const SITE: (&str, &str) = ("sitecustomize.py", include_str!("test_report/sitecustomize.py"));
/// Bats' formatter, a program of its own.
pub(crate) const BATS: (&str, &str) = ("lenz_bats.sh", include_str!("test_report/lenz_bats.sh"));
/// Those of Vitest, Jest and Node's own runner, each after what all of them use.
pub(crate) const VITEST: (&str, &str) = ("lenz_vitest.cjs", concat!(include_str!("test_report/lenz_js.cjs"), include_str!("test_report/lenz_vitest.cjs")));
pub(crate) const JEST: (&str, &str) = ("lenz_jest.cjs", concat!(include_str!("test_report/lenz_js.cjs"), include_str!("test_report/lenz_jest.cjs")));
pub(crate) const NODE: (&str, &str) = ("lenz_node.cjs", concat!(include_str!("test_report/lenz_js.cjs"), include_str!("test_report/lenz_node.cjs")));
/// A longer line (the reporter bounds each value to 8 MiB) is skipped and counted.
const LINE_LIMIT: usize = 20 << 20;
/// Bytes accepted from one run's report; later output is ignored and flagged.
const RUN_LIMIT: u64 = 64 << 20;
const CHUNK: usize = 64 << 10;

/// Writes a reporter into `cache_dir` once (atomically) and returns its path, whose folder names its content so a running
/// test never sees the file change under it. `apart` says which bytes its language splits the path at, with no quoting: a
/// path that holds one is refused (`InvalidInput`) rather than handed to a run it would break.
pub(crate) fn install(cache_dir: &Path, (name, text): (&str, &str), apart: fn(&u8) -> bool) -> std::io::Result<PathBuf> {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(text.as_bytes());
    let short = crate::index_cache::hex(digest.get(..6).unwrap_or_default());
    let path = cache_dir.join(format!("lenz-reporter-{short}")).join(name);
    if path.as_os_str().as_encoded_bytes().iter().any(apart) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{} is a path that a test run cannot be given", cache_dir.display())));
    }
    if std::fs::read(&path).is_ok_and(|bytes| bytes == text.as_bytes()) {
        return Ok(path);
    }
    crate::index_cache::atomic_write(&path, &[text.as_bytes()])?;
    Ok(path)
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "event", rename_all = "lowercase")]
pub(crate) enum Event {
    Start { framework: String },
    /// A test begins; one that never ends did not finish.
    Begin { file: PathBuf, line: u32, name: String },
    /// What began is over and has no result of its own: a group of tests.
    End { file: PathBuf, name: String },
    Example(Example),
    Finish { examples: u64, failures: u64 },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct Example {
    /// Where the example is defined: RSpec's example location, Minitest's test method (or `test` block).
    pub(crate) file: PathBuf,
    pub(crate) line: u32,
    pub(crate) name: String,
    pub(crate) status: Status,
    #[serde(default)]
    pub(crate) duration: f64,
    #[serde(default)]
    pub(crate) message: Option<String>,
    /// Set when a failed comparison left two values to diff.
    #[serde(default)]
    pub(crate) kind: Option<ValueKind>,
    #[serde(default)]
    pub(crate) expected: Option<String>,
    #[serde(default)]
    pub(crate) actual: Option<String>,
    /// Either value was cut at 8 MiB.
    #[serde(default)]
    pub(crate) truncated: bool,
    /// The failure's frames inside the project (vendor and gem paths excluded), at most 50.
    #[serde(default)]
    pub(crate) backtrace: Vec<Frame>,
    /// The project file read during the example whose JSON equals the expected value.
    #[serde(default)]
    pub(crate) fixture: Option<PathBuf>,
    #[serde(default)]
    pub(crate) extent: Extent,
    /// For what kept a package from running: a file of its, where the error may be another's.
    #[serde(default)]
    pub(crate) package: Option<PathBuf>,
    /// More about a result that was reported before.
    #[serde(default)]
    pub(crate) again: bool,
}

impl Example {
    /// The result of a test that began and never ended.
    pub(crate) fn unfinished(file: PathBuf, line: u32, name: String) -> Self {
        Self { file, line, name, status: Status::Error, duration: 0.0, message: Some(go::UNFINISHED.into()), kind: None, expected: None, actual: None, truncated: false, backtrace: Vec::new(),
            fixture: None, extent: Extent::Test, package: None, again: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Status {
    Passed,
    Failed,
    Pending,
    Skipped,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ValueKind {
    /// Both values are JSON documents, pretty-printed with two-space indentation in their key order.
    Json,
    /// Strings as they were, or the values' `pretty_inspect`.
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Frame {
    pub(crate) file: PathBuf,
    pub(crate) line: u32,
    #[serde(default)]
    pub(crate) label: String,
}

/// Follows one run's report file as it grows. Holds an incomplete trailing line until the rest arrives, and is
/// bounded: an oversized line is skipped, and the run stops being read after `RUN_LIMIT` bytes.
pub(crate) struct Reader {
    path: PathBuf,
    offset: u64,
    partial: Vec<u8>,
    /// Discarding the rest of an oversized line.
    skipping: bool,
    accepted: u64,
    malformed: u64,
    oversized: u64,
    capped: bool,
}

impl Reader {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path, offset: 0, partial: Vec::new(), skipping: false, accepted: 0, malformed: 0, oversized: 0, capped: false }
    }

    /// Lines that were not an event this reader knows.
    pub(crate) fn malformed(&self) -> u64 { self.malformed }
    /// Lines skipped for exceeding `LINE_LIMIT`.
    pub(crate) fn oversized(&self) -> u64 { self.oversized }
    /// The run wrote more than `RUN_LIMIT` bytes; nothing after that was read.
    pub(crate) fn capped(&self) -> bool { self.capped }

    /// The events completed since the last poll. A report that does not exist yet has none.
    pub(crate) fn poll(&mut self) -> std::io::Result<Vec<Event>> {
        let mut events = Vec::new();
        if self.capped {
            return Ok(events);
        }
        let mut file = match File::open(&self.path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(events),
            Err(e) => return Err(e),
        };
        let len = file.metadata()?.len();
        if len < self.offset {
            // Replaced or truncated: a new report starts.
            self.offset = 0;
            self.partial.clear();
            self.skipping = false;
        }
        if len == self.offset {
            return Ok(events);
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut chunk = vec![0; CHUNK];
        loop {
            let room = RUN_LIMIT.saturating_sub(self.accepted);
            if room == 0 {
                self.capped = true;
                self.partial = Vec::new();
                break;
            }
            let want = usize::try_from(room).map_or(CHUNK, |room| room.min(CHUNK));
            let Some(buffer) = chunk.get_mut(..want) else { break };
            let read = match file.read(buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            self.offset += read as u64;
            self.accepted += read as u64;
            if let Some(bytes) = chunk.get(..read) {
                self.consume(bytes, &mut events);
            }
        }
        Ok(events)
    }

    fn consume(&mut self, mut bytes: &[u8], events: &mut Vec<Event>) {
        while !bytes.is_empty() {
            let Some(end) = bytes.iter().position(|&b| b == b'\n') else {
                if !self.skipping {
                    if self.partial.len() + bytes.len() > LINE_LIMIT {
                        self.oversized += 1;
                        self.partial = Vec::new();
                        self.skipping = true;
                    } else {
                        self.partial.extend_from_slice(bytes);
                    }
                }
                return;
            };
            let (line, rest) = bytes.split_at(end);
            bytes = rest.get(1..).unwrap_or_default();
            if self.skipping {
                self.skipping = false;
            } else if self.partial.len() + line.len() > LINE_LIMIT {
                self.oversized += 1;
                self.partial = Vec::new();
            } else if self.partial.is_empty() {
                self.parse(line, events);
            } else {
                let mut whole = std::mem::take(&mut self.partial);
                whole.extend_from_slice(line);
                self.parse(&whole, events);
            }
        }
    }

    fn parse(&mut self, line: &[u8], events: &mut Vec<Event>) {
        if line.iter().all(u8::is_ascii_whitespace) {
            return;
        }
        // A test may say what is not text.
        match serde_json::from_str(&String::from_utf8_lossy(line)) {
            Ok(event) => events.push(event),
            Err(_) => self.malformed += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Output};

    fn append(path: &Path, bytes: &[u8]) {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
        file.write_all(bytes).unwrap();
    }

    const START: &str = r#"{"event":"start","framework":"rspec","pid":7}"#;
    const FINISH: &str = r#"{"event":"finish","examples":1,"failures":0,"duration":0.5}"#;

    #[test]
    fn test_report_reader_joins_partial_lines_across_polls() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.jsonl");
        let mut reader = Reader::new(path.clone());
        assert_eq!(reader.poll().unwrap(), vec![], "a report not written yet has no events");
        let example = r#"{"event":"example","file":"/p/spec/a_spec.rb","line":3,"name":"A works","status":"passed","duration":0.01,"message":null,"kind":null,"expected":null,"actual":null,"truncated":false,"backtrace":[],"fixture":null}"#;
        append(&path, format!("{START}\n{}", &example[..40]).as_bytes());
        assert_eq!(reader.poll().unwrap(), vec![Event::Start { framework: "rspec".into() }]);
        assert_eq!(reader.poll().unwrap(), vec![], "nothing new");
        append(&path, &example.as_bytes()[40..]);
        assert_eq!(reader.poll().unwrap(), vec![], "the line is not complete yet");
        append(&path, format!("\n{FINISH}\n").as_bytes());
        let events = reader.poll().unwrap();
        let [Event::Example(e), Event::Finish { examples: 1, failures: 0 }] = events.as_slice() else { panic!("{events:?}") };
        assert_eq!((e.file.as_path(), e.line, e.name.as_str(), e.status), (Path::new("/p/spec/a_spec.rb"), 3, "A works", Status::Passed));
        assert_eq!((reader.malformed(), reader.oversized(), reader.capped()), (0, 0, false));
    }

    #[test]
    fn test_report_reader_counts_malformed_lines_and_keeps_going() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.jsonl");
        append(&path, format!("not json\n{{\"event\":\"mystery\"}}\n\n{START}\n{{\"event\":\"finish\"\n{FINISH}\r\n").as_bytes());
        let mut reader = Reader::new(path);
        assert_eq!(reader.poll().unwrap(), vec![Event::Start { framework: "rspec".into() }, Event::Finish { examples: 1, failures: 0 }]);
        assert_eq!(reader.malformed(), 3, "unparsable, unknown event and incomplete object; the blank line is not counted");
    }

    #[test]
    fn test_report_reader_skips_an_oversized_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.jsonl");
        let mut reader = Reader::new(path.clone());
        append(&path, format!("{START}\n").as_bytes());
        // Longer than the limit, written in pieces so the reader meets it across polls and chunks.
        let piece = vec![b'x'; LINE_LIMIT / 4 + 1];
        for _ in 0..4 {
            append(&path, &piece);
            reader.poll().unwrap();
        }
        append(&path, format!("tail\n{FINISH}\n").as_bytes());
        assert_eq!(reader.poll().unwrap(), vec![Event::Finish { examples: 1, failures: 0 }]);
        assert_eq!((reader.oversized(), reader.malformed()), (1, 0));
        // An oversized line that arrives whole is skipped too.
        append(&path, &[vec![b'y'; LINE_LIMIT + 1], b"\n".to_vec(), format!("{START}\n").into_bytes()].concat());
        assert_eq!(reader.poll().unwrap(), vec![Event::Start { framework: "rspec".into() }]);
        assert_eq!(reader.oversized(), 2);
        assert!(reader.partial.capacity() <= LINE_LIMIT + CHUNK, "the skipped line is not held");
    }

    #[test]
    fn test_report_reader_stops_at_the_run_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.jsonl");
        let line = format!("{START}\n");
        let count = usize::try_from(RUN_LIMIT).unwrap() / line.len() + 10;
        append(&path, line.repeat(count).as_bytes());
        let mut reader = Reader::new(path.clone());
        let events = reader.poll().unwrap();
        assert!(reader.capped());
        assert_eq!(events.len(), usize::try_from(RUN_LIMIT).unwrap() / line.len(), "every complete line before the limit");
        append(&path, line.as_bytes());
        assert_eq!(reader.poll().unwrap(), vec![], "nothing is accepted after the limit");
    }

    #[test]
    fn test_report_install_writes_once_under_a_content_name() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let install = |cache: &Path| install(cache, RUBY, u8::is_ascii_whitespace);
        let path = install(&cache).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), RUBY.1);
        let folder = path.parent().unwrap().file_name().unwrap().to_str().unwrap();
        assert!(folder.starts_with("lenz-reporter-") && folder.len() == "lenz-reporter-".len() + 12 && path.ends_with(RUBY.0), "{path:?}");
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(install(&cache).unwrap(), path);
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), modified, "an intact copy is not rewritten");
        std::fs::write(&path, "damaged").unwrap();
        assert_eq!(install(&cache).unwrap(), path);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), RUBY.1, "a damaged copy is replaced");
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1, "no temporary file is left");
        assert_ne!(super::install(&cache, PYTEST, |_| false).unwrap().parent(), path.parent());
        let spaced = install(&dir.path().join("my cache")).unwrap_err();
        assert_eq!(spaced.kind(), std::io::ErrorKind::InvalidInput);
        assert!(!dir.path().join("my cache").exists());
    }

    // --- the reporter in real runs ------------------------------------------------------------------------------

    fn have(program: &str, args: &[&str]) -> bool {
        let found = Command::new(program).args(args).output().is_ok_and(|o| o.status.success());
        if !found {
            eprintln!("skipping: `{program}` is not available");
        }
        found
    }

    struct Project {
        _dir: tempfile::TempDir,
        root: PathBuf,
        reporter: PathBuf,
    }

    impl Project {
        fn new(files: &[(&str, &str)]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap().join("project");
            for (name, text) in files {
                let path = root.join(name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
            let reporter = install(&dir.path().canonicalize().unwrap().join("cache"), RUBY, u8::is_ascii_whitespace).unwrap();
            Self { _dir: dir, root, reporter }
        }

        fn rubyopt(&self, extra: &str) -> String {
            let existing = std::env::var("RUBYOPT").unwrap_or_default();
            format!("{existing} {extra}").trim().to_string()
        }

        fn command(&self, argv: &[&str]) -> Command {
            let mut command = Command::new(argv[0]);
            command.args(&argv[1..]).current_dir(&self.root).env_remove("LENZ_TEST_REPORT");
            command
        }

        fn plain(&self, argv: &[&str]) -> Output {
            self.command(argv).output().unwrap()
        }

        /// The run with the reporter loaded, and the events it reported.
        fn reported(&self, argv: &[&str], rubyopt: &str) -> (Output, Vec<Event>) {
            let report = self.root.parent().unwrap().join("report.jsonl");
            let _ = std::fs::remove_file(&report);
            let output = self.command(argv).env("RUBYOPT", self.rubyopt(rubyopt)).env("LENZ_TEST_REPORT", &report).output().unwrap();
            let mut reader = Reader::new(report);
            let events = reader.poll().unwrap();
            assert_eq!((reader.malformed(), reader.oversized(), reader.capped()), (0, 0, false));
            (output, events)
        }

        fn load(&self) -> String { format!("-r{}", self.reporter.display()) }
    }

    /// Output without timings and seeds, which differ between any two runs.
    fn stable(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes)
            .lines()
            .filter(|l| !l.starts_with("Finished in ") && !l.starts_with("Randomized with seed") && !l.starts_with("Run options:"))
            .map(untimed)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Minitest's verbose `Class#test = 0.01 s = .` without the time.
    fn untimed(line: &str) -> String {
        let timed = line.split_once(" = ").and_then(|(name, rest)| {
            let (time, result) = rest.split_once(" s = ")?;
            time.parse::<f64>().is_ok().then(|| format!("{name} = _ s = {result}"))
        });
        timed.unwrap_or_else(|| line.to_string())
    }

    fn assert_same_output(plain: &Output, reported: &Output) {
        assert_eq!(stable(&reported.stdout), stable(&plain.stdout), "stdout changed");
        assert_eq!(stable(&reported.stderr), stable(&plain.stderr), "stderr changed");
        assert_eq!(reported.status.code(), plain.status.code(), "exit status changed");
    }

    fn examples(events: &[Event]) -> Vec<&Example> {
        events.iter().filter_map(|e| if let Event::Example(e) = e { Some(e) } else { None }).collect()
    }

    fn named<'a>(events: &'a [Event], name: &str) -> &'a Example {
        examples(events).into_iter().find(|e| e.name == name).unwrap_or_else(|| panic!("no example {name:?} in {events:#?}"))
    }

    const USER_JSON: &str = "{\"name\": \"Ada\", \"roles\": [\"admin\", \"dev\"], \"age\": 36}\n";
    const PRETTY_USER_36: &str = "{\n  \"name\": \"Ada\",\n  \"roles\": [\n    \"admin\",\n    \"dev\"\n  ],\n  \"age\": 36\n}";

    const SPEC: &str = r#"require "json"

RSpec.describe "Sample" do
  it "passes" do
    expect(1).to eq(1)
  end

  it "compares hashes" do
    expect({"a" => 1, "b" => [1, 2]}).to eq({"a" => 1, "b" => [1, 3]})
  end

  it "compares JSON strings" do
    expect('{"x":1,"y":"é"}').to eq('{"x":2,"y":"é"}')
  end

  it "compares plain strings" do
    expect("one\ntwo").to eq("one\nthree")
  end

  it "is not diffable" do
    expect(5).to be > 10
  end

  it "raises" do
    raise ArgumentError, "boom"
  end

  it "reads a missing file" do
    File.read("spec/fixtures/missing.json")
  end

  it "is pending" do
    pending "later"
    expect(1).to eq(2)
  end

  xit "is skipped" do
  end

  context "when nested" do
    describe "deeper" do
      it "uses a fixture" do
        expected = JSON.parse(File.read("spec/fixtures/user.json"))
        actual = expected.merge("age" => 37)
        expect(actual).to eq(expected)
      end
    end
  end
end
"#;

    #[test]
    fn test_report_rspec_reports_examples_without_changing_the_run() {
        if !have("ruby", &["-e", "exit 0"]) || !have("rspec", &["--version"]) {
            return;
        }
        let project = Project::new(&[("spec/sample_spec.rb", SPEC), ("spec/fixtures/user.json", USER_JSON)]);
        let spec = project.root.join("spec/sample_spec.rb");
        for format in ["progress", "documentation"] {
            let argv = ["rspec", "--no-color", "--order", "defined", "--format", format];
            let plain = project.plain(&argv);
            let (reported, events) = project.reported(&argv, &project.load());
            assert_same_output(&plain, &reported);
            assert!(stable(&plain.stdout).contains("10 examples, 7 failures, 2 pending"), "{}", stable(&plain.stdout));
            assert_eq!(events.first(), Some(&Event::Start { framework: "rspec".into() }));
            assert_eq!(events.last(), Some(&Event::Finish { examples: 10, failures: 7 }));
            assert_eq!(examples(&events).len(), 10);
        }
        // Also with the default formatter chosen by RSpec itself.
        let plain = project.plain(&["rspec"]);
        let (reported, events) = project.reported(&["rspec"], &project.load());
        assert_same_output(&plain, &reported);

        let passed = named(&events, "Sample passes");
        assert_eq!((passed.file.as_path(), passed.line, passed.status), (spec.as_path(), 4, Status::Passed));
        assert_eq!((passed.message.as_deref(), passed.kind, passed.backtrace.len()), (None, None, 0));
        assert!(passed.duration >= 0.0);

        let hashes = named(&events, "Sample compares hashes");
        assert_eq!((hashes.line, hashes.status, hashes.kind), (8, Status::Failed, Some(ValueKind::Json)));
        assert_eq!(hashes.expected.as_deref(), Some("{\n  \"a\": 1,\n  \"b\": [\n    1,\n    3\n  ]\n}"));
        assert_eq!(hashes.actual.as_deref(), Some("{\n  \"a\": 1,\n  \"b\": [\n    1,\n    2\n  ]\n}"));
        assert!(hashes.message.as_deref().is_some_and(|m| m.contains("(compared using ==)")));
        assert_eq!(hashes.backtrace, vec![Frame { file: spec.clone(), line: 9, label: "block (2 levels) in <top (required)>".into() }]);
        assert!(!hashes.truncated && hashes.fixture.is_none());

        let strings = named(&events, "Sample compares JSON strings");
        assert_eq!(strings.kind, Some(ValueKind::Json));
        assert_eq!(strings.expected.as_deref(), Some("{\n  \"x\": 2,\n  \"y\": \"é\"\n}"));
        assert_eq!(strings.actual.as_deref(), Some("{\n  \"x\": 1,\n  \"y\": \"é\"\n}"));

        let text = named(&events, "Sample compares plain strings");
        assert_eq!((text.kind, text.expected.as_deref(), text.actual.as_deref()), (Some(ValueKind::Text), Some("one\nthree"), Some("one\ntwo")));

        let other = named(&events, "Sample is not diffable");
        assert_eq!((other.status, other.kind, other.expected.as_deref()), (Status::Failed, None, None));
        assert!(other.message.as_deref().is_some_and(|m| m.contains("expected: > 10")));

        let raised = named(&events, "Sample raises");
        assert_eq!((raised.status, raised.message.as_deref()), (Status::Failed, Some("ArgumentError: boom")));
        assert_eq!(raised.backtrace.first().map(|f| (f.file.as_path(), f.line)), Some((spec.as_path(), 25)));

        let missing = named(&events, "Sample reads a missing file");
        assert!(missing.message.as_deref().is_some_and(|m| m.starts_with("Errno::ENOENT: ")));
        // The reporter's own frames are gone; `File.read` reports its caller's line, as without the reporter.
        let frames: Vec<_> = missing.backtrace.iter().map(|f| (f.line, f.label.as_str())).collect();
        assert!(matches!(frames.as_slice(), [(29, read), (29, "block (2 levels) in <top (required)>")] if read.ends_with("read")), "{frames:?}");
        assert!(stable(&reported.stdout).contains("# ./spec/sample_spec.rb:29:in "));

        let pending = named(&events, "Sample is pending");
        assert_eq!((pending.status, pending.message.as_deref(), pending.kind), (Status::Pending, Some("later"), None));
        let skipped = named(&events, "Sample is skipped");
        assert_eq!((skipped.status, skipped.line), (Status::Skipped, 37));

        let fixture = named(&events, "Sample when nested deeper uses a fixture");
        assert_eq!((fixture.line, fixture.kind), (42, Some(ValueKind::Json)));
        assert_eq!(fixture.expected.as_deref(), Some(PRETTY_USER_36));
        assert_eq!(fixture.actual.as_deref(), Some(PRETTY_USER_36.replace("36", "37").as_str()));
        assert_eq!(fixture.fixture.as_deref(), Some(project.root.join("spec/fixtures/user.json").as_path()));
        assert_eq!(fixture.backtrace.iter().map(|f| f.line).collect::<Vec<_>>(), vec![45]);
    }

    const TEST: &str = r#"require "minitest/autorun"
require "json"

class SampleTest < Minitest::Test
  def test_passes
    assert_equal 1, 1
  end

  def test_hashes
    assert_equal({"a" => 1, "b" => [true, nil]}, {"a" => 2, "b" => [true, nil]})
  end

  def test_json_strings
    assert_equal '[1,2,{"k":"v"}]', '[1,2,{"k":"w"}]', "custom message"
  end

  def test_fixture
    expected = JSON.parse(File.read("test/fixtures/user.json"))
    assert_equal expected, expected.merge("age" => 37)
  end

  def test_other_values
    assert_equal :a, :b
  end

  def test_error
    raise "kaboom"
  end

  def test_skip
    skip "not now"
  end

  def test_assertion_is_rescued_then_another_fails
    assert_raises(Minitest::Assertion) { assert_equal({"x" => 1}, {"x" => 2}) }
    assert false, "plain failure"
  end
end
"#;

    /// A project helper in the style of a `DIFF_COMMAND` hook: it replaces `diff` on its test class (as one that
    /// launches an external diff tool does) and never calls Minitest's.
    const OWN_DIFF: &str = r#"require "minitest/autorun"

class OwnDiffTest < Minitest::Test
  def diff(exp, act)
    "Opened elsewhere"
  end

  def test_json_hashes
    assert_equal({"a" => 1}, {"a" => 2})
  end
end
"#;

    /// `assert_json_equal_except` as the workable_json_assertions gem writes it (keys dropped at every level, then
    /// `assert_equal` of indifferent-access hashes), in a test class whose `diff` a `DIFF_COMMAND` helper replaced.
    const JSON_EXCEPT: &str = r#"require "minitest/autorun"
require "active_support"
require "active_support/core_ext/hash/indifferent_access"

module JsonExcept
  def assert_json_equal_except(json1, json2, blacklist = [])
    json1 = recursive_except(json1, blacklist)
    json2 = recursive_except(json2, blacklist)
    assert_equal json1, json2
  end

  def recursive_except(obj, blacklist)
    case obj
    when Hash
      obj = obj.with_indifferent_access
      obj.each { |k, v| obj[k] = recursive_except(v, blacklist) }.except(*blacklist)
    when Array
      obj.map { |i| recursive_except(i, blacklist) }
    else
      obj
    end
  end
end

class JsonExceptTest < Minitest::Test
  include JsonExcept

  def diff(exp, act)
    system(ENV["DIFF_COMMAND"].to_s, exp.to_s, act.to_s) if ENV["DIFF_COMMAND"]
    "See the diff tool"
  end

  def test_body
    expected = { "id" => 1, "name" => "Ann", "tags" => [{ "id" => 7, "label" => "a" }], "updated_at" => "x" }
    actual = { id: 2, name: "Anne", tags: [{ id: 8, label: "a" }], updated_at: "y" }
    assert_json_equal_except expected, actual, %w[id updated_at]
  end
end
"#;

    #[test]
    fn test_report_minitest_values_of_assert_json_equal_except() {
        if !have("ruby", &["-rminitest", "-ractive_support", "-e", "exit 0"]) {
            return;
        }
        let project = Project::new(&[("test/json_except_test.rb", JSON_EXCEPT)]);
        let argv = &["ruby", "-Itest", "test/json_except_test.rb", "--seed", "5"][..];
        let plain = project.plain(argv);
        let (reported, events) = project.reported(argv, &project.load());
        assert_same_output(&plain, &reported);
        let failed = named(&events, "JsonExceptTest#test_body");
        assert_eq!((failed.status, failed.kind), (Status::Failed, Some(ValueKind::Json)));
        let pretty = |name: &str| format!("{{\n  \"name\": \"{name}\",\n  \"tags\": [\n    {{\n      \"label\": \"a\"\n    }}\n  ]\n}}");
        assert_eq!((failed.expected.as_deref(), failed.actual.as_deref()), (Some(pretty("Ann").as_str()), Some(pretty("Anne").as_str())), "the compared values, without the excepted keys");
    }

    #[test]
    fn test_report_minitest_values_survive_a_project_diff_override() {
        if !have("ruby", &["-rminitest", "-e", "exit 0"]) {
            return;
        }
        let project = Project::new(&[("test/own_diff_test.rb", OWN_DIFF)]);
        let argv = &["ruby", "-Itest", "test/own_diff_test.rb", "--seed", "3"][..];
        let plain = project.plain(argv);
        let (reported, events) = project.reported(argv, &project.load());
        assert_same_output(&plain, &reported);
        assert!(stable(&plain.stdout).contains("Opened elsewhere"), "the project's own diff still runs");
        let failed = named(&events, "OwnDiffTest#test_json_hashes");
        assert_eq!((failed.status, failed.kind), (Status::Failed, Some(ValueKind::Json)));
        assert_eq!((failed.expected.as_deref(), failed.actual.as_deref()), (Some("{\n  \"a\": 1\n}"), Some("{\n  \"a\": 2\n}")));
        let test = project.root.join("test/own_diff_test.rb");
        let frames: Vec<_> = failed.backtrace.iter().map(|f| (f.file.as_path(), f.line)).collect();
        assert_eq!(frames, vec![(test.as_path(), 9)], "no reporter frames");
    }

    #[test]
    fn test_report_minitest_reports_tests_without_changing_the_run() {
        if !have("ruby", &["-rminitest", "-e", "exit 0"]) {
            return;
        }
        let project = Project::new(&[("test/sample_test.rb", TEST), ("test/fixtures/user.json", USER_JSON)]);
        let test = project.root.join("test/sample_test.rb");
        for argv in [&["ruby", "-w", "-Itest", "test/sample_test.rb", "--seed", "7"][..], &["ruby", "-Itest", "test/sample_test.rb", "-v", "--seed", "7"]] {
            let plain = project.plain(argv);
            let (reported, events) = project.reported(argv, &project.load());
            assert_same_output(&plain, &reported);
            let summary = stable(&plain.stdout);
            assert!(summary.contains("8 runs, ") && summary.contains(" 5 failures, 1 errors, 1 skips"), "{summary}");
            assert_eq!(events.first(), Some(&Event::Start { framework: "minitest".into() }));
            assert_eq!(events.last(), Some(&Event::Finish { examples: 8, failures: 6 }));
        }
        let (_, events) = project.reported(&["ruby", "-Itest", "test/sample_test.rb"], &project.load());

        let passed = named(&events, "SampleTest#test_passes");
        assert_eq!((passed.file.as_path(), passed.line, passed.status, passed.message.as_deref()), (test.as_path(), 5, Status::Passed, None));

        let hashes = named(&events, "SampleTest#test_hashes");
        assert_eq!((hashes.line, hashes.status, hashes.kind), (9, Status::Failed, Some(ValueKind::Json)));
        assert_eq!(hashes.expected.as_deref(), Some("{\n  \"a\": 1,\n  \"b\": [\n    true,\n    null\n  ]\n}"));
        assert_eq!(hashes.actual.as_deref(), Some("{\n  \"a\": 2,\n  \"b\": [\n    true,\n    null\n  ]\n}"));
        let frames: Vec<_> = hashes.backtrace.iter().map(|f| (f.file.as_path(), f.line, f.label.ends_with("test_hashes"))).collect();
        assert_eq!(frames, vec![(test.as_path(), 10, true)]);

        let strings = named(&events, "SampleTest#test_json_strings");
        assert_eq!(strings.kind, Some(ValueKind::Json), "a custom message still pairs the failure with its values");
        assert_eq!(strings.expected.as_deref(), Some("[\n  1,\n  2,\n  {\n    \"k\": \"v\"\n  }\n]"));
        assert!(strings.message.as_deref().is_some_and(|m| m.starts_with("custom message.\n")));

        let fixture = named(&events, "SampleTest#test_fixture");
        assert_eq!((fixture.kind, fixture.expected.as_deref()), (Some(ValueKind::Json), Some(PRETTY_USER_36)));
        assert_eq!(fixture.fixture.as_deref(), Some(project.root.join("test/fixtures/user.json").as_path()));

        let other = named(&events, "SampleTest#test_other_values");
        assert_eq!((other.kind, other.expected.as_deref(), other.actual.as_deref()), (Some(ValueKind::Text), Some(":a"), Some(":b")));

        let error = named(&events, "SampleTest#test_error");
        assert_eq!((error.status, error.message.as_deref()), (Status::Error, Some("RuntimeError: kaboom")));
        assert_eq!(error.backtrace.first().map(|f| (f.file.as_path(), f.line)), Some((test.as_path(), 27)));

        let skip = named(&events, "SampleTest#test_skip");
        assert_eq!((skip.status, skip.message.as_deref(), skip.backtrace.len()), (Status::Skipped, Some("not now"), 0));

        let rescued = named(&events, "SampleTest#test_assertion_is_rescued_then_another_fails");
        assert_eq!((rescued.status, rescued.kind, rescued.message.as_deref()), (Status::Failed, None, Some("plain failure")));
    }

    #[test]
    fn test_report_reporter_is_inert_without_a_report_and_loads_once() {
        if !have("ruby", &["-rminitest", "-e", "exit 0"]) {
            return;
        }
        let project = Project::new(&[("test/sample_test.rb", TEST), ("test/fixtures/user.json", USER_JSON)]);
        let argv = ["ruby", "-Itest", "test/sample_test.rb", "--seed", "3"];
        let plain = project.plain(&argv);
        let listing = || { let mut names: Vec<_> = std::fs::read_dir(project.root.parent().unwrap()).unwrap().map(|e| e.unwrap().path()).collect(); names.sort(); names };
        let before = listing();
        let inert = project.command(&argv).env("RUBYOPT", project.rubyopt(&project.load())).output().unwrap();
        assert_same_output(&plain, &inert);
        assert_eq!(before, listing(), "no report file is created");
        let probe = project.command(&["ruby", "-e", "print defined?(LenzTestReporter).inspect"]).env("RUBYOPT", project.rubyopt(&project.load())).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&probe.stdout), "nil", "nothing is defined");
        let empty = project.command(&["ruby", "-e", "print defined?(LenzTestReporter).inspect"])
            .env("RUBYOPT", project.rubyopt(&project.load())).env("LENZ_TEST_REPORT", "").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&empty.stdout), "nil", "an empty LENZ_TEST_REPORT counts as unset");

        // Loaded twice: the same path repeated, and a second copy at another path.
        let copy = install(&project.root.parent().unwrap().join("other-cache"), RUBY, u8::is_ascii_whitespace).unwrap();
        let twice = format!("{} {} -r{}", project.load(), project.load(), copy.display());
        let (reported, events) = project.reported(&argv, &twice);
        assert_same_output(&plain, &reported);
        assert_eq!(events.iter().filter(|e| matches!(e, Event::Start { .. })).count(), 1);
        assert_eq!(examples(&events).len(), 8, "each test reported once");
        assert_eq!(events.iter().filter(|e| matches!(e, Event::Finish { .. })).count(), 1);
    }

    #[test]
    fn test_report_child_processes_do_not_report_into_the_run() {
        if !have("ruby", &["-rminitest", "-e", "exit 0"]) {
            return;
        }
        let inner = "require \"minitest/autorun\"\nclass InnerTest < Minitest::Test\n  def test_inner\n    assert true\n  end\nend\n";
        let outer = "require \"minitest/autorun\"\nrequire \"rbconfig\"\nclass OuterTest < Minitest::Test\n  def test_outer\n    assert system(RbConfig.ruby, \"inner.rb\", out: File::NULL)\n  end\nend\n";
        let project = Project::new(&[("inner.rb", inner), ("outer_test.rb", outer)]);
        let (output, events) = project.reported(&["ruby", "outer_test.rb"], &project.load());
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
        let names: Vec<_> = examples(&events).iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["OuterTest#test_outer"]);
    }

    #[test]
    fn test_report_only_the_first_framework_in_a_process_reports() {
        if !have("ruby", &["-rminitest", "-e", "exit 0"]) || !have("rspec", &["--version"]) {
            return;
        }
        // Minitest's autorun runs (an empty run) after RSpec exits successfully.
        let spec = "require \"minitest/autorun\"\nRSpec.describe \"Mixed\" do\n  it \"passes\" do\n    expect(1).to eq(1)\n  end\nend\n";
        let project = Project::new(&[("spec/mixed_spec.rb", spec)]);
        let plain = project.plain(&["rspec"]);
        assert!(stable(&plain.stdout).contains("0 runs, 0 assertions"), "{}", stable(&plain.stdout));
        let (reported, events) = project.reported(&["rspec"], &project.load());
        assert_same_output(&plain, &reported);
        assert_eq!(events.first(), Some(&Event::Start { framework: "rspec".into() }));
        assert_eq!(events.last(), Some(&Event::Finish { examples: 1, failures: 0 }));
        assert_eq!(events.len(), 3, "{events:#?}");
    }

    #[test]
    fn test_report_formatting_a_failure_loads_no_library_into_the_run() {
        if !have("ruby", &["-rminitest", "-e", "exit 0"]) {
            return;
        }
        let test = r#"require "minitest/autorun"
class LibraryTest < Minitest::Test
  i_suck_and_my_tests_are_order_dependent!

  def test_a_fails
    assert_equal({"a" => [1, {"b" => nil}]}, {"a" => [2, {"b" => nil}]})
  end

  def test_b_sees_no_json
    assert_nil defined?(::JSON)
    refute_respond_to Object.new, :to_json
  end
end
"#;
        let project = Project::new(&[("library_test.rb", test)]);
        let argv = ["ruby", "library_test.rb"];
        let plain = project.plain(&argv);
        let (reported, events) = project.reported(&argv, &project.load());
        assert_same_output(&plain, &reported);
        let failed = named(&events, "LibraryTest#test_a_fails");
        assert_eq!(failed.kind, Some(ValueKind::Json));
        assert_eq!(failed.expected.as_deref(), Some("{\n  \"a\": [\n    1,\n    {\n      \"b\": null\n    }\n  ]\n}"));
        assert_eq!(named(&events, "LibraryTest#test_b_sees_no_json").status, Status::Passed);
    }

    #[test]
    fn test_report_values_are_escaped_and_bounded() {
        if !have("ruby", &["-rminitest", "-e", "exit 0"]) {
            return;
        }
        let test = r#"require "minitest/autorun"
class EscapeTest < Minitest::Test
  def test_control_and_invalid_bytes
    assert_equal "a\"\\\u0001\t☃", "b\xff\xfe".b
  end

  def test_large
    assert_equal "x" * (9 * 1024 * 1024), "y"
  end
end
"#;
        let project = Project::new(&[("escape_test.rb", test)]);
        let (_, events) = project.reported(&["ruby", "escape_test.rb"], &project.load());
        let escaped = named(&events, "EscapeTest#test_control_and_invalid_bytes");
        assert_eq!(escaped.kind, Some(ValueKind::Text));
        assert_eq!(escaped.expected.as_deref(), Some("a\"\\\u{1}\t\u{2603}"));
        assert_eq!(escaped.actual.as_deref(), Some("b\u{fffd}\u{fffd}"));
        let large = named(&events, "EscapeTest#test_large");
        assert!(large.truncated);
        assert_eq!(large.expected.as_ref().map(String::len), Some(8 << 20));
        assert_eq!(large.actual.as_deref(), Some("y"));
    }
}
