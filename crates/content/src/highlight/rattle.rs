//! Rattle (`.rt`) is Rust with contracts and proofs, written in AnTT: `ensures { result ≡ x }`, `ghost Value = { ℕ };`. Rust's
//! grammar would lose the function around them, so it reads a *masked* copy, in which they are blanks. Every byte keeps its
//! offset.
// shortcut: colours only the words that begin a contract, and reads no other syntax of Rattle's own; a grammar of its own when
// there is one.

use std::ops::Range;

use tree_sitter::Tree;

use super::{Capture, Parsed, Span, Syntax, rust_tests, ruby_tests::{TestItems, TestStyle}};

/// Words before `{ … }` that no Rust stands behind.
const CLAUSES: [&str; 9] = ["requires", "ensures", "always", "canceled", "total_if", "panics_only_if", "limited_to", "spec", "ghost"];

pub(super) struct Masked {
    pub text: String,
    /// The words that begin what is blank.
    pub words: Vec<Range<usize>>,
}

/// `text` read by `grammar`, with the contracts' words as keywords.
pub(super) fn parse(text: &str, grammar: impl Fn(&str) -> Option<Syntax>) -> Option<Syntax> {
    let masked = mask(text);
    let mut syntax = grammar(&masked.text)?;
    let (starts, plain) = (crate::lines::line_starts(text), std::mem::replace(&mut syntax.parsed, Parsed { offsets: Vec::new(), spans: Vec::new(), limited: false }));
    let mut words = masked.words.into_iter().peekable();
    let out = &mut syntax.parsed;
    out.limited = plain.limited;
    for (line, ends) in plain.offsets.windows(2).enumerate() {
        let first = out.spans.len();
        out.offsets.push(first);
        out.spans.extend(plain.spans.get(ends[0]..ends[1]).unwrap_or_default().iter().map(|s| Span { ..*s }));
        let (base, next) = (starts.get(line).copied().unwrap_or(text.len()), starts.get(line + 1).copied().unwrap_or(text.len() + 1));
        while let Some(word) = words.next_if(|w| w.start < next) {
            out.spans.push(Span { start: (word.start - base) as u32, end: (word.end - base) as u32, capture: Capture::Keyword });
        }
        out.spans[first..].sort_by_key(|s| s.start);
    }
    out.offsets.push(out.spans.len());
    out.spans.shrink_to_fit();
    Some(syntax)
}

/// The tests in `tree`, a parse of what [`mask`] makes of a file.
pub(super) fn tests(text: &str, tree: &Tree, current: &dyn Fn() -> bool) -> Option<TestItems> {
    let mut found = rust_tests::find(text, tree, current)?;
    for test in &mut found.items { test.style = TestStyle::Rattle }
    Some(found)
}

/// Every byte in `range` a blank, but for the line ends.
fn blank(out: &mut [u8], range: Range<usize>) {
    for b in out.get_mut(range).into_iter().flatten() { if !matches!(b, b'\n' | b'\r') { *b = b' ' } }
}

pub(super) fn mask(text: &str) -> Masked {
    let b = text.as_bytes();
    let (mut out, mut words, mut at) = (b.to_vec(), Vec::new(), 0);
    let mut before = "";
    while at < b.len() {
        let end = token(b, at);
        let word = text.get(at..end).unwrap_or_default();
        let next = |from: usize| b.get(from..).and_then(|rest| rest.iter().position(|c| !c.is_ascii_whitespace())).map_or(b.len(), |i| from + i);
        if !word.starts_with(|c: char| c.is_alphabetic() || c == '_') {
            if !word.trim().is_empty() && !word.starts_with("//") && !word.starts_with("/*") { before = word }
            at = end;
            continue;
        }
        let named = matches!(before, "." | "::" | ":" | "fn" | "mod" | "struct" | "$" | "'");
        let after = b.get(next(end)).copied().unwrap_or_default();
        let blanked = match word {
            _ if named => None,
            _ if CLAUSES.contains(&word) => clause(b, end, word == "ghost"),
            "prove" if after == b'!' => clause(b, next(end) + 1, true),
            // `fn f<level l>`, `logic l`.
            "level" if matches!(before, "<" | ",") && after.is_ascii_alphabetic() => Some(end),
            "logic" if after.is_ascii_alphabetic() => Some(token(b, next(end))),
            // `where l >= 1,`
            _ if before == "where" && b.get(next(end)..).is_some_and(|rest| rest.starts_with(b">=")) => {
                blank(&mut out, at..(end..b.len()).find(|&i| matches!(b[i], b',' | b'{')).map_or(end, |i| i + usize::from(b[i] == b',')));
                None
            }
            // `&pin mut T`, `asm fn`.
            "pin" | "asm" | "final" | "safe" if after.is_ascii_alphabetic() => Some(end),
            _ => None,
        };
        // One that has no end yet would take all that follows.
        if blanked == Some(OPEN) { break }
        if let Some(to) = blanked {
            blank(&mut out, at..to);
            words.push(at..end);
        }
        at = blanked.unwrap_or(end);
        before = word;
    }
    Masked { text: String::from_utf8(out).unwrap_or_else(|_| text.to_owned()), words }
}

/// The end of a clause that is not closed.
const OPEN: usize = usize::MAX;

/// Where the clause ends whose first word ends at `from`: behind its `{ … }`, a ghost item's also behind its `;` or `,`.
fn clause(b: &[u8], from: usize, ghost: bool) -> Option<usize> {
    let open = (from..b.len()).find(|&i| matches!(b[i], b'{' | b';' | b'}') || !ghost && !(b[i].is_ascii_alphanumeric() || b[i].is_ascii_whitespace() || matches!(b[i], b'_' | b'*')))?;
    if b[open] != b'{' { return None }
    let (mut depth, mut at) = (0usize, open);
    while at < b.len() {
        match b[at] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            b'"' => { at = token(b, at); continue }
            _ => {}
        }
        at += 1;
        if depth == 0 { break }
    }
    if depth > 0 { return Some(OPEN) }
    // `ghost gives {a} = { … };`
    if ghost && let Some(more) = b.get(at..).and_then(|rest| rest.iter().position(|c| !c.is_ascii_whitespace())).filter(|&i| b[at + i] == b'=') { return clause(b, at + more + 1, ghost) }
    if ghost && matches!(b.get(at), Some(b';' | b',')) { at += 1 }
    Some(at)
}

/// Where the piece of Rust ends that starts at `at`: a word, a comment, a text or a character, blanks, or one sign.
fn token(b: &[u8], at: usize) -> usize {
    let to = |from: usize, done: &dyn Fn(u8) -> bool| (from..b.len()).find(|&i| done(b[i])).unwrap_or(b.len());
    let rest = &b[at..];
    match rest[0] {
        c if c.is_ascii_whitespace() => to(at, &|c| !c.is_ascii_whitespace()),
        b'r' | b'b' if raw(rest).is_some() => at + raw(rest).unwrap_or(1),
        c if c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80 => to(at, &|c| !(c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80)),
        b'/' if rest.starts_with(b"//") => to(at, &|c| c == b'\n'),
        b'/' if rest.starts_with(b"/*") => rest.windows(2).position(|w| w == b"*/").map_or(b.len(), |i| at + i + 2),
        b'"' => {
            let mut i = at + 1;
            while i < b.len() && b[i] != b'"' { i += if b[i] == b'\\' { 2 } else { 1 } }
            (i + 1).min(b.len())
        }
        // A lifetime has no second mark.
        b'\'' if rest.get(1) == Some(&b'\\') => to(at + 3, &|c| c == b'\'').saturating_add(1).min(b.len()),
        b'\'' => rest.iter().take(6).skip(2).position(|c| *c == b'\'').filter(|&i| i == 0 || rest[1] >= 0x80).map_or(at + 1, |i| at + i + 3),
        b':' if rest.starts_with(b"::") => at + 2,
        _ => at + 1,
    }
}

/// The length of the raw text (`r#"…"#`, `br"…"`) that `rest` starts with.
fn raw(rest: &[u8]) -> Option<usize> {
    let start = rest.iter().position(|c| *c != b'b' && *c != b'r').filter(|n| *n <= 2 && rest.get(n - 1) == Some(&b'r'))?;
    let hashes = rest.get(start..)?.iter().take_while(|c| **c == b'#').count();
    if rest.get(start + hashes) != Some(&b'"') { return None }
    let end = [&b"\""[..], &b"#".repeat(hashes)].concat();
    let body = start + hashes + 1;
    Some(rest.get(body..)?.windows(end.len()).position(|w| w == end).map_or(rest.len(), |i| body + i + end.len()))
}

#[cfg(test)]
mod unit {
    use super::*;
    use super::super::{Language, Want, declarations_while, parse_with, selection_steps_while};

    const CART: &str = r##"//! A cart.
use std::vec::Vec;

pub struct Cart<level l> { items: Vec<u8>, ghost total: { ℕ } }

impl Cart {
    ghost Value = { List ℕ };

    #[total]
    pub fn add(&mut self, price: u8) -> u8
        requires { price < 100 × "}" }
        ensures* { result ≡ sum { self } }
    {
        let ghost = self.ghost; // requires { a comment }
        prove! { ghost ≡ true };
        let text = r#"ensures { "it" }"#;
        price
    }
}

pub fn send<level l>(x: u8) -> u8
where
    l >= 1,
{
    x
}

#[cfg(test)]
mod tests {
    #[test]
    fn adds()
        panics_only_if { ⊤ }
    {
        assert!(true);
    }

    #[test]
    #[should_panic]
    fn fails() {}
}
"##;

    #[test]
    fn a_contract_is_no_error_and_its_words_are_keywords() {
        let want = Want { folds: true, declarations: true, tests: true };
        let syntax = parse_with(Language::Rattle, CART.into(), want, || true).unwrap();
        assert_eq!(syntax.errors.as_deref(), Some(&[][..]), "{}", mask(CART).text);
        let lines: Vec<&str> = CART.lines().collect();
        let painted = syntax.parsed.spans(0..lines.len());
        let keywords = |n: usize| painted[n].iter().filter(|(_, c)| *c == Capture::Keyword).map(|(r, _)| &lines[n][r.clone()]).collect::<Vec<_>>();
        for (n, words) in [(3, &["pub", "struct", "level", "ghost"][..]), (6, &["ghost"]), (10, &["requires"]), (11, &["ensures"]), (13, &["let"]), (14, &["prove"]), (15, &["let"]), (31, &["panics_only_if"])] { assert_eq!(keywords(n), words, "{}", lines[n]) }
        assert!(painted.iter().all(|line| line.windows(2).all(|w| w[0].0.end <= w[1].0.start)));
        assert_eq!(syntax.tests.unwrap().items.iter().map(|t| (t.style, t.name.as_str(), t.first_line)).collect::<Vec<_>>(),
            [(TestStyle::Rattle, "tests", 28), (TestStyle::Rattle, "tests::adds", 30), (TestStyle::Rattle, "tests::fails", 38)]);
        let names = |d: super::super::Declarations| d.items.iter().map(|d| d.name.to_string()).collect::<Vec<_>>();
        let found = names(syntax.declarations.unwrap());
        for name in ["Cart", "add", "send", "adds"] { assert!(found.iter().any(|n| n == name), "{name}: {found:?}") }
        assert_eq!(names(declarations_while(Language::Rattle, CART.into(), || true).unwrap()), found);
        let at = CART.find("price\n").unwrap();
        let body = CART.find("    {\n        let").unwrap() + 4;
        assert!(selection_steps_while(Language::Rattle, CART.into(), at..at, || true).unwrap().iter().any(|s| s.start == body), "a selection grows to the function's body");
    }

    #[test]
    fn every_byte_keeps_its_place() {
        let masked = mask(CART).text;
        assert_eq!((masked.len(), masked.lines().count()), (CART.len(), CART.lines().count()));
        // Rust as it is, also one with these words as names, and text cut anywhere.
        for text in ["fn requires() { spec.ghost(ensures::level, 'a', '\\'', '€', b\"{\") }\n", "struct S { ghost: u8 }", "let r = x < level;", "/* requires { */ fn f<'a>() {}"] { assert_eq!(mask(text).text, text) }
        for (at, _) in CART.char_indices() { assert_eq!(mask(&CART[..at]).text.len(), at); }
        // While a clause is written, what follows it stays.
        assert_eq!(mask("fn f() ensures { x\nfn g() {}\n").text, "fn f() ensures { x\nfn g() {}\n");
    }

    #[test]
    fn antt_is_read_by_its_own_grammar() {
        let text = "module Lib where\n\n-- Doubles.\ndouble : ℕ → ℕ\ndouble x = x + x\n";
        let syntax = parse_with(Language::Antt, text.into(), Want { declarations: true, ..Want::default() }, || true).unwrap();
        assert_eq!(syntax.errors.as_deref(), Some(&[][..]));
        let found: Vec<_> = syntax.declarations.unwrap().items.iter().map(|d| d.name.to_string()).collect();
        assert!(found.iter().any(|n| n == "double"), "{found:?}");
    }
}
