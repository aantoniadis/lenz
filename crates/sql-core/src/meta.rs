//! One table's or view's description, read from the database's own catalog on the connection's thread through
//! [`crate::db::Db::read`]: its columns with their types, nullability, defaults and primary key, its foreign keys, its
//! indexes, its other constraints and its DDL. Object Details shows it; editing a result, following a foreign key and
//! Generate SQL use it.
//!
//! The same five queries per kind, each row as text: columns (name, type, not null `1`/`0`, default, primary-key
//! position or empty), foreign keys (id, position, referenced table, column, referenced column), indexes (name,
//! unique `1`/`0`, origin, columns or definition), the object (its stored DDL or a view's definition, and `table` or
//! `view`), and constraints (name, definition).
use crate::connections::Kind;

/// A table named as a statement's FROM names it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TableRef {
    /// Its name as SQL, quoted as written: what statements generated for it say.
    pub sql: String,
    /// Its parts unquoted, schema first when given.
    pub parts: Vec<String>,
}

impl TableRef {
    /// The table's own name, without its schema.
    pub fn name(&self) -> &str { self.parts.last().map_or("", String::as_str) }

    /// The table named `name` in a connection's catalog of `kind`, as the Database panel lists it.
    pub fn of_catalog(kind: Kind, name: &str) -> Option<TableRef> {
        let sql = match kind {
            // Server names come from quote_ident: SQL already.
            Kind::Postgresql | Kind::Redshift => name.to_owned(),
            // DuckDB's are `schema.table`, its main schema left out.
            Kind::Duckdb => match name.split_once('.') {
                Some((schema, table)) => format!("{}.{}", quote(schema), quote(table)),
                None => quote(name),
            },
            Kind::Sqlite => quote(name),
        };
        crate::table::source_of(&format!("SELECT * FROM {sql}"), kind).map(|s| s.table)
    }
}

/// A column of a described table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnInfo {
    pub name: String,
    pub data_type: String,
    pub not_null: bool,
    pub default: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignKey {
    pub name: String,
    pub columns: Vec<String>,
    /// The referenced table, as SQL.
    pub table: String,
    pub references: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Index {
    pub name: String,
    pub unique: bool,
    /// Its columns, or its whole definition where the database gives one.
    pub definition: String,
}

/// What [`queries`] read about one table or view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableInfo {
    pub table: Option<TableRef>,
    pub columns: Vec<ColumnInfo>,
    /// The primary key's columns, in key order: none for a view or a table without one.
    pub primary_key: Vec<String>,
    pub foreign_keys: Vec<ForeignKey>,
    pub indexes: Vec<Index>,
    /// Other constraints by name and definition (checks, uniques).
    pub constraints: Vec<(String, String)>,
    pub view: bool,
    /// The database's own DDL, or a view's definition; a server table's is put together by [`TableInfo::ddl`].
    pub stored: Option<String>,
}

/// SQL string literal.
pub fn literal(text: &str) -> String { format!("'{}'", text.replace('\'', "''")) }

/// An identifier, double-quoted.
pub fn quote(name: &str) -> String { format!("\"{}\"", name.replace('"', "\"\"")) }

/// The five catalog queries describing `table` on a connection of `kind`.
pub fn queries(kind: Kind, table: &TableRef) -> Vec<String> {
    match kind {
        Kind::Sqlite => {
            let t = literal(table.name());
            vec![
                format!("SELECT name, type, \"notnull\", dflt_value, CASE WHEN pk > 0 THEN pk END FROM pragma_table_info({t}) ORDER BY cid"),
                // A reference to the parent's primary key names no column: the key's column at that position.
                format!("SELECT f.id, f.seq, f.\"table\", f.\"from\", coalesce(f.\"to\", (SELECT p.name FROM pragma_table_info(f.\"table\") p WHERE p.pk = f.seq + 1)) \
                    FROM pragma_foreign_key_list({t}) f ORDER BY f.id, f.seq"),
                format!("SELECT il.name, il.\"unique\", il.origin, (SELECT group_concat(ii.name, ', ') FROM pragma_index_info(il.name) ii) \
                    FROM pragma_index_list({t}) il ORDER BY il.name"),
                format!("SELECT sql, type FROM sqlite_schema WHERE name = {t} AND type IN ('table', 'view')"),
                "SELECT NULL, NULL WHERE 0".to_owned(),
            ]
        }
        Kind::Postgresql | Kind::Redshift => {
            let rel = format!("{}::regclass", literal(&table.sql));
            vec![
                format!("SELECT a.attname, format_type(a.atttypid, a.atttypmod), CASE WHEN a.attnotnull THEN '1' ELSE '0' END, pg_get_expr(d.adbin, d.adrelid), \
                    (SELECT k.n - array_lower(i.indkey, 1) + 1 FROM pg_index i, generate_subscripts(i.indkey, 1) k(n) WHERE i.indrelid = a.attrelid AND i.indisprimary AND i.indkey[k.n] = a.attnum) \
                    FROM pg_attribute a LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
                    WHERE a.attrelid = {rel} AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum"),
                format!("SELECT c.conname, k.n, c.confrelid::regclass::text, \
                    (SELECT attname FROM pg_attribute WHERE attrelid = c.conrelid AND attnum = c.conkey[k.n]), \
                    (SELECT attname FROM pg_attribute WHERE attrelid = c.confrelid AND attnum = c.confkey[k.n]) \
                    FROM pg_constraint c, generate_subscripts(c.conkey, 1) k(n) WHERE c.conrelid = {rel} AND c.contype = 'f' ORDER BY c.conname, k.n"),
                format!("SELECT i.relname, CASE WHEN x.indisunique THEN '1' ELSE '0' END, CASE WHEN x.indisprimary THEN 'pk' ELSE 'c' END, pg_get_indexdef(x.indexrelid) \
                    FROM pg_index x JOIN pg_class i ON i.oid = x.indexrelid WHERE x.indrelid = {rel} ORDER BY i.relname"),
                format!("SELECT CASE WHEN c.relkind IN ('v', 'm') THEN pg_get_viewdef(c.oid, true) END, CASE WHEN c.relkind IN ('v', 'm') THEN 'view' ELSE 'table' END \
                    FROM pg_class c WHERE c.oid = {rel}"),
                format!("SELECT conname, pg_get_constraintdef(oid) FROM pg_constraint WHERE conrelid = {rel} AND contype IN ('p', 'u', 'c', 'x') ORDER BY contype, conname"),
            ]
        }
        Kind::Duckdb => {
            let (schema, name) = match table.parts.as_slice() { [schema, name] => (literal(schema), literal(name)), _ => (literal("main"), literal(table.name())) };
            let at = format!("schema_name = {schema} AND table_name = {name}");
            vec![
                format!("SELECT column_name, data_type, CASE WHEN is_nullable THEN '0' ELSE '1' END, column_default, \
                    list_position((SELECT constraint_column_names FROM duckdb_constraints() WHERE {at} AND constraint_type = 'PRIMARY KEY' LIMIT 1), column_name) \
                    FROM duckdb_columns() WHERE {at} ORDER BY column_index"),
                format!("SELECT constraint_index, unnest(range(1, len(constraint_column_names) + 1)), referenced_table, unnest(constraint_column_names), \
                    unnest(referenced_column_names) FROM duckdb_constraints() WHERE {at} AND constraint_type = 'FOREIGN KEY' ORDER BY constraint_index"),
                format!("SELECT index_name, CASE WHEN is_unique THEN '1' ELSE '0' END, 'c', sql FROM duckdb_indexes() WHERE {at} ORDER BY index_name"),
                format!("SELECT sql, 'table' FROM duckdb_tables() WHERE {at} UNION ALL SELECT sql, 'view' FROM duckdb_views() WHERE schema_name = {schema} AND view_name = {name}"),
                format!("SELECT constraint_name, constraint_text FROM duckdb_constraints() WHERE {at} AND constraint_type IN ('UNIQUE', 'CHECK')"),
            ]
        }
    }
}

/// [`queries`]' rows as a description of `table`; `None` when the database knows no such table.
pub fn parse(table: &TableRef, tables: &[crate::db::Table]) -> Option<TableInfo> {
    let rows = |i: usize| tables.get(i).map_or(&[][..], Vec::as_slice);
    let text = |row: &[Option<String>], i: usize| row.get(i).cloned().flatten().unwrap_or_default();
    if rows(0).is_empty() { return None; }
    let mut info = TableInfo { table: Some(table.clone()), ..TableInfo::default() };
    let mut key: Vec<(u32, String)> = Vec::new();
    for row in rows(0) {
        let name = text(row, 0);
        if let Some(at) = row.get(4).cloned().flatten().and_then(|n| n.trim().parse::<u32>().ok()).filter(|n| *n > 0) { key.push((at, name.clone())); }
        info.columns.push(ColumnInfo { name, data_type: text(row, 1), not_null: text(row, 2) == "1", default: row.get(3).cloned().flatten() });
    }
    key.sort();
    info.primary_key = key.into_iter().map(|(_, name)| name).collect();
    for row in rows(1) {
        let (id, column, target, reference) = (text(row, 0), text(row, 3), text(row, 2), text(row, 4));
        match info.foreign_keys.last_mut() {
            Some(fk) if fk.name == id => { fk.columns.push(column); fk.references.push(reference); }
            _ => info.foreign_keys.push(ForeignKey { name: id, columns: vec![column], table: target, references: vec![reference] }),
        }
    }
    info.indexes = rows(2).iter().map(|row| Index { name: text(row, 0), unique: text(row, 1) == "1", definition: text(row, 3) }).collect();
    if let Some(row) = rows(3).first() {
        info.stored = row.first().cloned().flatten().filter(|s| !s.trim().is_empty());
        info.view = text(row, 1).eq_ignore_ascii_case("view");
    }
    info.constraints = rows(4).iter().map(|row| (text(row, 0), text(row, 1))).collect();
    // SQLite names a foreign key by number: a name of its columns reads better.
    for fk in &mut info.foreign_keys {
        if fk.name.chars().all(|c| c.is_ascii_digit()) { fk.name = format!("fk_{}", fk.columns.join("_")); }
    }
    Some(info)
}

impl TableInfo {
    /// The table's DDL: as the database stored it, or put together from its columns and constraints.
    pub fn ddl(&self) -> String {
        let name = self.table.as_ref().map_or_else(String::new, |t| t.sql.clone());
        if let Some(stored) = &self.stored {
            let stored = stored.trim().trim_end_matches(';');
            // PostgreSQL gives a view's query alone.
            return if self.view && !stored.to_ascii_uppercase().starts_with("CREATE") { format!("CREATE VIEW {name} AS\n{stored};") } else { format!("{stored};") };
        }
        let mut lines: Vec<String> = self.columns.iter().map(|c| {
            let default = c.default.as_ref().map_or(String::new(), |d| format!(" DEFAULT {d}"));
            format!("    {} {}{}{default}", quote(&c.name), c.data_type, if c.not_null { " NOT NULL" } else { "" })
        }).collect();
        lines.extend(self.constraints.iter().map(|(n, d)| format!("    CONSTRAINT {} {d}", quote(n))));
        lines.extend(self.foreign_keys.iter().map(|fk| format!("    CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})", quote(&fk.name),
            fk.columns.iter().map(|c| quote(c)).collect::<Vec<_>>().join(", "), fk.table, fk.references.iter().map(|c| quote(c)).collect::<Vec<_>>().join(", "))));
        let mut ddl = format!("CREATE TABLE {name} (\n{}\n);", lines.join(",\n"));
        for index in self.indexes.iter().filter(|i| i.definition.to_ascii_uppercase().starts_with("CREATE")) {
            // The key's own index comes with its constraint.
            if self.constraints.iter().any(|(n, _)| *n == index.name) { continue; }
            ddl.push_str(&format!("\n{};", index.definition.trim_end_matches(';')));
        }
        ddl
    }

    /// Object Details' pages: the columns; the keys, indexes and constraints; the DDL.
    pub fn pages(&self) -> Vec<(String, String, crate::highlight::Lang)> {
        let key = |name: &str| self.primary_key.iter().position(|k| k == name).map_or(String::new(), |i| format!("PK {}", i + 1));
        let fk = |name: &str| self.foreign_keys.iter().find(|f| f.columns.iter().any(|c| c == name)).map_or(String::new(), |f| format!("→ {}", f.table));
        let columns: Vec<Vec<String>> = self.columns.iter().map(|c| vec![c.name.clone(), c.data_type.clone(), if c.not_null { "NOT NULL".into() } else { String::new() },
            c.default.clone().unwrap_or_default(), key(&c.name), fk(&c.name)]).collect();
        let mut first = String::new();
        section(&mut first, &format!("{} columns", self.columns.len()), &["Name", "Type", "Null", "Default", "Key", "References"], &columns);
        let mut keys = String::new();
        let pk = if self.primary_key.is_empty() { "none".to_owned() } else { self.primary_key.join(", ") };
        keys.push_str(&format!("Primary key: {pk}\n\n"));
        let rows: Vec<Vec<String>> = self.foreign_keys.iter().map(|f| vec![f.name.clone(), f.columns.join(", "), format!("{} ({})", f.table, f.references.join(", "))]).collect();
        if rows.is_empty() { keys.push_str("No foreign keys\n\n"); } else { section(&mut keys, "Foreign keys", &["Name", "Columns", "References"], &rows); }
        let rows: Vec<Vec<String>> = self.indexes.iter().map(|i| vec![i.name.clone(), if i.unique { "unique".into() } else { String::new() }, i.definition.clone()]).collect();
        if rows.is_empty() { keys.push_str("No indexes\n\n"); } else { section(&mut keys, "Indexes", &["Name", "Unique", "Definition"], &rows); }
        let rows: Vec<Vec<String>> = self.constraints.iter().map(|(n, d)| vec![n.clone(), d.clone()]).collect();
        if !rows.is_empty() { section(&mut keys, "Constraints", &["Name", "Definition"], &rows); }
        use crate::highlight::Lang;
        vec![("Columns".into(), first.trim_end().to_owned(), Lang::Plain), ("Keys and Indexes".into(), keys.trim_end().to_owned(), Lang::Plain),
            ("DDL".into(), self.ddl(), Lang::Sql)]
    }

    /// Object Details' text: the columns, keys, indexes and constraints as aligned tables, then the DDL.
    pub fn details(&self) -> String {
        let mut out = String::new();
        let kind = if self.view { "View" } else { "Table" };
        out.push_str(&format!("{kind} {}\n\n", self.table.as_ref().map_or("", |t| t.sql.as_str())));
        let key = |name: &str| self.primary_key.iter().position(|k| k == name).map_or(String::new(), |i| format!("PK {}", i + 1));
        let fk = |name: &str| self.foreign_keys.iter().find(|f| f.columns.iter().any(|c| c == name))
            .map_or(String::new(), |f| format!("→ {}", f.table));
        let columns: Vec<Vec<String>> = self.columns.iter().map(|c| vec![c.name.clone(), c.data_type.clone(), if c.not_null { "NOT NULL".into() } else { String::new() },
            c.default.clone().unwrap_or_default(), key(&c.name), fk(&c.name)]).collect();
        section(&mut out, "Columns", &["Name", "Type", "Null", "Default", "Key", "References"], &columns);
        if !self.foreign_keys.is_empty() {
            let rows: Vec<Vec<String>> = self.foreign_keys.iter().map(|f| vec![f.name.clone(), f.columns.join(", "), format!("{} ({})", f.table, f.references.join(", "))]).collect();
            section(&mut out, "Foreign keys", &["Name", "Columns", "References"], &rows);
        }
        if !self.indexes.is_empty() {
            let rows: Vec<Vec<String>> = self.indexes.iter().map(|i| vec![i.name.clone(), if i.unique { "unique".into() } else { String::new() }, i.definition.clone()]).collect();
            section(&mut out, "Indexes", &["Name", "Unique", "Definition"], &rows);
        }
        if !self.constraints.is_empty() {
            let rows: Vec<Vec<String>> = self.constraints.iter().map(|(n, d)| vec![n.clone(), d.clone()]).collect();
            section(&mut out, "Constraints", &["Name", "Definition"], &rows);
        }
        out.push_str("DDL\n\n");
        out.push_str(&self.ddl());
        out.push('\n');
        out
    }
}

/// A titled table of text, its columns padded to their widest value.
fn section(out: &mut String, title: &str, head: &[&str], rows: &[Vec<String>]) {
    let width = |i: usize| rows.iter().map(|r| r.get(i).map_or(0, |v| v.chars().count())).max().unwrap_or(0).max(head[i].chars().count());
    let widths: Vec<usize> = (0..head.len()).map(width).collect();
    let line = |cells: Vec<&str>| cells.iter().enumerate().map(|(i, c)| format!("{c:<w$}", w = widths[i])).collect::<Vec<_>>().join("  ").trim_end().to_owned();
    out.push_str(&format!("{title}\n\n"));
    out.push_str(&line(head.to_vec()));
    out.push('\n');
    out.push_str(&line(widths.iter().map(|w| "─".repeat(*w)).collect::<Vec<_>>().iter().map(String::as_str).collect()));
    out.push('\n');
    for row in rows { out.push_str(&line(row.iter().map(String::as_str).collect())); out.push('\n'); }
    out.push('\n');
}

/// The query plan of `sql` as text: SQLite's EXPLAIN QUERY PLAN rows as an indented tree, the servers' and DuckDB's
/// own text as it comes.
pub fn explain_query(kind: Kind, sql: &str) -> String {
    let sql = sql.trim().trim_end_matches(';');
    match kind { Kind::Sqlite => format!("EXPLAIN QUERY PLAN {sql}"), _ => format!("EXPLAIN {sql}") }
}

/// What asks for `sql`'s plan in the form Lenz SQL reads; `measured`: it runs, for real numbers.
pub fn plan_query(kind: Kind, sql: &str, measured: bool) -> String {
    let body = sql.trim().trim_end_matches(';');
    match (kind, measured) {
        (Kind::Postgresql, true) => format!("EXPLAIN (ANALYZE, BUFFERS, VERBOSE, FORMAT JSON) {body}"),
        (Kind::Postgresql, false) => format!("EXPLAIN (VERBOSE, FORMAT JSON) {body}"),
        (Kind::Duckdb, true) => format!("EXPLAIN (ANALYZE, FORMAT JSON) {body}"),
        (Kind::Duckdb, false) => format!("EXPLAIN (FORMAT JSON) {body}"),
        (Kind::Sqlite | Kind::Redshift, _) => explain_query(kind, sql),
    }
}

/// [`plan_query`]'s rows as [`crate::plan::read`] takes them.
pub(crate) fn plan_answer(kind: Kind, rows: &crate::db::Table) -> String {
    match kind {
        Kind::Sqlite => serde_json::to_string(rows).unwrap_or_default(),
        // A setting may have it tell of the logical plans as well: the last is what is carried out.
        Kind::Duckdb => {
            let text = plan(kind, rows);
            serde_json::Deserializer::from_str(&text).into_iter::<serde_json::Value>().map_while(Result::ok).last().map_or(text, |json| json.to_string())
        }
        Kind::Postgresql | Kind::Redshift => plan(kind, rows),
    }
}

/// What reads the definitions of the views `sql` may name, those they read included; `None` when it names none.
pub(crate) fn views_query(kind: Kind, sql: &str, catalog: &code_core::sql_metadata::Catalog) -> Option<String> {
    let text = sql.to_lowercase();
    let named: std::collections::BTreeSet<String> = catalog.relations.iter().filter(|r| r.view).filter_map(|r| Some(r.name.rsplit('.').next()?.trim_matches('"').to_lowercase()))
        .filter(|n| !n.is_empty() && text.contains(n.as_str())).take(200).collect();
    if named.is_empty() { return None; }
    let list = named.iter().map(|n| format!("'{}'", n.replace('\'', "''"))).collect::<Vec<_>>().join(", ");
    Some(match kind {
        Kind::Sqlite => "SELECT name, sql FROM sqlite_master WHERE type = 'view' LIMIT 1000".into(),
        Kind::Duckdb => "SELECT schema_name || '.' || view_name, sql FROM duckdb_views() WHERE NOT internal LIMIT 1000".into(),
        Kind::Redshift => format!("SELECT schemaname || '.' || viewname, definition FROM pg_views WHERE lower(viewname) IN ({list}) LIMIT 1000"),
        Kind::Postgresql => format!("WITH RECURSIVE v(o) AS (SELECT c.oid FROM pg_catalog.pg_class c WHERE c.relkind = 'v' AND lower(c.relname) IN ({list}) \
            UNION SELECT c.oid FROM v JOIN pg_catalog.pg_rewrite r ON r.ev_class = v.o JOIN pg_catalog.pg_depend d ON d.classid = 'pg_catalog.pg_rewrite'::regclass AND d.objid = r.oid \
            AND d.refclassid = 'pg_catalog.pg_class'::regclass JOIN pg_catalog.pg_class c ON c.oid = d.refobjid AND c.relkind = 'v') \
            SELECT quote_ident(n.nspname) || '.' || quote_ident(c.relname), pg_get_viewdef(c.oid) FROM v JOIN pg_catalog.pg_class c ON c.oid = v.o \
            JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace LIMIT 1000"),
    })
}

/// [`explain_query`]'s rows as the plan's text.
pub fn plan(kind: Kind, rows: &crate::db::Table) -> String {
    let text = |row: &Vec<Option<String>>, i: usize| row.get(i).cloned().flatten().unwrap_or_default();
    match kind {
        Kind::Sqlite => {
            // id, parent, notused, detail: each row under its parent.
            let nodes: Vec<(String, String, String)> = rows.iter().map(|r| (text(r, 0), text(r, 1), text(r, 3))).collect();
            let mut out = String::new();
            fn walk(nodes: &[(String, String, String)], parent: &str, depth: usize, out: &mut String) {
                for (id, _, detail) in nodes.iter().filter(|n| n.1 == parent) {
                    out.push_str(&format!("{}{}{detail}\n", "   ".repeat(depth.saturating_sub(1)), if depth > 0 { "└─ " } else { "" }));
                    walk(nodes, id, depth + 1, out);
                }
            }
            walk(&nodes, "0", 0, &mut out);
            if out.is_empty() { nodes.iter().map(|n| n.2.clone()).collect::<Vec<_>>().join("\n") } else { out.trim_end().to_owned() }
        }
        // DuckDB: (explain_key, explain_value); the servers: one line a row.
        Kind::Duckdb => rows.iter().map(|r| text(r, r.len().saturating_sub(1))).collect::<Vec<_>>().join("\n"),
        Kind::Postgresql | Kind::Redshift => rows.iter().map(|r| text(r, 0)).collect::<Vec<_>>().join("\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(conn: &rusqlite::Connection, queries: &[String]) -> Vec<crate::db::Table> {
        queries.iter().map(|q| {
            let mut s = conn.prepare(q).unwrap();
            let n = s.column_count();
            s.query_map([], |r| Ok((0..n).map(|i| r.get_ref(i).ok().and_then(|v| match v {
                rusqlite::types::ValueRef::Null => None,
                rusqlite::types::ValueRef::Integer(i) => Some(i.to_string()),
                rusqlite::types::ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
                other => Some(format!("{other:?}")),
            })).collect())).unwrap().collect::<Result<_, _>>().unwrap()
        }).collect()
    }

    #[test]
    fn a_sqlite_table_reads_its_key_references_indexes_and_ddl() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("create table c(id integer primary key, name text not null default 'x');
            create table o(a int, b int, c_id int references c, total real, primary key (b, a)); create index o_total on o(total);
            create view v as select * from o;").unwrap();
        let table = TableRef::of_catalog(Kind::Sqlite, "o").unwrap();
        assert_eq!(table, TableRef { sql: "\"o\"".into(), parts: vec!["o".into()] });
        let info = parse(&table, &read(&conn, &queries(Kind::Sqlite, &table))).unwrap();
        assert_eq!(info.primary_key, ["b", "a"], "in key order");
        assert_eq!(info.foreign_keys, [ForeignKey { name: "fk_c_id".into(), columns: vec!["c_id".into()], table: "c".into(), references: vec!["id".into()] }],
            "a reference to the parent's key names its column");
        assert!(info.indexes.iter().any(|i| i.name == "o_total" && i.definition == "total" && !i.unique));
        assert!(info.ddl().starts_with("CREATE TABLE o(a int"), "{}", info.ddl());
        let details = info.details();
        let line = details.lines().find(|l| l.starts_with("c_id")).unwrap();
        assert!(line.contains("INT") && line.contains("→ c") && details.contains("PK 1"), "{details}");
        let view = TableRef::of_catalog(Kind::Sqlite, "v").unwrap();
        assert!(parse(&view, &read(&conn, &queries(Kind::Sqlite, &view))).unwrap().view);
        let missing = TableRef::of_catalog(Kind::Sqlite, "nothing").unwrap();
        assert_eq!(parse(&missing, &read(&conn, &queries(Kind::Sqlite, &missing))), None);
    }

    #[test]
    fn a_server_tables_ddl_is_put_together_from_its_parts() {
        let info = TableInfo {
            table: Some(TableRef { sql: "public.o".into(), parts: vec!["public".into(), "o".into()] }),
            columns: vec![ColumnInfo { name: "id".into(), data_type: "integer".into(), not_null: true, default: None }],
            primary_key: vec!["id".into()],
            constraints: vec![("o_pkey".into(), "PRIMARY KEY (id)".into())],
            indexes: vec![Index { name: "o_pkey".into(), unique: true, definition: "CREATE UNIQUE INDEX o_pkey ON public.o USING btree (id)".into() },
                Index { name: "o_x".into(), unique: false, definition: "CREATE INDEX o_x ON public.o USING btree (id)".into() }],
            ..TableInfo::default()
        };
        assert_eq!(info.ddl(), "CREATE TABLE public.o (\n    \"id\" integer NOT NULL,\n    CONSTRAINT \"o_pkey\" PRIMARY KEY (id)\n);\nCREATE INDEX o_x ON public.o USING btree (id);");
        let view = TableInfo { view: true, stored: Some(" SELECT 1;".into()), ..info };
        assert_eq!(view.ddl(), "CREATE VIEW public.o AS\nSELECT 1;");
    }

    #[test]
    fn sqlites_plan_rows_become_a_tree() {
        let rows = vec![
            vec![Some("2".into()), Some("0".into()), None, Some("SCAN o".into())],
            vec![Some("5".into()), Some("0".into()), None, Some("SEARCH c USING INTEGER PRIMARY KEY (rowid=?)".into())],
            vec![Some("9".into()), Some("5".into()), None, Some("LIST SUBQUERY 1".into())],
        ];
        assert_eq!(plan(Kind::Sqlite, &rows), "SCAN o\nSEARCH c USING INTEGER PRIMARY KEY (rowid=?)\n└─ LIST SUBQUERY 1");
    }
}
