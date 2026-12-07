//! Notebook files: a plain `.sql` file whose `-- %%` lines start SQL cells and `-- %% md` lines Markdown cells; text
//! before the first marker is the first cell. Saving rewrites only edited cells' bodies and keeps every other byte:
//! markers, the line endings between cells, and unedited cells.
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKind {
    Sql,
    Markdown,
}

/// A cell as read from the file: its marker line (none for text before the first marker), its body, and the line
/// ending that separates the body from what follows (empty at the end of the file without one).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parsed {
    pub kind: CellKind,
    pub marker: Option<Range<usize>>,
    pub body: Range<usize>,
    pub tail: Range<usize>,
}

/// The kind of cell a marker line starts, if `line` (without its line ending) is one.
fn marker(line: &str) -> Option<CellKind> {
    let rest = line.strip_prefix("-- %%")?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) { return None; }
    match rest.trim() {
        "md" => Some(CellKind::Markdown),
        "" | "sql" => Some(CellKind::Sql),
        _ => None,
    }
}

/// The cells of `text`; a text without markers is one SQL cell, an empty text one empty cell.
pub fn parse(text: &str) -> Vec<Parsed> {
    // (marker line range, kind)
    let mut markers = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        if let Some(kind) = marker(content) { markers.push((at..at + line.len(), kind)); }
        at += line.len();
    }
    let mut cells = Vec::new();
    let first = markers.first().map_or(text.len(), |(m, _)| m.start);
    if first > 0 || markers.is_empty() { cells.push(segment(text, None, CellKind::Sql, 0..first)); }
    for (i, (line, kind)) in markers.iter().enumerate() {
        let end = markers.get(i + 1).map_or(text.len(), |(m, _)| m.start);
        cells.push(segment(text, Some(line.clone()), *kind, line.end..end));
    }
    cells
}

/// A cell over `span`: its body without the one line ending that ends the span.
fn segment(text: &str, marker: Option<Range<usize>>, kind: CellKind, span: Range<usize>) -> Parsed {
    let piece = text.get(span.clone()).unwrap_or_default();
    let ending = if piece.ends_with("\r\n") { 2 } else if piece.ends_with('\n') { 1 } else { 0 };
    let split = span.end - ending;
    Parsed { kind, marker, body: span.start..split, tail: split..span.end }
}

/// The line ending a notebook's new lines use: CRLF when most of its lines end so.
pub fn line_ending(text: &str) -> &'static str {
    let crlf = text.matches("\r\n").count();
    if crlf * 2 > text.matches('\n').count() { "\r\n" } else { "\n" }
}

/// One cell of a notebook to write: read from the file (`Some`), or new; with its body, when edited or new.
pub struct Out<'a> {
    pub kind: CellKind,
    pub origin: Option<&'a Parsed>,
    /// The body to write; `None` keeps the file's bytes.
    pub body: Option<&'a str>,
}

/// The notebook text `cells` describe over `text`, the file as read: unedited cells and every marker keep their
/// bytes; an edited cell's body is replaced; a new cell gets a marker line.
pub fn write(text: &str, cells: &[Out<'_>]) -> String {
    let eol = line_ending(text);
    let mut out = String::with_capacity(text.len());
    for (i, cell) in cells.iter().enumerate() {
        // Each cell starts on its own line.
        if !out.is_empty() && !out.ends_with('\n') { out.push_str(eol); }
        let last = i + 1 == cells.len();
        match cell.origin {
            Some(origin) => {
                if let Some(m) = &origin.marker { out.push_str(text.get(m.clone()).unwrap_or_default()); }
                match cell.body {
                    Some(body) => out.push_str(&ended(body, eol)),
                    None => out.push_str(text.get(origin.body.clone()).unwrap_or_default()),
                }
                out.push_str(text.get(origin.tail.clone()).unwrap_or_default());
            }
            None => {
                out.push_str(if cell.kind == CellKind::Markdown { "-- %% md" } else { "-- %%" });
                out.push_str(eol);
                out.push_str(&ended(cell.body.unwrap_or_default(), eol));
                if !last { out.push_str(eol); }
            }
        }
    }
    out
}

/// `body` with the notebook's line endings: the editor's Enter gives a bare LF in a CRLF notebook.
pub(crate) fn ended<'a>(body: &'a str, eol: &str) -> std::borrow::Cow<'a, str> {
    if eol == "\n" || !body.contains('\n') { return body.into(); }
    body.replace("\r\n", "\n").replace('\n', "\r\n").into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bodies<'a>(text: &'a str, cells: &[Parsed]) -> Vec<(CellKind, &'a str)> {
        cells.iter().map(|c| (c.kind, &text[c.body.clone()])).collect()
    }

    #[test]
    fn a_file_without_markers_is_one_cell_and_markers_start_cells() {
        assert_eq!(bodies("select 1;\n", &parse("select 1;\n")), [(CellKind::Sql, "select 1;")]);
        assert_eq!(bodies("", &parse("")), [(CellKind::Sql, "")]);
        let text = "-- intro\n-- %%\nselect 1;\r\n-- %% md\n# Notes\n-- %%x\n-- %% sql\nselect 2;";
        assert_eq!(bodies(text, &parse(text)), [
            (CellKind::Sql, "-- intro"),
            (CellKind::Sql, "select 1;"),
            (CellKind::Markdown, "# Notes\n-- %%x"),
            (CellKind::Sql, "select 2;"),
        ]);
        let text = "-- %%\n-- %%\nx\n";
        assert_eq!(bodies(text, &parse(text)), [(CellKind::Sql, ""), (CellKind::Sql, "x")], "no cell before a first marker");
    }

    #[test]
    fn writing_keeps_unedited_bytes_and_replaces_only_edited_bodies() {
        let text = "-- %%\r\nselect 1;\r\n-- %% md\r\n# Notes\r\n-- %%\r\nselect 3;";
        let cells = parse(text);
        let same: Vec<Out> = cells.iter().map(|c| Out { kind: c.kind, origin: Some(c), body: None }).collect();
        assert_eq!(write(text, &same), text);
        let edited = [
            Out { kind: CellKind::Sql, origin: Some(&cells[0]), body: Some("select 10;\r\nselect 11;") },
            Out { kind: CellKind::Markdown, origin: Some(&cells[1]), body: None },
            Out { kind: CellKind::Sql, origin: Some(&cells[2]), body: Some("select 30;") },
            Out { kind: CellKind::Sql, origin: None, body: Some("select 4;") },
        ];
        assert_eq!(write(text, &edited), "-- %%\r\nselect 10;\r\nselect 11;\r\n-- %% md\r\n# Notes\r\n-- %%\r\nselect 30;\r\n-- %%\r\nselect 4;");
        // A deleted cell takes its marker with it; an emptied body keeps its line.
        let fewer = [Out { kind: CellKind::Sql, origin: Some(&cells[0]), body: Some("") }, Out { kind: CellKind::Sql, origin: Some(&cells[2]), body: None }];
        assert_eq!(write(text, &fewer), "-- %%\r\n\r\n-- %%\r\nselect 3;");
        let empty = "-- %%\n-- %%\nx\n";
        let cells = parse(empty);
        let typed = [Out { kind: CellKind::Sql, origin: Some(&cells[0]), body: Some("y") }, Out { kind: CellKind::Sql, origin: Some(&cells[1]), body: None }];
        assert_eq!(write(empty, &typed), "-- %%\ny\n-- %%\nx\n", "text typed into an empty cell gets its own line");
    }
}
