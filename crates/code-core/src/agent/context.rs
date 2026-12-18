//! A question's Context Pack from the captured project: the [`Profile`] from its file names, root manifests and
//! instruction files; the [`RepoMap`] from the declaration index, ranked by how many files mention each name; and the
//! pack itself ([`lenz_agent::context::Pack`]), budgeted to the Agent. Files are read one at a time with a
//! cancellation check between them, within fixed limits, an open document's text before the file on disk.
use std::collections::HashSet;

use lenz_agent::context::{self, Excerpt, Pack, Profile, Question, RepoMap, Symbol};
use lenz_agent::result::Lines;
use lenz_agent::tools::Cancel;
use lenz_content::highlight::DeclKind;

use super::{Workspace, cancelled};

/// The most files a map reads to count references; the rest are not counted.
const MAP_FILES: usize = 5_000;
/// The most bytes a map reads in all, and from one file.
const MAP_BYTES: usize = 64 << 20;
const MAP_FILE_BYTES: u64 = 1 << 20;
/// The largest manifest or instruction file a profile reads.
const PROFILE_FILE_BYTES: u64 = 256 << 10;

/// An excerpt's place in a question: a file's lines, why they are sent, and the line asked about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub file: String,
    pub lines: Lines,
    pub why: String,
    pub focus: Option<u32>,
}

/// Said of an Agent with Lenz's tools in the first-send confirmation: the code it reads is not in the question.
pub const READS: &str = " (the Agent reads the code it needs, from the whole project, with Lenz's read-only tools)";

/// What `pack` sends, for the first-send confirmation of an Agent that `explores` or not.
pub fn sends(pack: &Pack, explores: bool) -> String {
    let held = pack.summary();
    if !explores { return held; }
    // A pack that fit nothing else calls itself "the question".
    if held == "the question" { format!("{held}{READS}") } else { format!("the question, with {held}{READS}") }
}

/// What a question asks about: its text, the asked code and what else the caller found related, in its order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub text: String,
    /// The asked code; none when the question is about no particular code.
    pub target: Option<Wanted>,
    pub related: Vec<Wanted>,
}

/// How much of the project a map counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    pub files: usize,
    /// Files past the limits, unreadable or too large.
    pub skipped: usize,
}

/// Declarations a map shows: code, not markup headings, CSS selectors or HTML elements.
fn mapped(kind: DeclKind) -> bool {
    match kind {
        DeclKind::Module | DeclKind::Type | DeclKind::Interface | DeclKind::Function | DeclKind::Method
            | DeclKind::Component | DeclKind::Constant | DeclKind::Macro => true,
        DeclKind::Element | DeclKind::Selector | DeclKind::Impl | DeclKind::Heading => false,
    }
}

/// Whether `file` is code whose names count as uses: not documentation, markup, styles or data.
fn code(file: &str) -> bool {
    let path = std::path::Path::new(file);
    let prose = path.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(),
        "md" | "markdown" | "txt" | "rst" | "adoc" | "html" | "htm" | "css" | "scss" | "json" | "yaml" | "yml" | "toml" | "xml" | "lock" | "csv"));
    !prose && lenz_content::highlight::detect(path, "").is_some()
}

impl Workspace {
    /// The project's profile: languages and build files from the file list, frameworks and test tools from the root
    /// manifests, and `AGENTS.md` / `CLAUDE.md` from its root.
    pub fn profile(&self) -> Profile {
        let files: Vec<&str> = self.files.iter().map(|f| &**f).collect();
        Profile::detect(&files, &mut |name| {
            let small = self.open.contains_key(name) || lenz_agent::tools::project_path(&self.root, name).ok()
                .and_then(|p| std::fs::metadata(p).ok()).is_some_and(|m| m.len() <= PROFILE_FILE_BYTES);
            small.then(|| self.text_of(name).ok()).flatten().map(|t| t.to_string())
        })
    }

    /// The indexed declarations as a map ranked by references: each file with a declaration is read once for its
    /// signature lines and the names it mentions, within [`MAP_FILES`] and [`MAP_BYTES`].
    pub fn repo_map(&self, cancel: &Cancel) -> Result<(RepoMap, Counted), String> {
        let mut symbols = Vec::new();
        let mut texts: Vec<std::sync::Arc<str>> = Vec::new();
        let mut counted = Counted::default();
        let mut bytes = 0;
        let declared: std::collections::HashMap<&str, &std::sync::Arc<[crate::index::Indexed]>> = self.index.iter().map(|(f, e)| (&**f, e)).collect();
        // The files with declarations first, so their signatures are read; then the rest of the code that mentions them.
        let order = self.index.iter().map(|(f, _)| f).chain(self.files.iter().filter(|f| !declared.contains_key(&***f)));
        for file in order {
            if cancel.is_cancelled() { return Err(cancelled()); }
            if counted.files >= MAP_FILES || bytes >= MAP_BYTES { counted.skipped += 1; continue; }
            let entries = declared.get(&**file).filter(|e| e.iter().any(|i| mapped(i.decl.kind)));
            if entries.is_none() && !code(file) { continue; }
            let size_ok = self.open.contains_key(&**file) || lenz_agent::tools::project_path(&self.root, file).ok()
                .and_then(|p| std::fs::metadata(p).ok()).is_some_and(|m| m.len() <= MAP_FILE_BYTES);
            let Some(text) = size_ok.then(|| self.text_of(file).ok()).flatten() else { counted.skipped += 1; continue };
            counted.files += 1;
            bytes += text.len();
            if let Some(entries) = entries {
                let lines: Vec<&str> = text.lines().collect();
                for item in entries.iter().filter(|i| mapped(i.decl.kind)) {
                    let signature = lines.get(item.line as usize).copied().unwrap_or(&item.decl.name);
                    symbols.push(Symbol::new(file, item.line + 1, item.decl.kind.label(), &item.decl.name, signature));
                }
            }
            texts.push(text);
        }
        let names: HashSet<&str> = symbols.iter().map(|s| s.name.as_str()).collect();
        let references = context::count_references(&names, texts.iter().map(|t| &**t), cancel).ok_or_else(cancelled)?;
        Ok((RepoMap::rank(symbols, &references), counted))
    }

    /// The lines of the innermost indexed declaration holding `line` (counted from 1) of `file`, for "the asked
    /// method"; `None` when no declaration holds it.
    pub fn enclosing(&self, file: &str, line: u32) -> Option<Lines> {
        let (_, entries) = self.index.iter().find(|(f, _)| &**f == file)?;
        let at = line.checked_sub(1)?;
        entries.iter().filter(|i| mapped(i.decl.kind) && i.decl.first_line <= at && at <= i.decl.last_line)
            .min_by_key(|i| i.decl.last_line - i.decl.first_line)
            .map(|i| Lines { start: i.decl.first_line + 1, end: i.decl.last_line + 1 })
    }

    fn excerpt(&self, wanted: &Wanted) -> Result<Excerpt, String> {
        let text = self.text_of(&wanted.file)?;
        let start = wanted.lines.start.max(1);
        let lines: Vec<String> = text.lines().skip(start as usize - 1).take((wanted.lines.end.saturating_sub(start) + 1) as usize).map(str::to_owned).collect();
        if lines.is_empty() { return Err(format!("{} has no line {start}", wanted.file)); }
        let end = start + lines.len() as u32 - 1;
        Ok(Excerpt { file: wanted.file.clone(), lines: Lines { start, end }, text: lines, why: wanted.why.clone(), focus: wanted.focus })
    }

    /// The pack for `ask` within `budget` tokens. The asked code must be readable; a related excerpt that cannot be
    /// read is left out. An Agent that `explores` ([`lenz_agent::ask::explores`]) reads the project itself and is given
    /// no code: its question says where to look.
    pub fn pack(&self, ask: &Ask, budget: usize, explores: bool, cancel: &Cancel) -> Result<Pack, String> {
        let target = ask.target.as_ref().map(|t| self.excerpt(t)).transpose()?;
        let related = ask.related.iter().filter_map(|w| self.excerpt(w).ok()).collect();
        self.build(&ask.text, target, related, budget, explores, cancel)
    }

    /// The pack for `text` with what the user attached, the first as the asked code. Unlike [`Self::pack`], an excerpt
    /// that cannot be read is an error: the user chose it, so the question does not go without it.
    pub fn pack_attached(&self, text: &str, attached: &[Wanted], budget: usize, explores: bool, cancel: &Cancel) -> Result<Pack, String> {
        // The reading tools' errors end with advice for the Agent (`…; list files with search`): the user gets the fact.
        let read = |w: &Wanted| self.excerpt(w).map_err(|why| why.split(';').next().unwrap_or_default().to_owned());
        let mut excerpts = attached.iter().map(read).collect::<Result<Vec<_>, _>>()?.into_iter();
        let target = excerpts.next();
        self.build(text, target, excerpts.collect(), budget, explores, cancel)
    }

    fn build(&self, text: &str, target: Option<Excerpt>, related: Vec<Excerpt>, budget: usize, explores: bool, cancel: &Cancel) -> Result<Pack, String> {
        let profile = self.profile();
        if cancel.is_cancelled() { return Err(cancelled()); }
        let map = if explores { None } else { Some(self.repo_map(cancel)?.0) };
        let conventions = if explores { &[] } else { profile.conventions.as_slice() };
        let (target, related) = if explores { (None, Vec::new()) } else { (target, related) };
        Ok(Pack::build(Question { text, target, profile: Some(&profile), related, conventions, map: map.as_ref() }, budget))
    }
}

#[cfg(test)]
mod tests;
