//! Bats tests found in a script's lines, for the editor's run controls. Bats looks for them line by line too, before Bash reads
//! the file: `@test "adds prices" {`, or a function whose line ends with `# @test`. What Bash's grammar makes of the first is no
//! help.

use super::ruby_tests::{MAX_ITEMS, MAX_NAME, TestItem, TestItems, TestKind, TestStyle};

/// The tests in `text`, a script.
pub(super) fn find(text: &str) -> TestItems {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = TestItems::default();
    for (at, line) in lines.iter().enumerate() {
        let Some(name) = test(line).or_else(|| function(line)).filter(|n| !n.is_empty() && n.len() <= MAX_NAME) else { continue };
        if out.items.len() == MAX_ITEMS { out.limited = true; break }
        let (Ok(first_line), Ok(length)) = (u32::try_from(at), u32::try_from(lines.get(at..).map_or(0, length))) else { break };
        out.items.push(TestItem { style: TestStyle::Bats, kind: TestKind::Example, first_line, last_line: first_line + length, name: name.to_owned(), method: None, parent: None });
    }
    out
}

const BLANK: [char; 2] = [' ', '\t'];

/// The name in `@test "…" {`: what is before the last brace that follows a space, without its quotes.
fn test(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(BLANK).strip_prefix("@test").filter(|r| r.starts_with(BLANK))?;
    let (at, _) = rest.rmatch_indices('{').find(|(at, _)| rest.get(..*at).is_some_and(|before| before.ends_with(BLANK)))?;
    let name = rest.get(..at)?.trim_matches(BLANK);
    let name = name.strip_prefix(['\'', '"']).unwrap_or(name);
    Some(name.strip_suffix(['\'', '"']).unwrap_or(name))
}

/// The name in `adds_prices() { # @test`.
fn function(line: &str) -> Option<&str> {
    let rest = line.trim_end_matches(BLANK).strip_suffix("@test")?.trim_end_matches(BLANK).strip_suffix('#').filter(|r| r.ends_with(BLANK))?;
    let rest = rest.trim_end_matches(BLANK).strip_suffix('{').filter(|r| r.ends_with(BLANK))?.trim_end_matches(BLANK);
    rest.trim_end_matches([')', '(', ' ', '\t']).rsplit([' ', '\t', '(', ')']).next()
}

/// How many lines the test that the first of `lines` begins goes on for: to the brace below it that closes it, else to the next test.
fn length(lines: &[&str]) -> usize {
    let Some((first, rest)) = lines.split_first() else { return 0 };
    if first.trim_end().ends_with('}') { return 0 }
    let indent = first.len() - first.trim_start_matches(BLANK).len();
    let closes = |l: &&str| l.get(indent..).is_some_and(|own| own.starts_with('}')) && l.get(..indent).is_some_and(|i| i.trim_matches(BLANK).is_empty());
    let next = rest.iter().position(|l| test(l).or_else(|| function(l)).is_some()).unwrap_or(rest.len());
    rest.iter().take(next).position(closes).map_or(next, |at| at + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::highlight::{Language, Want, detect, parse_with};

    #[test]
    fn tests_are_the_lines_that_bats_takes() {
        let text = "#!/usr/bin/env bats\n\nsetup() { true; }\n\n@test \"adds two prices\" {\n  if true; then\n    x={}\n  fi\n}\n\n  @test 'one line' { true; }\n@test unquoted \t{ # why\n  true\n}\n\
            @test \"has { a brace\" {\n  true\n\n# @test \"not this\" {\nadds_more() { # @test\n  true\n}\nfunction other {  #@test \n}\n@test\n@tests \"no\" {\n@test \"\" {\n}\necho '@test'\n";
        let found = parse_with(Language::Bash, text.into(), Want { tests: true, ..Want::default() }, || true).unwrap().tests.unwrap();
        assert_eq!(found.items.iter().map(|t| (t.name.as_str(), t.first_line, t.last_line)).collect::<Vec<_>>(),
            [("adds two prices", 4, 8), ("one line", 10, 10), ("unquoted", 11, 13), ("has { a brace", 14, 17), ("adds_more", 18, 20), ("other", 21, 22)]);
        assert!(found.items.iter().all(|t| t.style == TestStyle::Bats && t.kind == TestKind::Example) && !found.syntax_errors && !found.limited);
        for (path, first) in [("test/cart.bats", ""), ("test/cart", "#!/usr/bin/env bats")] { assert_eq!(detect(path.as_ref(), first), Some(Language::Bash), "{path}") }
    }
}
