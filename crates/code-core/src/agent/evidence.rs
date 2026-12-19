//! What Lenz confirms of a Lineage from the project's text ([`lenz_agent::result::lineage::Evidence`]), never from
//! the agent's word: a name written on its lines; an assignment whose right side names the value; a call passing
//! it to the function that declares the parameter; a call of the function it is returned from; a step whose lines
//! use it. These are textual checks on the lines the anchors name: they confirm what is written there, not what
//! the language resolves it to, so a confirmed edge can still be wrong where two names coincide.
use std::path::Path;

use lenz_agent::result::canvas::Declared;
use lenz_agent::result::lineage::{EdgeKind, Evidence};
use lenz_agent::result::{Anchor, Lines};
use lenz_content::highlight::{self, DeclKind};

use super::{Workspace, short_symbol};
use crate::index::Indexed;

impl Workspace {
    /// The anchored lines, as the editor has them.
    fn anchored(&self, anchor: &Anchor) -> Vec<String> {
        let Ok(text) = self.text_of(&anchor.file) else { return Vec::new() };
        text.lines().skip(anchor.start.saturating_sub(1) as usize).take((anchor.end.saturating_sub(anchor.start) + 1) as usize).map(str::to_owned).collect()
    }

    fn indexed(&self, file: &str) -> Option<&[Indexed]> { self.index.iter().find(|(f, _)| &**f == file).map(|(_, entries)| &**entries) }

    /// The name of the innermost indexed function, method or type declared around `line` (counted from 1) of
    /// `file`.
    fn declared_around(&self, file: &str, line: u32) -> Option<String> {
        let at = line.checked_sub(1)?;
        use DeclKind as K;
        self.indexed(file)?.iter().filter(|i| matches!(i.decl.kind, K::Function | K::Method | K::Component) && i.decl.first_line <= at && at <= i.decl.last_line)
            .min_by_key(|i| i.decl.last_line - i.decl.first_line)
            .map(|i| short_symbol(&i.decl.name).to_owned())
    }

    /// Code at `from` that says `name` of nothing else means the one at `to`, in the same file: the only one there, or that of
    /// the type or function around both.
    fn nearest(&self, from: &Anchor, to: &Anchor, name: &str) -> bool {
        if self.indexed(&to.file).is_none_or(|all| all.iter().filter(|i| short_symbol(&i.decl.name) == name).take(2).count() < 2) { return true; }
        let all = self.declared(&to.file).unwrap_or_default();
        let target = all.iter().filter(|d| short_symbol(&d.name) == name && d.lines.start <= to.end && to.start <= d.lines.end).min_by_key(|d| d.lines.end - d.lines.start);
        target.is_some_and(|target| match target.name.strip_suffix(name).map(|owner| owner.trim_end_matches("::")) {
            Some(owner) if !owner.is_empty() => all.iter().any(|d| d.name == owner && d.lines.start <= from.start && from.start <= d.lines.end),
            _ => true,
        })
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

/// What the name after `before` is called on, and what that is called on: `new` and `Cart` for `x = Cart.new(1).`. It is empty
/// where that is no name, as in `carts[0].`, or stands on the line before.
fn called_on(before: &str) -> [Option<&str>; 2] {
    let mut rest = before;
    [(); 2].map(|()| {
        // `?.` and `->` too, but not what a name is only written after, as `!` or `&`.
        rest = [".", "::", "->", "#"].iter().find_map(|sign| rest.strip_suffix(sign))?.trim_end_matches(['?', '!']);
        // Past what it is given.
        if rest.ends_with(')') {
            let mut depth = 0;
            let open = rest.char_indices().rev().find(|(_, c)| { match c { ')' => depth += 1, '(' => depth -= 1, _ => {} } depth == 0 });
            rest = open.and_then(|(open, _)| rest.get(..open)).unwrap_or_default();
        }
        let word = rest.char_indices().rev().take_while(|(_, c)| part(*c)).last().map_or(rest.len(), |(i, _)| i);
        let (before, word) = rest.split_at_checked(word)?;
        rest = before;
        Some(word)
    })
}

/// `value` is named after `owner`, as `last_report` and `report` are after `Report`.
fn names(value: &str, owner: &str) -> bool { plain(value).ends_with(&plain(owner)) }

/// `name` without what `last_report` and `LastReport` differ in.
fn plain(name: &str) -> String { name.chars().filter(|c| *c != '_').flat_map(char::to_lowercase).collect() }

/// The name code calls `file` by: its own, or its folder's where that says nothing.
fn module(file: &str) -> &str {
    let mut parts = file.rsplit('/');
    let stem = parts.next().and_then(|name| name.split('.').next()).unwrap_or_default();
    if ["mod", "lib", "main", "index", "__init__"].contains(&stem) { parts.next().unwrap_or(stem) } else { stem }
}

/// `line` is a comment as a whole, in the languages that mark one at its start.
fn comment(line: &str) -> bool {
    let line = line.trim_start();
    ["//", "/*", "* ", "--"].iter().any(|mark| line.starts_with(mark)) || line.starts_with('#') && !line.starts_with("#[")
}

impl Evidence for Workspace {
    fn declared(&self, file: &str) -> Option<Vec<Declared>> {
        // Read from the text: the index leaves out constants and the impl blocks that are for no trait.
        if !crate::index::DeclIndex::wants(file) { return None; }
        let found = highlight::declarations_while(highlight::detect(Path::new(file), "")?, self.text_of(file).ok()?, || true)?;
        // The declarations still open around the next one: where they end, and their names one after the other.
        let mut open: Vec<(u32, String)> = Vec::new();
        Some(found.items.iter().map(|d| {
            while open.last().is_some_and(|(end, _)| *end <= d.range.start) { open.pop(); }
            let name = if d.kind == DeclKind::Impl { crate::reference::impl_type(&d.name) } else { d.name.to_string() };
            let name = match open.last() { Some((_, owner)) => format!("{owner}::{name}"), None => name };
            open.push((d.range.end, name.clone()));
            Declared { name, lines: Lines { start: d.first_line + 1, end: d.last_line + 1 }, constant: d.kind == DeclKind::Constant }
        }).collect())
    }

    fn calls(&self, from: &Anchor, to: &Anchor, name: &str) -> bool {
        let (full, name) = (name, short_symbol(name));
        let owner = full.strip_suffix(name).map(|rest| short_symbol(rest.trim_end_matches(|c| !part(c)))).filter(|o| !o.is_empty());
        // Many things can have that name: it is this one by what it is called on, or because there is no other.
        let meant = |line: &str, at: usize| {
            let before = line.get(..at).unwrap_or_default();
            let [on, its] = called_on(before);
            // `cart.add`, `Cart::open(id).add`, `carts.add` for a function of carts.rs.
            if owner.is_some_and(|owner| on.is_some_and(|on| names(on, owner)) || its == Some(owner)) || on.is_some_and(|on| plain(on) == plain(module(&to.file))) { return true; }
            if from.file == to.file && on.is_none_or(|on| ["self", "Self", "this", "cls", "super"].contains(&on)) { return self.nearest(from, to, name); }
            // `Vec::new` is no `new` of ours, be it the only one.
            (owner.is_none() || !before.ends_with("::"))
                && self.index.iter().flat_map(|(_, entries)| entries.iter()).filter(|i| short_symbol(&i.decl.name) == name).take(2).count() == 1
        };
        // Where `name` is declared it is written too, which is no call of it.
        let own = |line: u32, at: usize| self.indexed(&from.file).into_iter().flatten()
            .any(|i| i.line == line && i.decl.name_range.start.checked_sub(i.line_start) == u32::try_from(at).ok());
        self.anchored(from).iter().zip(from.start.saturating_sub(1)..).any(|(text, line)| !comment(text) && words(text, name).any(|at| !own(line, at) && meant(text, at)))
    }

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
