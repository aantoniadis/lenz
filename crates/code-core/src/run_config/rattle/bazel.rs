//! As much of a Bazel file as names Rattle's targets.

use std::path::{Path, PathBuf};

/// One of Rattle's rules in a Bazel file.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Rule {
    pub kind: String,
    pub name: String,
    /// The crate that a test is of.
    pub of: Option<String>,
    /// The file of the crate's root module, where it is not the usual one.
    pub root: Option<String>,
    /// 1-based.
    pub line: u32,
}

enum Token<'a> { Word(&'a str), Text(&'a str), Sign(char) }

/// The words, texts and signs of a Bazel file, each with its line.
fn tokens(text: &str) -> Vec<(Token<'_>, u32)> {
    let (mut out, mut rest, mut line) = (Vec::new(), text, 1);
    while let Some(c) = rest.chars().next() {
        let (token, end) = match c {
            '#' => (None, rest.find('\n').unwrap_or(rest.len())),
            '"' | '\'' => {
                let long = [r#"""""#, "'''"].into_iter().find(|m| rest.starts_with(m));
                let mark = long.unwrap_or(if c == '"' { "\"" } else { "'" });
                let inner = rest.get(mark.len()..).unwrap_or_default();
                // Labels and names hold no `\"`: a text that does is only cut short.
                let end = inner.find(mark).unwrap_or(inner.len());
                (inner.get(..end).map(Token::Text), (mark.len() * 2 + end).min(rest.len()))
            }
            c if c.is_alphanumeric() || c == '_' => {
                let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len());
                (rest.get(..end).map(Token::Word), end)
            }
            c => ((!c.is_whitespace()).then_some(Token::Sign(c)), c.len_utf8()),
        };
        let Some((read, after)) = rest.split_at_checked(end) else { break };
        out.extend(token.map(|t| (t, line)));
        line += read.matches('\n').count() as u32;
        rest = after;
    }
    out
}

/// Rattle's rules in `text`, a Bazel file. Those that another macro writes are not known.
pub(crate) fn rules(text: &str) -> Vec<Rule> {
    let tokens = tokens(text);
    let (mut out, mut open, mut depth) = (Vec::new(), None::<Rule>, 0usize);
    for (i, (token, line)) in tokens.iter().enumerate() {
        let next = |n: usize| tokens.get(i + n).map(|(t, _)| t);
        match token {
            Token::Sign('(' | '[' | '{') => depth += 1,
            Token::Sign(')' | ']' | '}') => {
                depth = depth.saturating_sub(1);
                if depth == 0 { out.extend(open.take().filter(|r| !r.name.is_empty())) }
            }
            Token::Word(kind) if depth == 0 && kind.starts_with("rattle_") && matches!(next(1), Some(Token::Sign('('))) => open = Some(Rule { kind: (*kind).to_owned(), line: *line, ..Rule::default() }),
            Token::Word(key) if depth == 1 && let (Some(rule), Some(Token::Sign('=')), Some(Token::Text(value))) = (&mut open, next(1), next(2)) => match *key {
                "name" => rule.name = (*value).to_owned(),
                "crate" => rule.of = Some((*value).to_owned()),
                "root" => rule.root = Some((*value).to_owned()),
                _ => {}
            },
            _ => {}
        }
    }
    out
}

/// The folder of the Bazel package that `dir` belongs to, and its Bazel file.
pub(crate) fn package(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    dir.ancestors().find_map(|d| ["BUILD.bazel", "BUILD"].iter().map(|n| d.join(n)).find(|f| f.is_file()).map(|f| (d.to_path_buf(), f)))
}

/// The folder that labels start from.
pub(crate) fn workspace(dir: &Path) -> Option<&Path> {
    dir.ancestors().find(|d| ["MODULE.bazel", "WORKSPACE.bazel", "WORKSPACE", "REPO.bazel"].iter().any(|n| d.join(n).is_file()))
}

/// The label of the target `name` in the package in `dir`.
pub(crate) fn label(dir: &Path, name: &str) -> Option<String> {
    let path: Vec<&str> = dir.strip_prefix(workspace(dir)?).ok()?.iter().map(|part| part.to_str()).collect::<Option<_>>()?;
    Some(format!("//{}:{name}", path.join("/")))
}

/// The folder and the name that `label` says, written in the package in `dir`; `None` for another workspace's.
pub(crate) fn target(label: &str, dir: &Path) -> Option<(PathBuf, String)> {
    let label = label.strip_prefix("@@").unwrap_or(label);
    let Some(path) = label.strip_prefix("//") else { return (!label.starts_with('@')).then(|| (dir.to_path_buf(), label.trim_start_matches(':').to_owned())) };
    let (package, name) = path.split_once(':').unwrap_or((path, path.rsplit('/').next().unwrap_or(path)));
    Some((workspace(dir)?.join(package), name.to_owned()))
}

#[cfg(test)]
mod unit {
    use super::*;
    use crate::run_config::javascript::fixture::put;

    #[test]
    fn the_rules_of_a_bazel_file_are_read() {
        let text = r##""""Not one: rattle_test(name = "no")."""
load("@rattle//bazel:rules.bzl", "rattle_binary", "rattle_test")

# rattle_binary(name = "old")
rattle_library(name = 'cart', deps = select({"//a:b": ["name"]}))

rattle_test(
    name = "cart_test",
    size = "small",  # ")"
    args = [dict(name = "inner")],
    crate = ":cart",
)
cc_binary(name = "rattle_test")
rattle_binary(name = NAME, root = "parts.rt")
rattle_binary(root = "parts.rt", name = "parts")
rattle_test(
    name = "open""##;
        let rule = |kind: &str, name: &str, of: Option<&str>, root: Option<&str>, line| Rule { kind: kind.into(), name: name.into(), of: of.map(str::to_owned), root: root.map(str::to_owned), line };
        assert_eq!(rules(text), [rule("rattle_library", "cart", None, None, 5), rule("rattle_test", "cart_test", Some(":cart"), None, 7), rule("rattle_binary", "parts", None, Some("parts.rt"), 15)]);
        for text in ["", "\"", "'''", "rattle_test(", "))", "é(", "\"é"] { assert_eq!(rules(text), []) }
    }

    #[test]
    fn labels_start_from_the_workspace() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        for file in ["MODULE.bazel", "a/b/BUILD.bazel", "a/b/src/main.rt"] { put(root, file, "") }
        let own = root.join("a/b");
        assert_eq!(package(&own.join("src")), Some((own.clone(), own.join("BUILD.bazel"))));
        assert_eq!((label(&own, "x"), label(root, "x"), label(Path::new("/none"), "x")), (Some("//a/b:x".into()), Some("//:x".into()), None));
        for (label, at) in [(":x", Some(("a/b", "x"))), ("x", Some(("a/b", "x"))), ("//c:x", Some(("c", "x"))), ("//c/d", Some(("c/d", "d"))), ("@@//:x", Some(("", "x"))), ("@rattle//library/std", None)] {
            assert_eq!(target(label, &own), at.map(|(dir, name)| (if dir.is_empty() { root.join("") } else { root.join(dir) }, name.to_owned())), "{label}");
        }
    }
}
