//! What dbt runs of one file, for its run controls and its results: a model, a snapshot or a test of its own in SQL, and
//! in YAML the tests of each model, seed, snapshot and source, by the names that dbt gives them.
use std::path::Path;

use lenz_content::{highlight::{TestItem, TestItems, TestKind, TestStyle}, yaml::{self, Node as Yaml, Scalar}};

use super::{Package, Part, facts, yaml_file};

/// Between what a test is of and its own name.
pub(crate) const APART: &str = " › ";
const MAX_ITEMS: usize = 10_000;

/// The items of the file `path`, whose text `text` gives, when the nearest project above it, inside the folder `within`, runs any of
/// it. Reads that project's file.
pub(crate) fn of_file(path: &Path, within: Option<&Path>, text: impl FnOnce() -> String) -> Option<TestItems> {
    if !path.extension().is_some_and(|e| e == "sql" || e == "yml" || e == "yaml" || e == "py") { return None; }
    let package = Package::above(path).filter(|p| within.is_none_or(|w| p.root.starts_with(w)))?;
    let part = package.part(path).filter(|p| *p == Part::Models || path.extension().is_none_or(|e| e != "py"))?;
    let items = if yaml_file(path) { in_yaml(&text()) } else { in_sql(path, &text(), part) };
    Some(TestItems { limited: items.len() >= MAX_ITEMS, items, ..TestItems::default() })
}

fn item(kind: TestKind, name: String, first_line: u32, last_line: u32, parent: Option<u32>) -> TestItem {
    TestItem { style: TestStyle::Dbt, kind, first_line, last_line, name, method: None, parent }
}

fn in_sql(path: &Path, text: &str, part: Part) -> Vec<TestItem> {
    let last = text.lines().count().saturating_sub(1) as u32;
    let stem = || path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    match part {
        Part::Models => vec![item(TestKind::Example, stem(), 0, last, None)],
        // One that declares generic tests is no test itself.
        Part::Tests if facts(path, text).declared.is_empty() => vec![item(TestKind::Example, stem(), 0, last, None)],
        Part::Snapshots => {
            let all: Vec<_> = facts(path, text).declared.into_iter().filter(|d| d.snapshot).collect();
            all.iter().enumerate().map(|(i, d)| item(TestKind::Example, d.name.clone(), d.place.line, all.get(i + 1).map_or(last, |next| next.place.line.saturating_sub(1).max(d.place.line)), None)).collect()
        }
        Part::Tests | Part::Seeds | Part::Analyses | Part::Macros => Vec::new(),
    }
}

pub(crate) fn in_yaml(text: &str) -> Vec<TestItem> {
    let doc = yaml::read(text);
    let Yaml::Map(entries) = &doc else { return Vec::new() };
    let starts = lenz_content::lines::line_starts(text);
    let line = |at: usize| starts.partition_point(|&s| s <= at).saturating_sub(1) as u32;
    let mut out = Vec::new();
    for (key, list) in entries {
        for node in list.items() {
            if out.len() >= MAX_ITEMS { return out; }
            match key.text.as_str() {
                "models" | "seeds" | "snapshots" => {
                    let Some(name) = node.get("name").and_then(Yaml::scalar) else { continue };
                    group(&mut out, text, &line, node, name, &name.text, &name.text);
                }
                "sources" => {
                    let Some(source) = node.get("name").and_then(Yaml::text) else { continue };
                    for table in node.get("tables").map_or(&[][..], Yaml::items) {
                        let Some(name) = table.get("name").and_then(Yaml::scalar) else { continue };
                        group(&mut out, text, &line, table, name, &format!("{source}.{}", name.text), &format!("{source}_{}", name.text));
                    }
                }
                "unit_tests" => {
                    let Some((name, model)) = node.get("name").and_then(Yaml::scalar).zip(node.get("model").and_then(Yaml::text)) else { continue };
                    out.push(item(TestKind::Example, format!("{}{APART}{}", model_of(model), name.text), line(name.range.start), line(end(node).max(name.range.start)), None));
                }
                _ => {}
            }
        }
    }
    // As the file has them, whatever its order of keys: a group before what it holds.
    let mut order: Vec<usize> = (0..out.len()).collect();
    order.sort_by_key(|&i| out.get(i).map_or(0, |t| t.first_line));
    let mut now = vec![0u32; out.len()];
    for (to, &from) in order.iter().enumerate() { if let Some(n) = now.get_mut(from) { *n = to as u32; } }
    order.iter().filter_map(|&i| out.get(i).cloned()).map(|mut t| { t.parent = t.parent.and_then(|p| now.get(p as usize).copied()); t }).collect()
}

/// `ref('orders')` or `orders`.
fn model_of(text: &str) -> &str {
    text.trim().strip_prefix("ref(").and_then(|r| r.strip_suffix(')')).map_or(text, |r| r.rsplit(',').next().unwrap_or(r).trim().trim_matches(['\'', '"']))
}

/// The end of the last scalar in `node`.
fn end(node: &Yaml) -> usize {
    match node {
        Yaml::Map(entries) => entries.iter().map(|(k, v)| k.range.end.max(end(v))).max().unwrap_or(0),
        Yaml::List(items) => items.iter().map(end).max().unwrap_or(0),
        Yaml::Scalar(s) => s.range.end,
        Yaml::Null => 0,
    }
}

/// `node`, called `shown` here and `of` in its tests' names, with its tests and its columns'.
fn group(out: &mut Vec<TestItem>, text: &str, line: &dyn Fn(usize) -> u32, node: &Yaml, name: &Scalar, shown: &str, of: &str) {
    let source = shown != of;
    let mut tests: Vec<(u32, u32, String)> = Vec::new();
    let mut add = |holder: &Yaml, column: Option<&str>| {
        for key in ["data_tests", "tests"] {
            for test in holder.get(key).map_or(&[][..], Yaml::items) {
                if let Some((at, name)) = test_name(text, test, of, column, source) { tests.push((line(at), line(end(test).max(at)), name)); }
            }
        }
    };
    add(node, None);
    for column in node.get("columns").map_or(&[][..], Yaml::items) { add(column, column.get("name").and_then(Yaml::text)); }
    tests.sort_by_key(|t| t.0);
    let first = tests.iter().map(|t| t.0).fold(line(name.range.start), u32::min);
    let parent = out.len() as u32;
    out.push(item(TestKind::Group, shown.to_owned(), first, line(end(node).max(name.range.start)), None));
    out.extend(tests.into_iter().map(|(first, last, name)| item(TestKind::Example, format!("{shown}{APART}{name}"), first, last, Some(parent))));
}

/// What a test's entry says that is no argument of it.
const SETTINGS: &[&str] = &["name", "test_name", "description", "config", "arguments", "severity", "tags", "enabled", "where", "limit", "warn_if", "error_if", "fail_calc", "store_failures", "store_failures_as",
    "meta", "database", "schema", "alias", "model"];

/// The name dbt gives the test that `entry` asks for, and where the entry starts: the test's name, what it is of, and its
/// arguments in the order of their names, as `synthesize_generic_test_names` in dbt's source joins them.
fn test_name(text: &str, entry: &Yaml, of: &str, column: Option<&str>, source: bool) -> Option<(usize, String)> {
    let (test, given) = match entry {
        Yaml::Scalar(name) => (name, None),
        Yaml::Map(entries) => match entries.iter().find(|(k, _)| k.text == "test_name") {
            Some((_, Yaml::Scalar(name))) => (name, Some(entry)),
            _ => entries.first().map(|(k, v)| (k, Some(v)))?,
        },
        Yaml::List(_) | Yaml::Null => return None,
    };
    let at = test.range.start;
    let given = given.unwrap_or(&Yaml::Null);
    if let Some(name) = given.get("name").and_then(Yaml::text) { return Some((at, name.to_owned())); }
    let column = column.map(|c| ("column_name", vec![c.to_owned()]));
    let nested = given.get("arguments");
    let arguments = [Some(given), nested].into_iter().flatten().flat_map(|m| match m { Yaml::Map(entries) => entries.as_slice(), _ => &[] })
        .filter(|(k, _)| !SETTINGS.contains(&k.text.as_str())).map(|(k, v)| (k.text.as_str(), values(text, v)));
    let mut all: Vec<(&str, Vec<String>)> = column.into_iter().chain(arguments).collect();
    all.sort_by(|a, b| a.0.cmp(b.0));
    let unique: Vec<String> = all.into_iter().flat_map(|(_, v)| v).map(|v| cleaned(&v)).collect();
    let (package, test) = test.text.rsplit_once('.').map_or((None, test.text.as_str()), |(p, t)| (Some(p), t));
    let test = [source.then_some("source"), package, Some(test)].into_iter().flatten().collect::<Vec<_>>().join("_");
    Some((at, format!("{test}_{of}_{}", unique.join("__"))))
}

/// Runs of what is no letter, digit or `_` as one `_`.
fn cleaned(value: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in value.chars() {
        let kept = c == '_' || c.is_ascii_alphanumeric();
        if kept { out.push(c); } else if !gap { out.push('_'); }
        gap = !kept;
    }
    out
}

/// An argument's values, as Python writes each.
fn values(text: &str, node: &Yaml) -> Vec<String> {
    match node {
        Yaml::List(items) => items.iter().map(|i| python(text, i)).collect(),
        Yaml::Map(entries) => entries.iter().map(|(_, v)| python(text, v)).collect(),
        one => vec![python(text, one)],
    }
}

fn python(text: &str, node: &Yaml) -> String {
    match node {
        Yaml::Null => "None".into(),
        Yaml::Scalar(s) => {
            let quoted = s.range.start.checked_sub(1).and_then(|i| text.as_bytes().get(i)).is_some_and(|b| matches!(b, b'"' | b'\''));
            match s.text.as_str() {
                "true" | "True" | "yes" | "on" if !quoted => "True".into(),
                "false" | "False" | "no" | "off" if !quoted => "False".into(),
                "null" | "~" | "" if !quoted => "None".into(),
                text => text.to_owned(),
            }
        }
        // Only how its letters are apart counts, not the marks between them.
        Yaml::List(items) => format!("[{}]", items.iter().map(|i| python(text, i)).collect::<Vec<_>>().join(", ")),
        Yaml::Map(entries) => format!("{{{}}}", entries.iter().map(|(k, v)| format!("'{}': {}", k.text, python(text, v))).collect::<Vec<_>>().join(", ")),
    }
}

/// What selects the item called `name` in dbt's command.
pub(crate) fn selector(name: &str) -> String {
    if let Some((_, test)) = name.rsplit_once(APART) { return test.to_owned(); }
    match name.rsplit_once('.') {
        Some((_, version)) if version.strip_prefix('v').is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit())) => name.to_owned(),
        Some(_) => format!("source:{name}"),
        None => name.to_owned(),
    }
}

/// Whether `name` is `of` or one of its tests.
pub(crate) fn within(name: &str, of: &str) -> bool { name.strip_prefix(of).is_some_and(|rest| rest.is_empty() || rest.starts_with(APART)) }

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<(u32, u32, String)> { in_yaml(text).into_iter().map(|t| (t.first_line, t.last_line, t.name)).collect() }

    #[test]
    fn tests_are_named_as_dbt_names_them() {
        // Each pair was made by dbt 1.12 and 2.0 from this YAML.
        let text = r#"models:
  - name: orders
    data_tests:
      - dbt_utils.unique_combination_of_columns:
          arguments:
            combination_of_columns: [id, line no]
      - named: {name: my_own, arguments: {field: x}}
    columns:
      - name: status
        data_tests:
          - unique
          - accepted_values:
              arguments:
                values: ['placed', 'in transit', "5"]
                quote: false
          - relationships: {arguments: {to: ref('stg_orders'), field: id}, config: {severity: warn}}
sources:
  - name: raw
    tables:
      - name: orders
        columns:
          - name: id
            tests: [not_null]
unit_tests:
  - name: adds_up
    model: orders
    given: []
    expect: {rows: [{id: 1}]}
"#;
        let found = names(text);
        let shown: Vec<_> = found.iter().map(|(a, _, n)| (*a, n.as_str())).collect();
        assert_eq!(shown, [
            (1, "orders"), (3, "orders › dbt_utils_unique_combination_of_columns_orders_id__line_no"), (6, "orders › my_own"), (10, "orders › unique_orders_status"),
            (11, "orders › accepted_values_orders_status__False__placed__in_transit__5"), (15, "orders › relationships_orders_status__id__ref_stg_orders_"),
            (19, "raw.orders"), (22, "raw.orders › source_not_null_raw_orders_id"), (24, "orders › adds_up"),
        ]);
        let items = in_yaml(text);
        assert_eq!(items.iter().map(|t| t.parent).collect::<Vec<_>>(), [None, Some(0), Some(0), Some(0), Some(0), Some(0), None, Some(6), None]);
        assert_eq!((items[0].kind, items[0].last_line, items[1].kind), (TestKind::Group, 15, TestKind::Example));
    }

    #[test]
    fn a_name_selects_what_it_names() {
        for (name, is) in [("orders", "orders"), ("orders.v2", "orders.v2"), ("raw.orders", "source:raw.orders"), ("orders › unique_orders_id", "unique_orders_id"), ("raw.orders › source_unique_raw_orders_id", "source_unique_raw_orders_id")] { assert_eq!(selector(name), is); }
        assert!(within("orders › a", "orders") && within("orders", "orders") && !within("orders_2", "orders"));
    }

    #[test]
    fn a_files_items_follow_the_folder_it_is_in() {
        let d = tempfile::tempdir().unwrap();
        let put = |file: &str, text: &str| { let p = d.path().join(file); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(&p, text).unwrap(); p };
        put("dbt/dbt_project.yml", "name: shop\nmodel-paths: [models, marts]\n");
        let of = |file: &str, text: &str| { let p = put(file, text); of_file(&p, Some(d.path()), || text.to_owned()).map(|t| t.items.into_iter().map(|t| (t.first_line, t.last_line, t.name)).collect::<Vec<_>>()) };
        assert_eq!(of("dbt/marts/orders.sql", "select 1\n\nfrom x\n"), Some(vec![(0, 2, "orders".into())]));
        assert_eq!(of("dbt/tests/adds_up.sql", "select 1"), Some(vec![(0, 0, "adds_up".into())]));
        assert_eq!(of("dbt/tests/generic/even.sql", "{% test even(model) %}\nselect 1\n{% endtest %}\n"), Some(vec![]), "a test that others name");
        assert_eq!(of("dbt/snapshots/all.sql", "{% snapshot a %}\nselect 1\n{% endsnapshot %}\n{% snapshot b %}\nselect 2\n{% endsnapshot %}\n"), Some(vec![(0, 2, "a".into()), (3, 5, "b".into())]));
        assert_eq!(of("dbt/macros/cents.sql", "{% macro cents(x) %}{% endmacro %}"), Some(vec![]));
        for file in ["dbt/dbt_project.yml", "dbt/scripts/x.sql", "other/x.sql"] { assert_eq!(of(file, "name: shop\n"), None, "{file}"); }
        assert_eq!(of_file(&d.path().join("dbt/marts/orders.sql"), Some(&d.path().join("dbt/marts")), String::new).map(|t| t.items.len()), None, "its project is above the opened folder");
    }
}
