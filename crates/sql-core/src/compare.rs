//! Schema compare: each side's schema as normalized DDL, one file per object (tables with their columns and
//! constraints, views, indexes, sequences, functions) in a folder per kind, for Lenz Diff to compare two folders.
//! The same schema writes the same bytes, so an unchanged object shows no change.
use std::{io, path::{Path, PathBuf}};

use crate::{connections::{Kind, folder_name}, db::Table};

/// One object's DDL and where it goes: `folder/name.sql`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub folder: &'static str,
    pub name: String,
    pub ddl: String,
}

/// PostgreSQL's user schemas, by the namespace alias `n`.
const PG_SCHEMAS: &str = "n.nspname NOT IN ('pg_catalog', 'information_schema') AND n.nspname NOT LIKE 'pg\\_toast%' \
    AND n.nspname NOT LIKE 'pg\\_temp\\_%'";

/// Redshift's user schemas, by their name: what its `SVV_ALL_*` views list of this database only.
pub(crate) fn redshift_schemas(name: &str) -> String {
    format!("{name} NOT IN ('pg_catalog', 'information_schema', 'pg_internal', 'pg_automv') AND LEFT({name}, 8) <> 'pg_temp_'")
}

/// A Redshift column's type as `SVV_ALL_COLUMNS` describes it, with its length or precision, by the alias `c`.
pub(crate) const REDSHIFT_TYPE: &str = "c.data_type || CASE WHEN c.character_maximum_length IS NOT NULL \
    THEN '(' || CAST(c.character_maximum_length AS VARCHAR) || ')' WHEN c.data_type = 'numeric' AND c.numeric_precision IS NOT NULL \
    THEN '(' || CAST(c.numeric_precision AS VARCHAR) || ',' || CAST(c.numeric_scale AS VARCHAR) || ')' ELSE '' END";

/// The catalog queries [`objects`] reads `kind`'s schema with, in its order.
pub fn queries(kind: Kind) -> Vec<String> {
    let ext = |oid: &str| format!("NOT EXISTS (SELECT 1 FROM pg_depend e WHERE e.objid = {oid} AND e.deptype = 'e')");
    match kind {
        Kind::Sqlite => vec![
            "SELECT type, name, sql FROM sqlite_schema WHERE type IN ('table', 'view', 'index') AND sql IS NOT NULL \
             AND name NOT LIKE 'sqlite_%' ORDER BY type, name".to_owned(),
        ],
        Kind::Duckdb => [
            "SELECT schema_name, table_name, sql FROM duckdb_tables() WHERE NOT internal AND NOT temporary",
            "SELECT schema_name, view_name, sql FROM duckdb_views() WHERE NOT internal AND NOT temporary",
            "SELECT schema_name, index_name, sql FROM duckdb_indexes() WHERE sql IS NOT NULL",
            "SELECT schema_name, sequence_name, sql FROM duckdb_sequences() WHERE NOT temporary",
        ].iter().map(|q| format!("{q} AND database_name = current_database() ORDER BY 1, 2"))
            .chain([
                "SELECT schema_name, function_name, function_type, CAST(parameters AS VARCHAR), macro_definition FROM duckdb_functions() \
                 WHERE database_name = current_database() AND NOT internal AND function_type IN ('macro', 'table_macro') \
                 ORDER BY 1, 2, 4".to_owned(),
            ])
            .collect(),
        Kind::Postgresql => vec![
            format!("SELECT quote_ident(n.nspname), quote_ident(c.relname), quote_ident(a.attname), format_type(a.atttypid, a.atttypmod), \
                a.attnotnull, pg_get_expr(d.adbin, d.adrelid), a.attidentity, a.attgenerated FROM pg_class c \
                JOIN pg_namespace n ON n.oid = c.relnamespace JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped \
                LEFT JOIN pg_attrdef d ON d.adrelid = c.oid AND d.adnum = a.attnum \
                WHERE c.relkind IN ('r', 'p') AND {PG_SCHEMAS} AND {} ORDER BY n.nspname, c.relname, a.attnum", ext("c.oid")),
            // PostgreSQL 18 also lists NOT NULL as constraints: the columns say it.
            format!("SELECT quote_ident(n.nspname), quote_ident(c.relname), quote_ident(k.conname), pg_get_constraintdef(k.oid, true) \
                FROM pg_constraint k JOIN pg_class c ON c.oid = k.conrelid JOIN pg_namespace n ON n.oid = c.relnamespace \
                WHERE c.relkind IN ('r', 'p') AND k.contype <> 'n' AND {PG_SCHEMAS} AND {} ORDER BY n.nspname, c.relname, k.conname", ext("c.oid")),
            format!("SELECT quote_ident(n.nspname), quote_ident(c.relname), c.relkind, pg_get_viewdef(c.oid, true) FROM pg_class c \
                JOIN pg_namespace n ON n.oid = c.relnamespace WHERE c.relkind IN ('v', 'm') AND {PG_SCHEMAS} AND {} \
                ORDER BY n.nspname, c.relname", ext("c.oid")),
            // An index behind a primary key, unique or exclusion constraint is that constraint, in its table.
            format!("SELECT quote_ident(n.nspname), quote_ident(i.relname), pg_get_indexdef(x.indexrelid) FROM pg_index x \
                JOIN pg_class i ON i.oid = x.indexrelid JOIN pg_namespace n ON n.oid = i.relnamespace WHERE {PG_SCHEMAS} AND {} \
                AND NOT EXISTS (SELECT 1 FROM pg_constraint k WHERE k.conindid = x.indexrelid AND k.contype IN ('p', 'u', 'x')) \
                ORDER BY n.nspname, i.relname", ext("x.indexrelid")),
            format!("SELECT quote_ident(n.nspname), quote_ident(c.relname), format_type(s.seqtypid, NULL), s.seqstart, s.seqmin, s.seqmax, \
                s.seqincrement, s.seqcycle FROM pg_sequence s JOIN pg_class c ON c.oid = s.seqrelid JOIN pg_namespace n ON n.oid = c.relnamespace \
                WHERE {PG_SCHEMAS} AND {} ORDER BY n.nspname, c.relname", ext("c.oid")),
            format!("SELECT quote_ident(n.nspname), quote_ident(p.proname), pg_get_function_identity_arguments(p.oid), pg_get_functiondef(p.oid) \
                FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace WHERE p.prokind IN ('f', 'p') AND {PG_SCHEMAS} AND {} \
                ORDER BY n.nspname, p.proname, 3", ext("p.oid")),
        ],
        // Redshift has no indexes or sequences; its views' text comes from pg_views, the rest from SVV_* views.
        Kind::Redshift => vec![
            format!("SELECT quote_ident(c.schema_name), quote_ident(c.table_name), quote_ident(c.column_name), {REDSHIFT_TYPE}, c.is_nullable, \
                c.column_default FROM svv_all_columns c JOIN svv_all_tables t ON t.database_name = c.database_name AND t.schema_name = c.schema_name \
                AND t.table_name = c.table_name WHERE c.database_name = current_database() AND t.table_type = 'TABLE' AND {} \
                ORDER BY c.schema_name, c.table_name, c.ordinal_position", redshift_schemas("c.schema_name")),
            format!("SELECT quote_ident(schemaname), quote_ident(viewname), definition FROM pg_views WHERE {} ORDER BY schemaname, viewname",
                redshift_schemas("schemaname")),
            format!("SELECT quote_ident(schema_name), quote_ident(function_name), argument_type, result_type FROM svv_redshift_functions \
                WHERE database_name = current_database() AND {} ORDER BY schema_name, function_name, argument_type", redshift_schemas("schema_name")),
        ],
    }
}

/// `kind`'s objects from the rows of its [`queries`], sorted by folder and name.
pub fn objects(kind: Kind, tables: &[Table]) -> Vec<Object> {
    let cell = |row: &[Option<String>], i: usize| row.get(i).cloned().flatten().unwrap_or_default();
    let mut objects = Vec::new();
    let mut push = |folder: &'static str, name: String, ddl: String| objects.push(Object { folder, name, ddl });
    match kind {
        Kind::Sqlite => for row in tables.first().into_iter().flatten() {
            let folder = match cell(row, 0).as_str() { "table" => "tables", "view" => "views", _ => "indexes" };
            push(folder, cell(row, 1), tidy(&cell(row, 2), &sqlparser::dialect::SQLiteDialect {}));
        },
        Kind::Duckdb => {
            for (table, folder) in tables.iter().zip(["tables", "views", "indexes", "sequences"]) {
                for row in table { push(folder, format!("{}.{}", cell(row, 0), cell(row, 1)), tidy(&cell(row, 2), &sqlparser::dialect::DuckDbDialect {})); }
            }
            for row in tables.get(4).into_iter().flatten() {
                // shortcut: the CLI lists parameters without their defaults; a changed default shows no change.
                let params = cell(row, 3);
                let params = params.trim_start_matches('[').trim_end_matches(']');
                let body = if cell(row, 2) == "table_macro" { format!("TABLE {}", cell(row, 4)) } else { cell(row, 4) };
                let name = format!("{}.{}", cell(row, 0), cell(row, 1));
                push("functions", format!("{name}({params})"), format!("CREATE MACRO {name}({params}) AS {body};\n"));
            }
        }
        Kind::Postgresql => postgres(tables, &cell, &mut push),
        Kind::Redshift => redshift(tables, &cell, &mut push),
    }
    objects.sort_by(|a, b| (a.folder, &a.name).cmp(&(b.folder, &b.name)));
    objects
}

/// PostgreSQL's objects: tables built from their columns and constraints, the rest as the server prints them.
fn postgres(tables: &[Table], cell: &dyn Fn(&[Option<String>], usize) -> String, push: &mut dyn FnMut(&'static str, String, String)) {
    let [columns, constraints, views, indexes, sequences, functions] = [0, 1, 2, 3, 4, 5].map(|i| tables.get(i).map_or(&[][..], Vec::as_slice));
    // Rows come ordered by schema and table: each table's lines are one run of rows.
    let mut lines: Vec<(String, Vec<String>)> = Vec::new();
    for row in columns {
        let name = format!("{}.{}", cell(row, 0), cell(row, 1));
        let mut line = format!("{} {}", cell(row, 2), cell(row, 3));
        match (cell(row, 6).as_str(), cell(row, 7).as_str()) {
            ("a", _) => line.push_str(" GENERATED ALWAYS AS IDENTITY"),
            ("d", _) => line.push_str(" GENERATED BY DEFAULT AS IDENTITY"),
            (_, "s") => line.push_str(&format!(" GENERATED ALWAYS AS ({}) STORED", cell(row, 5))),
            (_, "v") => line.push_str(&format!(" GENERATED ALWAYS AS ({}) VIRTUAL", cell(row, 5))),
            _ if row.get(5).is_some_and(Option::is_some) => line.push_str(&format!(" DEFAULT {}", cell(row, 5))),
            _ => {}
        }
        if cell(row, 4) == "t" { line.push_str(" NOT NULL"); }
        match lines.last_mut() {
            Some((at, l)) if *at == name => l.push(line),
            _ => lines.push((name, vec![line])),
        }
    }
    for row in constraints {
        let name = format!("{}.{}", cell(row, 0), cell(row, 1));
        let line = format!("CONSTRAINT {} {}", cell(row, 2), cell(row, 3));
        if let Some((_, l)) = lines.iter_mut().find(|(at, _)| *at == name) { l.push(line); }
    }
    for (name, l) in lines { push("tables", name.clone(), format!("CREATE TABLE {name} (\n    {}\n);\n", l.join(",\n    "))); }
    for row in views {
        let (name, kind) = (format!("{}.{}", cell(row, 0), cell(row, 1)), if cell(row, 2) == "m" { "MATERIALIZED VIEW" } else { "VIEW" });
        push("views", name.clone(), format!("CREATE {kind} {name} AS\n{}\n", lines_of(&cell(row, 3))));
    }
    for row in indexes { push("indexes", format!("{}.{}", cell(row, 0), cell(row, 1)), format!("{};\n", cell(row, 2))); }
    for row in sequences {
        let name = format!("{}.{}", cell(row, 0), cell(row, 1));
        let cycle = if cell(row, 7) == "t" { "CYCLE" } else { "NO CYCLE" };
        push("sequences", name.clone(), format!("CREATE SEQUENCE {name} AS {} START {} MINVALUE {} MAXVALUE {} INCREMENT BY {} {cycle};\n",
            cell(row, 2), cell(row, 3), cell(row, 4), cell(row, 5), cell(row, 6)));
    }
    for row in functions {
        push("functions", format!("{}.{}({})", cell(row, 0), cell(row, 1), cell(row, 2)), format!("{}\n", lines_of(&cell(row, 3))));
    }
}

/// Redshift's objects: tables built from their columns, views as the server prints them, functions by signature.
/// shortcut: no constraints, distribution or sort keys, encodings or function bodies; add them from `SHOW TABLE` when
/// field reports ask.
fn redshift(tables: &[Table], cell: &dyn Fn(&[Option<String>], usize) -> String, push: &mut dyn FnMut(&'static str, String, String)) {
    let [columns, views, functions] = [0, 1, 2].map(|i| tables.get(i).map_or(&[][..], Vec::as_slice));
    // Rows come ordered by schema and table: each table's lines are one run of rows.
    let mut lines: Vec<(String, Vec<String>)> = Vec::new();
    for row in columns {
        let name = format!("{}.{}", cell(row, 0), cell(row, 1));
        let mut line = format!("{} {}", cell(row, 2), cell(row, 3));
        if row.get(5).is_some_and(Option::is_some) { line.push_str(&format!(" DEFAULT {}", cell(row, 5))); }
        if cell(row, 4) == "NO" { line.push_str(" NOT NULL"); }
        match lines.last_mut() {
            Some((at, l)) if *at == name => l.push(line),
            _ => lines.push((name, vec![line])),
        }
    }
    for (name, l) in lines { push("tables", name.clone(), format!("CREATE TABLE {name} (\n    {}\n);\n", l.join(",\n    "))); }
    for row in views {
        let name = format!("{}.{}", cell(row, 0), cell(row, 1));
        push("views", name.clone(), format!("CREATE VIEW {name} AS\n{}\n", lines_of(&cell(row, 2))));
    }
    for row in functions {
        let signature = format!("{}.{}({})", cell(row, 0), cell(row, 1), cell(row, 2));
        push("functions", signature.clone(), format!("CREATE FUNCTION {signature} RETURNS {};\n", cell(row, 3)));
    }
}

/// `text` with each line's trailing blanks and the blank lines around it removed; a statement ends with `;`.
fn lines_of(text: &str) -> String {
    let text: Vec<&str> = text.lines().map(str::trim_end).collect();
    let text = text.join("\n");
    let text = text.trim_matches('\n');
    if text.ends_with(';') { text.to_owned() } else { format!("{text};") }
}

/// One stored statement normalized: parsed and printed one clause or column a line, so spacing and keyword case
/// make no difference; as stored, its blanks collapsed, when the parser does not take it.
fn tidy(sql: &str, dialect: &dyn sqlparser::dialect::Dialect) -> String {
    match sqlparser::parser::Parser::parse_sql(dialect, sql).as_deref() {
        Ok([statement]) => format!("{}\n", lines_of(&format!("{statement:#}"))),
        _ => format!("{};\n", sql.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches(';')),
    }
}

/// Writes `objects` into `folder`, emptied first: `tables/name.sql` and so on. `folder` is Lenz SQL's own, in its
/// cache.
pub fn write(objects: &[Object], folder: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    std::fs::create_dir_all(folder)?;
    for (o, name) in objects.iter().zip(file_names(objects)) {
        let dir = folder.join(o.folder);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(format!("{name}.sql")), &o.ddl)?;
    }
    Ok(())
}

/// The longest file name taken whole, in bytes: a file system allows 255, and a function's signature can be longer.
const LONG_NAME: usize = 120;

/// Each object's file name: its name made safe; cut short and marked with a hash of the whole name when long, and
/// marked so too when another object's in its folder comes out the same, also in another letter case (which a
/// macOS or Windows folder keeps apart only by case). The same object gets the same name on both sides.
fn file_names(objects: &[Object]) -> Vec<String> {
    let marked = |name: &str, stem: &str| format!("{stem}~{:08x}", fnv(name));
    let stems: Vec<String> = objects.iter().map(|o| match folder_name(&o.name) {
        stem if stem.is_empty() => marked(&o.name, "_"),
        stem if stem.len() > LONG_NAME => {
            let cut: String = stem.char_indices().take_while(|(i, c)| i + c.len_utf8() <= LONG_NAME - 10).map(|(_, c)| c).collect();
            marked(&o.name, &cut)
        }
        stem => stem,
    }).collect();
    let mut seen = std::collections::HashMap::<_, usize>::new();
    for (o, stem) in objects.iter().zip(&stems) { *seen.entry((o.folder, stem.to_lowercase())).or_default() += 1; }
    objects.iter().zip(stems).map(|(o, stem)| if seen.get(&(o.folder, stem.to_lowercase())).is_some_and(|&n| n > 1) { marked(&o.name, &stem) } else { stem }).collect()
}

/// FNV-1a: a short hash that stays the same from one run, build and platform to the next.
fn fnv(text: &str) -> u32 {
    text.bytes().fold(0x811c_9dc5, |hash, b| (hash ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// The folder one side's schema is written to: under `root`, by its connection id. An id with nothing left of it
/// is "_", never `root` itself, which [`write`] would empty.
pub fn side(root: &Path, id: &str) -> PathBuf {
    let name = folder_name(id);
    root.join(if name.is_empty() { "_" } else { &name })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(rows: &[&[Option<&str>]]) -> Table { rows.iter().map(|r| r.iter().map(|v| v.map(str::to_owned)).collect()).collect() }

    #[test]
    fn stored_statements_print_one_column_a_line_whatever_their_spacing() {
        let a = tidy("create table t (id integer primary key,  name text not null)", &sqlparser::dialect::SQLiteDialect {});
        let b = tidy("CREATE TABLE t(\n  id INTEGER PRIMARY KEY,\n  name TEXT NOT NULL\n)", &sqlparser::dialect::SQLiteDialect {});
        assert_eq!(a, b);
        assert_eq!(a, "CREATE TABLE t (\n  id INTEGER PRIMARY KEY,\n  name TEXT NOT NULL\n);\n");
        assert_eq!(tidy("not  sql\tat all;", &sqlparser::dialect::SQLiteDialect {}), "not sql at all;\n");
    }

    #[test]
    fn postgres_tables_join_their_columns_and_constraints() {
        fn t(n: &str) -> Option<&str> { Some(n) }
        let tables = [
            rows(&[&[t("public"), t("t"), t("id"), t("integer"), t("t"), None, t("a"), t("")],
                &[t("public"), t("t"), t("note"), t("text"), t("f"), t("'x'::text"), t(""), t("")]]),
            rows(&[&[t("public"), t("t"), t("t_pkey"), t("PRIMARY KEY (id)")]]),
            rows(&[&[t("public"), t("v"), t("v"), t(" SELECT id\n   FROM t;  \n")]]),
            rows(&[&[t("public"), t("t_note"), t("CREATE INDEX t_note ON public.t USING btree (note)")]]),
            rows(&[]),
            rows(&[&[t("public"), t("f"), t("a integer"), t("CREATE OR REPLACE FUNCTION public.f(a integer)\n RETURNS integer\nAS $$ select a $$ LANGUAGE sql\n")]]),
        ];
        let objects = objects(Kind::Postgresql, &tables);
        let names: Vec<_> = objects.iter().map(|o| format!("{}/{}", o.folder, o.name)).collect();
        assert_eq!(names, ["functions/public.f(a integer)", "indexes/public.t_note", "tables/public.t", "views/public.v"]);
        assert_eq!(objects[2].ddl, "CREATE TABLE public.t (\n    id integer GENERATED ALWAYS AS IDENTITY NOT NULL,\n    note text DEFAULT 'x'::text,\n    \
            CONSTRAINT t_pkey PRIMARY KEY (id)\n);\n");
        assert_eq!(objects[3].ddl, "CREATE VIEW public.v AS\n SELECT id\n   FROM t;\n");
        assert!(objects[0].ddl.ends_with("LANGUAGE sql;\n"), "{}", objects[0].ddl);
    }

    #[test]
    fn redshift_tables_join_their_columns_from_recorded_svv_rows() {
        fn t(n: &str) -> Option<&str> { Some(n) }
        // As SVV_ALL_COLUMNS, pg_views and SVV_REDSHIFT_FUNCTIONS return them.
        let tables = [
            rows(&[&[t("public"), t("sales"), t("id"), t("integer"), t("NO"), t("\"identity\"(101, 0, '1,1'::text)")],
                &[t("public"), t("sales"), t("note"), t("character varying(256)"), t("YES"), None]]),
            rows(&[&[t("public"), t("recent"), t(" SELECT sales.id FROM sales;")]]),
            rows(&[&[t("public"), t("f_add"), t("integer, integer"), t("integer")]]),
        ];
        let objects = objects(Kind::Redshift, &tables);
        let names: Vec<_> = objects.iter().map(|o| format!("{}/{}", o.folder, o.name)).collect();
        assert_eq!(names, ["functions/public.f_add(integer, integer)", "tables/public.sales", "views/public.recent"]);
        assert_eq!(objects[1].ddl, "CREATE TABLE public.sales (\n    id integer DEFAULT \"identity\"(101, 0, '1,1'::text) NOT NULL,\n    \
            note character varying(256)\n);\n");
        assert_eq!(objects[0].ddl, "CREATE FUNCTION public.f_add(integer, integer) RETURNS integer;\n");
        assert_eq!(objects[2].ddl, "CREATE VIEW public.recent AS\n SELECT sales.id FROM sales;\n");
        assert!(queries(Kind::Redshift).iter().all(|q| !q.contains("json")), "no JSON functions on Redshift");
    }

    #[test]
    fn writing_empties_the_folder_first_and_names_files_safely() {
        assert_eq!((side(Path::new("/c"), ".."), side(Path::new("/c"), "../..")), (PathBuf::from("/c/_"), PathBuf::from("/c/_..")));
        assert_eq!(side(Path::new("/c"), "a/b"), Path::new("/c/a_b"));
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("side");
        std::fs::create_dir_all(folder.join("tables")).unwrap();
        std::fs::write(folder.join("tables/old.sql"), "gone").unwrap();
        write(&[Object { folder: "functions", name: "s.f(a/b)".into(), ddl: "x;\n".into() }], &folder).unwrap();
        assert!(!folder.join("tables/old.sql").exists());
        assert_eq!(std::fs::read_to_string(folder.join("functions/s.f(a_b).sql")).unwrap(), "x;\n");
    }

    #[test]
    fn long_and_clashing_names_still_write_one_file_each_named_alike_on_both_sides() {
        let dir = tempfile::tempdir().unwrap();
        let long = format!("public.f({})", ["timestamp with time zone"; 12].join(", "));
        let object = |folder, name: &str| Object { folder, name: name.into(), ddl: format!("{name};\n") };
        let objects = [object("functions", &long), object("tables", "a/b"), object("tables", "a_b"), object("tables", "Users"), object("tables", "users"), object("views", "users")];
        write(&objects, dir.path()).unwrap();
        let names = file_names(&objects);
        assert!(names[0].len() <= LONG_NAME && names[0].starts_with("public.f(timestamp with time zone"), "{}", names[0]);
        let files = |folder: &str| std::fs::read_dir(dir.path().join(folder)).unwrap().count();
        assert_eq!((files("functions"), files("tables"), files("views")), (1, 4, 1), "{names:?}");
        assert_eq!(names[5], "users", "another folder's name is no clash");
        for (o, name) in objects.iter().zip(&names) {
            assert_eq!(std::fs::read_to_string(dir.path().join(o.folder).join(format!("{name}.sql"))).unwrap(), o.ddl);
        }
        assert_eq!(file_names(&objects[..1]), names[..1], "the other side names it the same");
    }
}
