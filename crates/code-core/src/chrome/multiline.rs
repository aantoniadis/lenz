//! Caret moves in a multi-line text field (the Evaluate window's code), shared by the desktop and the terminal; the
//! edits themselves are [`lenz_content::field_edit`]'s.

/// The line index and the column (in characters) of byte `caret` of `text`.
pub fn line_col(text: &str, caret: usize) -> (usize, usize) {
    let caret = caret.min(text.len());
    let before = text.get(..caret).unwrap_or(text);
    let line = before.matches('\n').count();
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    (line, before.get(start..).unwrap_or_default().chars().count())
}

/// The byte where line `line` of `text` starts, and the line's text.
pub fn line_at(text: &str, line: usize) -> Option<(usize, &str)> {
    let mut start = 0;
    for (i, l) in text.split('\n').enumerate() {
        if i == line { return Some((start, l)) }
        start += l.len() + 1;
    }
    None
}

/// The caret one line up (or down) from byte `caret`, at the same column or the line's end; `None` past the first or
/// last line.
pub fn vertical(text: &str, caret: usize, down: bool) -> Option<usize> {
    let (line, column) = line_col(text, caret);
    let target = if down { line + 1 } else { line.checked_sub(1)? };
    let (start, l) = line_at(text, target)?;
    Some(start + l.char_indices().nth(column).map_or(l.len(), |(i, _)| i))
}

/// The caret at the start (or end) of byte `caret`'s line.
pub fn line_edge(text: &str, caret: usize, end: bool) -> usize {
    let (line, _) = line_col(text, caret);
    line_at(text, line).map_or(caret, |(start, l)| if end { start + l.len() } else { start })
}

/// Run a field command on multi-line `text`: as [`lenz_content::field_edit::Cursor::execute`] does, except that typed
/// or pasted text keeps its line breaks (`\r\n` read as `\n`).
pub fn execute(cursor: &mut lenz_content::field_edit::Cursor, text: &mut String, command: lenz_content::field_edit::Command) -> lenz_content::field_edit::Outcome {
    use lenz_content::field_edit::{Command, Outcome};
    match command {
        Command::Insert(value) if value.contains(['\n', '\r']) => {
            let value = value.replace("\r\n", "\n").replace('\r', "\n");
            let caret = cursor.caret(text);
            let range = cursor.selection(text).unwrap_or(caret..caret);
            text.replace_range(range.clone(), &value);
            let at = range.start + value.len();
            *cursor = lenz_content::field_edit::Cursor { caret: Some(at), anchor: None };
            Outcome { changed: true, copy: None }
        }
        other => cursor.execute(text, other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carets_move_between_lines_by_column() {
        let text = "def twice(x)\n  x * 2\nend\ntwice(21)";
        assert_eq!(line_col(text, 0), (0, 0));
        assert_eq!(line_col(text, 15), (1, 2));
        assert_eq!(vertical(text, 4, true), Some(17), "column 4 of the second line");
        assert_eq!(vertical(text, 17, true), Some(24), "past the end of a shorter line: its end");
        assert_eq!(vertical(text, 2, false), None);
        assert_eq!(vertical(text, text.len(), true), None);
        assert_eq!(line_edge(text, 15, false), 13);
        assert_eq!(line_edge(text, 15, true), 20);
        assert_eq!(line_col("é\nx", 3), (1, 0));
        let mut text = "ab".to_owned();
        let mut cursor = lenz_content::field_edit::Cursor { caret: Some(1), anchor: None };
        assert!(execute(&mut cursor, &mut text, lenz_content::field_edit::Command::Insert("1\r\n2".into())).changed);
        assert_eq!((text.as_str(), cursor.caret), ("a1\n2b", Some(4)));
        assert_eq!(vertical("éé\nx", 2, true), Some(6), "column 1 of a one-character line: its end");
    }
}
