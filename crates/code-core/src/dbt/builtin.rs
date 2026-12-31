//! What dbt itself brings: the macros of its own package `dbt` and of the warehouse's, which are files beside a dbt v1. A dbt v2
//! has them inside its program, so the ones a model uses most are described here.
use std::path::{Path, PathBuf};

/// The name that every macro of dbt's own goes by, whichever package it is in.
pub(crate) const NAMESPACE: &str = "dbt";

/// The folders of dbt's own packages, for the project at `root` and the dbt `program` that runs it. Reads folders only.
pub(crate) fn folders(root: &Path, program: Option<&Path>) -> Vec<PathBuf> {
    // A dbt on the PATH may be a link into an environment of its own.
    let environment = program.and_then(|p| std::fs::canonicalize(p).ok()).and_then(|p| Some(p.parent()?.parent()?.to_owned()));
    let mut libraries: Vec<PathBuf> = environment.iter().flat_map(|e| std::fs::read_dir(e.join("lib")).into_iter().flatten().flatten().map(|d| d.path().join("site-packages"))).collect();
    libraries.extend(environment.map(|e| e.join("Lib/site-packages")));
    libraries.sort();
    let mut out: Vec<PathBuf> = libraries.into_iter().map(|l| l.join("dbt/include")).chain([root.join("dbt_internal_packages")])
        .flat_map(|include| std::fs::read_dir(include).into_iter().flatten().flatten().map(|e| e.path())).filter(|p| p.join(super::PROJECT_FILE).is_file()).collect();
    out.sort();
    out
}

/// The macro `name`, or the one that it is a warehouse's own way of (`duckdb__date_trunc`).
pub(crate) fn general(name: &str) -> Option<&str> { name.split_once("__").filter(|(warehouse, rest)| !warehouse.is_empty() && !rest.is_empty()).map(|(_, rest)| rest) }

/// dbt's macros that models use, with their arguments and what each is.
pub(crate) const MACROS: &[(&str, &str, &str)] = &[
    ("any_value", "(expression)", "Any value of the group."),
    ("array_append", "(array, new_element)", "The array with one more element."),
    ("array_concat", "(array_1, array_2)", "Two arrays as one."),
    ("array_construct", "(inputs, data_type)", "An array of these values."),
    ("bool_or", "(expression)", "True when it is true in any row of the group."),
    ("cast", "(field, type)", "The value as another type."),
    ("cast_bool_to_text", "(field)", "A boolean as text."),
    ("concat", "(fields)", "The texts in the list, one after the other."),
    ("current_timestamp", "()", "The time now."),
    ("date", "(year, month, day)", "A date from numbers."),
    ("date_spine", "(datepart, start_date, end_date)", "A row for each date part from the start up to, not with, the end."),
    ("date_trunc", "(datepart, date)", "The first moment of the date part that a time is in."),
    ("dateadd", "(datepart, interval, from_date_or_timestamp)", "A time with this many date parts added."),
    ("datediff", "(first_date, second_date, datepart)", "How many date parts lie between two times."),
    ("equals", "(expr1, expr2)", "Whether two values are the same, two nulls included."),
    ("escape_single_quotes", "(expression)", "Text with its single quotes escaped, for a string."),
    ("except", "()", "The warehouse's `except`."),
    ("generate_series", "(upper_bound)", "Rows numbered from 1."),
    ("hash", "(field)", "A hash of the value."),
    ("intersect", "()", "The warehouse's `intersect`."),
    ("last_day", "(date, datepart)", "The last day of the date part that a date is in."),
    ("length", "(expression)", "The number of characters of a text."),
    ("listagg", "(measure, delimiter_text, order_by_clause, limit_num)", "The group's values as one text."),
    ("position", "(substring_text, string_text)", "Where a text begins in another."),
    ("replace", "(field, old_chars, new_chars)", "Text with some characters replaced."),
    ("right", "(string_text, length_expression)", "The last characters of a text."),
    ("safe_cast", "(field, type)", "The value as another type, or null where it is none."),
    ("split_part", "(string_text, delimiter_text, part_number)", "One part of a text split at a delimiter."),
    ("string_literal", "(value)", "Text as a string of SQL."),
    ("type_bigint", "()", "The warehouse's type of large whole numbers."),
    ("type_boolean", "()", "The warehouse's type of true and false."),
    ("type_float", "()", "The warehouse's type of fractions."),
    ("type_int", "()", "The warehouse's type of whole numbers."),
    ("type_numeric", "()", "The warehouse's type of exact fractions."),
    ("type_string", "()", "The warehouse's type of text."),
    ("type_timestamp", "()", "The warehouse's type of times."),
];
