//! YAML as data with the place of each scalar, read from the highlighter's grammar: enough to look names up in a
//! project's configuration. Anchors, aliases, tags and merge keys are not resolved, and nothing is typed: every scalar is
//! its text.
use std::ops::Range;

/// Deeper nesting is read as [`Node::Null`].
const MAX_DEPTH: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scalar {
    pub text: String,
    /// In the source, without its quotes.
    pub range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Map(Vec<(Scalar, Node)>),
    List(Vec<Node>),
    Scalar(Scalar),
    Null,
}

impl Node {
    /// The value of `key` in a map.
    pub fn get(&self, key: &str) -> Option<&Node> {
        match self { Node::Map(entries) => entries.iter().find(|(k, _)| k.text == key).map(|(_, v)| v), _ => None }
    }
    pub fn scalar(&self) -> Option<&Scalar> { match self { Node::Scalar(s) => Some(s), _ => None } }
    pub fn text(&self) -> Option<&str> { self.scalar().map(|s| s.text.as_str()) }
    /// A list's items; none for anything else.
    pub fn items(&self) -> &[Node] { match self { Node::List(items) => items, _ => &[] } }
}

/// Whether `text` nests its blocks deeper than the grammar's scanner can keep (its state holds some 250 levels, and past
/// them the parser aborts the process): such a text must not be parsed. Every level is a further column, or two (a list
/// may stand at its key's own column).
pub fn too_deep(text: &str) -> bool {
    const MAX_COLUMNS: usize = 120;
    let mut columns: Vec<usize> = Vec::new();
    for line in text.lines() {
        let b = line.as_bytes();
        for (i, &c) in b.iter().enumerate() {
            if matches!(c, b' ' | b'\t') { continue; }
            while columns.last().is_some_and(|&last| last > i) { columns.pop(); }
            if columns.last() != Some(&i) { columns.push(i); }
            if columns.len() > MAX_COLUMNS { return true; }
            if !(matches!(c, b'-' | b'?' | b':') && b.get(i + 1).is_none_or(|n| matches!(n, b' ' | b'\t'))) { break; }
        }
    }
    false
}

/// The first document in `text`. What the grammar rejects is left out: the rest is still read.
pub fn read(text: &str) -> Node {
    if too_deep(text) { return Node::Null; }
    let mut parser = tree_sitter::Parser::new();
    if parser.set_language(&tree_sitter_yaml::LANGUAGE.into()).is_err() { return Node::Null; }
    let Some(tree) = parser.parse(text, None) else { return Node::Null };
    let root = tree.root_node();
    let mut cursor = root.walk();
    let document = root.named_children(&mut cursor).find(|n| n.kind() == "document");
    document.map_or(Node::Null, |d| node(text, d, 0))
}

fn node(text: &str, n: tree_sitter::Node, depth: usize) -> Node {
    if depth > MAX_DEPTH { return Node::Null; }
    let mut cursor = n.walk();
    let mut children = n.named_children(&mut cursor);
    match n.kind() {
        "document" | "block_node" | "flow_node" | "block_sequence_item" => children.map(|c| node(text, c, depth + 1)).find(|v| *v != Node::Null).unwrap_or(Node::Null),
        "block_mapping" | "flow_mapping" => Node::Map(children.filter(|c| matches!(c.kind(), "block_mapping_pair" | "flow_pair")).filter_map(|pair| {
            let Node::Scalar(key) = node(text, pair.child_by_field_name("key")?, depth + 1) else { return None };
            Some((key, pair.child_by_field_name("value").map_or(Node::Null, |v| node(text, v, depth + 1))))
        }).collect()),
        "block_sequence" => Node::List(children.filter(|c| c.kind() == "block_sequence_item").map(|c| node(text, c, depth + 1)).collect()),
        "flow_sequence" => Node::List(children.filter(|c| c.kind() != "comment").map(|c| node(text, c, depth + 1)).collect()),
        "plain_scalar" => scalar(text, n.byte_range(), folded),
        "single_quote_scalar" => scalar(text, inner(n), |s| folded(&s.replace("''", "'"))),
        "double_quote_scalar" => scalar(text, inner(n), |s| unescaped(&folded(s))),
        "block_scalar" => scalar(text, n.byte_range(), block),
        _ => children.next().map_or(Node::Null, |c| node(text, c, depth + 1)),
    }
}

fn inner(n: tree_sitter::Node) -> Range<usize> {
    let range = n.byte_range();
    let start = (range.start + 1).min(range.end);
    start..range.end.saturating_sub(1).max(start)
}

fn scalar(text: &str, range: Range<usize>, read: impl Fn(&str) -> String) -> Node {
    text.get(range.clone()).map_or(Node::Null, |raw| Node::Scalar(Scalar { text: read(raw), range }))
}

/// A flow scalar over several lines: each break is a space, a blank line a break.
fn folded(raw: &str) -> String {
    if !raw.contains('\n') { return raw.to_owned(); }
    let mut out = String::with_capacity(raw.len());
    let mut breaks = 0;
    for line in raw.lines().map(str::trim) {
        if line.is_empty() { breaks += 1; continue; }
        if !out.is_empty() { if breaks > 0 { out.extend(std::iter::repeat_n('\n', breaks)); } else { out.push(' '); } }
        breaks = 0;
        out.push_str(line);
    }
    out
}

fn unescaped(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' { out.push(c); continue; }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(c) => out.push(c),
            None => {}
        }
    }
    out
}

/// A `|` or `>` scalar's text: its header and common indentation dropped, `>`'s single breaks folded.
fn block(raw: &str) -> String {
    let (header, body) = raw.split_once('\n').unwrap_or((raw, ""));
    let lines: Vec<&str> = body.lines().collect();
    let indent = lines.iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start_matches(' ').len()).min().unwrap_or(0);
    let text = lines.iter().map(|l| l.get(indent..).unwrap_or_default().trim_end()).collect::<Vec<_>>().join("\n");
    if header.starts_with('>') { folded(text.trim_end()) } else { text.trim_end().to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCES: &str = "version: 2\n\nsources:\n  - name: shop   # raw\n    description: >\n      Raw\n      data.\n\n      More\n    tables:\n      - name: \"orders\"\n        columns: [{name: id, tests: [unique]}, {name: 'it''s'}]\n      - name: \n\nmodels: ~\n";

    #[test]
    fn blocks_flows_quotes_and_places() {
        let doc = read(SOURCES);
        let source = &doc.get("sources").unwrap().items()[0];
        let name = source.get("name").unwrap().scalar().unwrap();
        assert_eq!((name.text.as_str(), &SOURCES[name.range.clone()]), ("shop", "shop"));
        assert_eq!(source.get("description").unwrap().text(), Some("Raw data.\nMore"));
        let tables = source.get("tables").unwrap().items();
        let orders = tables[0].get("name").unwrap().scalar().unwrap();
        assert_eq!((orders.text.as_str(), &SOURCES[orders.range.clone()]), ("orders", "orders"), "its quotes are not part of it");
        let columns: Vec<_> = tables[0].get("columns").unwrap().items().iter().filter_map(|c| c.get("name")?.text()).collect();
        assert_eq!(columns, ["id", "it's"]);
        assert_eq!(tables[1].get("name"), Some(&Node::Null), "a name being typed");
        assert!(doc.get("models").unwrap().items().is_empty());
    }

    #[test]
    fn broken_and_deep_yaml_ends() {
        assert_eq!(read(""), Node::Null);
        assert!(matches!(read("a: [1, 2\nb: 3\n"), Node::Null | Node::Map(_) | Node::List(_) | Node::Scalar(_)));
        read(&"[".repeat(5_000));
        read(&"{a: ".repeat(5_000));
        // At the limit, each column twice (a key and a list at its column), the grammar still reads.
        let nested = |levels: usize| (0..levels).flat_map(|i| { let pad = " ".repeat(i); [format!("{pad}a:\n"), format!("{pad}- b\n")] }).collect::<String>();
        assert!(!too_deep(&nested(110)));
        read(&nested(110));
        assert!(too_deep(&nested(130)) && too_deep(&"- ".repeat(5_000)) && !too_deep(&"- a\n".repeat(5_000)));
        assert_eq!(read(&"- ".repeat(5_000)), Node::Null);
        assert_eq!(read("text: |\n  a\n   b\n").get("text").unwrap().text(), Some("a\n b"));
    }
}
