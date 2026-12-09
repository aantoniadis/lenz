//! Results that edit their table: which statements read one table's columns as they are, how a result's columns map
//! to the table's, the edits staged on its rows, and the statements that apply them by the table's primary key. Also
//! the SELECT a table view opens with, and the statements Generate SQL writes.
use std::{collections::{BTreeMap, BTreeSet}, sync::Arc};

use sqlparser::ast::{Expr, GroupByExpr, ObjectNamePart, SelectItem, SetExpr, Statement as Ast, TableFactor};

use crate::{
    connections::Kind,
    export,
    meta::{TableInfo, TableRef, quote},
    result::{Column, Value},
};

/// What a projection item reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// `*`: every column of the table, in its order.
    All,
    /// One column of the table, by its name as written.
    Column(String),
    /// Anything else: an expression, a literal.
    Other,
}

/// A statement that reads one table: the table and what each projection item reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub table: TableRef,
    pub items: Vec<Item>,
}

/// The table `sql` reads its rows from as they are, if it is a plain `SELECT … FROM table`: one statement, one table
/// without joins, no DISTINCT, GROUP BY, HAVING, set operation or WITH. WHERE, ORDER BY and LIMIT may narrow it.
pub fn source_of(sql: &str, kind: Kind) -> Option<Source> {
    let mut statements = sqlparser::parser::Parser::parse_sql(crate::split::dialect(kind), sql).ok()?;
    let Some(Ast::Query(query)) = statements.pop().filter(|_| statements.is_empty()) else { return None };
    if query.with.is_some() { return None; }
    let SetExpr::Select(select) = query.body.as_ref() else { return None };
    let grouped = match &select.group_by { GroupByExpr::All(_) => true, GroupByExpr::Expressions(e, _) => !e.is_empty() };
    if select.distinct.is_some() || grouped || select.having.is_some() || select.from.len() != 1 || select.top.is_some() || select.into.is_some() { return None; }
    let from = &select.from[0];
    if !from.joins.is_empty() { return None; }
    let TableFactor::Table { name, alias, args: None, .. } = &from.relation else { return None };
    let parts: Vec<String> = name.0.iter().map(|p| match p { ObjectNamePart::Identifier(i) => Some(i.value.clone()), _ => None }).collect::<Option<_>>()?;
    let alias = alias.as_ref().map(|a| a.name.value.clone());
    let own = |qualifier: &[sqlparser::ast::Ident]| match (qualifier.last(), &alias) {
        (Some(q), Some(a)) => q.value == *a,
        (Some(q), None) => parts.last().is_some_and(|p| p.eq_ignore_ascii_case(&q.value)),
        (None, _) => true,
    };
    let column = |expr: &Expr| match expr {
        Expr::Identifier(i) => Item::Column(i.value.clone()),
        Expr::CompoundIdentifier(ids) if own(&ids[..ids.len() - 1]) => Item::Column(ids[ids.len() - 1].value.clone()),
        _ => Item::Other,
    };
    let items = select.projection.iter().map(|item| match item {
        SelectItem::Wildcard(_) => Item::All,
        SelectItem::QualifiedWildcard(sqlparser::ast::SelectItemQualifiedWildcardKind::ObjectName(n), _)
            if own(&n.0.iter().filter_map(|p| p.as_ident().cloned()).collect::<Vec<_>>()) => Item::All,
        SelectItem::UnnamedExpr(e) | SelectItem::ExprWithAlias { expr: e, .. } => column(e),
        _ => Item::Other,
    }).collect();
    Some(Source { table: TableRef { sql: name.to_string(), parts }, items })
}

/// Why a result does not edit its table.
pub const NO_SOURCE: &str = "Only a SELECT of one table's columns, without joins, grouping or DISTINCT, edits its rows";
pub const NO_KEY: &str = "The table has no primary key: its rows cannot be told apart";
pub const KEY_NOT_SHOWN: &str = "The result leaves out a column of the table's primary key";
pub const A_VIEW: &str = "A view's rows are not edited here";
pub const NOT_A_COLUMN: &str = "This column is computed, not one of the table's";
pub const BLOB: &str = "Binary values are not edited here";

/// A result read from one described table: which of the table's columns each result column is, and its key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Editable {
    pub info: Arc<TableInfo>,
    /// Per result column, the table's column (by its index in [`TableInfo::columns`]), if it is one.
    pub columns: Vec<Option<usize>>,
    /// The result columns holding the primary key, in key order; or why the rows cannot be edited.
    pub key: Result<Vec<usize>, &'static str>,
}

impl Editable {
    /// `source`'s result with `columns` against the table as `info` describes it; `None` when they do not line up.
    pub fn new(source: &Source, info: Arc<TableInfo>, columns: &[Column]) -> Option<Self> {
        let find = |name: &str| info.columns.iter().position(|c| c.name == name).or_else(|| info.columns.iter().position(|c| c.name.eq_ignore_ascii_case(name)));
        let mut mapped = Vec::new();
        for item in &source.items {
            match item {
                Item::All => mapped.extend((0..info.columns.len()).map(Some)),
                Item::Column(name) => mapped.push(Some(find(name)?)),
                Item::Other => mapped.push(None),
            }
        }
        if mapped.len() != columns.len() { return None; }
        let key = if info.view { Err(A_VIEW) } else if info.primary_key.is_empty() { Err(NO_KEY) } else {
            info.primary_key.iter().map(|k| {
                let at = info.columns.iter().position(|c| &c.name == k)?;
                mapped.iter().position(|m| *m == Some(at))
            }).collect::<Option<Vec<_>>>().ok_or(KEY_NOT_SHOWN)
        };
        Some(Self { info, columns: mapped, key })
    }

    /// The table's column name of result column `column`.
    pub fn column_name(&self, column: usize) -> Option<&str> {
        self.columns.get(column).copied().flatten().and_then(|c| self.info.columns.get(c)).map(|c| c.name.as_str())
    }

    /// Whether result column `column` takes edits, else why not.
    pub fn column_ready(&self, column: usize) -> Result<(), &'static str> {
        self.key.as_ref().map_err(|e| *e)?;
        let at = self.columns.get(column).copied().flatten().ok_or(NOT_A_COLUMN)?;
        let ty = self.info.columns.get(at).map_or("", |c| c.data_type.as_str()).to_ascii_lowercase();
        if ty.contains("blob") || ty == "bytea" { return Err(BLOB); }
        Ok(())
    }

    fn table(&self) -> &str { self.info.table.as_ref().map_or("", |t| t.sql.as_str()) }

    /// `row`'s key as a WHERE condition: `IS NULL` for a NULL part.
    fn key_condition(&self, row: &[Value]) -> Option<String> {
        let key = self.key.as_ref().ok()?;
        Some(key.iter().map(|&c| {
            let name = quote(self.column_name(c).unwrap_or_default());
            match row.get(c) { Some(Value::Null) | None => format!("{name} IS NULL"), Some(v) => format!("{name} = {}", export::literal(v)) }
        }).collect::<Vec<_>>().join(" AND "))
    }

    /// The UPDATE setting `changes` (result column, new value) on the row whose values were `row`.
    pub fn update(&self, row: &[Value], changes: &[(usize, Value)]) -> Option<String> {
        let set = changes.iter().map(|(c, v)| Some(format!("{} = {}", quote(self.column_name(*c)?), export::literal(v)))).collect::<Option<Vec<_>>>()?;
        Some(format!("UPDATE {} SET {} WHERE {}", self.table(), set.join(", "), self.key_condition(row)?))
    }

    /// The DELETE of the row whose values were `row`.
    pub fn delete(&self, row: &[Value]) -> Option<String> { Some(format!("DELETE FROM {} WHERE {}", self.table(), self.key_condition(row)?)) }

    /// The INSERT of a new row: its values by result column, NULL ones left to the table's defaults.
    pub fn insert(&self, values: &[(usize, Value)]) -> Option<String> {
        let set: Vec<(String, String)> = values.iter().filter(|(_, v)| *v != Value::Null)
            .filter_map(|(c, v)| Some((quote(self.column_name(*c)?), export::literal(v)))).collect();
        if set.is_empty() { return Some(format!("INSERT INTO {} DEFAULT VALUES", self.table())); }
        let (names, values): (Vec<String>, Vec<String>) = set.into_iter().unzip();
        Some(format!("INSERT INTO {} ({}) VALUES ({})", self.table(), names.join(", "), values.join(", ")))
    }

    /// The SELECT of the rows result column `column`'s foreign key references from `row`, and the referenced table.
    pub fn reference(&self, column: usize, row: &[Value]) -> Option<(String, String)> {
        let name = self.column_name(column)?;
        let fk = self.info.foreign_keys.iter().find(|f| f.columns.iter().any(|c| c == name))?;
        let conditions = fk.columns.iter().zip(&fk.references).map(|(from, to)| {
            let at = self.columns.iter().position(|m| m.and_then(|m| self.info.columns.get(m)).is_some_and(|c| &c.name == from))?;
            Some(match row.get(at)? { Value::Null => format!("{} IS NULL", quote(to)), v => format!("{} = {}", quote(to), export::literal(v)) })
        }).collect::<Option<Vec<_>>>()?;
        Some((fk.table.clone(), format!("SELECT * FROM {} WHERE {}", fk.table, conditions.join(" AND "))))
    }
}

/// A result's edits, staged until Apply: new values by fetched row and column, rows to delete, and the cell being typed
/// in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edits {
    pub cells: BTreeMap<(usize, usize), Value>,
    pub deleted: BTreeSet<usize>,
    /// New rows, a value per result column (NULL: the table's default), after the fetched rows: row index
    /// `rows.len() + i` is `added[i]`.
    pub added: Vec<Vec<Value>>,
    /// The cell being typed in: its row (fetched, or added past them) and column, and its text.
    pub typing: Option<(usize, usize, String)>,
}

impl Edits {
    pub fn is_empty(&self) -> bool { self.cells.is_empty() && self.deleted.is_empty() && self.added.is_empty() }
    /// The rows Apply changes: rows with new values (not deleted ones), rows deleted and rows added.
    pub fn count(&self) -> usize {
        self.cells.keys().map(|(r, _)| *r).filter(|r| !self.deleted.contains(r)).collect::<BTreeSet<_>>().len() + self.deleted.len() + self.added.len()
    }
}

/// How a staged cell shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    None,
    /// A new value waits to be applied.
    Edited,
    /// Its row will be deleted.
    Deleted,
    /// Its row will be inserted.
    Added,
}

/// What a result column is to its table, for the grid's header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Role {
    /// Part of the primary key, at this position (from 1).
    Key(usize),
    /// A foreign key's column, referencing this table.
    Reference(String),
    /// One of the table's columns.
    Column,
    /// Not one of the table's columns: computed by the statement.
    Computed,
}

/// Text typed for a column whose fetched value was `like`: the same kind of value when it reads as one, else text.
pub fn typed(text: &str, like: &Value) -> Value {
    match like {
        Value::Integer(_) => text.trim().parse().map_or_else(|_| Value::Text(text.to_owned()), Value::Integer),
        Value::Real(_) => text.trim().parse().map_or_else(|_| Value::Text(text.to_owned()), Value::Real),
        // An exact number stays exact: its digits as typed.
        Value::Decimal(_) if text.trim().parse::<f64>().is_ok_and(f64::is_finite) => Value::Decimal(text.trim().to_owned()),
        Value::Boolean(_) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "t" | "1" | "yes" => Value::Boolean(true),
            "false" | "f" | "0" | "no" => Value::Boolean(false),
            _ => Value::Text(text.to_owned()),
        },
        _ => Value::Text(text.to_owned()),
    }
}

/// The SELECT a table view opens with: every column, optionally narrowed and ordered.
pub fn select(table: &str, filter: Option<&str>, order: Option<(&str, bool)>) -> String {
    let mut sql = format!("SELECT * FROM {table}");
    if let Some(filter) = filter { sql.push_str(&format!(" WHERE {filter}")); }
    if let Some((column, ascending)) = order { sql.push_str(&format!(" ORDER BY {}{}", quote(column), if ascending { "" } else { " DESC" })); }
    sql.push(';');
    sql
}

/// `sql` with its ORDER BY set to `column` (`None`: removed), if it is a table view's plain SELECT.
pub fn reorder(sql: &str, kind: Kind, order: Option<(&str, bool)>) -> Option<String> {
    let mut statements = sqlparser::parser::Parser::parse_sql(crate::split::dialect(kind), sql).ok()?;
    let Some(Ast::Query(mut query)) = statements.pop().filter(|_| statements.is_empty()) else { return None };
    query.order_by = match order {
        None => None,
        Some((column, ascending)) => {
            let text = format!("SELECT 1 ORDER BY {}{}", quote(column), if ascending { "" } else { " DESC" });
            let Some(Ast::Query(q)) = sqlparser::parser::Parser::parse_sql(crate::split::dialect(kind), &text).ok()?.pop() else { return None };
            q.order_by
        }
    };
    Some(format!("{query};"))
}

/// What Generate SQL writes for a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generate {
    Select,
    Insert,
    Update,
    Delete,
    Ddl,
}

impl Generate {
    pub const ALL: [Generate; 5] = [Generate::Select, Generate::Insert, Generate::Update, Generate::Delete, Generate::Ddl];
    pub fn label(self) -> &'static str {
        match self { Generate::Select => "SELECT", Generate::Insert => "INSERT", Generate::Update => "UPDATE", Generate::Delete => "DELETE", Generate::Ddl => "DDL" }
    }

    /// The statement for the table `info` describes, its values as placeholders to fill in (`:column`).
    pub fn sql(self, info: &TableInfo) -> String {
        let table = info.table.as_ref().map_or("", |t| t.sql.as_str());
        let names: Vec<String> = info.columns.iter().map(|c| quote(&c.name)).collect();
        let key: Vec<&str> = if info.primary_key.is_empty() { info.columns.first().map(|c| c.name.as_str()).into_iter().collect() }
            else { info.primary_key.iter().map(String::as_str).collect() };
        let place = |name: &str| format!(":{}", placeholder(name));
        let condition = key.iter().map(|k| format!("{} = {}", quote(k), place(k))).collect::<Vec<_>>().join(" AND ");
        match self {
            Generate::Select => format!("SELECT {}\nFROM {table};\n", names.join(",\n       ")),
            Generate::Insert => format!("INSERT INTO {table} ({})\nVALUES ({});\n", names.join(", "),
                info.columns.iter().map(|c| place(&c.name)).collect::<Vec<_>>().join(", ")),
            Generate::Update => {
                let set: Vec<String> = info.columns.iter().filter(|c| !key.contains(&c.name.as_str())).map(|c| format!("{} = {}", quote(&c.name), place(&c.name))).collect();
                format!("UPDATE {table}\nSET {}\nWHERE {condition};\n", set.join(",\n    "))
            }
            Generate::Delete => format!("DELETE FROM {table}\nWHERE {condition};\n"),
            Generate::Ddl => format!("{}\n", info.ddl()),
        }
    }
}

/// A column's name as a placeholder's: letters, digits and underscores.
fn placeholder(name: &str) -> String {
    let p: String = name.chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if p.starts_with(|c: char| c.is_ascii_digit()) { format!("_{p}") } else { p }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::{ColumnInfo, ForeignKey};

    fn info() -> Arc<TableInfo> {
        let column = |name: &str, ty: &str| ColumnInfo { name: name.into(), data_type: ty.into(), not_null: false, default: None };
        Arc::new(TableInfo {
            table: Some(TableRef { sql: "o".into(), parts: vec!["o".into()] }),
            columns: vec![column("id", "integer"), column("c_id", "integer"), column("note", "text"), column("pic", "blob")],
            primary_key: vec!["id".into()],
            foreign_keys: vec![ForeignKey { name: "fk".into(), columns: vec!["c_id".into()], table: "c".into(), references: vec!["id".into()] }],
            ..TableInfo::default()
        })
    }

    fn cols(names: &[&str]) -> Vec<Column> { names.iter().map(|n| Column { name: (*n).into(), declared: None }).collect() }

    #[test]
    fn a_plain_select_of_one_table_is_its_source_and_others_are_not() {
        let s = source_of("select * from main.o where id > 1 order by id limit 5", Kind::Sqlite).unwrap();
        assert_eq!((s.table.sql.as_str(), s.table.parts.as_slice(), s.items.as_slice()), ("main.o", &["main".to_owned(), "o".to_owned()][..], &[Item::All][..]));
        let s = source_of("SELECT x.note AS n, id, id + 1, \"C_Id\" FROM o x", Kind::Postgresql).unwrap();
        assert_eq!(s.items, [Item::Column("note".into()), Item::Column("id".into()), Item::Other, Item::Column("C_Id".into())]);
        for sql in ["select * from a join b on true", "select distinct id from o", "select count(*) from o group by id", "with w as (select 1) select * from w",
            "select 1 union select 2", "select * from o; select 1", "update o set id = 1", "select * from generate_series(1, 3)"] {
            assert_eq!(source_of(sql, Kind::Postgresql), None, "{sql}");
        }
    }

    #[test]
    fn a_results_columns_map_to_the_tables_and_its_key_writes_the_statements() {
        let all = source_of("select * from o", Kind::Sqlite).unwrap();
        let e = Editable::new(&all, info(), &cols(&["id", "c_id", "note", "pic"])).unwrap();
        assert_eq!((e.columns.clone(), e.key.clone()), (vec![Some(0), Some(1), Some(2), Some(3)], Ok(vec![0])));
        let row = [Value::Integer(7), Value::Integer(2), Value::Text("it's".into()), Value::Null];
        assert_eq!(e.update(&row, &[(2, Value::Text("new 'one'".into())), (1, Value::Null)]).as_deref(),
            Some("UPDATE o SET \"note\" = 'new ''one''', \"c_id\" = NULL WHERE \"id\" = 7"));
        assert_eq!(e.delete(&row).as_deref(), Some("DELETE FROM o WHERE \"id\" = 7"));
        assert_eq!(e.insert(&[(0, Value::Null), (2, Value::Text("x".into()))]).as_deref(), Some("INSERT INTO o (\"note\") VALUES ('x')"));
        assert_eq!(e.column_ready(3), Err(BLOB));
        assert_eq!(e.reference(1, &row), Some(("c".into(), "SELECT * FROM c WHERE \"id\" = 2".into())));
        assert_eq!(e.reference(2, &row), None, "no foreign key");
        let narrow = source_of("select note, upper(note) from o", Kind::Sqlite).unwrap();
        let e = Editable::new(&narrow, info(), &cols(&["note", "upper"])).unwrap();
        assert_eq!(e.key, Err(KEY_NOT_SHOWN));
        assert_eq!(Editable::new(&narrow, info(), &cols(&["note"])), None, "the columns do not line up");
        let view = Arc::new(TableInfo { view: true, ..(*info()).clone() });
        assert_eq!(Editable::new(&all, view, &cols(&["id", "c_id", "note", "pic"])).unwrap().key, Err(A_VIEW));
    }

    #[test]
    fn typed_text_keeps_the_kind_of_value_it_replaces() {
        assert_eq!(typed(" 42 ", &Value::Integer(1)), Value::Integer(42));
        assert_eq!(typed("4.5", &Value::Null), Value::Text("4.5".into()));
        assert_eq!(typed("no", &Value::Boolean(true)), Value::Boolean(false));
        assert_eq!(typed("abc", &Value::Real(1.0)), Value::Text("abc".into()));
    }

    #[test]
    fn a_table_view_sorts_by_rewriting_its_order() {
        assert_eq!(select("\"o\"", None, None), "SELECT * FROM \"o\";");
        assert_eq!(reorder("SELECT * FROM \"o\" WHERE id > 1;", Kind::Sqlite, Some(("note", false))).as_deref(), Some("SELECT * FROM \"o\" WHERE id > 1 ORDER BY \"note\" DESC;"));
        assert_eq!(reorder("SELECT * FROM o ORDER BY id", Kind::Sqlite, None).as_deref(), Some("SELECT * FROM o;"));
    }

    #[test]
    fn generate_sql_writes_each_statement_with_placeholders() {
        let i = info();
        assert_eq!(Generate::Select.sql(&i), "SELECT \"id\",\n       \"c_id\",\n       \"note\",\n       \"pic\"\nFROM o;\n");
        assert_eq!(Generate::Update.sql(&i), "UPDATE o\nSET \"c_id\" = :c_id,\n    \"note\" = :note,\n    \"pic\" = :pic\nWHERE \"id\" = :id;\n");
        assert_eq!(Generate::Delete.sql(&i), "DELETE FROM o\nWHERE \"id\" = :id;\n");
        assert!(Generate::Insert.sql(&i).ends_with("VALUES (:id, :c_id, :note, :pic);\n"));
    }
}
