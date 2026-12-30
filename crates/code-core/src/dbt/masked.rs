//! A model's text as SQL that parses: each Jinja tag gives way to a name of the same length, or to spaces, so that every place
//! in the one is that place in the other. No macro runs, so what one writes is one unknown name.
use std::ops::Range;

use lenz_content::jinja::{self, Kind, Tag, TokenKind};

use super::{Mention, mentions_in, unquoted};

/// What a name in the masked text stands for.
#[derive(Clone, Debug)]
pub(super) enum Stands {
    Relation(Mention),
    /// What a macro or a variable writes, with the strings it is given: often names of columns.
    Written(Vec<(String, Range<usize>)>),
}

#[derive(Clone, Debug)]
pub(super) struct Mark { /** The name in the masked text. */ pub at: Range<usize>, pub stands: Stands }

pub(super) struct Masked { pub text: String, pub marks: Vec<Mark> }

/// What to make of the parts that Jinja may leave out: tried in turn until the text parses.
#[derive(Clone, Copy, Debug)]
struct Way { /** Conditions hold. */ holds: bool, /** A tag alone on its line writes nothing. */ alone: bool }
const WAYS: [Way; 4] = [Way { holds: true, alone: false }, Way { holds: true, alone: true }, Way { holds: false, alone: false }, Way { holds: false, alone: true }];

/// The masked texts of `text`, the likeliest first.
pub(super) fn ways(text: &str) -> impl Iterator<Item = Masked> + '_ {
    let tags = jinja::tags(text);
    let plain = tags.is_empty();
    WAYS.into_iter().take(if plain { 1 } else { WAYS.len() }).map(move |way| masked(text, &tags, way))
}

/// What a block's text is worth.
#[derive(Clone, Copy, PartialEq)]
enum Block { /** Kept, or not by what is around it. */ Kept, Dropped, /** An `if` whose kept branch was already seen. */ Spent }

fn masked(text: &str, tags: &[Tag], way: Way) -> Masked {
    let mut out = text.as_bytes().to_vec();
    let mut marks = Vec::new();
    let mut blocks: Vec<(&str, Block)> = Vec::new();
    let mut from = 0;
    let blank = |out: &mut Vec<u8>, range: Range<usize>| for b in out.get_mut(range).unwrap_or_default() { if !matches!(*b, b'\n' | b'\r') { *b = b' '; } };
    for tag in tags {
        if blocks.iter().any(|(_, b)| *b != Block::Kept) { blank(&mut out, from..tag.range.start); }
        from = tag.range.end;
        let code = text.get(tag.code.clone()).unwrap_or_default().trim();
        let dropped = blocks.iter().any(|(_, b)| *b != Block::Kept);
        blank(&mut out, tag.range.clone());
        match tag.kind {
            Kind::Comment => {}
            Kind::Statement => {
                let first = code.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or_default();
                match first {
                    "if" => blocks.push(("if", if holds(code.get(2..).unwrap_or_default(), way.holds) { Block::Kept } else { Block::Dropped })),
                    "elif" | "else" => if let Some((of, state)) = blocks.last_mut() && *of == "if" {
                        *state = match *state { Block::Dropped if first == "else" || holds(code.get(4..).unwrap_or_default(), way.holds) => Block::Kept, Block::Dropped => Block::Dropped, _ => Block::Spent };
                    } else if let Some((_, state)) = blocks.last_mut() { *state = Block::Dropped; },
                    "for" => blocks.push(("for", Block::Kept)),
                    "snapshot" | "raw" | "filter" => blocks.push((first, Block::Kept)),
                    "set" if !code.contains('=') => blocks.push(("set", Block::Dropped)),
                    "macro" | "test" | "docs" | "call" | "materialization" => blocks.push((first, Block::Dropped)),
                    // An end without its beginning ends nothing.
                    _ => if first.strip_prefix("end").is_some_and(|of| blocks.last().is_some_and(|(open, _)| *open == of)) { blocks.pop(); },
                }
            }
            Kind::Expression => {
                if dropped { continue; }
                let mentions = mentions_in(text, tag.code.clone());
                let written = || {
                    let tokens = jinja::tokens(text, tag.code.clone());
                    tokens.into_iter().filter(|t| t.kind == TokenKind::String).filter_map(|t| Some((unquoted(text.get(t.range.clone())?)?.to_owned(), t.range.start + 1..t.range.end - 1))).collect()
                };
                let first = jinja::tokens(text, tag.code.clone()).into_iter().next().and_then(|t| text.get(t.range)).unwrap_or_default();
                let stands = match mentions.into_iter().next() {
                    Some(m) if matches!(first, "ref" | "source") && matches!(m.mention, Mention::Ref { .. } | Mention::Source { .. }) => Stands::Relation(m.mention),
                    _ if first == "config" => continue,
                    _ if way.alone && alone(text, &tag.range) => continue,
                    _ => Stands::Written(written()),
                };
                // A name is on one line.
                let whole = text.get(tag.range.clone()).unwrap_or_default();
                let at = tag.range.start..tag.range.start + whole.find(['\n', '\r']).unwrap_or(whole.len());
                for b in out.get_mut(at.clone()).unwrap_or_default() { *b = b'z'; }
                marks.push(Mark { at, stands });
            }
        }
    }
    // A block without its end drops nothing more: the text is being typed.
    Masked { text: String::from_utf8(out).unwrap_or_default(), marks }
}

/// Whether condition `code` holds, for a text in which each loop runs once.
fn holds(code: &str, otherwise: bool) -> bool {
    match code.split_whitespace().collect::<Vec<_>>().join(" ").as_str() {
        "not loop.last" | "not loop.first" | "loop.index > 1" | "loop.index0 > 0" => false,
        "loop.last" | "loop.first" => true,
        _ => otherwise,
    }
}

fn alone(text: &str, tag: &Range<usize>) -> bool {
    let before = text.get(..tag.start).unwrap_or_default();
    let after = text.get(tag.end..).unwrap_or_default();
    before.rsplit('\n').next().unwrap_or_default().trim().is_empty() && after.split('\n').next().unwrap_or_default().trim().is_empty()
}
