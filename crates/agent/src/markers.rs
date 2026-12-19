//! Derived indexes from text rules: **source markers**, the lines where values enter a program (a request
//! parameter, an environment variable, a database query, the clock), and **string-keyed links**, emitters and
//! receivers of the same literal key (an event name, an injection name, a message topic, a callback named by a
//! string). Both answer the `sources` and `links` tools and give Lineage its evidence for a Claimed hand-off
//! ([`Rules::link_between`]); a rule's match is a hint, never Verified.
//!
//! The rules are data: Lenz's own in `markers/rules.toml`, and a user's `markers.toml` beside `agents.toml`, read
//! when a tool needs them ([`Rules::current`]), whose rules add to Lenz's or replace one by id (`off = true`
//! switches one off). Each rule carries examples it must match and miss, and the false positives it is known to
//! make; loading checks them, so a broken rule says so instead of answering wrongly.
//!
//! Matching is per line, after skipping lines that start with a comment. Not seen: a value or key split over
//! lines, keys built at run time (`emit("order." + state)`), Python docstrings, and code in templates.
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use regex::{Regex, RegexBuilder, RegexSet, RegexSetBuilder};
use serde::Deserialize;

use crate::result::lineage::SourceKind;

/// The languages rules name; `"*"` names them all.
pub const LANGUAGES: [&str; 8] = ["ruby", "python", "rust", "javascript", "typescript", "java", "kotlin", "bash"];
/// The user's rules, in Lenz's configuration folder.
pub const FILE: &str = "markers.toml";
const BUILTIN: &str = include_str!("markers/rules.toml");
/// Longer lines (minified code, data) are not matched.
const MAX_LINE: usize = 2_000;
/// Longer keys are not keys.
const MAX_KEY: usize = 80;
/// The most a compiled pattern may take.
const PATTERN_SIZE: usize = 1 << 20;

/// The rules' language name for a file, from its name or first line; `None` for a language no rule reads.
pub fn language(path: &Path, first_line: &str) -> Option<&'static str> {
    use lenz_content::highlight::{self, Language};
    Some(match highlight::detect(path, first_line)? {
        Language::Ruby => "ruby",
        Language::Python => "python",
        Language::Rust => "rust",
        Language::JavaScript => "javascript",
        Language::TypeScript | Language::Tsx => "typescript",
        Language::Java => "java",
        Language::Kotlin => "kotlin",
        Language::Bash => "bash",
        _ => return None,
    })
}

/// Which end of a link a line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// The key is sent, raised, provided or named as a callback.
    Emit,
    /// The key is handled, injected or defined.
    Receive,
    /// The key is used and the line does not say which end it is.
    Mention,
}

/// A rule for where values enter.
#[derive(Clone, Debug)]
pub struct SourceRule {
    pub id: String,
    pub languages: Vec<String>,
    /// The frameworks it is for, when it is for some: `Rails`.
    pub framework: Option<String>,
    pub kind: SourceKind,
    /// What enters there, in a few words: `a request parameter`.
    pub note: String,
    pattern: Regex,
}

/// A rule for emitters and receivers of one literal key.
#[derive(Clone, Debug)]
pub struct LinkRule {
    pub id: String,
    pub languages: Vec<String>,
    /// What the key names: `event`, `injection name`.
    pub kind: String,
    /// Why the two ends are linked: `same event name`.
    pub evidence: String,
    patterns: Vec<(Side, Regex)>,
}

/// A line where a value may enter: 1-based, with its text.
#[derive(Clone, Copy, Debug)]
pub struct SourceHit<'r, 't> {
    pub line: u32,
    pub text: &'t str,
    pub rule: &'r SourceRule,
}

/// A line with one end of a link: 1-based, with its text.
#[derive(Clone, Debug)]
pub struct LinkHit<'r, 't> {
    pub line: u32,
    pub text: &'t str,
    pub rule: &'r LinkRule,
    pub side: Side,
    pub key: String,
}

/// Compiled rules, matched a line at a time.
#[derive(Debug)]
pub struct Rules {
    sources: Vec<SourceRule>,
    links: Vec<LinkRule>,
    /// Every source rule's pattern, by index.
    source_set: RegexSet,
    /// Every link pattern, and its (rule, pattern) indexes.
    link_set: RegexSet,
    link_patterns: Vec<(usize, usize)>,
}

impl Rules {
    /// Lenz's own rules.
    pub fn builtin() -> Arc<Rules> {
        static BUILT: OnceLock<Arc<Rules>> = OnceLock::new();
        // The fixture tests check that Lenz's rules load; none is the safe answer if they ever did not.
        BUILT.get_or_init(|| Arc::new(Rules::parse(BUILTIN).unwrap_or_else(|_| Rules::empty()))).clone()
    }

    /// Lenz's rules with the user's `markers.toml`, read again when it changes, and a sentence when it cannot be
    /// used (Lenz's rules answer alone then).
    pub fn current() -> (Arc<Rules>, Option<String>) {
        match crate::config::dir() {
            Some(dir) => Rules::with_file(&dir.join(FILE)),
            None => (Rules::builtin(), None),
        }
    }

    /// Lenz's rules with the user's at `path`, if it exists; see [`Rules::current`].
    pub fn with_file(path: &Path) -> (Arc<Rules>, Option<String>) {
        type Loaded = (std::path::PathBuf, Option<SystemTime>, u64, Arc<Rules>, Option<String>);
        static LAST: Mutex<Option<Loaded>> = Mutex::new(None);
        let Ok(meta) = std::fs::metadata(path) else { return (Rules::builtin(), None) };
        let (modified, len) = (meta.modified().ok(), meta.len());
        let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((p, m, l, rules, warning)) = last.as_ref() && p == path && *m == modified && *l == len {
            return (rules.clone(), warning.clone());
        }
        let shown = path.display();
        let loaded = match std::fs::read_to_string(path) {
            Err(e) => (Rules::builtin(), Some(format!("{shown} cannot be read ({e}); Lenz's own rules answer alone"))),
            Ok(text) => match Rules::merged(&text) {
                Ok(rules) => (Arc::new(rules), None),
                Err(problems) => (Rules::builtin(), Some(format!("{shown} is not used until it is fixed: {}", problems.join("; ")))),
            },
        };
        *last = Some((path.to_owned(), modified, len, loaded.0.clone(), loaded.1.clone()));
        loaded
    }

    /// Rules from one file's text, each checked against its examples.
    pub fn parse(text: &str) -> Result<Rules, Vec<String>> { compile(read(text)?) }

    /// Lenz's rules, then `user`'s: a rule with the same id replaces Lenz's, or switches it off.
    pub fn merged(user: &str) -> Result<Rules, Vec<String>> {
        let mut base = read(BUILTIN)?;
        let user = read(user)?;
        for rule in user.source {
            base.source.retain(|r| r.id != rule.id);
            if !rule.off { base.source.push(rule); }
        }
        for rule in user.link {
            base.link.retain(|r| r.id != rule.id);
            if !rule.off { base.link.push(rule); }
        }
        compile(base)
    }

    fn empty() -> Rules {
        Rules { sources: vec![], links: vec![], source_set: RegexSet::empty(), link_set: RegexSet::empty(), link_patterns: vec![] }
    }

    pub fn source_rules(&self) -> &[SourceRule] { &self.sources }
    pub fn link_rules(&self) -> &[LinkRule] { &self.links }

    /// The lines of `text`, in `language`, where values enter.
    pub fn sources<'t>(&self, language: &str, text: &'t str) -> Vec<SourceHit<'_, 't>> {
        let mut hits = vec![];
        for (line, content) in code_lines(language, text) {
            for i in self.source_set.matches(content).iter() {
                if let Some(rule) = self.sources.get(i).filter(|r| for_language(&r.languages, language)) { hits.push(SourceHit { line, text: content, rule }); }
            }
        }
        hits
    }

    /// The ends of links in `text`, in `language`; only those of `key` when given.
    pub fn links<'t>(&self, language: &str, text: &'t str, key: Option<&str>) -> Vec<LinkHit<'_, 't>> {
        let mut hits = vec![];
        for (line, content) in code_lines(language, text) {
            if key.is_some_and(|k| !content.contains(k)) { continue; }
            self.links_in(language, line, content, key, &mut hits);
        }
        hits
    }

    fn links_in<'r, 't>(&'r self, language: &str, line: u32, content: &'t str, key: Option<&str>, hits: &mut Vec<LinkHit<'r, 't>>) {
        let mut seen = HashSet::new();
        for i in self.link_set.matches(content).iter() {
            let Some(&(r, p)) = self.link_patterns.get(i) else { continue };
            let Some(rule) = self.links.get(r).filter(|r| for_language(&r.languages, language)) else { continue };
            let Some((side, pattern)) = rule.patterns.get(p) else { continue };
            for found in keys(pattern, content) {
                if key.is_some_and(|k| k != found) || !seen.insert((r, *side, found.clone())) { continue; }
                hits.push(LinkHit { line, text: content, rule, side: *side, key: found });
            }
        }
    }

    /// Why line `a` and line `b` (each in its file's language) are linked by a literal key: a rule finds the same
    /// key at both, at different ends or at a mention; `same event name "order.paid"`.
    pub fn link_between(&self, a: (&str, &str), b: (&str, &str)) -> Option<String> {
        let (a, b) = (self.ends(a), self.ends(b));
        a.iter().find_map(|x| b.iter().find(|y| {
            std::ptr::eq(x.rule, y.rule) && x.key == y.key && (x.side != y.side || x.side == Side::Mention)
        }).map(|_| format!("{} \"{}\"", x.rule.evidence, x.key)))
    }
}

impl Rules {
    fn ends<'t>(&self, (language, line): (&str, &'t str)) -> Vec<LinkHit<'_, 't>> {
        let mut hits = vec![];
        if let Some((n, content)) = code_lines(language, line).next() { self.links_in(language, n, content, None, &mut hits); }
        hits
    }
}

/// `text`'s lines, 1-based, without comment lines and over-long ones.
fn code_lines<'t>(language: &str, text: &'t str) -> impl Iterator<Item = (u32, &'t str)> {
    let hash = matches!(language, "ruby" | "python" | "bash");
    text.lines().zip(1u32..).filter(move |(content, _)| {
        let t = content.trim_start();
        let comment = if hash { t.starts_with('#') } else { t.starts_with("//") || t.starts_with("/*") || t.starts_with('*') };
        !comment && content.len() <= MAX_LINE
    }).map(|(content, n)| (n, content))
}

fn for_language(languages: &[String], language: &str) -> bool { languages.iter().any(|l| l == "*" || l == language) }

/// The keys `pattern` captures in `line`: per match, its first group named `key…` that takes part.
fn keys(pattern: &Regex, line: &str) -> Vec<String> {
    let names: Vec<&str> = pattern.capture_names().flatten().filter(|n| n.starts_with("key")).collect();
    pattern.captures_iter(line).filter_map(|c| names.iter().find_map(|n| c.name(n)))
        .map(|m| m.as_str()).filter(|k| !k.is_empty() && k.len() <= MAX_KEY).map(str::to_owned).collect()
}

// --- The rules file -------------------------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RulesIn {
    #[serde(default)]
    source: Vec<SourceIn>,
    #[serde(default)]
    link: Vec<LinkIn>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceIn {
    id: String,
    #[serde(default)]
    off: bool,
    #[serde(default)]
    languages: Vec<String>,
    framework: Option<String>,
    kind: Option<SourceKind>,
    note: Option<String>,
    pattern: Option<String>,
    #[serde(default)]
    matches: Vec<String>,
    #[serde(default)]
    misses: Vec<String>,
    #[serde(default)]
    false_positives: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkIn {
    id: String,
    #[serde(default)]
    off: bool,
    #[serde(default)]
    languages: Vec<String>,
    kind: Option<String>,
    evidence: Option<String>,
    #[serde(default)]
    emit: Vec<String>,
    #[serde(default)]
    receive: Vec<String>,
    #[serde(default)]
    mention: Vec<String>,
    #[serde(default)]
    matches: Vec<Example>,
    #[serde(default)]
    misses: Vec<String>,
    #[serde(default)]
    false_positives: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Example {
    line: String,
    side: Side,
    key: String,
}

fn read(text: &str) -> Result<RulesIn, Vec<String>> {
    toml::from_str(text).map_err(|e| vec![e.message().to_owned()])
}

fn compile(rules: RulesIn) -> Result<Rules, Vec<String>> {
    let mut problems = vec![];
    let mut ids = HashSet::new();
    let mut sources = vec![];
    for rule in rules.source.into_iter().filter(|r| !r.off) {
        let mut say = |what: String| problems.push(format!("source rule {:?}: {what}", rule.id));
        if !ids.insert(rule.id.clone()) || rule.id.trim().is_empty() { say("its id is empty or used twice".into()); continue; }
        languages(&rule.languages, &mut say);
        let (Some(kind), Some(pattern)) = (rule.kind, rule.pattern.as_deref()) else { say("it needs a kind and a pattern".into()); continue };
        let Some(pattern) = regex(pattern, &mut say) else { continue };
        for line in &rule.matches { if !pattern.is_match(line) { say(format!("it does not match its example {line:?}")); } }
        for line in &rule.misses { if pattern.is_match(line) { say(format!("it matches {line:?}, which it should miss")); } }
        for line in &rule.false_positives { if !pattern.is_match(line) { say(format!("it does not match its recorded false positive {line:?}")); } }
        let note = rule.note.unwrap_or_else(|| format!("{kind:?}").to_lowercase());
        sources.push(SourceRule { id: rule.id, languages: rule.languages, framework: rule.framework, kind, note, pattern });
    }
    let mut links = vec![];
    for rule in rules.link.into_iter().filter(|r| !r.off) {
        let mut say = |what: String| problems.push(format!("link rule {:?}: {what}", rule.id));
        if !ids.insert(rule.id.clone()) || rule.id.trim().is_empty() { say("its id is empty or used twice".into()); continue; }
        languages(&rule.languages, &mut say);
        let (Some(kind), Some(evidence)) = (rule.kind, rule.evidence) else { say("it needs a kind and an evidence".into()); continue };
        let sides = [(Side::Emit, &rule.emit), (Side::Receive, &rule.receive), (Side::Mention, &rule.mention)];
        let mut patterns = vec![];
        for (side, list) in sides {
            for text in list {
                let Some(pattern) = regex(text, &mut say) else { continue };
                if !pattern.capture_names().flatten().any(|n| n.starts_with("key")) { say(format!("{text:?} has no group named key")); continue; }
                patterns.push((side, pattern));
            }
        }
        if patterns.is_empty() { say("it needs at least one emit, receive or mention pattern".into()); continue; }
        for example in &rule.matches {
            let found: Vec<String> = matching(&patterns, &example.line).filter(|(s, _)| *s == example.side).flat_map(|(_, p)| keys(p, &example.line)).collect();
            if !found.contains(&example.key) {
                say(format!("{:?} gives {found:?} as its {} key, not {:?}", example.line, side_name(example.side), example.key));
            }
        }
        for line in &rule.misses { if matching(&patterns, line).next().is_some() { say(format!("it matches {line:?}, which it should miss")); } }
        for line in &rule.false_positives { if matching(&patterns, line).next().is_none() { say(format!("it does not match its recorded false positive {line:?}")); } }
        links.push(LinkRule { id: rule.id, languages: rule.languages, kind, evidence, patterns });
    }
    if !problems.is_empty() { return Err(problems); }
    let set = |patterns: Vec<&str>| RegexSetBuilder::new(patterns).size_limit(PATTERN_SIZE * 64).build().map_err(|e| vec![e.to_string()]);
    let source_set = set(sources.iter().map(|r| r.pattern.as_str()).collect())?;
    let link_patterns: Vec<(usize, usize)> = links.iter().enumerate().flat_map(|(r, rule)| (0..rule.patterns.len()).map(move |p| (r, p))).collect();
    let link_set = set(links.iter().flat_map(|r| r.patterns.iter().map(|(_, p)| p.as_str())).collect())?;
    Ok(Rules { sources, links, source_set, link_set, link_patterns })
}

fn matching<'a>(patterns: &'a [(Side, Regex)], line: &'a str) -> impl Iterator<Item = &'a (Side, Regex)> + 'a {
    patterns.iter().filter(move |(_, p)| p.is_match(line))
}

fn side_name(side: Side) -> &'static str {
    match side { Side::Emit => "emit", Side::Receive => "receive", Side::Mention => "mention" }
}

fn languages(list: &[String], say: &mut impl FnMut(String)) {
    if list.is_empty() { say("it names no languages".into()); }
    for l in list.iter().filter(|l| *l != "*" && !LANGUAGES.contains(&l.as_str())) {
        say(format!("{l:?} is not a language Lenz reads; use {} or \"*\"", LANGUAGES.join(", ")));
    }
}

fn regex(text: &str, say: &mut impl FnMut(String)) -> Option<Regex> {
    RegexBuilder::new(text).size_limit(PATTERN_SIZE).build().map_err(|e| say(format!("{text:?} is not a valid pattern: {e}"))).ok()
}

#[cfg(test)]
mod tests;
