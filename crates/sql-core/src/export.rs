//! A result written to a file: CSV, TSV, JSON, JSON Lines, Markdown, HTML, SQL `INSERT` statements or an Excel
//! workbook, through a temporary file renamed over the target only once complete, so a failed or stopped export leaves
//! the target as it was. Every format is written row by row as the rows come, so a whole result streams.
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
    /// A GitHub-flavoured Markdown table: pipes escaped, line breaks as `<br>`, NULL an empty cell.
    Markdown,
    /// A standalone HTML page with one table; NULL an empty cell marked `class="null"`.
    Html,
    /// One `INSERT INTO <table> (…) VALUES (…);` per row, the table named after the file; NULL as `NULL`, a blob as
    /// a hexadecimal literal.
    Sql,
    /// An Excel workbook (Office Open XML) with one sheet: numbers and booleans typed, NULL an empty cell, the header
    /// row bold and frozen. At most [`XLSX_ROWS`] rows; a text keeps its first [`XLSX_TEXT`] characters.
    Xlsx,
}

/// The rows an Excel sheet holds below its header.
pub const XLSX_ROWS: usize = 1_048_575;
/// The characters an Excel cell holds.
pub const XLSX_TEXT: usize = 32_767;

impl Format {
    pub const ALL: [Format; 8] = [Format::Csv, Format::Tsv, Format::Json, Format::JsonLines, Format::Markdown, Format::Html, Format::Sql, Format::Xlsx];

    pub fn label(self) -> &'static str {
        match self {
            Format::Csv => "CSV",
            Format::Tsv => "TSV",
            Format::Json => "JSON",
            Format::JsonLines => "JSON Lines",
            Format::Markdown => "Markdown",
            Format::Html => "HTML",
            Format::Sql => "SQL INSERT",
            Format::Xlsx => "Excel (XLSX)",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Csv => "csv",
            Format::Tsv => "tsv",
            Format::Json => "json",
            Format::JsonLines => "jsonl",
            Format::Markdown => "md",
            Format::Html => "html",
            Format::Sql => "sql",
            Format::Xlsx => "xlsx",
        }
    }

    /// The format of a file name's extension, any letter case.
    pub fn of_extension(ext: &str) -> Option<Format> {
        let ext = ext.to_ascii_lowercase();
        Format::ALL.into_iter().find(|f| f.extension() == ext || (ext == "markdown" && *f == Format::Markdown) || (ext == "htm" && *f == Format::Html))
    }
}

/// The table a SQL export inserts into: the file's name without its extension, quoted where it is not a plain
/// lower-case identifier.
pub fn table_for(target: &Path) -> String {
    let stem = target.file_stem().map_or_else(|| "result".to_owned(), |s| s.to_string_lossy().into_owned());
    identifier(if stem.is_empty() { "result" } else { &stem })
}

/// `name` as a SQL identifier: as it is when plain (`[a-z_][a-z0-9_]*`), else double-quoted.
pub fn identifier(name: &str) -> String {
    let plain = name.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if plain { name.to_owned() } else { format!("\"{}\"", name.replace('"', "\"\"")) }
}

/// A value as a SQL literal.
pub(crate) fn literal(value: &Value) -> String {
    match value {
        Value::Null => "NULL".to_owned(),
        Value::Integer(i) => i.to_string(),
        Value::Real(r) if r.is_finite() => format!("{r:?}"),
        // NaN and the infinities have no literal: a quoted text the databases cast.
        Value::Real(r) => format!("'{r}'"),
        // An exact number as printed; NaN and the infinities quoted, as a real's.
        Value::Decimal(d) if crate::result::float(d).is_finite() => d.trim().to_owned(),
        Value::Decimal(d) => format!("'{}'", d.trim()),
        Value::Boolean(b) => if *b { "TRUE" } else { "FALSE" }.to_owned(),
        Value::Text(t) => format!("'{}'", t.replace('\'', "''")),
        Value::Blob(b) => format!("X'{}'", b.iter().map(|byte| format!("{byte:02X}")).collect::<String>()),
    }
}

/// Text escaped for HTML and XML: `&`, `<`, `>` and `"`.
fn markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// A Markdown table cell: pipes and backslashes escaped, `<` as `&lt;` so a value is never read as HTML, line breaks
/// as `<br>`.
fn markdown_cell(text: &str) -> String {
    text.replace('\\', "\\\\").replace('|', "\\|").replace('<', "&lt;").replace("\r\n", "<br>").replace(['\n', '\r'], "<br>")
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
    out: Sink<W>,
    format: Format,
    /// The column names: JSON-quoted for objects, SQL identifiers for inserts.
    names: Vec<String>,
    /// A SQL export's table.
    table: String,
    rows: usize,
}

/// Where a writer's bytes go: the file itself, or the workbook's sheet inside its zip archive.
enum Sink<W: Write> {
    Plain(W),
    // Boxed: the zip writer's buffers would make every plain sink as large.
    Zip(Box<zip::ZipWriter<zip::write::StreamWriter<W>>>),
}

impl<W: Write> Write for Sink<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Sink::Plain(w) => w.write(buf),
            Sink::Zip(w) => w.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Sink::Plain(w) => w.flush(),
            Sink::Zip(w) => w.flush(),
        }
    }
}

fn zip_error(e: zip::result::ZipError) -> io::Error {
    match e {
        zip::result::ZipError::Io(e) => e,
        other => io::Error::other(other.to_string()),
    }
}

/// The workbook's parts before its sheet, which streams last.
const XLSX_PARTS: [(&str, &str); 5] = [
    ("[Content_Types].xml", concat!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#, "\n",
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
        r#"<Default Extension="xml" ContentType="application/xml"/>"#,
        r#"<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>"#,
        r#"<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>"#,
        r#"<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#,
        "</Types>")),
    ("_rels/.rels", concat!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#, "\n",
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>"#,
        "</Relationships>")),
    ("xl/workbook.xml", concat!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#, "\n",
        r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
        r#"<sheets><sheet name="Result" sheetId="1" r:id="rId1"/></sheets></workbook>"#)),
    ("xl/_rels/workbook.xml.rels", concat!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#, "\n",
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>"#,
        r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
        "</Relationships>")),
    ("xl/styles.xml", concat!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#, "\n",
        r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts>"#,
        r#"<fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>"#,
        r#"<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>"#,
        r#"<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>"#,
        r#"<cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/></cellXfs>"#,
        r#"<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>"#,
        "</styleSheet>")),
];

/// A text as an inline string cell, without the characters XML 1.0 cannot hold, cut to [`XLSX_TEXT`] characters.
fn xlsx_text(text: &str, style: &str) -> String {
    let kept: String = text.chars().filter(|&c| matches!(c, '\t' | '\n' | '\r') || (c >= ' ' && c != '\u{fffe}' && c != '\u{ffff}')).take(XLSX_TEXT).collect();
    format!(r#"<c t="inlineStr"{style}><is><t xml:space="preserve">{}</t></is></c>"#, markup(&kept))
}

impl<W: Write> Writer<W> {
    /// Starts the file: the header row, the array's bracket, or the workbook's parts; `table` is what a SQL export
    /// inserts into ([`table_for`] its file).
    pub fn new(out: W, format: Format, columns: &[String], table: &str) -> io::Result<Self> {
        let mut out = match format {
            Format::Xlsx => {
                let mut zip = zip::ZipWriter::new_stream(out);
                let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
                for (name, body) in XLSX_PARTS {
                    zip.start_file(name, options).map_err(zip_error)?;
                    zip.write_all(body.as_bytes())?;
                }
                zip.start_file("xl/worksheets/sheet1.xml", options).map_err(zip_error)?;
                Sink::Zip(Box::new(zip))
            }
            _ => Sink::Plain(out),
        };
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
            Format::Markdown => {
                let header: Vec<String> = columns.iter().map(|c| markdown_cell(c)).collect();
                writeln!(out, "| {} |", header.join(" | "))?;
                writeln!(out, "|{}", "---|".repeat(columns.len().max(1)))?;
                Vec::new()
            }
            Format::Html => {
                out.write_all(concat!("<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>Result</title>\n<style>\n",
                    "table { border-collapse: collapse; font-family: sans-serif; font-size: 14px; }\n",
                    "th, td { border: 1px solid #ccc; padding: 4px 8px; text-align: left; vertical-align: top; white-space: pre-wrap; }\n",
                    "th { background: #f2f2f2; position: sticky; top: 0; }\ntd.number { text-align: right; }\ntd.null { background: #fafafa; }\n",
                    "</style>\n</head>\n<body>\n<table>\n<thead>\n<tr>").as_bytes())?;
                for c in columns { write!(out, "<th>{}</th>", markup(c))?; }
                out.write_all(b"</tr>\n</thead>\n<tbody>\n")?;
                Vec::new()
            }
            Format::Sql => columns.iter().map(|c| identifier(c)).collect(),
            Format::Xlsx => {
                out.write_all(concat!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#, "\n",
                    r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
                    r#"<sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews>"#,
                    "<sheetData><row>").as_bytes())?;
                for c in columns { out.write_all(xlsx_text(c, r#" s="1""#).as_bytes())?; }
                out.write_all(b"</row>")?;
                Vec::new()
            }
        };
        Ok(Self { out, format, names, table: table.to_owned(), rows: 0 })
    }

    pub fn row(&mut self, values: &[Value]) -> io::Result<()> {
        let out = &mut self.out;
        match self.format {
            Format::Csv | Format::Tsv => {
                let (delimiter, end) = delimited(self.format);
                writeln_end(out, &values.iter().map(|v| field(&text(v), delimiter)).collect::<Vec<_>>().join(&delimiter.to_string()), end)?;
            }
            Format::Json | Format::JsonLines => {
                // Written by hand, not as a map, to keep the columns' order and every column of a repeated name.
                let pairs: Vec<String> = self.names.iter().zip(values).map(|(name, v)| format!("{name}:{}", json(v))).collect();
                let object = format!("{{{}}}", pairs.join(","));
                match self.format {
                    Format::Json => write!(out, "{}\n{object}", if self.rows == 0 { "" } else { "," })?,
                    _ => writeln!(out, "{object}")?,
                }
            }
            Format::Markdown => {
                let cells: Vec<String> = values.iter().map(|v| markdown_cell(&text(v))).collect();
                writeln!(out, "| {} |", cells.join(" | "))?;
            }
            Format::Html => {
                out.write_all(b"<tr>")?;
                for v in values {
                    match v {
                        Value::Null => out.write_all(b"<td class=\"null\"></td>")?,
                        Value::Integer(_) | Value::Real(_) => write!(out, "<td class=\"number\">{}</td>", markup(&text(v)))?,
                        _ => write!(out, "<td>{}</td>", markup(&text(v)))?,
                    }
                }
                out.write_all(b"</tr>\n")?;
            }
            Format::Sql => {
                let literals: Vec<String> = values.iter().map(literal).collect();
                writeln!(out, "INSERT INTO {} ({}) VALUES ({});", self.table, self.names.join(", "), literals.join(", "))?;
            }
            Format::Xlsx => {
                if self.rows >= XLSX_ROWS { return Err(io::Error::other(format!("An Excel sheet holds at most {XLSX_ROWS} rows: choose CSV for more"))); }
                out.write_all(b"<row>")?;
                for v in values {
                    match v {
                        Value::Null => out.write_all(b"<c/>")?,
                        Value::Integer(i) => write!(out, "<c><v>{i}</v></c>")?,
                        Value::Real(r) if r.is_finite() => write!(out, "<c><v>{r:?}</v></c>")?,
                        Value::Boolean(b) => write!(out, r#"<c t="b"><v>{}</v></c>"#, u8::from(*b))?,
                        _ => out.write_all(xlsx_text(&text(v), "").as_bytes())?,
                    }
                }
                out.write_all(b"</row>")?;
            }
        }
        self.rows += 1;
        Ok(())
    }

    /// Ends the file; returns the rows written and the output.
    pub fn finish(mut self) -> io::Result<(usize, W)> {
        match self.format {
            Format::Json => self.out.write_all(if self.rows == 0 { b"]\n" } else { b"\n]\n" })?,
            Format::Html => self.out.write_all(b"</tbody>\n</table>\n</body>\n</html>\n")?,
            Format::Xlsx => self.out.write_all(b"</sheetData></worksheet>")?,
            _ => {}
        }
        self.out.flush()?;
        let out = match self.out {
            Sink::Plain(w) => w,
            Sink::Zip(zip) => zip.finish().map_err(zip_error)?.into_inner(),
        };
        Ok((self.rows, out))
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
    let mut writer = Writer::new(file, format, columns, &table_for(target))?;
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

    fn bytes_of(format: Format) -> Vec<u8> {
        let (columns, mut rows) = sample();
        if !matches!(format, Format::Csv | Format::Tsv | Format::Json | Format::JsonLines) {
            rows.push(vec![Value::Boolean(true), Value::Text("<b>&</b> | \\".into()), Value::Real(f64::INFINITY), Value::Text("it's".into())]);
        }
        let mut writer = Writer::new(Vec::new(), format, &columns, "people").unwrap();
        for row in &rows { writer.row(row).unwrap(); }
        writer.finish().unwrap().1
    }

    fn bytes(format: Format) -> String {
        String::from_utf8(bytes_of(format)).unwrap()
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
        let empty = Writer::new(Vec::new(), Format::Json, &["a".to_owned()], "t").unwrap().finish().unwrap().1;
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&empty).unwrap(), serde_json::json!([]));
    }

    #[test]
    fn markdown_html_and_sql_write_their_golden_files() {
        assert_eq!(bytes(Format::Markdown), include_str!("golden/export.md"));
        assert_eq!(bytes(Format::Html), include_str!("golden/export.html"));
        assert_eq!(bytes(Format::Sql), include_str!("golden/export.sql"));
        // A SQL export's table is its file's name, quoted unless plain.
        assert_eq!(table_for(Path::new("/tmp/orders.sql")), "orders");
        assert_eq!(table_for(Path::new("/tmp/Order Lines.sql")), "\"Order Lines\"");
        assert_eq!(table_for(Path::new("/tmp/.sql")), "\".sql\"");
        assert_eq!(Format::of_extension("XLSX"), Some(Format::Xlsx));
        assert_eq!(Format::of_extension("markdown"), Some(Format::Markdown));
        assert_eq!(Format::of_extension("txt"), None);
    }

    #[test]
    fn an_excel_workbook_is_a_zip_of_its_parts_with_typed_cells() {
        use std::io::Read;
        let xlsx = bytes_of(Format::Xlsx);
        let mut archive = zip::ZipArchive::new(io::Cursor::new(xlsx)).unwrap();
        let names: Vec<String> = (0..archive.len()).map(|i| archive.by_index(i).unwrap().name().unwrap().into_owned()).collect();
        for part in ["[Content_Types].xml", "_rels/.rels", "xl/workbook.xml", "xl/_rels/workbook.xml.rels", "xl/styles.xml", "xl/worksheets/sheet1.xml"] {
            assert!(names.iter().any(|n| n == part), "{part} in {names:?}");
        }
        let mut sheet = String::new();
        archive.by_name("xl/worksheets/sheet1.xml").unwrap().read_to_string(&mut sheet).unwrap();
        assert!(sheet.contains(r#"<c t="inlineStr" s="1"><is><t xml:space="preserve">name, &quot;nick&quot;</t></is></c>"#), "{sheet}");
        assert!(sheet.contains("<c><v>-3</v></c>") && sheet.contains("<c><v>2.5</v></c>") && sheet.contains("<c/>"), "{sheet}");
        // NaN has no number: it is its text. The tab and line break stay, inside the cell.
        assert!(sheet.contains(r#"<t xml:space="preserve">NaN</t>"#) && sheet.contains("line\nbreak &quot;q&quot;\tt"), "{sheet}");
        assert!(sheet.ends_with("</row></sheetData></worksheet>"), "{sheet}");
        // Text XML cannot hold is dropped, and a long text is cut to what a cell takes.
        let mut writer = Writer::new(Vec::new(), Format::Xlsx, &["a".to_owned()], "t").unwrap();
        writer.row(&[Value::Text(format!("x\u{1}y{}", "z".repeat(XLSX_TEXT)))]).unwrap();
        let mut archive = zip::ZipArchive::new(io::Cursor::new(writer.finish().unwrap().1)).unwrap();
        let mut sheet = String::new();
        archive.by_name("xl/worksheets/sheet1.xml").unwrap().read_to_string(&mut sheet).unwrap();
        assert!(sheet.contains(&format!(">xy{}<", "z".repeat(XLSX_TEXT - 2))), "the control character is gone and the text cut");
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
