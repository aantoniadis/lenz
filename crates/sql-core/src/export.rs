//! A result written to a file: CSV, TSV, JSON or JSON Lines, through a temporary file renamed over the target only
//! once complete, so a failed or stopped export leaves the target as it was.
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
};

use crate::result::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// RFC 4180: a header row, CRLF line ends, fields with a comma, quote or line break quoted; NULL an empty field.
    Csv,
    /// Tab-separated, as Copy writes it: fields with a tab, line break or quote quoted; NULL an empty field.
    Tsv,
    /// An array of objects, numbers and NULL as JSON types.
    Json,
    /// One object per line.
    JsonLines,
}

impl Format {
    pub const ALL: [Format; 4] = [Format::Csv, Format::Tsv, Format::Json, Format::JsonLines];

    pub fn label(self) -> &'static str {
        match self {
            Format::Csv => "CSV",
            Format::Tsv => "TSV",
            Format::Json => "JSON",
            Format::JsonLines => "JSON Lines",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Csv => "csv",
            Format::Tsv => "tsv",
            Format::Json => "json",
            Format::JsonLines => "jsonl",
        }
    }
}

/// A value as text in a file or on the clipboard: NULL empty, text as it is, a blob in full hexadecimal.
pub fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Text(t) => t.clone(),
        Value::Blob(b) => format!("x'{}'", b.iter().map(|byte| format!("{byte:02x}")).collect::<String>()),
        other => other.display().into_owned(),
    }
}

/// `text` as one field of a delimited line: quoted when it holds `delimiter`, a quote or a line break.
pub fn field(text: &str, delimiter: char) -> String {
    if text.contains([delimiter, '"', '\n', '\r']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text.to_owned() }
}

fn json(value: &Value) -> serde_json::Value {
    match value {
        Value::Null => serde_json::Value::Null,
        Value::Integer(i) => (*i).into(),
        // A NaN or infinity has no JSON number: it is null.
        Value::Real(r) => serde_json::Number::from_f64(*r).map_or(serde_json::Value::Null, serde_json::Value::Number),
        Value::Boolean(b) => (*b).into(),
        // An exact number stays the server's text, so no digit is lost to a float.
        Value::Text(_) | Value::Blob(_) | Value::Decimal(_) => text(value).into(),
    }
}

/// Writes rows in `format` as they come.
pub struct Writer<W: Write> {
    out: W,
    format: Format,
    /// The column names, JSON-quoted for objects.
    names: Vec<String>,
    rows: usize,
}

impl<W: Write> Writer<W> {
    /// Starts the file: the header row, or the array's bracket.
    pub fn new(mut out: W, format: Format, columns: &[String]) -> io::Result<Self> {
        let names = match format {
            Format::Csv | Format::Tsv => {
                let (delimiter, end) = delimited(format);
                writeln_end(&mut out, &columns.iter().map(|c| field(c, delimiter)).collect::<Vec<_>>().join(&delimiter.to_string()), end)?;
                Vec::new()
            }
            Format::Json | Format::JsonLines => {
                if format == Format::Json { out.write_all(b"[")?; }
                columns.iter().map(|c| serde_json::to_string(c).unwrap_or_default()).collect()
            }
        };
        Ok(Self { out, format, names, rows: 0 })
    }

    pub fn row(&mut self, values: &[Value]) -> io::Result<()> {
        match self.format {
            Format::Csv | Format::Tsv => {
                let (delimiter, end) = delimited(self.format);
                writeln_end(&mut self.out, &values.iter().map(|v| field(&text(v), delimiter)).collect::<Vec<_>>().join(&delimiter.to_string()), end)?;
            }
            Format::Json | Format::JsonLines => {
                // Written by hand, not as a map, to keep the columns' order and every column of a repeated name.
                let pairs: Vec<String> = self.names.iter().zip(values).map(|(name, v)| format!("{name}:{}", json(v))).collect();
                let object = format!("{{{}}}", pairs.join(","));
                match self.format {
                    Format::Json => write!(self.out, "{}\n{object}", if self.rows == 0 { "" } else { "," })?,
                    _ => writeln!(self.out, "{object}")?,
                }
            }
        }
        self.rows += 1;
        Ok(())
    }

    /// Ends the file; returns the rows written and the output.
    pub fn finish(mut self) -> io::Result<(usize, W)> {
        if self.format == Format::Json { self.out.write_all(if self.rows == 0 { b"]\n" } else { b"\n]\n" })?; }
        self.out.flush()?;
        Ok((self.rows, self.out))
    }
}

fn delimited(format: Format) -> (char, &'static str) {
    if format == Format::Csv { (',', "\r\n") } else { ('\t', "\n") }
}

fn writeln_end(out: &mut impl Write, line: &str, end: &str) -> io::Result<()> {
    out.write_all(line.as_bytes())?;
    out.write_all(end.as_bytes())
}

/// A file being written beside `target`, renamed over it by [`Pending::keep`]; dropped unkept, it is removed.
pub struct Pending {
    temp: tempfile::TempPath,
    target: PathBuf,
}

impl Pending {
    /// Creates the temporary file in `target`'s folder, so the rename stays on one file system: a new name that no
    /// link can stand in for. A file it replaces keeps its permissions; a new one gets any program's (0666 less the
    /// umask), not a temporary file's 0600.
    pub fn create(target: &Path) -> io::Result<(Self, BufWriter<File>)> {
        let name = target.file_name().map_or_else(Default::default, |n| n.to_string_lossy().into_owned());
        let folder = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let prefix = format!(".{name}.");
        let mut builder = tempfile::Builder::new();
        builder.prefix(&prefix).suffix(".lenz-export");
        #[cfg(unix)]
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
        let (file, temp) = builder.tempfile_in(folder)?.into_parts();
        #[cfg(unix)]
        if let Ok(old) = std::fs::metadata(target) { file.set_permissions(old.permissions())?; }
        Ok((Self { temp, target: target.to_owned() }, BufWriter::new(file)))
    }

    /// The finished file takes the target's place.
    pub fn keep(self, file: BufWriter<File>) -> io::Result<()> {
        file.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        self.temp.persist(&self.target).map_err(|e| e.error)
    }
}

/// Writes `rows` with `columns` to `target` in `format`; returns the rows written.
pub fn write<'a>(target: &Path, format: Format, columns: &[String], rows: impl IntoIterator<Item = &'a [Value]>) -> io::Result<usize> {
    let (pending, file) = Pending::create(target)?;
    let mut writer = Writer::new(file, format, columns)?;
    for row in rows { writer.row(row)?; }
    let (n, file) = writer.finish()?;
    pending.keep(file)?;
    Ok(n)
}

/// Whether running `sql` again only reads: a query (`SELECT`, `WITH … SELECT`, `VALUES`, `TABLE`) changing nothing,
/// `SHOW`, `DESCRIBE`, or `EXPLAIN` without `ANALYZE`. Anything else, or SQL that does not parse, is not.
pub fn plain_read(sql: &str) -> bool {
    use sqlparser::{ast::Statement, dialect::GenericDialect, parser::Parser, tokenizer::{Token, Tokenizer}};
    let first = Tokenizer::new(&GenericDialect {}, sql).tokenize().ok()
        .and_then(|tokens| tokens.into_iter().find_map(|t| match t { Token::Word(w) => Some(w.value.to_ascii_uppercase()), Token::Whitespace(_) => None, _ => Some(String::new()) }));
    if matches!(first.as_deref(), Some("SHOW" | "DESCRIBE" | "DESC")) { return true; }
    let Ok(mut statements) = Parser::parse_sql(&GenericDialect {}, sql) else { return false };
    if statements.len() != 1 { return false; }
    match statements.remove(0) {
        Statement::Query(query) => reads(&query),
        Statement::Explain { analyze, options, statement, .. } => {
            !analyze && !options.iter().flatten().any(|o| o.name.value.eq_ignore_ascii_case("analyze")) && !matches!(*statement, Statement::Explain { .. })
        }
        Statement::ExplainTable { .. } => true,
        _ => false,
    }
}

/// A query changes nothing: no `SELECT … INTO`, no data-changing body or common table expression, no row locks.
fn reads(query: &sqlparser::ast::Query) -> bool {
    use sqlparser::ast::SetExpr;
    fn body(set: &SetExpr) -> bool {
        match set {
            SetExpr::Select(select) => select.into.is_none(),
            SetExpr::Query(query) => reads(query),
            SetExpr::SetOperation { left, right, .. } => body(left) && body(right),
            SetExpr::Values(_) | SetExpr::Table(_) => true,
            _ => false,
        }
    }
    query.locks.is_empty() && query.with.as_ref().is_none_or(|w| w.cte_tables.iter().all(|cte| reads(&cte.query))) && body(&query.body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (Vec<String>, Vec<Vec<Value>>) {
        let columns = vec!["id".to_owned(), "name, \"nick\"".to_owned(), "score".to_owned(), "note".to_owned()];
        let rows = vec![
            vec![Value::Integer(1), Value::Text("Zoë".into()), Value::Real(2.5), Value::Null],
            vec![Value::Integer(2), Value::Text("a,b".into()), Value::Real(3.0), Value::Text("line\nbreak \"q\"\tt".into())],
            vec![Value::Integer(-3), Value::Text(String::new()), Value::Real(f64::NAN), Value::Blob(vec![0, 255])],
        ];
        (columns, rows)
    }

    fn bytes(format: Format) -> String {
        let (columns, rows) = sample();
        let mut writer = Writer::new(Vec::new(), format, &columns).unwrap();
        for row in &rows { writer.row(row).unwrap(); }
        String::from_utf8(writer.finish().unwrap().1).unwrap()
    }

    #[test]
    fn each_format_writes_its_golden_file() {
        assert_eq!(bytes(Format::Csv), include_str!("golden/export.csv"));
        assert_eq!(bytes(Format::Tsv), include_str!("golden/export.tsv"));
        assert_eq!(bytes(Format::Json), include_str!("golden/export.json"));
        assert_eq!(bytes(Format::JsonLines), include_str!("golden/export.jsonl"));
        // JSON keeps the types: a number, NULL and the empty text stay apart.
        let parsed: serde_json::Value = serde_json::from_str(&bytes(Format::Json)).unwrap();
        assert_eq!(parsed[0]["id"], serde_json::json!(1));
        assert_eq!(parsed[0]["score"], serde_json::json!(2.5));
        assert_eq!(parsed[0]["note"], serde_json::Value::Null);
        assert_eq!(parsed[2]["name, \"nick\""], serde_json::json!(""));
        let empty = Writer::new(Vec::new(), Format::Json, &["a".to_owned()]).unwrap().finish().unwrap().1;
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&empty).unwrap(), serde_json::json!([]));
    }

    #[test]
    fn a_failed_write_leaves_the_target_and_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("out.csv");
        std::fs::write(&target, "before").unwrap();
        {
            let (_pending, mut file) = Pending::create(&target).unwrap();
            file.write_all(b"partial").unwrap();
            // Dropped unkept, as a stopped export is.
        }
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "before");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        let (columns, rows) = sample();
        assert_eq!(write(&target, Format::Csv, &columns, rows.iter().map(Vec::as_slice)).unwrap(), 3);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), include_str!("golden/export.csv"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_replaced_file_keeps_its_permissions_and_a_link_at_a_guessable_name_is_never_followed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("out.csv");
        std::fs::write(&target, "old").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let row = [Value::Integer(1)];
        write(&target, Format::Csv, &["x".into()], [&row[..]]).unwrap();
        assert_eq!(mode(&target), 0o600, "a private file stays private");
        let new = dir.path().join("new.csv");
        write(&new, Format::Csv, &["x".into()], [&row[..]]).unwrap();
        assert_ne!(mode(&new), 0o600, "a new file is not a temporary one's");
        // The old temporary name, made a link to another file beforehand, is not written through.
        let elsewhere = dir.path().join("elsewhere");
        std::fs::write(&elsewhere, "mine").unwrap();
        std::os::unix::fs::symlink(&elsewhere, dir.path().join(format!(".out.csv.lenz-export-{}", std::process::id()))).unwrap();
        write(&target, Format::Csv, &["x".into()], [&row[..]]).unwrap();
        assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "mine");
    }

    #[test]
    fn only_plain_reads_run_again() {
        for sql in ["select 1", "  with a as (select 1) select * from a", "values (1), (2)", "select 1 union select 2", "explain select 1",
            "explain query plan select 1", "show tables", "describe t", "(select 1)"] {
            assert!(plain_read(sql), "{sql}");
        }
        for sql in ["insert into t values (1) returning *", "update t set a = 1", "delete from t", "create table t(a)", "explain analyze select 1",
            "select * into t2 from t", "with d as (delete from t returning *) select * from d", "select 1; select 2", "select * from t for update",
            "pragma table_info(t)", "attach 'x' as y", "not sql at all", ""] {
            assert!(!plain_read(sql), "{sql}");
        }
    }
}
