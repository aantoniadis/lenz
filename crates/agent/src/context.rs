//! What Lenz tells an Agent about the project before it asks: the [`Profile`] (languages, build tools, frameworks,
//! test layout and the project's own instructions for agents), a [`RepoMap`] of signature skeletons ranked by how
//! often other files mention them, and the [`Pack`] for one question, budgeted to the Agent's context. A pack always
//! starts with the question and the asked code; what does not fit is cut or left out in a fixed order, and
//! [`Pack::contents`] says which, for the first-send confirmation. Nothing here reads files: callers hand it text.
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::result::Lines;
use crate::tools::Cancel;

/// The context window assumed when neither the Agent nor its endpoint says.
pub const DEFAULT_CONTEXT: u64 = 32_768;
/// The smallest pack Lenz builds, however small the window: the question and a few lines of code.
pub const MIN_BUDGET: usize = 512;
/// The most of one instruction file (`AGENTS.md`, `CLAUDE.md`) a profile keeps.
pub const MAX_CONVENTION_CHARS: usize = 16_000;
/// The longest signature line a map shows.
const MAX_SIGNATURE_CHARS: usize = 120;
/// Lines a cut excerpt keeps at least; fewer and it is left out.
const MIN_CUT_LINES: usize = 3;

/// The files that tell agents how to work in a project, read from its root.
pub const CONVENTION_FILES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];

/// An estimate of the tokens `text` costs: a token per three characters, which over-counts English and matches
/// dense code, so a pack stays inside the window for any tokenizer Lenz meets.
pub fn tokens(text: &str) -> usize { text.chars().count().div_ceil(3) }

/// The tokens a question's pack may use: half the window (the rest holds the instructions, the tool turns and the
/// answer), and half the per-question limit when that is smaller, never below [`MIN_BUDGET`].
pub fn budget(context: Option<u64>, question_limit: Option<u64>) -> usize {
    let window = context.filter(|c| *c > 0).unwrap_or(DEFAULT_CONTEXT) / 2;
    let limit = question_limit.map_or(u64::MAX, |l| l / 2);
    usize::try_from(window.min(limit)).unwrap_or(usize::MAX).max(MIN_BUDGET)
}

/// What a project is: found from its file names, a few manifests and its instruction files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    /// Languages by how many files use them, most first.
    pub languages: Vec<(&'static str, usize)>,
    pub build: Vec<&'static str>,
    pub frameworks: Vec<&'static str>,
    /// Test folders and file patterns found, with the test tools named in manifests.
    pub tests: Vec<String>,
    /// `AGENTS.md` and `CLAUDE.md` at the root, shortened to [`MAX_CONVENTION_CHARS`].
    pub conventions: Vec<Convention>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Convention {
    pub file: String,
    pub text: String,
    /// Whether the file was longer than the profile keeps.
    pub cut: bool,
}

/// Extensions of the languages Lenz names, as they are written in a project.
const LANGUAGES: [(&[&str], &str); 13] = [
    (&["rs"], "Rust"), (&["rb", "rake"], "Ruby"), (&["py"], "Python"), (&["ts", "tsx", "mts", "cts"], "TypeScript"),
    (&["js", "jsx", "mjs", "cjs"], "JavaScript"), (&["java"], "Java"), (&["kt", "kts"], "Kotlin"), (&["sh", "bash"], "Bash"),
    (&["go"], "Go"), (&["c", "h"], "C"), (&["cc", "cpp", "hpp", "cxx"], "C++"), (&["cs"], "C#"), (&["php"], "PHP"),
];

/// A build tool and the file that shows it (at the root or in a folder).
const BUILD: [(&str, &str); 16] = [
    ("Cargo.toml", "Cargo"), ("Gemfile", "Bundler"), ("Rakefile", "Rake"), ("pom.xml", "Maven"), ("build.gradle", "Gradle"),
    ("build.gradle.kts", "Gradle"), ("yarn.lock", "Yarn"), ("pnpm-lock.yaml", "pnpm"), ("package-lock.json", "npm"),
    ("bun.lockb", "Bun"), ("poetry.lock", "Poetry"), ("uv.lock", "uv"), ("requirements.txt", "pip"), ("go.mod", "Go modules"),
    ("Makefile", "Make"), ("CMakeLists.txt", "CMake"),
];

/// Manifests whose text names frameworks and test tools.
const MANIFESTS: [&str; 9] = ["Gemfile", "package.json", "pyproject.toml", "requirements.txt", "pom.xml", "build.gradle", "build.gradle.kts", "Cargo.toml", "go.mod"];

/// A framework, a test tool when `test`, and what a manifest says when it uses it.
const NAMED: [(&str, &str, bool); 24] = [
    ("rails", "Rails", false), ("sinatra", "Sinatra", false), ("rspec", "RSpec", true), ("minitest", "Minitest", true),
    ("\"react\"", "React", false), ("\"next\"", "Next.js", false), ("\"express\"", "Express", false), ("\"vue\"", "Vue", false),
    ("@angular/core", "Angular", false), ("@nestjs/core", "NestJS", false), ("\"jest\"", "Jest", true), ("\"vitest\"", "Vitest", true),
    ("django", "Django", false), ("flask", "Flask", false), ("fastapi", "FastAPI", false), ("pytest", "pytest", true),
    ("spring-boot", "Spring Boot", false), ("io.ktor", "Ktor", false), ("junit", "JUnit", true), ("axum", "axum", false),
    ("actix-web", "Actix Web", false), ("rocket", "Rocket", false), ("tokio", "Tokio", false), ("gin-gonic", "Gin", false),
];

/// Folders that hold tests, and file names that are tests.
const TEST_FOLDERS: [&str; 6] = ["spec", "test", "tests", "__tests__", "src/test", "e2e"];
const TEST_NAMES: [(&str, &str); 7] = [("_spec.rb", "*_spec.rb"), ("_test.rb", "*_test.rb"), ("_test.py", "*_test.py"), (".test.ts", "*.test.ts"),
    (".spec.ts", "*.spec.ts"), (".test.js", "*.test.js"), ("_test.go", "*_test.go")];

impl Profile {
    /// The profile of a project with these files (paths relative to its root, `/`-separated). `read` gives the text
    /// of a root-level manifest or instruction file, or `None`.
    pub fn detect(files: &[&str], read: &mut dyn FnMut(&str) -> Option<String>) -> Profile {
        let mut counts: HashMap<&'static str, usize> = HashMap::new();
        let mut build: Vec<&'static str> = Vec::new();
        let mut folders: Vec<&str> = Vec::new();
        let mut names: Vec<&str> = Vec::new();
        let mut python_tests = false;
        let (mut node, mut pyproject) = (false, false);
        for file in files {
            let base = file.rsplit('/').next().unwrap_or(file);
            if let Some((_, ext)) = base.rsplit_once('.')
                && let Some((_, language)) = LANGUAGES.iter().find(|(exts, _)| exts.contains(&ext.to_ascii_lowercase().as_str()))
            {
                *counts.entry(language).or_default() += 1;
            }
            if let Some((_, tool)) = BUILD.iter().find(|(name, _)| *name == base) && !build.contains(tool) { build.push(tool); }
            node |= base == "package.json";
            pyproject |= base == "pyproject.toml";
            for folder in TEST_FOLDERS {
                if (file.starts_with(&format!("{folder}/")) || file.contains(&format!("/{folder}/"))) && !folders.contains(&folder) { folders.push(folder); }
            }
            if let Some((_, pattern)) = TEST_NAMES.iter().find(|(end, _)| base.ends_with(end)) && !names.contains(pattern) { names.push(pattern); }
            python_tests |= base.starts_with("test_") && base.ends_with(".py");
        }
        // A lockfile names the package manager better than package.json does; without one, npm reads it.
        if node && !build.iter().any(|b| ["Yarn", "pnpm", "npm", "Bun"].contains(b)) { build.push("npm"); }
        if build.contains(&"npm") && build.iter().any(|b| ["Yarn", "pnpm", "Bun"].contains(b)) { build.retain(|b| *b != "npm"); }
        if pyproject && !build.iter().any(|b| ["Poetry", "uv"].contains(b)) { build.push("pyproject.toml"); }
        let mut languages: Vec<(&'static str, usize)> = counts.into_iter().collect();
        languages.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let mut frameworks = Vec::new();
        let mut tools = Vec::new();
        for manifest in MANIFESTS.iter().filter(|m| files.contains(m)) {
            let Some(text) = read(manifest) else { continue };
            let text = text.to_ascii_lowercase();
            for (needle, name, test) in NAMED {
                if text.contains(needle) {
                    let list = if test { &mut tools } else { &mut frameworks };
                    if !list.contains(&name) { list.push(name); }
                }
            }
        }
        let mut tests: Vec<String> = folders.iter().map(|f| format!("{f}/")).collect();
        tests.extend(names.iter().map(|n| (*n).to_owned()));
        if python_tests { tests.push("test_*.py".into()); }
        tests.extend(tools.iter().map(|t| (*t).to_owned()));
        let conventions = CONVENTION_FILES.iter().filter(|f| files.contains(f)).filter_map(|file| {
            let text = read(file)?;
            let cut = text.chars().count() > MAX_CONVENTION_CHARS;
            let text = if cut { text.chars().take(MAX_CONVENTION_CHARS).collect() } else { text };
            Some(Convention { file: (*file).to_owned(), text, cut })
        }).collect();
        Profile { languages, build, frameworks, tests, conventions }
    }

    /// The profile in a few lines, without the instruction files' text.
    pub fn summary(&self) -> String {
        let mut lines = Vec::new();
        let list = |items: Vec<String>| items.join(", ");
        if !self.languages.is_empty() { lines.push(format!("Languages: {}", list(self.languages.iter().map(|(l, n)| format!("{l} ({n} files)")).collect()))); }
        if !self.build.is_empty() { lines.push(format!("Build: {}", list(self.build.iter().map(|b| (*b).to_owned()).collect()))); }
        if !self.frameworks.is_empty() { lines.push(format!("Frameworks: {}", list(self.frameworks.iter().map(|f| (*f).to_owned()).collect()))); }
        if !self.tests.is_empty() { lines.push(format!("Tests: {}", self.tests.join(", "))); }
        if !self.conventions.is_empty() { lines.push(format!("Instructions for agents: {}", list(self.conventions.iter().map(|c| c.file.clone()).collect()))); }
        lines.join("\n")
    }
}

/// A declaration the map can show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub file: String,
    /// Counted from 1.
    pub line: u32,
    /// `class`, `method`, `function`, …
    pub kind: String,
    pub name: String,
    /// The declaration's line, trimmed and shortened.
    pub signature: String,
}

impl Symbol {
    pub fn new(file: &str, line: u32, kind: &str, name: &str, signature: &str) -> Symbol {
        let signature = signature.trim();
        let signature = if signature.chars().count() > MAX_SIGNATURE_CHARS { format!("{}…", signature.chars().take(MAX_SIGNATURE_CHARS - 1).collect::<String>()) } else { signature.to_owned() };
        Symbol { file: file.to_owned(), line, kind: kind.to_owned(), name: name.to_owned(), signature }
    }
}

/// How many files mention each of `names` as a whole identifier, counting a file once; `None` when cancelled.
pub fn count_references<'a>(names: &HashSet<&str>, texts: impl IntoIterator<Item = &'a str>, cancel: &Cancel) -> Option<HashMap<String, usize>> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for text in texts {
        if cancel.is_cancelled() { return None; }
        seen.clear();
        for word in text.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()) {
            if let Some(name) = names.get(word) && seen.insert(name) { *counts.entry((*name).to_owned()).or_default() += 1; }
        }
    }
    Some(counts)
}

/// One file of the map: its declarations in line order and the file's rank.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapFile {
    pub file: String,
    /// The sum of its declarations' references from other files.
    pub score: usize,
    pub symbols: Vec<Symbol>,
}

impl MapFile {
    pub fn render(&self) -> String {
        let mut out = self.file.clone();
        for s in &self.symbols { out.push_str(&format!("\n  {}: {}", s.line, s.signature)); }
        out
    }
}

/// Signature skeletons of the project, the most referenced files first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoMap {
    pub files: Vec<MapFile>,
}

impl RepoMap {
    /// Ranks `symbols` by `references` (files mentioning each name, the declaring file among them). A name shorter
    /// than three characters ranks nothing: such names match too much to mean a use.
    pub fn rank(symbols: Vec<Symbol>, references: &HashMap<String, usize>) -> RepoMap {
        let mut by_file: BTreeMap<String, Vec<Symbol>> = BTreeMap::new();
        for s in symbols { by_file.entry(s.file.clone()).or_default().push(s); }
        let mut files: Vec<MapFile> = by_file.into_iter().map(|(file, mut symbols)| {
            symbols.sort_by_key(|s| s.line);
            symbols.dedup_by(|a, b| a.line == b.line && a.name == b.name);
            let score = symbols.iter().filter(|s| s.name.chars().count() >= 3).map(|s| references.get(&s.name).copied().unwrap_or(0).saturating_sub(1)).sum();
            MapFile { file, score, symbols }
        }).collect();
        files.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.file.cmp(&b.file)));
        RepoMap { files }
    }
}

/// What a pack holds, in the order Lenz fills it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    Question,
    /// The code the question is about.
    Target,
    Profile,
    /// Code the caller found related (callers, callees, call sites, writes), in its order.
    Related,
    /// `AGENTS.md` or `CLAUDE.md`.
    Convention,
    Map,
}

/// Whether a part is in the pack as it is, shortened, or left out for want of room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fit {
    Whole,
    /// Shortened: the lines kept when it is code, else `None`.
    Cut(Option<Lines>),
    Omitted,
}

/// A piece of a pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub kind: PartKind,
    /// What it is, for the confirmation: `shop/order.rb lines 10–42`, `the project profile`.
    pub label: String,
    /// The text sent; empty when omitted.
    pub text: String,
    pub fit: Fit,
    /// The project file it quotes.
    pub file: Option<String>,
}

/// A code excerpt for a pack: a file's lines, the first counted from `lines.start`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Excerpt {
    pub file: String,
    pub lines: Lines,
    pub text: Vec<String>,
    /// Why it is included: `caller`, `definition of total`.
    pub why: String,
    /// The line it is about, kept when the excerpt is cut (defaults to its first).
    pub focus: Option<u32>,
}

/// What a question sends: see [`Pack::build`].
pub struct Question<'a> {
    /// What the Agent is asked, with Lenz's instructions for it.
    pub text: &'a str,
    /// The asked code; none for a question about no particular code (a chat with nothing attached).
    pub target: Option<Excerpt>,
    pub profile: Option<&'a Profile>,
    pub related: Vec<Excerpt>,
    /// The instruction files whose text goes, usually the profile's.
    pub conventions: &'a [Convention],
    pub map: Option<&'a RepoMap>,
}

/// The context for one question, within its budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pack {
    pub parts: Vec<Part>,
    pub budget: usize,
    /// A part did not fit whole: the rest are left out.
    full: bool,
}

impl Pack {
    /// Fills a pack of at most `budget` tokens (by [`tokens`], counting [`Pack::render`]'s text). The question comes
    /// first, then the asked code; then the profile, the related excerpts in their order, the instruction files and
    /// the map's files by rank. Parts go in whole, in that order, until one does not fit: that one is shortened (code
    /// keeps the lines around its focus, an instruction file its first lines, the map its first files) or left out,
    /// and every part after it is left out. So a smaller budget only ever gives up the end of that order.
    pub fn build(question: Question<'_>, budget: usize) -> Pack {
        let mut pack = Pack { parts: Vec::new(), budget, full: false };
        let mut left = budget;
        // The question always goes, shortened only when it would leave the asked code less than half the budget.
        let target = question.target.as_ref().map_or(0, |t| tokens(&t.text.join("\n")) + t.text.len() * 3 + 16);
        let asked = cut_text(question.text, left.saturating_sub(target.min(budget / 2)));
        left = left.saturating_sub(tokens(&asked) + SEPARATOR);
        pack.parts.push(Part { kind: PartKind::Question, label: "the question".into(), fit: if asked.len() < question.text.len() { Fit::Cut(None) } else { Fit::Whole }, text: asked, file: None });
        // The asked code, as much as fits: at least its focus line.
        if let Some(target) = &question.target { pack.push_excerpt(PartKind::Target, target, &mut left, 1); }
        if let Some(profile) = question.profile {
            let summary = profile.summary();
            let text = format!("## Project\n{summary}");
            pack.push_whole(PartKind::Profile, "the project profile".into(), text, &mut left);
        }
        for excerpt in &question.related { pack.push_excerpt(PartKind::Related, excerpt, &mut left, MIN_CUT_LINES); }
        for convention in question.conventions {
            let head = format!("## {}\n", convention.file);
            let room = left.saturating_sub(tokens(&head) + SEPARATOR);
            let kept = if pack.full { String::new() } else { cut_lines(&convention.text, room) };
            let (text, fit) = if kept.is_empty() { (String::new(), Fit::Omitted) }
                else if kept.len() < convention.text.len() { (format!("{head}{kept}"), Fit::Cut(None)) }
                else { (format!("{head}{kept}"), Fit::Whole) };
            left = left.saturating_sub(if text.is_empty() { 0 } else { tokens(&text) + SEPARATOR });
            pack.full |= fit != Fit::Whole;
            pack.parts.push(Part { kind: PartKind::Convention, label: convention.file.clone(), text, fit, file: None });
        }
        if let Some(map) = question.map.filter(|m| !m.files.is_empty()) {
            let head = "## Repository map (most used first)";
            let mut text = head.to_owned();
            let mut shown = 0;
            for file in map.files.iter().take(if pack.full { 0 } else { map.files.len() }) {
                let next = format!("\n{}", file.render());
                if tokens(&text) + tokens(&next) + SEPARATOR > left { break; }
                text.push_str(&next);
                shown += 1;
            }
            let total = map.files.len();
            let label = format!("a map of {total} files");
            if shown == 0 {
                pack.parts.push(Part { kind: PartKind::Map, label, text: String::new(), fit: Fit::Omitted, file: None });
            } else {
                let fit = if shown == total { Fit::Whole } else { Fit::Cut(None) };
                pack.parts.push(Part { kind: PartKind::Map, label: if shown == total { label } else { format!("a map of {shown} of {total} files") }, text, fit, file: None });
            }
        }
        pack
    }

    fn push_whole(&mut self, kind: PartKind, label: String, text: String, left: &mut usize) {
        let cost = tokens(&text) + SEPARATOR;
        if !self.full && cost <= *left {
            *left -= cost;
            self.parts.push(Part { kind, label, text, fit: Fit::Whole, file: None });
        } else {
            self.omit(kind, label);
        }
    }

    fn omit(&mut self, kind: PartKind, label: String) {
        self.full = true;
        self.parts.push(Part { kind, label, text: String::new(), fit: Fit::Omitted, file: None });
    }

    /// An excerpt whole, or the lines around its focus that fit (at least `min` of them), or left out.
    fn push_excerpt(&mut self, kind: PartKind, excerpt: &Excerpt, left: &mut usize, min: usize) {
        let head = |lines: Lines| format!("## {} lines {}–{} ({})", excerpt.file, lines.start, lines.end, excerpt.why);
        let render = |from: usize, to: usize| -> String {
            let first = excerpt.lines.start + from as u32;
            let mut out = head(Lines { start: first, end: first + (to - from) as u32 - 1 });
            for (i, line) in excerpt.text[from..to].iter().enumerate() { out.push_str(&format!("\n{:>5}  {line}", first + i as u32)); }
            out
        };
        let label = |lines: Lines| format!("{} lines {}–{}", excerpt.file, lines.start, lines.end);
        let n = excerpt.text.len();
        if n == 0 || self.full { return self.omit(kind, label(excerpt.lines)); }
        let whole = render(0, n);
        if tokens(&whole) + SEPARATOR <= *left {
            *left -= tokens(&whole) + SEPARATOR;
            self.parts.push(Part { kind, label: label(Lines { start: excerpt.lines.start, end: excerpt.lines.start + n as u32 - 1 }), text: whole, fit: Fit::Whole, file: Some(excerpt.file.clone()) });
            return;
        }
        // Grow a window around the focus, a line on each side in turn, while it fits.
        let focus = excerpt.focus.and_then(|f| f.checked_sub(excerpt.lines.start)).map_or(0, |f| (f as usize).min(n - 1));
        let (mut from, mut to) = (focus, focus + 1);
        if tokens(&render(from, to)) + SEPARATOR > *left { return self.omit(kind, label(excerpt.lines)); }
        loop {
            let mut grew = false;
            if to < n && tokens(&render(from, to + 1)) + SEPARATOR <= *left { to += 1; grew = true; }
            if from > 0 && tokens(&render(from - 1, to)) + SEPARATOR <= *left { from -= 1; grew = true; }
            if !grew { break; }
        }
        if to - from < min { return self.omit(kind, label(excerpt.lines)); }
        let text = render(from, to);
        *left -= tokens(&text) + SEPARATOR;
        self.full = true;
        let kept = Lines { start: excerpt.lines.start + from as u32, end: excerpt.lines.start + to as u32 - 1 };
        self.parts.push(Part { kind, label: label(kept), text, fit: Fit::Cut(Some(kept)), file: Some(excerpt.file.clone()) });
    }

    /// The text sent to the Agent: the parts in order, blank lines between them.
    pub fn render(&self) -> String { render(&self.parts) }

    /// The tokens [`Pack::render`] costs.
    pub fn used(&self) -> usize { tokens(&self.render()) }

    /// Each part and whether it fit, for the confirmation and the run's report.
    pub fn contents(&self) -> Vec<String> {
        self.parts.iter().filter(|p| p.kind != PartKind::Question).map(|p| match &p.fit {
            Fit::Whole => p.label.clone(),
            Fit::Cut(_) => format!("{} (shortened)", p.label),
            Fit::Omitted => format!("not {} (no room)", p.label),
        }).collect()
    }

    /// The code excerpts that did not go whole, as [`Pack::contents`] words them: what of the attached code the Agent
    /// was not given.
    pub fn trimmed(&self) -> Vec<String> {
        self.parts.iter().filter(|p| matches!(p.kind, PartKind::Target | PartKind::Related)).filter_map(|p| match &p.fit {
            Fit::Whole => None,
            Fit::Cut(_) => Some(format!("{} (shortened)", p.label)),
            Fit::Omitted => Some(format!("not {} (no room)", p.label)),
        }).collect()
    }

    /// What is sent, in one phrase for the first-send confirmation: the parts that went, joined.
    pub fn summary(&self) -> String {
        let sent: Vec<String> = self.parts.iter().filter(|p| p.kind != PartKind::Question && p.fit != Fit::Omitted).map(|p| p.label.clone()).collect();
        match sent.as_slice() {
            [] => "the question".into(),
            [one] => one.clone(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        }
    }
}

/// `parts` as the Agent reads them.
pub fn render(parts: &[Part]) -> String {
    parts.iter().filter(|p| !p.text.is_empty()).map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n\n")
}

/// The two newlines [`Pack::render`] puts between parts, counted generously.
const SEPARATOR: usize = 1;

/// The beginning of `text` that costs at most `budget` tokens.
fn cut_text(text: &str, budget: usize) -> String {
    if tokens(text) <= budget { return text.to_owned(); }
    text.chars().take(budget * 3).collect()
}

/// The whole lines at the beginning of `text` that cost at most `budget` tokens.
fn cut_lines(text: &str, budget: usize) -> String {
    if tokens(text) <= budget { return text.to_owned(); }
    let mut kept = String::new();
    for line in text.lines() {
        let next = if kept.is_empty() { line.to_owned() } else { format!("{kept}\n{line}") };
        if tokens(&next) > budget { break; }
        kept = next;
    }
    kept
}

#[cfg(test)]
mod tests;
