use super::*;

/// Text with `|` at the caret.
fn caret(text: &str) -> (String, usize) { let at = text.find('|').unwrap(); (text.replacen('|', "", 1), at) }
fn at(text: &str, syntax: Syntax) -> Option<(Mention, String)> {
    let (text, at) = caret(text);
    mention_at(&text, at, syntax).map(|(m, r)| (m, text[r].to_owned()))
}
fn wants(text: &str, syntax: Syntax) -> Option<(String, Wanted)> {
    let (text, at) = caret(text);
    completing(&text, at, syntax).map(|(from, wanted)| (text[from..at].to_owned(), wanted))
}
fn reference(name: &str) -> Mention { Mention::Ref { package: None, name: name.into(), version: None } }
fn call(package: Option<&str>, name: &str) -> Mention { Mention::Macro { package: package.map(Into::into), name: name.into() } }

#[test]
fn the_name_at_the_caret() {
    let orders = Some((reference("orders"), "orders".to_owned()));
    for text in ["from {{ ref('or|ders') }}", "from {{ r|ef('orders') }}", "from {{ ref('orders'|) }}", "from {{- ref( \"orders|\" ) -}}", "{% set o = ref('|orders') %}"] {
        assert_eq!(at(text, Syntax::Sql), orders, "{text}");
    }
    assert_eq!(at("{{ ref('shop', 'or|ders', v=2) }}", Syntax::Sql).unwrap().0, Mention::Ref { package: Some("shop".into()), name: "orders".into(), version: Some("2".into()) });
    assert_eq!(at("{{ source('raw', 'o|rders') }}", Syntax::Sql).unwrap(), (Mention::Source { source: "raw".into(), table: "orders".into() }, "orders".into()));
    assert_eq!(at("{{ cen|ts('amount') }}", Syntax::Sql).unwrap(), (call(None, "cents"), "cents".into()));
    assert_eq!(at("{{ dbt_ut|ils.star(from=ref('a')) }}", Syntax::Sql).unwrap(), (call(Some("dbt_utils"), "star"), "star".into()));
    assert_eq!(at("{{ dbt_utils.star(from=ref('|a')) }}", Syntax::Sql).unwrap().0, reference("a"));
    assert_eq!(at("{% macro ce|nts(column) %}", Syntax::Sql).unwrap().0, call(None, "cents"));
    assert_eq!(at("{% snapshot or|ders_history %}", Syntax::Sql).unwrap().0, reference("orders_history"));
    for text in ["select or|ders from x", "-- ref('or|ders')", "{# ref('or|ders') #}", "{{ this.i|d }}", "{{ ref('') }}|", "{{ ref(na|me) }}"] { assert_eq!(at(text, Syntax::Sql), None, "{text}"); }
    for text in ["      to: ref('or|ders')", "  relation: \"{{ ref('or|ders') }}\""] { assert_eq!(at(text, Syntax::Yaml), orders, "{text}"); }
    for text in ["# ref('or|ders')", "x: my_ref('or|ders')", "name: or|ders"] { assert_eq!(at(text, Syntax::Yaml), None, "{text}"); }
}

#[test]
fn what_is_being_typed() {
    let nodes = |word: &str| Some((word.to_owned(), Wanted::Nodes(None)));
    assert_eq!(wants("from {{ ref('|", Syntax::Sql), nodes(""));
    assert_eq!(wants("from {{ ref('st|') }} join {{ ref('b') }}", Syntax::Sql), nodes("st"));
    assert_eq!(wants("from {{ ref(\"stg|\nwhere x = '1'", Syntax::Sql), nodes("stg"));
    assert_eq!(wants("{{ ref('shop', 'o|') }}", Syntax::Sql), Some(("o".into(), Wanted::Nodes(Some("shop".into())))));
    assert_eq!(wants("{{ source('|') }}", Syntax::Sql), Some(("".into(), Wanted::Sources)));
    assert_eq!(wants("{{ source('raw', 'o|') }}", Syntax::Sql), Some(("o".into(), Wanted::Tables("raw".into()))));
    assert_eq!(wants("select {{ ce|", Syntax::Sql), Some(("ce".into(), Wanted::Macros(None))));
    assert_eq!(wants("select {{ | }}", Syntax::Sql), Some(("".into(), Wanted::Macros(None))));
    assert_eq!(wants("select {{ dbt_utils.| }}", Syntax::Sql), Some(("".into(), Wanted::Macros(Some("dbt_utils".into())))));
    assert_eq!(wants("{% if is_i|", Syntax::Sql), Some(("is_i".into(), Wanted::Macros(None))));
    for text in ["{# ref('| #}", "{% macro na|", "{{ var('x|') }}", "{% i|", "{{ ref('a')| }}"] {
        assert!(matches!(wants(text, Syntax::Sql), Some((_, Wanted::Nothing))), "{text}: {:?}", wants(text, Syntax::Sql));
    }
    for text in ["select | from x", "{{ ref('a') }} | where", "select '{'|"] { assert_eq!(wants(text, Syntax::Sql), None, "{text}"); }
    assert_eq!(wants("  to: ref('o|", Syntax::Yaml), nodes("o"));
    assert_eq!(wants("  name: o|", Syntax::Yaml), None);
    assert_eq!(wants("    x = dbt.ref('o|", Syntax::Python), nodes("o"));
    assert_eq!(wants("    x = dbt.source(\"raw\", \"o|\")", Syntax::Python), Some(("o".into(), Wanted::Tables("raw".into()))));
    assert_eq!(wants("    x = dbt.source(\"raw\", \"o|", Syntax::Python), Some(("o".into(), Wanted::Tables("raw".into()))));
    assert_eq!(wants("  description: \"{{ doc('or|", Syntax::Yaml), Some(("or".into(), Wanted::Docs(None))));
    assert_eq!(wants("{{ adapter.dispatch('c|') }}", Syntax::Sql), Some(("c".into(), Wanted::Dispatched)));
    for text in ["x = ref('o|", "x = my.ref('o|", "# dbt.ref('o|"] { assert_eq!(wants(text, Syntax::Python), None, "{text}"); }
}

#[test]
fn text_blocks_python_models_and_what_dispatch_leads_to() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(root, &[
        ("p/dbt_project.yml", "name: shop\n"),
        ("p/models/a.sql", "select {{ money('x') }}, {{ dbt.date_trunc('day', 'at') }}, {{ dbt.type_string() }} from {{ ref('b') }}"),
        ("p/models/b.sql", "select 1 as x"),
        ("p/models/score.py", "def model(dbt, session):\n    a = dbt.ref(\"a\")\n    b = dbt.source('raw', 'events')\n    return a\n"),
        ("p/models/schema.yml", "models:\n  - name: a\n    description: \"{{ doc('a_text') }} Daily.\"\n    columns:\n      - name: x\n        description: '{{ doc(\"x_text\") }}'\n"),
        ("p/models/texts.md", "# Texts\n{% docs a_text %}\nMoney of **a**.\n{% enddocs %}\n\n{% docs x_text %} In euro. {% enddocs %}\n"),
        ("p/macros/money.sql", "{% macro money(c) %}{{ adapter.dispatch('money', 'shop')(c) }}{% endmacro %}\n{% macro default__money(c) %}{{ c }}{% endmacro %}\n{% macro duckdb__money(c) %}{{ round_it(c) }}{% endmacro %}\n{% macro round_it(c) %}round({{ c }}){% endmacro %}"),
        ("env/bin/dbt", ""),
        ("env/lib/python3.12/site-packages/dbt/include/global_project/dbt_project.yml", "name: dbt\nmacro-paths: [macros]\ntest-paths: [tests]\n"),
        ("env/lib/python3.12/site-packages/dbt/include/global_project/macros/date.sql", "{% macro date_trunc(datepart, date) %}{{ return(adapter.dispatch('date_trunc', 'dbt')(datepart, date)) }}{% endmacro %}\n{% macro default__date_trunc(datepart, date) %}date_trunc{% endmacro %}\n{% macro run_hooks() %}{% endmacro %}"),
        ("env/lib/python3.12/site-packages/dbt/include/duckdb/dbt_project.yml", "name: dbt_duckdb\n"),
        ("env/lib/python3.12/site-packages/dbt/include/duckdb/macros/date.sql", "{% macro duckdb__date_trunc(datepart, date) %}date_trunc{% endmacro %}"),
    ]);
    let (home, folders) = (root.join("p"), builtin::folders(&root.join("p"), Some(&root.join("env/bin/dbt"))));
    assert_eq!(folders.len(), 2);
    let read = |builtin: &[PathBuf]| Project::read(&home, &home, builtin, &HashMap::new(), &mut Cache::default(), &|| true).unwrap();
    let p = read(&folders);
    let block = |name: &str| Mention::Doc { package: None, name: name.into() };
    let dispatch = |package: &str, name: &str| Mention::Dispatch { package: Some(package.into()), name: name.into() };
    assert_eq!(at("{% docs a_|text %}", Syntax::Markdown).unwrap().0, block("a_text"));
    assert_eq!(at("{{ adapter.dispatch('mo|ney', macro_namespace='shop')(c) }}", Syntax::Sql).unwrap(), (dispatch("shop", "money"), "money".into()));
    assert_eq!(at("  a = dbt.ref(\"or|ders\", v=1)", Syntax::Python).unwrap().0, Mention::Ref { package: None, name: "orders".into(), version: Some("1".into()) });
    let lines = |mention: &Mention, file: &str| p.definitions(mention, &home.join(file)).iter().map(|t| format!("{}:{}", t.path.file_name().unwrap().to_str().unwrap(), t.place.line)).collect::<Vec<_>>();
    assert_eq!(lines(&block("x_text"), "models/schema.yml"), ["texts.md:5"]);
    assert_eq!(lines(&dispatch("shop", "money"), "macros/money.sql"), ["money.sql:1", "money.sql:2"]);
    assert_eq!(lines(&call(Some("dbt"), "date_trunc"), "models/a.sql"), ["date.sql:0"]);
    assert_eq!(lines(&dispatch("dbt", "date_trunc"), "models/a.sql").len(), 2);
    let used = |mention: &Mention, file: &str| p.usages(mention, &home.join(file), &|| true).unwrap().iter().map(|t| format!("{}:{}", t.path.file_name().unwrap().to_str().unwrap(), t.place.line)).collect::<Vec<_>>();
    assert_eq!(used(&block("a_text"), "models/texts.md"), ["schema.yml:2"]);
    assert_eq!(used(&call(None, "duckdb__money"), "macros/money.sql"), ["money.sql:0"], "where it is dispatched");
    assert_eq!(used(&reference("a"), "models/a.sql"), ["score.py:1"]);
    assert_eq!(used(&call(Some("dbt"), "date_trunc"), "models/a.sql"), ["a.sql:0"], "what dbt does with it inside is left out");
    let about = p.documentation(&reference("a"), &home.join("models/a.sql")).unwrap();
    assert!(about.contains("Money of **a**. Daily.") && about.contains("- `x`: In euro."), "{about}");
    assert!(p.documentation(&call(Some("dbt"), "date_trunc"), &home.join("models/a.sql")).unwrap().contains("part of dbt (`dbt`)"));
    let names = |p: &Project, wanted: Wanted| p.suggestions(&wanted, &home.join("models/a.sql")).into_iter().map(|i| i.name).collect::<Vec<_>>();
    assert_eq!(names(&p, Wanted::Docs(None)), ["a_text", "x_text"]);
    assert_eq!(names(&p, Wanted::Dispatched), ["money"]);
    let own = names(&p, Wanted::Macros(Some("dbt".into())));
    assert!(own.contains(&"date_trunc".to_owned()) && own.contains(&"run_hooks".to_owned()) && !own.iter().any(|n| n.contains("__")), "{own:?}");
    assert!(!names(&p, Wanted::Macros(None)).contains(&"run_hooks".to_owned()));
    // What a model needs through every warehouse's way of a macro, dbt's own left out.
    let graph = graph::Graph::new(&p);
    let id = |name: &str| graph.id(&reference(name), &home).unwrap();
    assert_eq!(graph.needs(&id("score")).iter().map(|i| graph.link(i).name).collect::<Vec<_>>(), ["a", "raw.events"]);
    let old = std::fs::read_to_string(home.join("macros/money.sql")).unwrap().replace("round(", "ceil(");
    assert_eq!(graph.touched(&[home.join("macros/money.sql")], &|_| Some(old.clone()), &|| true).unwrap().changed.into_iter().collect::<Vec<_>>(), ["a"]);
    // dbt 2 has them in its program: what they are is known, not where.
    let p = read(&[]);
    assert!(p.definition(&call(Some("dbt"), "date_trunc"), &home.join("models/a.sql")).is_none());
    assert!(p.documentation(&call(Some("dbt"), "date_trunc"), &home.join("models/a.sql")).unwrap().contains("(datepart, date)"));
    assert!(names(&p, Wanted::Macros(Some("dbt".into()))).contains(&"safe_cast".to_owned()));
}

fn write(root: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn shop() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &[
        ("dbt_project.yml", "name: shop\nversion: '1.0'\nmodel-paths: [models]\n"),
        ("seeds/raw_orders.csv", "id\n1\n"),
        ("models/staging/stg_orders.sql", "select {{ cents('amount') }} from {{ ref('raw_orders') }} union all select 1 from {{ source('raw', 'payments') }}\n"),
        ("models/orders.sql", "{{ config(materialized='table') }}\nselect * from {{ ref('stg_orders') }} join {{ ref('dim') }} using (id) join {{ ref('dim', v=1) }} using (id)\n"),
        ("models/scores.py", "def model(dbt, session):\n    return dbt.ref('orders')\n"),
        ("models/dim_v1.sql", "select 1"), ("models/dim.sql", "select 2"), ("models/dim_old.sql", "select 0"),
        ("models/schema.yml", "models:\n  - name: orders\n    description: One row per order\n    columns:\n      - name: id\n        data_type: integer\n        description: The key\n  - name: dim\n    versions:\n      - v: 1\n      - v: 2\n      - v: 0\n        defined_in: dim_old\n  - name: x\n    data_tests:\n      - relationships:\n          to: ref('orders')\nsources:\n  - name: raw\n    tables:\n      - name: payments\n        description: Card payments\n"),
        ("snapshots/history.sql", "{% snapshot orders_history %}\nselect * from {{ ref('orders') }}\n{% endsnapshot %}\n"),
        ("snapshots/yaml.yml", "snapshots:\n  - name: dim_history\n    relation: ref('dim')\n"),
        ("macros/money.sql", "{% macro cents(column, places=2) -%}\n  round({{ column }} / 100.0, {{ places }})\n{%- endmacro %}\n{% macro both() %}{{ cents('a') }}{{ util.star() }}{% endmacro %}\n"),
        ("tests/generic/positive.sql", "{% test positive(model, column_name) %}select 1{% endtest %}"),
        ("dbt_packages/util/dbt_project.yml", "name: util\n"),
        ("dbt_packages/util/macros/star.sql", "{% macro star() %}*{% endmacro %}\n{% macro inner() %}{{ star() }}{% endmacro %}"),
        ("dbt_packages/util/models/calendar.sql", "select 1"),
    ]);
    dir
}

fn read_with(root: &Path, open: &HashMap<PathBuf, String>, cache: &mut Cache) -> Project { Project::read(root, root, &[], open, cache, &|| true).unwrap() }

fn leads(p: &Project, root: &Path, mention: &Mention, file: &str) -> Option<(String, Place)> {
    p.definition(mention, &root.join(file)).map(|t| (t.path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"), t.place))
}

#[test]
fn definitions_versions_packages_and_yaml_snapshots() {
    let dir = shop();
    let root = dir.path();
    let p = read_with(root, &HashMap::new(), &mut Cache::default());
    let file = |m: &Mention| leads(&p, root, m, "models/orders.sql").map(|(path, _)| path);
    let versioned = |v: &str| Mention::Ref { package: None, name: "dim".into(), version: Some(v.into()) };
    for (mention, path) in [
        (reference("stg_orders"), "models/staging/stg_orders.sql"), (reference("raw_orders"), "seeds/raw_orders.csv"), (reference("scores"), "models/scores.py"),
        (reference("calendar"), "dbt_packages/util/models/calendar.sql"), (reference("orders_history"), "snapshots/history.sql"), (reference("dim_history"), "snapshots/yaml.yml"),
        // The latest version may be in the file without a version.
        (reference("dim"), "models/dim.sql"), (versioned("1"), "models/dim_v1.sql"), (versioned("2"), "models/dim.sql"), (versioned("0"), "models/dim_old.sql"),
        (call(Some("util"), "star"), "dbt_packages/util/macros/star.sql"),
        (Mention::Source { source: "raw".into(), table: "payments".into() }, "models/schema.yml"),
    ] { assert_eq!(file(&mention).as_deref(), Some(path), "{mention:?}"); }
    for missing in [reference("nope"), versioned("9"), call(None, "star"), call(Some("other"), "star"), Mention::Ref { package: Some("util".into()), name: "orders".into(), version: None }] {
        assert_eq!(file(&missing), None, "{missing:?}");
    }
    assert_eq!(leads(&p, root, &call(None, "cents"), "models/orders.sql").unwrap().1, Place { line: 0, start: 9, end: 14 });
    assert_eq!(leads(&p, root, &call(None, "star"), "dbt_packages/util/macros/star.sql").unwrap().0, "dbt_packages/util/macros/star.sql", "a package calls its own macro by its name");
}

#[test]
fn usages_documentation_and_suggestions() {
    let dir = shop();
    let root = dir.path();
    let p = read_with(root, &HashMap::new(), &mut Cache::default());
    let from = root.join("models/orders.sql");
    let usages = |m: &Mention| { let mut v: Vec<String> = p.usages(m, &from, &|| true).unwrap().into_iter().map(|t| format!("{}:{}", t.path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"), t.place.line)).collect(); v.sort(); v };
    assert_eq!(usages(&reference("orders")), ["models/schema.yml:16", "models/scores.py:1", "snapshots/history.sql:1"]);
    assert_eq!(usages(&reference("dim")), ["models/orders.sql:1", "snapshots/yaml.yml:2"], "not the pinned version");
    assert_eq!(usages(&call(None, "cents")), ["macros/money.sql:3", "models/staging/stg_orders.sql:0"]);
    assert_eq!(usages(&call(Some("util"), "star")), ["dbt_packages/util/macros/star.sql:1", "macros/money.sql:3"]);
    assert_eq!(p.usages(&reference("orders"), &from, &|| false), None, "superseded");

    let docs = p.documentation(&reference("orders"), &from).unwrap();
    for part in ["**orders** · model", "`models", "One row per order", "- `id` *integer*: The key"] { assert!(docs.contains(part), "{part}: {docs}"); }
    assert!(p.documentation(&call(None, "cents"), &from).unwrap().contains("cents(column, places=2)"));
    assert!(p.documentation(&Mention::Source { source: "raw".into(), table: "payments".into() }, &from).unwrap().contains("Card payments"));
    assert!(p.documentation(&call(None, "is_incremental"), &from).unwrap().contains("incremental"));
    assert_eq!(p.documentation(&reference("nope"), &from), None);

    let names = |w: Wanted| p.suggestions(&w, &from).into_iter().map(|i| i.name).collect::<Vec<_>>();
    assert_eq!(names(Wanted::Nodes(None)), ["calendar", "dim", "dim_history", "orders_history", "raw_orders", "scores", "stg_orders"], "not the model itself, each name once");
    assert_eq!(names(Wanted::Nodes(Some("util".into()))), ["calendar"]);
    assert_eq!((names(Wanted::Sources), names(Wanted::Tables("raw".into()))), (vec!["raw".to_owned()], vec!["payments".to_owned()]));
    assert_eq!(names(Wanted::Macros(Some("util".into()))), ["inner", "star"]);
    let macros = names(Wanted::Macros(None));
    assert!(["both", "cents", "config", "ref", "util"].iter().all(|n| macros.iter().any(|m| m == n)) && !macros.iter().any(|m| m.contains("positive") || m == "star"), "{macros:?}");
}

#[test]
fn drafts_changes_and_files_outside() {
    let dir = shop();
    let root = &dir.path().join("inner");
    write(root, &[("dbt_project.yml", "name: inner\nmodel-paths: ['../models', 'm']\nmacro-paths: ['macros']\n"), ("m/a.sql", "select 1"), ("macros/one.sql", "{% macro one() %}{% endmacro %}")]);
    let mut cache = Cache::default();
    let p = read_with(root, &HashMap::new(), &mut cache);
    assert!(p.definition(&reference("orders"), root).is_none(), "a folder outside the opened one is not read");
    assert!(p.definition(&reference("a"), root).is_some() && p.definition(&call(None, "one"), root).is_some());
    // An unsaved draft is read as it stands; a changed file again; an unchanged one not.
    let one = root.join("macros/one.sql");
    let kept = cache.files[&one].1.clone();
    let p = read_with(root, &HashMap::from([(one.clone(), "\n{% macro two() %}{% endmacro %}".to_owned())]), &mut cache);
    assert_eq!(p.definition(&call(None, "two"), root).unwrap().place.line, 1);
    read_with(root, &HashMap::new(), &mut cache);
    assert!(Arc::ptr_eq(&kept, &cache.files[&one].1));
    std::fs::write(&one, "{% macro three() %}{% endmacro %}").unwrap();
    std::fs::remove_file(root.join("m/a.sql")).unwrap();
    let p = read_with(root, &HashMap::new(), &mut cache);
    assert!(p.definition(&call(None, "three"), root).is_some() && p.definition(&call(None, "one"), root).is_none() && p.definition(&reference("a"), root).is_none());
    assert!(Project::read(root, root, &[], &HashMap::new(), &mut cache, &|| false).is_none());
    assert!(Project::read(&root.join("m"), root, &[], &HashMap::new(), &mut cache, &|| true).is_none(), "no project there");
}

#[test]
fn a_name_over_lines_and_empty_files_have_places() {
    for text in ["", "{{", "{% macro %}", "{{ ref('a\nb') }}", "{{ ref('é') }}", "{% macro é() %}", "{{ ref(\"", "{{ ref('') }}"] {
        for path in ["a.sql", "a.yml", "a.py", "a.md"] { facts(Path::new(path), text); }
        for at in (0..=text.len()).filter(|i| text.is_char_boundary(*i)) {
            for syntax in [Syntax::Sql, Syntax::Yaml, Syntax::Python, Syntax::Markdown] { mention_at(text, at, syntax); completing(text, at, syntax); }
        }
    }
}

#[test]
fn a_change_touches_what_it_gives_other_rows() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let put = |file: &str, text: &str| { let p = root.join(file); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, text).unwrap(); };
    let yaml = "models:\n  - name: a\n    columns:\n      - name: id\n        tests: [unique]\n  - name: b\n    description: B\n";
    put("dbt_project.yml", "name: shop\n");
    put("models/a.sql", "select {{ outer('x') }} from {{ source('raw', 'orders') }}\n");
    put("models/b.sql", "select * from {{ ref('a') }}\n");
    put("models/c.sql", "select * from {{ ref('b') }} join {{ ref('a') }} using (id)\n");
    put("models/schema.yml", yaml);
    put("macros/m.sql", "{% macro outer(x) %}{{ inner(x) }}{% endmacro %}\n{% macro inner(x) %}{{ x }}{% endmacro %}\n{% macro unused() %}{% endmacro %}\n");
    let project = read_with(root, &HashMap::new(), &mut Cache::default());
    let graph = graph::Graph::new(&project);
    let names = |ids: Vec<graph::Id>| -> Vec<String> { ids.iter().map(|id| graph.link(id).name).collect() };
    let id = |name: &str| graph.id(&reference(name), root).unwrap();
    assert_eq!((names(graph.needs(&id("c"))), names(graph.used_by(&id("a"), &|| true).unwrap())), (vec!["b".to_owned(), "a".into()], vec!["b".to_owned(), "c".into()]));
    let source = graph::Id::Source { source: "raw".into(), table: "orders".into() };
    assert_eq!((graph.needs(&id("a")), names(graph.used_by(&source, &|| true).unwrap())), (vec![source.clone()], vec!["a".to_owned()]));
    for id in [id("b"), source] { assert_eq!(graph.find(&graph.key(&id)), Some(id)); }

    let touched = |file: &str, old: Option<&str>| {
        let t = graph.touched(&[root.join(file)], &|_| old.map(str::to_owned), &|| true).unwrap();
        (t.changed.into_iter().collect::<Vec<_>>().join(" "), t.said.into_iter().collect::<Vec<_>>().join(" "), t.project)
    };
    let is = |changed: &str, said: &str, project: bool| (changed.to_owned(), said.to_owned(), project);
    assert_eq!(touched("models/b.sql", None), is("b", "", false));
    assert_eq!(touched("dbt_project.yml", None), is("", "", true));
    assert_eq!(touched("README.md", None), is("", "", false));
    let macros = std::fs::read_to_string(root.join("macros/m.sql")).unwrap();
    assert_eq!(touched("macros/m.sql", Some(&macros.replace("{{ x }}", "{{ x }}1"))), is("a", "", false), "through the macro that calls it");
    assert_eq!(touched("macros/m.sql", Some(&macros.replace("unused() %}", "unused() %}1"))), is("", "", false));
    assert_eq!(touched("models/schema.yml", Some(&yaml.replace("description: B", "description: C"))), is("", "b", false), "only what is said of b");
    assert!(graph.touched(&[root.join("models/b.sql")], &|_| None, &|| false).is_none());
}
