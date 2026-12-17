//! What Lenz confirms of a Lineage from the project's text ([`lenz_agent::result::lineage::Evidence`]), never from
//! the agent's word: a name written on its lines; an assignment whose right side names the value; a call passing
//! it to the function that declares the parameter; a call of the function it is returned from; a step whose lines
//! use it. These are textual checks on the lines the anchors name: they confirm what is written there, not what
//! the language resolves it to, so a confirmed edge can still be wrong where two names coincide.
use lenz_agent::result::Anchor;
use lenz_agent::result::lineage::{EdgeKind, Evidence};

use super::{Workspace, short_symbol};

impl Workspace {
    /// The anchored lines, as the editor has them.
    fn anchored(&self, anchor: &Anchor) -> Vec<String> {
        let Ok(text) = self.text_of(&anchor.file) else { return Vec::new() };
        text.lines().skip(anchor.start.saturating_sub(1) as usize).take((anchor.end.saturating_sub(anchor.start) + 1) as usize).map(str::to_owned).collect()
    }

    /// The name of the innermost indexed function, method or type declared around `line` (counted from 1) of
    /// `file`.
    fn declared_around(&self, file: &str, line: u32) -> Option<String> {
        let (_, entries) = self.index.iter().find(|(f, _)| &**f == file)?;
        let at = line.checked_sub(1)?;
        use lenz_content::highlight::DeclKind as K;
        entries.iter().filter(|i| matches!(i.decl.kind, K::Function | K::Method | K::Component) && i.decl.first_line <= at && at <= i.decl.last_line)
            .min_by_key(|i| i.decl.last_line - i.decl.first_line)
            .map(|i| short_symbol(&i.decl.name).to_owned())
    }
}

/// The anchor's symbol as a plain name: `Cart::add` and `cart.total` give `add` and `total`.
fn name(anchor: &Anchor) -> Option<&str> { anchor.symbol.as_deref().map(short_symbol).filter(|s| !s.is_empty()) }

fn part(c: char) -> bool { c.is_alphanumeric() || c == '_' }

/// Byte offsets where `word` stands alone in `line`.
fn words<'a>(line: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    line.match_indices(word).map(|(i, _)| i).filter(move |&i| {
        let (before, after) = (line.get(..i).unwrap_or_default(), line.get(i + word.len()..).unwrap_or_default());
        !word.is_empty() && !before.chars().next_back().is_some_and(part) && !after.chars().next().is_some_and(part)
    })
}

fn has_word(line: &str, word: &str) -> bool { words(line, word).next().is_some() }

/// `to` is assigned on `line` from an expression that names `from`: `to = …from…`, `to += …`, `let to: T = …`,
/// `to := …`. A comparison (`==`), a match arm (`=>`) or a hash key (`to: …`) is not an assignment.
fn assigns(line: &str, to: &str, from: &str) -> bool {
    words(line, to).any(|i| {
        let rest = line.get(i + to.len()..).unwrap_or_default().trim_start();
        // A type annotation, or Go's `:=`, sits between the name and `=`.
        let rest = match rest.strip_prefix(':') {
            Some(r) => match r.find('=').and_then(|e| r.get(e..)) { Some(r) => r, None => return false },
            None => rest,
        };
        let value = if let Some(v) = rest.strip_prefix(['+', '-', '*', '/', '|', '&', '%']).and_then(|r| r.strip_prefix('=')) { v }
            else if let Some(v) = rest.strip_prefix('=') { if v.starts_with(['=', '>', '~']) { return false; } v }
            else { return false };
        has_word(value, from)
    })
}

/// `line` calls `function` with an argument naming `value`.
fn calls_with(line: &str, function: &str, value: &str) -> bool {
    words(line, function).any(|i| {
        let after = line.get(i + function.len()..).unwrap_or_default();
        // Ruby and Bash call without parentheses; the value must come after the name either way.
        has_word(after, value) && after.trim_start().chars().next().is_some_and(|c| c == '(' || c == ' ' || c.is_alphanumeric() || c == '_' || c == ':' || c == '"' || c == '\'' || c == '@' || c == '$')
    })
}

impl Evidence for Workspace {
    fn symbol(&self, anchor: &Anchor, symbol: &str) -> bool {
        let symbol = short_symbol(symbol);
        !symbol.is_empty() && self.anchored(anchor).iter().any(|l| has_word(l, symbol))
    }

    fn edge(&self, from: &Anchor, to: &Anchor, at: Option<&Anchor>, kind: EdgeKind) -> bool {
        let (Some(value), Some(target)) = (name(from), name(to)) else { return false };
        let place = at.unwrap_or(to);
        let lines = self.anchored(place);
        match kind {
            EdgeKind::Assigned | EdgeKind::Renamed => lines.iter().any(|l| assigns(l, target, value)),
            EdgeKind::Merged => lines.iter().any(|l| has_word(l, value)),
            // A call of the function declaring the parameter, passing the value.
            EdgeKind::Passed => {
                let Some(function) = self.declared_around(&to.file, to.start) else { return false };
                let call = self.anchored(at.unwrap_or(from));
                self.symbol(to, target) && call.iter().any(|l| calls_with(l, &function, value))
            }
            // A call of the function the value is returned from, where the value arrives.
            EdgeKind::Returned => {
                let Some(function) = self.declared_around(&from.file, from.start) else { return false };
                self.symbol(from, value) && lines.iter().any(|l| has_word(l, &function))
            }
        }
    }

    fn link(&self, from: &Anchor, to: &Anchor) -> Option<String> {
        let (rules, _) = lenz_agent::markers::Rules::current();
        let line = |a: &Anchor| -> Option<(&'static str, String)> {
            let text = self.text_of(&a.file).ok()?;
            let language = lenz_agent::markers::language(std::path::Path::new(&a.file), text.lines().next().unwrap_or_default())?;
            Some((language, text.lines().nth(a.start.saturating_sub(1) as usize)?.to_owned()))
        };
        let ((la, ta), (lb, tb)) = (line(from)?, line(to)?);
        rules.link_between((la, &ta), (lb, &tb))
    }
}

#[cfg(test)]
mod tests;
