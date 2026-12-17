//! What an agent's read-only tools see of the project: a [`Workspace`] captured on the UI thread (the folder, its
//! files, the declaration index, the open documents' text and their latest problems), answering on a worker.
//! Nothing here writes; every path stays inside the project folder.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use lenz_agent::result::{Lines, Snapshot};
use lenz_agent::tools::{self, Answer, Backend, BlameLine, Cancel, Commit, Diagnostic, Location, Place, Request};
use lenz_content::highlight;

use crate::index::Indexed;
use crate::text::TextSnapshot;

/// Locations an answer collects before it stops looking (rendering shows fewer).
const MAX_LOCATIONS: usize = 200;
/// Files a search reads between checks for cancellation.
const SEARCH_CHUNK: usize = 64;
/// The largest file read from disk for an agent.
const MAX_FILE_BYTES: u64 = 8 << 20;
/// Commits `log` lists.
const LOG_COMMITS: usize = 20;

/// Language-server questions, answered through the session; see [`crate::session::Session::agent_bridge`].
pub trait Semantic: Send + Sync {
    fn ask(&self, request: &Request, cancel: &Cancel) -> Result<Answer, String>;
}

/// The project as the session saw it when a run started.
pub struct Workspace {
    root: PathBuf,
    files: Arc<[Arc<str>]>,
    index: Vec<(Arc<str>, Arc<[Indexed]>)>,
    open: HashMap<Arc<str>, Arc<TextSnapshot>>,
    problems: HashMap<Arc<str>, Vec<Diagnostic>>,
    semantic: Option<Arc<dyn Semantic>>,
}

impl Workspace {
    pub fn new(root: PathBuf, files: Arc<[Arc<str>]>, index: Vec<(Arc<str>, Arc<[Indexed]>)>) -> Self {
        Self { root, files, index, open: HashMap::new(), problems: HashMap::new(), semantic: None }
    }
    /// An open document's text, which the agent reads instead of the file on disk.
    pub fn with_open(mut self, file: Arc<str>, text: Arc<TextSnapshot>) -> Self { self.open.insert(file, text); self }
    pub fn with_problems(mut self, file: Arc<str>, problems: Vec<Diagnostic>) -> Self { self.problems.insert(file, problems); self }
    pub fn with_semantic(mut self, semantic: Arc<dyn Semantic>) -> Self { self.semantic = Some(semantic); self }
    pub fn root(&self) -> &Path { &self.root }
    pub fn files(&self) -> &[Arc<str>] { &self.files }

    /// The text of `file`, open or on disk.
    fn text_of(&self, file: &str) -> Result<Arc<str>, String> {
        if let Some(open) = self.open.get(file) {
            return open.copy_range(0..open.len_bytes()).map(Arc::from).ok_or_else(|| format!("{file} cannot be read"));
        }
        let path = tools::project_path(&self.root, file)?;
        let meta = std::fs::metadata(&path).map_err(|_| format!("{file} does not exist; list files with search or symbols"))?;
        if meta.is_dir() { return Err(format!("{file} is a folder; give a file inside it")); }
        if meta.len() > MAX_FILE_BYTES { return Err(format!("{file} is too large to read ({} MB)", meta.len() >> 20)); }
        let bytes = std::fs::read(&path).map_err(|e| format!("{file} cannot be read: {e}"))?;
        if bytes.iter().take(8192).any(|b| *b == 0) && !bytes.starts_with(b"\xFF\xFE") && !bytes.starts_with(b"\xFE\xFF") {
            return Err(format!("{file} is a binary file"));
        }
        Ok(match String::from_utf8(bytes) {
            Ok(text) => text.into(),
            Err(e) => lenz_content::encoding::decode(e.as_bytes(), None).text.into(),
        })
    }

    fn read(&self, file: &str, lines: Lines) -> Result<Answer, String> {
        let text = self.text_of(file)?;
        let total = text.lines().count().max(1) as u32;
        if lines.start > total { return Err(format!("{file} has {total} lines; line {} is past its end", lines.start)); }
        let end = lines.end.min(total);
        let shown = text.lines().skip(lines.start.saturating_sub(1) as usize).take((end + 1).saturating_sub(lines.start) as usize).map(str::to_owned).collect();
        Ok(Answer::Text { file: file.to_owned(), start: lines.start.max(1), lines: shown })
    }

    fn symbols(&self, query: &str, cancel: &Cancel) -> Result<Answer, String> {
        let cancel = cancel.clone();
        let (ranked, _) = crate::index::rank(&self.index, query, move || !cancel.is_cancelled()).ok_or_else(cancelled)?;
        Ok(Answer::Locations(ranked.into_iter().take(MAX_LOCATIONS).map(|(file, item)| Location {
            file: file.to_string(), line: item.line + 1, text: item.decl.name.to_string(), note: Some(item.decl.kind.label().to_owned()),
        }).collect()))
    }

    /// Whole-word matches of `text` (or a regular expression), open documents as they are shown.
    fn search(&self, text: &str, regex: bool, word: bool, folder: Option<&str>, cancel: &Cancel) -> Result<Vec<Location>, String> {
        if text.is_empty() { return Err("Give the text to find".into()); }
        if let Some(folder) = folder { tools::project_path(&self.root, folder)?; }
        let folder = folder.map(|f| f.trim_end_matches('/')).filter(|f| !f.is_empty() && *f != ".");
        let within = |f: &str| folder.is_none_or(|d| f.strip_prefix(d).is_some_and(|rest| rest.starts_with('/')));
        // Lowercase text matches any case; any capital asks for exactly that case.
        let options = lenz_content::find::FindOptions { case: text.chars().any(char::is_uppercase), word, regex };
        let query = lenz_content::find::Query { text: text.to_owned(), options };
        let mut found = Vec::new();
        let mut error = None;
        for (file, snapshot) in self.open.iter().filter(|(f, _)| within(f)) {
            if cancel.is_cancelled() { return Err(cancelled()); }
            let Some(text) = snapshot.copy_range(0..snapshot.len_bytes()) else { continue };
            let result = crate::search::search_text(&query, file, &text);
            if let Some(e) = result.error { return Err(e); }
            found.extend(result.hits);
        }
        let disk: Vec<Arc<str>> = self.files.iter().filter(|f| within(f) && !self.open.contains_key(*f)).cloned().collect();
        let latest = AtomicU64::new(0);
        for chunk in disk.chunks(SEARCH_CHUNK) {
            if cancel.is_cancelled() { return Err(cancelled()); }
            if found.len() >= MAX_LOCATIONS { break; }
            crate::search::search_files(&self.root, chunk, &query, 0, &latest, &mut |batch| {
                if batch.error.is_some() { error = batch.error; return false; }
                found.extend(batch.hits);
                !cancel.is_cancelled()
            });
            if let Some(e) = error.take() { return Err(e); }
        }
        found.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
        Ok(found.into_iter().take(MAX_LOCATIONS).map(|h| Location { file: h.path.to_string(), line: h.line as u32 + 1, text: h.text.into(), note: None }).collect())
    }

    fn diagnostics(&self, file: &str) -> Result<Answer, String> {
        tools::project_path(&self.root, file)?;
        Ok(Answer::Diagnostics(self.problems.get(file).cloned().unwrap_or_default()))
    }

    fn tests(&self, file: &str, cancel: &Cancel) -> Result<Answer, String> {
        let text = self.text_of(file)?;
        let first = text.lines().next().unwrap_or_default();
        let language = highlight::detect(Path::new(file), first).ok_or_else(|| format!("Lenz does not know {file}'s language"))?;
        if !highlight::has_tests(language) { return Err(format!("Lenz lists tests in Ruby files only so far; read {file} instead")); }
        let cancel = cancel.clone();
        let want = highlight::Want { folds: false, declarations: false, tests: true };
        let syntax = highlight::parse_with(language, text, want, move || !cancel.is_cancelled()).ok_or_else(cancelled)?;
        let items = syntax.tests.map(|t| t.items).unwrap_or_default();
        Ok(Answer::Locations(items.into_iter().take(MAX_LOCATIONS).map(|t| Location {
            file: file.to_owned(), line: t.first_line + 1, text: t.name,
            note: Some(match t.kind { highlight::TestKind::Group => "group", highlight::TestKind::Example => "test" }.into()),
        }).collect()))
    }

    fn go_to_test(&self, file: &str) -> Result<Answer, String> {
        tools::project_path(&self.root, file)?;
        let found = crate::relevant::counterparts(file, self.files.iter().map(|f| &**f))?;
        Ok(Answer::Files(found.candidates))
    }

    /// The repository holding `file`, and its path there.
    fn repository(&self, file: &str) -> Result<(PathBuf, String), String> {
        let path = tools::project_path(&self.root, file)?;
        if !path.is_file() { return Err(format!("{file} does not exist")); }
        lenz_content::blame::repository(&path)
    }

    fn blame(&self, file: &str, lines: Lines, cancel: &Cancel) -> Result<Answer, String> {
        let (root, path) = self.repository(file)?;
        if !lenz_content::blame::in_head(&root, &path) { return Err(format!("{file} is not committed yet")); }
        let mut args = vec!["blame".to_owned(), "--incremental".to_owned(), "-L".to_owned(), format!("{},{}", lines.start, lines.end)];
        args.extend(lenz_content::blame::ignore_revs_args(&root)?);
        args.extend(["--".to_owned(), path]);
        let mut found = Vec::new();
        let current = || !cancel.is_cancelled();
        lenz_content::blame::run_blame(&root, &args, None, &current, |hunk| {
            for line in hunk.lines.clone() {
                let c = &hunk.commit;
                found.push(BlameLine { line: line as u32 + 1, commit: short(&c.sha), author: c.author.clone(), date: lenz_content::blame::date(c.author_time), summary: c.summary.clone() });
            }
        })?;
        if cancel.is_cancelled() { return Err(cancelled()); }
        found.sort_by_key(|b| b.line);
        Ok(Answer::Blame(found))
    }

    fn log(&self, file: &str, lines: Lines) -> Result<Answer, String> {
        let (root, path) = self.repository(file)?;
        if !lenz_content::blame::in_head(&root, &path) { return Err(format!("{file} is not committed yet")); }
        let range = format!("-L{},{}:{path}", lines.start, lines.end);
        let count = format!("-n{LOG_COMMITS}");
        let out = lenz_content::git::run(&root, &["log", "--no-patch", "--format=%H%x1f%an%x1f%at%x1f%s", &count, &range])?;
        Ok(Answer::Log(String::from_utf8_lossy(&out).lines().filter_map(|line| {
            let mut parts = line.splitn(4, '\x1f');
            let (sha, author, time, summary) = (parts.next()?, parts.next()?, parts.next()?, parts.next().unwrap_or_default());
            Some(Commit { commit: short(sha), author: author.to_owned(), date: lenz_content::blame::date(time.parse().ok()?), summary: summary.to_owned() })
        }).collect()))
    }

    /// Without a language server: declarations named `symbol`, found by Lenz's index.
    fn definition_by_name(&self, place: &Place) -> Answer {
        let name = short_symbol(&place.symbol);
        Answer::Locations(self.index.iter().flat_map(|(file, items)| items.iter().filter(|i| &*i.decl.name == name).map(move |i| Location {
            file: file.to_string(), line: i.line + 1, text: i.decl.name.to_string(), note: Some(format!("{} with this name", i.decl.kind.label())),
        })).take(MAX_LOCATIONS).collect())
    }
}

fn short(sha: &str) -> String { sha.chars().take(10).collect() }
fn cancelled() -> String { "Cancelled".into() }

/// `Cart::add` and `cart.add` name `add`.
fn short_symbol(symbol: &str) -> &str {
    let cut = ["::", ".", "#", "->"].iter().filter_map(|sep| symbol.rfind(sep).map(|at| at + sep.len())).max().unwrap_or(0);
    symbol.get(cut..).filter(|s| !s.is_empty()).unwrap_or(symbol)
}

impl Backend for Workspace {
    fn answer(&self, request: &Request, cancel: &Cancel) -> Result<Answer, String> {
        if cancel.is_cancelled() { return Err(cancelled()); }
        match request {
            Request::Symbols { query } => self.symbols(query, cancel),
            Request::Read { file, lines } => self.read(file, *lines),
            Request::Search { text, regex, folder } => self.search(text, *regex, false, folder.as_deref(), cancel).map(Answer::Locations),
            Request::Diagnostics { file } => self.diagnostics(file),
            Request::Tests { file } => self.tests(file, cancel),
            Request::GoToTest { file } => self.go_to_test(file),
            Request::Blame { file, lines } => self.blame(file, *lines, cancel),
            Request::Log { file, lines } => self.log(file, *lines),
            Request::Definition(place) | Request::References(place) | Request::Calls { place, .. } | Request::Types { place, .. } | Request::Hover(place) => {
                tools::project_path(&self.root, &place.file)?;
                if let Some(semantic) = &self.semantic {
                    match semantic.ask(request, cancel) {
                        Ok(answer) => return Ok(answer),
                        Err(e) if !matches!(request, Request::Definition(_) | Request::References(_)) => return Err(e),
                        Err(_) => {}
                    }
                }
                match request {
                    Request::Definition(place) => Ok(self.definition_by_name(place)),
                    Request::References(place) => self.search(short_symbol(&place.symbol), false, true, None, cancel).map(|found| {
                        Answer::Locations(found.into_iter().map(|l| Location { note: Some("text match".into()), ..l }).collect())
                    }),
                    _ => Err("No language server answers this here (none runs for this language, or the project is not trusted); \
                              use definition, references, search and read instead".into()),
                }
            }
        }
    }
}

impl Snapshot for Workspace {
    fn text(&self, file: &str) -> Option<Arc<str>> { self.text_of(file).ok() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lenz_agent::tools::Answer;

    fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let p = dir.path().join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let names: Vec<Arc<str>> = files.iter().map(|(n, _)| Arc::from(*n)).collect();
        let mut index = crate::index::DeclIndex::new(crate::index::INDEX_BYTES);
        index.enqueue(names.iter().cloned(), true);
        for name in index.next_chunk() { index.add(name.clone(), crate::index::index_file(&root, &name, || true)); }
        let ws = Workspace::new(root, names.into(), index.snapshot());
        (dir, ws)
    }

    fn ask(ws: &Workspace, request: Request) -> Result<Answer, String> { ws.answer(&request, &Cancel::default()) }
    fn files(answer: Result<Answer, String>) -> Vec<(String, u32)> {
        match answer.unwrap() { Answer::Locations(l) => l.into_iter().map(|l| (l.file, l.line)).collect(), other => panic!("{other:?}") }
    }
    fn lines(start: u32, end: u32) -> Lines { Lines { start, end } }

    const CART: &str = "class Cart\n  def add(item, qty)\n    @items << item * qty\n  end\nend\n";

    #[test]
    fn reads_ranges_from_disk_and_from_open_documents() {
        let (_d, ws) = project(&[("app/cart.rb", CART)]);
        assert_eq!(ask(&ws, Request::Read { file: "app/cart.rb".into(), lines: lines(2, 3) }).unwrap(),
            Answer::Text { file: "app/cart.rb".into(), start: 2, lines: vec!["  def add(item, qty)".into(), "    @items << item * qty".into()] });
        // Past the end: clamped; starting past it: refused with the length.
        assert!(matches!(ask(&ws, Request::Read { file: "app/cart.rb".into(), lines: lines(5, 90) }), Ok(Answer::Text { lines, .. }) if lines == vec!["end".to_string()]));
        assert!(ask(&ws, Request::Read { file: "app/cart.rb".into(), lines: lines(40, 41) }).unwrap_err().contains("5 lines"));
        let doc = crate::document::Document::decode(std::path::PathBuf::from("app/cart.rb"), 0, b"edited\n");
        let ws = ws.with_open("app/cart.rb".into(), Arc::new(TextSnapshot::from_document(crate::text::BufferId(1), &doc)));
        assert!(matches!(ask(&ws, Request::Read { file: "app/cart.rb".into(), lines: lines(1, 1) }), Ok(Answer::Text { lines, .. }) if lines == vec!["edited".to_string()]));
        assert_eq!(ws.text("app/cart.rb").as_deref(), Some("edited\n"));
    }

    #[test]
    fn refuses_paths_outside_the_project() {
        let (dir, ws) = project(&[("a.rb", CART)]);
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "key").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
        for file in ["../x.rb", "/etc/passwd", "link/secret.txt"] {
            let err = ask(&ws, Request::Read { file: file.into(), lines: lines(1, 1) }).unwrap_err();
            assert!(err.contains("not a path inside the project"), "{file}: {err}");
        }
        assert!(ask(&ws, Request::Search { text: "key".into(), regex: false, folder: Some("../".into()) }).is_err());
        assert!(ask(&ws, Request::Diagnostics { file: "../a.rb".into() }).is_err());
        assert!(ws.text("../a.rb").is_none());
    }

    #[test]
    fn symbols_come_from_the_index() {
        let (_d, ws) = project(&[("app/cart.rb", CART), ("app/order.rb", "class Order\nend\n")]);
        let found = files(ask(&ws, Request::Symbols { query: "Cart".into() }));
        assert_eq!(found.first(), Some(&("app/cart.rb".to_string(), 1)));
        assert!(matches!(ask(&ws, Request::Symbols { query: "add".into() }), Ok(Answer::Locations(l)) if l.iter().any(|l| l.line == 2 && l.note.as_deref() == Some("method"))));
    }

    #[test]
    fn search_reads_files_and_folders_and_matches_case_smartly() {
        let (_d, ws) = project(&[("app/cart.rb", CART), ("lib/qty.rb", "QTY = 1\n"), ("notes.txt", "qty here\n")]);
        assert_eq!(files(ask(&ws, Request::Search { text: "qty".into(), regex: false, folder: None })),
            vec![("app/cart.rb".into(), 2), ("app/cart.rb".into(), 3), ("lib/qty.rb".into(), 1), ("notes.txt".into(), 1)]);
        assert_eq!(files(ask(&ws, Request::Search { text: "QTY".into(), regex: false, folder: None })), vec![("lib/qty.rb".into(), 1)]);
        assert_eq!(files(ask(&ws, Request::Search { text: "qty".into(), regex: false, folder: Some("app".into()) })).len(), 2);
        assert_eq!(files(ask(&ws, Request::Search { text: r"@\w+".into(), regex: true, folder: None })), vec![("app/cart.rb".into(), 3)]);
        assert!(ask(&ws, Request::Search { text: "(".into(), regex: true, folder: None }).is_err());
    }

    #[test]
    fn without_a_language_server_definition_and_references_go_by_name() {
        let (_d, ws) = project(&[("app/cart.rb", CART), ("app/use.rb", "cart.add(1, 2)\nadder = 1\n")]);
        let place = Place { file: "app/use.rb".into(), line: 1, symbol: "cart.add".into() };
        let found = ask(&ws, Request::Definition(place.clone())).unwrap();
        assert!(matches!(&found, Answer::Locations(l) if l.len() == 1 && l[0].file == "app/cart.rb" && l[0].line == 2), "{found:?}");
        // Whole words only: `adder` is not a reference to `add`.
        assert_eq!(files(ask(&ws, Request::References(place.clone()))), vec![("app/cart.rb".into(), 2), ("app/use.rb".into(), 1)]);
        assert!(ask(&ws, Request::Hover(place)).unwrap_err().contains("No language server"));
    }

    #[test]
    fn tests_and_counterparts() {
        let spec = "describe Cart do\n  it 'adds' do\n  end\nend\n";
        let (_d, ws) = project(&[("app/models/cart.rb", CART), ("spec/models/cart_spec.rb", spec), ("src/cart.ts", "export {}\n")]);
        let found = ask(&ws, Request::Tests { file: "spec/models/cart_spec.rb".into() }).unwrap();
        assert!(matches!(&found, Answer::Locations(l) if l.len() == 2 && l[1].line == 2 && l[1].note.as_deref() == Some("test")), "{found:?}");
        assert!(ask(&ws, Request::Tests { file: "src/cart.ts".into() }).unwrap_err().contains("Ruby files only"));
        assert_eq!(ask(&ws, Request::GoToTest { file: "app/models/cart.rb".into() }).unwrap(), Answer::Files(vec!["spec/models/cart_spec.rb".into()]));
    }

    #[test]
    fn problems_are_those_captured() {
        let (_d, ws) = project(&[("a.rb", CART)]);
        let ws = ws.with_problems("a.rb".into(), vec![Diagnostic { line: 2, severity: "error".into(), message: "bad".into() }]);
        assert!(matches!(ask(&ws, Request::Diagnostics { file: "a.rb".into() }), Ok(Answer::Diagnostics(d)) if d.len() == 1));
        assert_eq!(ask(&ws, Request::Diagnostics { file: "b.rb".into() }).unwrap(), Answer::Diagnostics(Vec::new()));
    }

    #[test]
    fn blame_and_log_cover_the_range() {
        use lenz_content::git::testing::git_at;
        let (d, ws) = project(&[("a.rb", "one\ntwo\n")]);
        git_at(d.path(), &["init", "-q"], None);
        git_at(d.path(), &["add", "."], None);
        git_at(d.path(), &["commit", "-qm", "first", "--date=1767323045 +0000"], None);
        std::fs::write(d.path().join("a.rb"), "one\nTWO\n").unwrap();
        git_at(d.path(), &["commit", "-qam", "second", "--date=1770087845 +0000"], None);
        let Answer::Blame(blame) = ask(&ws, Request::Blame { file: "a.rb".into(), lines: lines(2, 2) }).unwrap() else { panic!() };
        assert_eq!(blame.iter().map(|b| (b.line, b.author.as_str(), b.summary.as_str())).collect::<Vec<_>>(), vec![(2, "t", "second")]);
        let Answer::Log(log) = ask(&ws, Request::Log { file: "a.rb".into(), lines: lines(1, 1) }).unwrap() else { panic!() };
        assert_eq!(log.iter().map(|c| c.summary.as_str()).collect::<Vec<_>>(), vec!["first"]);
        let Answer::Log(log) = ask(&ws, Request::Log { file: "a.rb".into(), lines: lines(1, 2) }).unwrap() else { panic!() };
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].date, lenz_content::blame::date(1_770_087_845));
        std::fs::write(d.path().join("new.rb"), "x\n").unwrap();
        assert!(ask(&ws, Request::Blame { file: "new.rb".into(), lines: lines(1, 1) }).unwrap_err().contains("not committed"));
    }

    #[test]
    fn a_cancelled_call_starts_nothing() {
        let (_d, ws) = project(&[("a.rb", CART)]);
        let cancel = Cancel::default();
        cancel.cancel();
        for request in [Request::Search { text: "a".into(), regex: false, folder: None }, Request::Symbols { query: "C".into() }, Request::Read { file: "a.rb".into(), lines: lines(1, 1) }] {
            assert_eq!(ws.answer(&request, &cancel), Err("Cancelled".into()));
        }
    }
}
