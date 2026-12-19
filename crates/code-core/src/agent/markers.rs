//! `sources` and `links`: Lenz's marker rules ([`lenz_agent::markers`]) over the project's files, read one at a
//! time (an open document's text before the file on disk) with a cancellation check between files. A key or name
//! is looked for in a file's text before its lines are matched.
use std::path::Path;

use lenz_agent::markers::{self, Rules, Side, SourceRule};
use lenz_agent::tools::{Answer, Cancel, Link, LinkKey, Location, Scanned};

use super::{Workspace, cancelled};

/// The most files one call reads; the rest are counted as not read.
const MAX_FILES: usize = 5_000;
/// The most keys a `links` call by line follows.
const MAX_LINE_KEYS: usize = 3;

impl Workspace {
    pub(super) fn sources(&self, path: Option<&str>, name: Option<&str>, cancel: &Cancel) -> Result<Answer, String> {
        let (rules, warning) = Rules::current();
        let mut scanned = Scanned { warning, ..Scanned::default() };
        let mut found = vec![];
        let wanted = |text: &str| name.is_none_or(|n| text.contains(n));
        self.scan(path, wanted, cancel, &mut scanned, |file, language, text| {
            for hit in rules.sources(language, text) {
                if name.is_some_and(|n| !whole_word(hit.text, n)) { continue; }
                found.push(Location { file: file.to_owned(), line: hit.line, text: hit.text.trim().to_owned(), note: Some(note(hit.rule)) });
            }
        })?;
        Ok(Answer::Sources { found, scanned })
    }

    pub(super) fn links(&self, asked: &LinkKey, cancel: &Cancel) -> Result<Answer, String> {
        let (rules, warning) = Rules::current();
        let keys = match asked {
            LinkKey::Key(key) => vec![key.clone()],
            LinkKey::Line { file, line } => self.keys_at(&rules, file, *line)?,
        };
        let mut scanned = Scanned { warning, ..Scanned::default() };
        let mut links: Vec<Link> = vec![];
        let wanted = |text: &str| keys.iter().any(|k| text.contains(k.as_str()));
        self.scan(None, wanted, cancel, &mut scanned, |file, language, text| {
            for key in &keys {
                for hit in rules.links(language, text, Some(key)) {
                    let at = links.iter().position(|l| l.key == hit.key && l.kind == hit.rule.kind && l.evidence == hit.rule.evidence);
                    let at = at.unwrap_or_else(|| {
                        links.push(Link { key: hit.key.clone(), kind: hit.rule.kind.clone(), evidence: hit.rule.evidence.clone(),
                            emits: vec![], receives: vec![], mentions: vec![] });
                        links.len() - 1
                    });
                    let Some(link) = links.get_mut(at) else { continue };
                    let place = Location { file: file.to_owned(), line: hit.line, text: hit.text.trim().to_owned(), note: None };
                    match hit.side { Side::Emit => link.emits.push(place), Side::Receive => link.receives.push(place), Side::Mention => link.mentions.push(place) }
                }
            }
        })?;
        Ok(Answer::Links { links, scanned })
    }

    /// The keys the link rules find on `file`'s `line`.
    fn keys_at(&self, rules: &Rules, file: &str, line: u32) -> Result<Vec<String>, String> {
        let text = self.text_of(file)?;
        let language = markers::language(Path::new(file), text.lines().next().unwrap_or_default())
            .ok_or_else(|| format!("Lenz has no link rules for {file}'s language; give the key instead"))?;
        let content = text.lines().nth(line.saturating_sub(1) as usize).ok_or_else(|| format!("{file} has no line {line}"))?;
        let mut keys: Vec<String> = vec![];
        for hit in rules.links(language, content, None) {
            if !keys.contains(&hit.key) { keys.push(hit.key); }
        }
        if keys.is_empty() { return Err(format!("Lenz's link rules find no key on {file}:{line}; read the line and give the key instead")); }
        keys.truncate(MAX_LINE_KEYS);
        Ok(keys)
    }

    /// Calls `each` with the files under `path` (all when `None`) in a language the rules read, whose text
    /// `wanted` accepts.
    fn scan(&self, path: Option<&str>, wanted: impl Fn(&str) -> bool, cancel: &Cancel, scanned: &mut Scanned,
            mut each: impl FnMut(&str, &'static str, &str)) -> Result<(), String> {
        if let Some(path) = path { lenz_agent::tools::project_path(&self.root, path)?; }
        let within = |f: &str| path.is_none_or(|p| f == p || f.strip_prefix(p).is_some_and(|rest| rest.starts_with('/')));
        for file in self.files.iter().filter(|f| within(f)) {
            if cancel.is_cancelled() { return Err(cancelled()); }
            // Most files say their language by name; only a file without an extension is read for its first line.
            let by_name = markers::language(Path::new(&**file), "");
            if by_name.is_none() && Path::new(&**file).extension().is_some() { continue; }
            if scanned.files >= MAX_FILES { scanned.skipped += 1; continue; }
            let Ok(text) = self.text_of(file) else { scanned.skipped += usize::from(by_name.is_some()); continue };
            let Some(language) = by_name.or_else(|| markers::language(Path::new(&**file), text.lines().next().unwrap_or_default())) else { continue };
            scanned.files += 1;
            if wanted(&text) { each(file, language, &text); }
        }
        Ok(())
    }
}

/// `request: a request parameter (Rails)`.
fn note(rule: &SourceRule) -> String {
    let kind = serde_json::to_value(rule.kind).ok().and_then(|v| v.as_str().map(|s| s.replace('_', " "))).unwrap_or_default();
    match &rule.framework {
        Some(framework) => format!("{kind}: {} ({framework})", rule.note),
        None => format!("{kind}: {}", rule.note),
    }
}

/// `name` appears in `line` with no letter, digit or `_` either side.
fn whole_word(line: &str, name: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    line.match_indices(name).any(|(at, _)| {
        !line.get(..at).and_then(|b| b.chars().next_back()).is_some_and(part) && !line.get(at + name.len()..).and_then(|a| a.chars().next()).is_some_and(part)
    })
}

#[cfg(test)]
mod tests;
