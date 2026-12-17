//! `call_sites` and `write_sites` for one symbol, on demand: its references (from its language server, else a
//! whole-word search), each read with syntax ([`lenz_content::highlight::sites`]) one file at a time on the syntax
//! pool, at most [`MAX_FILES`] files, checking for cancellation between files.
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use lenz_agent::tools::{Answer, CallSite, Cancel, Location, Passed, Place};
use lenz_content::highlight::sites::{self, Ask, Parameter, ParameterKind, Use};
use lenz_content::highlight::{self, Language};

use super::{AgentQuestion, LineCache, Question, Workspace, cancelled, short_symbol, word_in};

/// Files a `call_sites` or `write_sites` answer reads, at most; references in other files are counted as unread.
const MAX_FILES: usize = 40;
/// Files whose language server Lenz asks which references write (document highlights), at most.
const MAX_HIGHLIGHT_FILES: usize = 10;
/// Declarations tried for a function's parameters, at most.
const MAX_DECLARATIONS: usize = 4;
/// LSP `DocumentHighlightKind.Write`.
const HIGHLIGHT_WRITE: u64 = 3;

/// A reference: its project file, line (0-based) and, from a language server, its column in UTF-16 units.
#[derive(Clone, Debug)]
struct Point {
    file: String,
    line: u32,
    column: Option<u32>,
}

/// One file's references, read.
struct Read {
    file: String,
    language: Language,
    /// Each reference's line (0-based), byte range and what it does.
    uses: Vec<(u32, Range<usize>, Use)>,
}

impl Workspace {
    pub(super) fn call_sites(&self, place: &Place, cancel: &Cancel) -> Result<Answer, String> {
        let name = short_symbol(&place.symbol);
        let points = self.points(place, cancel)?;
        let parameters = self.parameters(place, cancel);
        let (reads, unread) = self.read_points(&points, name, cancel)?;
        let mut lines = LineCache::default();
        let (mut calls, mut other) = (Vec::new(), 0usize);
        for read in &reads {
            for (line, _, used) in &read.uses {
                let Use::Call(arguments) = used else { other += 1; continue };
                let bound = sites::bind(read.language, parameters.as_deref().unwrap_or_default(), arguments);
                let passed = bound.into_iter().map(|b| Passed { parameter: b.parameter, text: b.text, default: b.default }).collect();
                let location = Location { file: read.file.clone(), line: line + 1, text: lines.line(self, &read.file, *line), note: None };
                calls.push(CallSite { location, passed });
            }
        }
        // The declaration itself is a reference that is not a call.
        if parameters.is_some() { other = other.saturating_sub(1); }
        Ok(Answer::CallSites { parameters: parameters.map(|list| list.iter().map(shown).collect()), calls, other, unread })
    }

    pub(super) fn write_sites(&self, place: &Place, cancel: &Cancel) -> Result<Answer, String> {
        let name = short_symbol(&place.symbol);
        let points = self.points(place, cancel)?;
        let (reads, unread) = self.read_points(&points, name, cancel)?;
        let mut lines = LineCache::default();
        let (mut writes, mut count) = (Vec::new(), 0);
        for (n, read) in reads.iter().enumerate() {
            let server = if n < MAX_HIGHLIGHT_FILES { self.server_writes(read, cancel) } else { Vec::new() };
            for (line, range, used) in &read.uses {
                let note = match used {
                    Use::Write(write) => write.label(),
                    _ if server.contains(&range.start) => "writes (its language server says)".into(),
                    _ => { count += 1; continue; }
                };
                writes.push(Location { file: read.file.clone(), line: line + 1, text: lines.line(self, &read.file, *line), note: Some(note) });
            }
        }
        Ok(Answer::Writes { writes, reads: count, unread })
    }

    /// The symbol's references, the asked place included: from its language server, else every whole-word match.
    fn points(&self, place: &Place, cancel: &Cancel) -> Result<Vec<Point>, String> {
        let mut points = vec![Point { file: place.file.clone(), line: place.line.saturating_sub(1), column: None }];
        if let Some(semantic) = &self.semantic && let Ok(at) = self.question_at(place)
            && let Ok(reply) = semantic.ask(at(Question::Usages), cancel) {
            points.extend(self.server_points(&reply.value));
            return Ok(points);
        }
        if cancel.is_cancelled() { return Err(cancelled()); }
        let found = self.search(short_symbol(&place.symbol), false, true, None, cancel)?;
        points.extend(found.into_iter().map(|l| Point { file: l.file, line: l.line.saturating_sub(1), column: None }));
        Ok(points)
    }

    /// Locations a server answered, inside the project, with their columns.
    fn server_points(&self, value: &serde_json::Value) -> Vec<Point> {
        let all: Vec<&serde_json::Value> = match value { serde_json::Value::Array(items) => items.iter().collect(), serde_json::Value::Null => Vec::new(), one => vec![one] };
        all.into_iter().filter_map(|l| {
            let uri = l["uri"].as_str().or_else(|| l["targetUri"].as_str())?;
            let range = if l["range"].is_object() { &l["range"] } else { &l["targetSelectionRange"] };
            let line = u32::try_from(range["start"]["line"].as_u64()?).ok()?;
            let column = range["start"]["character"].as_u64().and_then(|c| u32::try_from(c).ok());
            Some(Point { file: self.relative(uri)?, line, column })
        }).collect()
    }

    /// Reads the points' files with syntax: at most [`MAX_FILES`], in a stable order; references elsewhere, or in a
    /// language Lenz does not read, are counted as unread.
    fn read_points(&self, points: &[Point], name: &str, cancel: &Cancel) -> Result<(Vec<Read>, usize), String> {
        let mut by_file: BTreeMap<&str, Vec<&Point>> = BTreeMap::new();
        for point in points { by_file.entry(&point.file).or_default().push(point); }
        let (mut reads, mut unread) = (Vec::new(), 0);
        for (n, (file, points)) in by_file.into_iter().enumerate() {
            if cancel.is_cancelled() { return Err(cancelled()); }
            let Some((text, language)) = (n < MAX_FILES).then(|| self.readable(file)).flatten() else { unread += points.len(); continue };
            let ranges = ranges(&text, &points, name);
            let ask = Ask { uses: ranges.iter().map(|(_, r)| r.clone()).collect(), declaration: None };
            let current = { let cancel = cancel.clone(); move || !cancel.is_cancelled() };
            let Some(found) = sites::sites_while(language, text, ask, current) else {
                if cancel.is_cancelled() { return Err(cancelled()); }
                unread += ranges.len();
                continue;
            };
            let uses = ranges.into_iter().zip(found.uses).map(|((line, range), used)| (line, range, used)).collect();
            reads.push(Read { file: file.to_owned(), language, uses });
        }
        Ok((reads, unread))
    }

    /// A file's text and language, when Lenz reads its syntax.
    fn readable(&self, file: &str) -> Option<(std::sync::Arc<str>, Language)> {
        let text = self.text_of(file).ok()?;
        let path = lenz_agent::tools::project_path(&self.root, file).ok()?;
        let language = highlight::detect(&path, text.lines().next().unwrap_or_default()).filter(|l| sites::has_sites(*l))?;
        Some((text, language))
    }

    /// The function's parameters, from the first declaration that has them: the language server's definition, the
    /// asked place, then declarations of that name in Lenz's index.
    fn parameters(&self, place: &Place, cancel: &Cancel) -> Option<Vec<Parameter>> {
        let name = short_symbol(&place.symbol);
        let mut candidates = Vec::new();
        if let Some(semantic) = &self.semantic && let Ok(at) = self.question_at(place)
            && let Ok(reply) = semantic.ask(at(Question::Definition), cancel) {
            candidates.extend(self.server_points(&reply.value));
        }
        candidates.push(Point { file: place.file.clone(), line: place.line.saturating_sub(1), column: None });
        candidates.extend(self.index.iter().flat_map(|(file, items)| items.iter().filter(|i| &*i.decl.name == name)
            .map(|i| Point { file: file.to_string(), line: i.line, column: None })));
        for candidate in candidates.into_iter().take(MAX_DECLARATIONS) {
            if cancel.is_cancelled() { return None; }
            let Some((text, language)) = self.readable(&candidate.file) else { continue };
            for (_, range) in ranges(&text, &[&candidate], name) {
                let current = { let cancel = cancel.clone(); move || !cancel.is_cancelled() };
                let ask = Ask { uses: Vec::new(), declaration: Some(range) };
                if let Some(parameters) = sites::sites_while(language, text.clone(), ask, current).and_then(|s| s.parameters) { return Some(parameters); }
            }
        }
        None
    }

    /// Where `read`'s language server says its document writes the symbol (byte offsets), when it says.
    fn server_writes(&self, read: &Read, cancel: &Cancel) -> Vec<usize> {
        let (Some(semantic), Some((line, range, _))) = (&self.semantic, read.uses.first()) else { return Vec::new() };
        let Ok(text) = self.text_of(&read.file) else { return Vec::new() };
        let Ok(path) = lenz_agent::tools::project_path(&self.root, &read.file) else { return Vec::new() };
        let starts = line_starts(&text);
        let column = |line: usize, byte: usize| starts.get(line).and_then(|&s| text.get(s..byte)).map(|before| before.encode_utf16().count());
        let Some(start) = starts.get(*line as usize) else { return Vec::new() };
        let (Ok(byte), Some(utf16)) = (u32::try_from(range.start - start), column(*line as usize, range.start)) else { return Vec::new() };
        let question = AgentQuestion::At { path, language: read.language, line: *line, columns: (byte, utf16 as u32), question: Question::Highlight };
        let Ok(reply) = semantic.ask(question, cancel) else { return Vec::new() };
        let writes: Vec<(usize, usize)> = reply.value.as_array().into_iter().flatten().filter(|h| h["kind"].as_u64() == Some(HIGHLIGHT_WRITE)).filter_map(|h| {
            let start = &h["range"]["start"];
            Some((usize::try_from(start["line"].as_u64()?).ok()?, usize::try_from(start["character"].as_u64()?).ok()?))
        }).collect();
        read.uses.iter().filter(|(line, range, _)| column(*line as usize, range.start).is_some_and(|c| writes.contains(&(*line as usize, c))))
            .map(|(_, range, _)| range.start).collect()
    }
}

/// A parameter as declared: `speed`, `express = false`, `*rest`, `**opts`, `&blk`, `key = 3 (by name)`.
fn shown(p: &Parameter) -> String {
    let name = match p.kind {
        ParameterKind::Rest => format!("*{}", p.name),
        ParameterKind::KeywordRest => format!("**{}", p.name),
        ParameterKind::Block => format!("&{}", p.name),
        ParameterKind::Positional | ParameterKind::Keyword => p.name.clone(),
    };
    let default = p.default.as_ref().map(|d| format!(" = {d}")).unwrap_or_default();
    let by_name = if p.kind == ParameterKind::Keyword { " (by name)" } else { "" };
    format!("{name}{default}{by_name}")
}

/// Byte offsets where each line of `text` starts.
fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect()
}

/// Each point's byte range of `name`: at a server's column, or every whole-word `name` on its line; duplicates
/// (a server's reference and the asked place) once.
fn ranges(text: &str, points: &[&Point], name: &str) -> Vec<(u32, Range<usize>)> {
    let starts = line_starts(text);
    let mut out: Vec<(u32, Range<usize>)> = Vec::new();
    let mut seen: HashMap<usize, ()> = HashMap::new();
    for point in points {
        let Some(&start) = starts.get(point.line as usize) else { continue };
        let end = starts.get(point.line as usize + 1).map_or(text.len(), |e| e.saturating_sub(1));
        let Some(line) = text.get(start..end) else { continue };
        let at_column = point.column.and_then(|c| byte_at_utf16(line, c as usize)).filter(|&b| line.get(b..).is_some_and(|rest| rest.starts_with(name)));
        let found: Vec<usize> = match at_column { Some(byte) => vec![byte], None => words(line, name) };
        for byte in found {
            if seen.insert(start + byte, ()).is_none() { out.push((point.line, start + byte..start + byte + name.len())); }
        }
    }
    out.sort_by_key(|(_, r)| r.start);
    out
}

fn byte_at_utf16(line: &str, column: usize) -> Option<usize> {
    let mut units = 0;
    for (byte, c) in line.char_indices() {
        if units >= column { return Some(byte); }
        units += c.len_utf16();
    }
    (units == column).then_some(line.len())
}

/// Every whole-word `name` in `line`, in bytes.
fn words(line: &str, name: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rest) = line.get(from..) && let Some(at) = word_in(rest, name).filter(|&at| rest.get(at..).is_some_and(|r| r.starts_with(name))) {
        let before = rest.get(..at).and_then(|b| b.chars().next_back());
        let after = rest.get(at + name.len()..).and_then(|a| a.chars().next());
        let part = |c: char| c.is_alphanumeric() || c == '_';
        if !before.is_some_and(part) && !after.is_some_and(part) { out.push(from + at); }
        from += at + name.len().max(1);
    }
    out
}

#[cfg(test)]
mod tests;
