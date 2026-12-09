//! CSV and TSV import: the file read a record at a time (quoted fields may span lines), its columns matched to the
//! table's by header name or by position, and the rows sent as multi-row INSERTs on a connection that allows writes,
//! in its transaction. Values go as text literals the database casts to each column's type; an empty field is NULL
//! when chosen.
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

/// Rows an INSERT carries.
pub const BATCH: usize = 200;

/// Fields are separated by this, or found from the file's first line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delimiter {
    Auto,
    Comma,
    Tab,
    Semicolon,
}

impl Delimiter {
    pub const ALL: [Delimiter; 4] = [Delimiter::Auto, Delimiter::Comma, Delimiter::Tab, Delimiter::Semicolon];
    pub fn label(self) -> &'static str {
        match self { Delimiter::Auto => "Find from the file", Delimiter::Comma => "Comma", Delimiter::Tab => "Tab", Delimiter::Semicolon => "Semicolon" }
    }
    fn byte(self) -> Option<u8> {
        match self { Delimiter::Auto => None, Delimiter::Comma => Some(b','), Delimiter::Tab => Some(b'\t'), Delimiter::Semicolon => Some(b';') }
    }
}

/// A CSV file read a record at a time.
pub struct Reader {
    lines: BufReader<File>,
    delimiter: u8,
    /// Records read so far, for errors.
    pub records: usize,
}

impl Reader {
    /// Opens `path`; the delimiter is found from its first line unless given (a TSV's extension means a tab).
    pub fn open(path: &Path, delimiter: Delimiter) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut lines = BufReader::new(file);
        let delimiter = match delimiter.byte() {
            Some(b) => b,
            None if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tsv") || e.eq_ignore_ascii_case("tab")) => b'\t',
            None => {
                let first = lines.fill_buf().map_err(|e| e.to_string())?;
                let line = first.split(|b| *b == b'\n').next().unwrap_or_default();
                b"\t;,".iter().copied().max_by_key(|d| line.iter().filter(|b| *b == d).count()).filter(|d| line.contains(d)).unwrap_or(b',')
            }
        };
        Ok(Self { lines, delimiter, records: 0 })
    }

    /// The next record's fields; `None` at the end.
    pub fn record(&mut self) -> Result<Option<Vec<String>>, String> {
        let mut text = String::new();
        loop {
            let mut line = String::new();
            let n = self.lines.read_line(&mut line).map_err(|e| format!("record {}: {e}", self.records + 1))?;
            if n == 0 {
                if text.is_empty() { return Ok(None); }
                return Err(format!("record {}: a quote is never closed", self.records + 1));
            }
            if self.records == 0 && text.is_empty() { line = line.trim_start_matches('\u{feff}').to_owned(); }
            text.push_str(&line);
            // A record ends at a line break outside quotes.
            if text.matches('"').count().is_multiple_of(2) { break; }
        }
        let record = text.trim_end_matches(['\n', '\r']);
        self.records += 1;
        if record.is_empty() { return self.record(); }
        Ok(Some(split(record, self.delimiter as char)))
    }
}

/// One record's fields: a quoted field may hold the delimiter, line breaks and doubled quotes.
fn split(record: &str, delimiter: char) -> Vec<String> {
    let (mut fields, mut field, mut quoted, mut chars) = (Vec::new(), String::new(), false, record.chars().peekable());
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => { field.push('"'); chars.next(); }
            '"' if quoted => quoted = false,
            '"' if field.is_empty() => quoted = true,
            c if c == delimiter && !quoted => fields.push(std::mem::take(&mut field)),
            c => field.push(c),
        }
    }
    fields.push(field);
    fields
}

/// For each of the file's columns, the table column it goes to: by header name (any case) or, without a header, by
/// position. Columns left over are skipped.
pub fn mapping(header: Option<&[String]>, width: usize, table: &[String]) -> Vec<Option<usize>> {
    match header {
        Some(names) => names.iter().map(|n| {
            let n = n.trim();
            table.iter().position(|c| c == n).or_else(|| table.iter().position(|c| c.eq_ignore_ascii_case(n)))
        }).collect(),
        None => (0..width).map(|i| (i < table.len()).then_some(i)).collect(),
    }
}

/// The INSERT of `rows` into `table`'s `columns`, each field going to the column `map` gives it.
pub fn insert(table: &str, columns: &[String], map: &[Option<usize>], rows: &[Vec<String>], empty_null: bool) -> Option<String> {
    let used: Vec<(usize, usize)> = map.iter().enumerate().filter_map(|(field, c)| c.map(|c| (field, c))).collect();
    if used.is_empty() || rows.is_empty() { return None; }
    let names = used.iter().map(|(_, c)| crate::meta::quote(&columns[*c])).collect::<Vec<_>>().join(", ");
    let values = rows.iter().map(|row| {
        let fields = used.iter().map(|(f, _)| match row.get(*f).map(String::as_str) {
            None => "NULL".to_owned(),
            Some("") if empty_null => "NULL".to_owned(),
            Some(text) => crate::meta::literal(text),
        });
        format!("({})", fields.collect::<Vec<_>>().join(", "))
    }).collect::<Vec<_>>().join(",\n");
    Some(format!("INSERT INTO {table} ({names}) VALUES\n{values}"))
}

/// A new table's CREATE for a file with `header`: a text column per header name.
pub fn create(table: &str, header: &[String]) -> String {
    let columns = header.iter().enumerate().map(|(i, n)| {
        let name = if n.trim().is_empty() { format!("column{}", i + 1) } else { n.trim().to_owned() };
        format!("{} TEXT", crate::meta::quote(&name))
    }).collect::<Vec<_>>().join(", ");
    format!("CREATE TABLE {table} ({columns})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_split_with_quotes_line_breaks_and_a_found_delimiter() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.csv");
        std::fs::write(&path, "\u{feff}id;name;note\n1;\"Ada; L\";\"two\nlines\"\r\n\n2;Bob;\"say \"\"hi\"\"\"\n").unwrap();
        let mut r = Reader::open(&path, Delimiter::Auto).unwrap();
        assert_eq!(r.record().unwrap(), Some(vec!["id".into(), "name".into(), "note".into()]));
        assert_eq!(r.record().unwrap(), Some(vec!["1".into(), "Ada; L".into(), "two\nlines".into()]));
        assert_eq!(r.record().unwrap(), Some(vec!["2".into(), "Bob".into(), "say \"hi\"".into()]));
        assert_eq!(r.record().unwrap(), None);
        std::fs::write(&path, "a,\"b\n").unwrap();
        let mut r = Reader::open(&path, Delimiter::Comma).unwrap();
        assert!(r.record().unwrap_err().contains("never closed"));
    }

    #[test]
    fn columns_match_by_header_or_position_and_rows_insert_as_text() {
        let table = ["id".to_owned(), "Name".to_owned()];
        assert_eq!(mapping(Some(&["name".into(), "extra".into(), "ID".into()]), 3, &table), [Some(1), None, Some(0)]);
        assert_eq!(mapping(None, 3, &table), [Some(0), Some(1), None]);
        let sql = insert("t", &table, &[Some(1), None, Some(0)], &[vec!["O'Neil".into(), "x".into(), "1".into()], vec!["".into(), "y".into(), "2".into()]], true);
        assert_eq!(sql.as_deref(), Some("INSERT INTO t (\"Name\", \"id\") VALUES\n('O''Neil', '1'),\n(NULL, '2')"));
        assert_eq!(create("\"n\"", &["a".into(), " ".into()]), "CREATE TABLE \"n\" (\"a\" TEXT, \"column2\" TEXT)");
    }
}
