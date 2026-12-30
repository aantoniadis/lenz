use super::*;
use std::collections::HashMap as Map;

struct Shop { root: tempfile::TempDir, project: Project }

fn shop(files: &[(&str, &str)]) -> Shop {
    let root = tempfile::tempdir().unwrap();
    let put = |path: &str, text: &str| { let path = root.path().join(path); std::fs::create_dir_all(path.parent().unwrap()).unwrap(); std::fs::write(path, text).unwrap(); };
    put("dbt_project.yml", "name: shop\n");
    for (path, text) in files { put(path, text); }
    let project = Project::read(root.path(), root.path(), &[], &Map::new(), &mut super::super::Cache::default(), &|| true).unwrap();
    Shop { root, project }
}

impl Shop {
    fn with<T>(&self, ask: impl FnOnce(&Columns, &Graph) -> T) -> T {
        let graph = Graph::new(&self.project);
        let read = super::super::read_text;
        let read = |path: &Path| read(path);
        ask(&Columns::new(&self.project, &graph, &read, &|| true), &graph)
    }
    fn path(&self, file: &str) -> PathBuf { self.root.path().join(file) }
    fn text(&self, file: &str) -> String { std::fs::read_to_string(self.path(file)).unwrap() }
    /// The columns of the model in `file`, with `+` after them when there may be more.
    fn columns(&self, file: &str) -> String {
        self.with(|columns, graph| { let (all, open) = columns.of(&graph.at(&self.path(file), 0).unwrap()); format!("{}{}", all.join(" "), if open { " +" } else { "" }) })
    }
    fn wrong(&self, file: &str) -> Vec<String> {
        let text = self.text(file);
        self.with(|columns, _| columns.wrong(&self.path(file)).into_iter().map(|w| format!("{}: {}", &text[w.range], w.message)).collect())
    }
    fn show(&self, target: &Target) -> String {
        let file = target.path.strip_prefix(self.root.path()).unwrap().to_string_lossy().replace('\\', "/");
        let text = self.text(&file);
        let line = text.split('\n').nth(target.place.line as usize).unwrap();
        format!("{file}:{}:{}", target.place.line + 1, &line[target.place.start as usize..target.place.end as usize])
    }
    /// What the first `name` after `after` in `file` leads to.
    fn leads(&self, file: &str, after: &str) -> Vec<String> {
        let text = self.text(file);
        let at = text.find(after).unwrap_or_else(|| panic!("{after}")) + after.len();
        self.with(|columns, _| columns.at(&self.path(file), at).map(|f| f.leads.iter().map(|t| self.show(t)).collect()).unwrap_or_default())
    }
    fn usages(&self, file: &str, after: &str) -> Vec<String> {
        let at = self.text(file).find(after).unwrap() + after.len();
        self.with(|columns, _| {
            let found = columns.at(&self.path(file), at).unwrap();
            columns.usages(&found).unwrap().iter().map(|m| format!("{}{}{}", self.show(&m.target), if m.names { " names" } else { "" }, if m.shared { " shared" } else { "" })).collect()
        })
    }
}

const SOURCES: &str = "sources:\n  - name: raw\n    tables:\n      - name: payments\n        columns:\n          - name: id\n            data_type: bigint\n            description: Its number.\n          - name: amount\n";

fn sample() -> Shop {
    shop(&[
        ("seeds/raw_orders.csv", "id,\"customer\", total\n1,2,3\n"),
        ("models/schema.yml", SOURCES),
        ("models/stg_orders.sql", "{{ config(materialized='view') }}\nwith source as (\n    select * from {{ ref('raw_orders') }}\n)\nselect id as order_id, customer, total from source\n"),
        ("models/stg_payments.sql", "select id as payment_id, amount, order_id from {{ source('raw', 'payments') }}\n"),
        ("models/orders.sql", "select\n    o.*,\n    o.total * 2 as twice,\n    sum(p.amount) over () as paid\nfrom {{ ref('stg_orders') }} o\nleft join {{ ref('stg_payments') }} p using (order_id)\nwhere o.customer > 0\n"),
        ("models/schema_orders.yml", "models:\n  - name: orders\n    columns:\n      - name: order_id\n        description: One order.\n"),
        ("models/last.sql", "select order_id, twice as four, paid from {{ ref('orders') }} order by four\n"),
    ])
}

#[test]
fn columns_are_followed_through_the_project() {
    let shop = sample();
    assert_eq!(shop.columns("seeds/raw_orders.csv"), "id customer total");
    assert_eq!(shop.columns("models/stg_orders.sql"), "order_id customer total");
    assert_eq!(shop.columns("models/stg_payments.sql"), "payment_id amount order_id");
    assert_eq!(shop.columns("models/orders.sql"), "order_id customer total twice paid");
    assert_eq!(shop.columns("models/last.sql"), "order_id four paid");
    // A name leads to where it is written, through all that only passes it on.
    assert_eq!(shop.leads("models/last.sql", "select order"), ["models/stg_orders.sql:5:order_id"]);
    assert_eq!(shop.leads("models/last.sql", "twi"), ["models/orders.sql:3:twice"]);
    assert_eq!(shop.leads("models/last.sql", "order by fo"), ["models/last.sql:1:four"]);
    assert_eq!(shop.leads("models/orders.sql", "o.to"), ["models/stg_orders.sql:5:total"]);
    assert_eq!(shop.leads("models/stg_orders.sql", "select i"), ["seeds/raw_orders.csv:1:id"]);
    assert_eq!(shop.leads("models/stg_payments.sql", "select i"), ["models/schema.yml:6:id"]);
    assert_eq!(shop.leads("models/schema_orders.yml", "name: order_"), ["models/stg_orders.sql:5:order_id"]);
    // And where it is written, to what it is made of.
    assert_eq!(shop.leads("models/orders.sql", "as tw"), ["models/stg_orders.sql:5:total"]);
    assert_eq!(shop.leads("models/orders.sql", "as pa"), ["models/stg_payments.sql:1:amount"]);
    assert!(shop.leads("models/last.sql", "sel").is_empty());
    for file in ["models/stg_orders.sql", "models/stg_payments.sql", "models/orders.sql", "models/last.sql"] { assert!(shop.wrong(file).is_empty(), "{file}: {:?}", shop.wrong(file)); }
}

#[test]
fn usages_lineage_and_what_yaml_says() {
    let shop = sample();
    assert_eq!(shop.usages("models/stg_orders.sql", "id as ord"), ["models/last.sql:1:order_id names", "models/orders.sql:6:order_id shared", "models/schema_orders.yml:4:order_id", "models/stg_orders.sql:5:order_id"]);
    assert_eq!(shop.usages("models/last.sql", "twi"), ["models/last.sql:1:twice", "models/orders.sql:3:twice"]);
    shop.with(|columns, graph| {
        let root = |file: &str, column: &str| Root { id: graph.at(&shop.path(file), 0).unwrap(), column: column.into() };
        assert_eq!(columns.next(&root("models/last.sql", "four"), false).unwrap(), [root("models/orders.sql", "twice")]);
        assert_eq!(columns.next(&root("models/orders.sql", "twice"), false).unwrap(), [root("models/stg_orders.sql", "total")]);
        assert_eq!(columns.next(&root("seeds/raw_orders.csv", "total"), true).unwrap(), [root("models/stg_orders.sql", "total")]);
        assert_eq!(columns.next(&root("models/stg_orders.sql", "total"), true).unwrap(), [root("models/orders.sql", "total"), root("models/orders.sql", "twice")]);
        let source = Id::Source { source: "raw".into(), table: "payments".into() };
        assert_eq!(columns.next(&Root { id: source, column: "amount".into() }, true).unwrap(), [root("models/stg_payments.sql", "amount")]);
        assert_eq!(columns.told(&root("models/last.sql", "order_id")), (None, Some("One order.".into())));
        assert_eq!(columns.told(&root("models/stg_payments.sql", "payment_id")), (Some("bigint".into()), Some("Its number.".into())), "of the column it is under another name");
        assert!(columns.has(&root("models/last.sql", "four")) && !columns.has(&root("models/last.sql", "five")));
    });
}

#[test]
fn names_of_one_query_and_what_is_wrong_in_yaml() {
    let shop = shop(&[
        ("seeds/a.csv", "id,total\n"), ("models/m.sql", "with src as (select * from {{ ref('a') }}), more as (select x.id from src x)\nselect more.id, src.total from src join more on more.id = src.id\n"),
        ("models/s.yml", "models:\n  - name: m\n    columns:\n      - name: id\n      - name: amount\n  - name: gone\nseeds:\n  - name: a\n    columns: [{name: ID}]\n"),
    ]);
    assert_eq!(shop.leads("models/m.sql", "from sr"), ["models/m.sql:1:src"]);
    assert_eq!(shop.leads("models/m.sql", "select x"), ["models/m.sql:1:x"]);
    assert_eq!(shop.usages("models/m.sql", "with sr"), ["models/m.sql:1:src", "models/m.sql:1:src", "models/m.sql:2:src", "models/m.sql:2:src", "models/m.sql:2:src"]);
    assert_eq!(shop.wrong("models/s.yml"), ["amount: m has no column amount. It has id, total", "gone: No model, seed or snapshot is named gone"]);
    shop.with(|columns, _| {
        let found = |after: &str| columns.at(&shop.path("models/m.sql"), shop.text("models/m.sql").find(after).unwrap() + after.len()).unwrap();
        assert_eq!(columns.documentation(&found("with sr")), "**src** · a name of this query\n\nColumns: `id`, `total`");
        assert_eq!(columns.documentation(&found("src.to")), "**total** · column of seed `a`");
    });
}

#[test]
fn a_missing_name_is_wrong_only_where_that_is_sure() {
    let with = |sql: &str| {
        let shop = shop(&[("seeds/a.csv", "id,total\n"), ("seeds/b.csv", "id,name\n"), ("models/s.yml", SOURCES), ("models/m.sql", sql), ("macros/k.sql", "{% macro k(c) %}{{ c }}{% endmacro %}")]);
        shop.wrong("models/m.sql")
    };
    assert_eq!(with("select totl from {{ ref('a') }}"), ["totl: No column totl in a. It has id, total"]);
    assert_eq!(with("select x.totl from {{ ref('a') }} x"), ["totl: No column totl in x. It has id, total"]);
    assert_eq!(with("with c as (select id from {{ ref('a') }}) select total from c"), ["total: No column total in c. It has id"]);
    assert_eq!(with("select id from {{ ref('a') }} where missing = 1 order by gone"), ["missing: No column missing in a. It has id, total", "gone: No column gone in a. It has id, total"]);
    assert_eq!(with("select a.id from {{ ref('a') }} a join {{ ref('b') }} b on a.id = b.idd"), ["idd: No column idd in b. It has id, name"]);
    assert_eq!(with("select 1 from {{ ref('gone') }}"), ["gone: No model, seed or snapshot is named gone"]);
    assert_eq!(with("select 1 from {{ source('raw', 'gone') }}"), ["gone: No YAML of this project declares the source raw.gone"]);
    for right in [
        "select anything from {{ source('raw', 'payments') }}", "select x from other.table", "select {{ k('totl') }}, id from {{ ref('a') }}",
        "with c as (select {{ k('id') }} from {{ ref('a') }}) select what from c", "select extract(year from id), date_trunc('day', id), date_part(year, id), current_date from {{ ref('a') }}",
        "select id, total as t, t + 1 as u from {{ ref('a') }} where t > 1 group by all having u > 1", "select * from {{ ref('a') }} where exists (select 1 from {{ ref('b') }} b where b.id = a.id and total > 1)",
        "select list_transform([1], x -> x + id) as l from {{ ref('a') }}", "select a from {{ ref('a') }}", "select \"ID\", Total from {{ ref('a') }}",
        "select id, u.v from {{ ref('a') }}, unnest([1]) as u(v)", "select g from {{ ref('a') }}, generate_series(1, 2) as g", "select o.id, l.top from {{ ref('b') }} o left join lateral (select total as top from {{ ref('a') }} where id = o.id) l on true",
        "with recursive r as (select id, 1 as n from {{ ref('a') }} union all select id, n + 1 from r) select id, n from r",
        "select * from (select id, row_number() over (partition by total order by id) as rn from {{ ref('a') }}) where rn = 1", "select id from {{ ref('a') }} qualify row_number() over (order by total) = 1",
        "{% set cols = ['a', 'b'] %}\nselect id{% for c in cols %}, sum(total) as {{ c }}_total{% endfor %} from {{ ref('a') }} group by 1",
        "select {% for c in ['x', 'y'] %} {{ c }}{% if not loop.last %},{% endif %} {% endfor %} from {{ ref('a') }}",
        "select id from {{ ref('a') }}\n{% if is_incremental() %}\n where total > (select max(total) from {{ this }})\n{% endif %}",
        "{% if x %} select id from {{ ref('a') }} {% else %} select total from {{ ref('a') }} {% endif %}", "this is no sql {{ ref('a') }}", "",
    ] { assert!(with(right).is_empty(), "{right}: {:?}", with(right)); }
}

#[test]
fn stars_unions_snapshots_and_python() {
    let shop = shop(&[
        ("seeds/a.csv", "\u{feff}id,total,name\n"), ("seeds/semi.csv", "id;total\n"), ("seeds/empty.csv", ""),
        ("models/less.sql", "select * exclude (total) from {{ ref('a') }}"), ("models/other.sql", "select * exclude (total) replace (upper(name) as name) from {{ ref('a') }}"),
        ("models/named.sql", "select id, x.name from {{ ref('a') }} x union all select total, name from {{ ref('a') }}"),
        ("models/both.sql", "select * from {{ ref('a') }} join {{ ref('less') }} using (id)"),
        ("models/lost.sql", "select *, 1 + 1 from {{ ref('a') }}"), ("models/py.py", "def model(dbt, session):\n    return dbt.ref('a')\n"), ("models/of_py.sql", "select *, 1 as one from {{ ref('py') }}"),
        ("models/py.yml", "models:\n  - name: py\n    columns:\n      - name: said\n"),
        ("models/cte.sql", "with r(x, y) as (select id, name from {{ ref('a') }}) select x, y from r"),
        ("models/one.sql", "select * from {{ ref('two') }}"), ("models/two.sql", "select *, 1 as n from {{ ref('one') }}"),
        ("snapshots/s.sql", "{% snapshot old %}\nselect id from {{ ref('a') }}\n{% endsnapshot %}\n{% snapshot new %}\nselect name from {{ ref('a') }}\n{% endsnapshot %}\n"), ("models/of_new.sql", "select name, dbt_valid_to from {{ ref('new') }}"),
        ("tests/t.sql", "select * from {{ ref('less') }} where nam is null"), ("models/broken.sql", "select id frm {{ ref('a') "),
    ]);
    assert_eq!(shop.columns("seeds/a.csv"), "id total name");
    assert_eq!(shop.columns("seeds/semi.csv"), " +");
    assert_eq!(shop.columns("models/less.sql"), "id name");
    assert_eq!(shop.columns("models/other.sql"), "id name");
    assert_eq!(shop.columns("models/named.sql"), "id name");
    assert_eq!(shop.columns("models/both.sql"), "id total name");
    assert_eq!(shop.columns("models/lost.sql"), "id total name +");
    assert_eq!(shop.columns("models/of_py.sql"), "said one +");
    assert_eq!(shop.columns("models/cte.sql"), "x y");
    assert_eq!(shop.columns("models/broken.sql"), " +");
    assert!(shop.columns("models/one.sql").ends_with('+') && shop.columns("models/two.sql").ends_with('+'), "models that need each other");
    assert_eq!(shop.leads("models/of_new.sql", "select na"), ["snapshots/s.sql:5:name"]);
    assert!(shop.wrong("models/of_new.sql").is_empty());
    assert_eq!(shop.wrong("tests/t.sql"), ["nam: No column nam in less. It has id, name"]);
    shop.with(|columns, graph| {
        let root = |file: &str, column: &str| Root { id: graph.at(&shop.path(file), 0).unwrap(), column: column.into() };
        assert_eq!(columns.next(&root("models/named.sql", "id"), false).unwrap(), [root("seeds/a.csv", "id"), root("seeds/a.csv", "total")]);
    });
}

#[test]
fn what_can_be_written_at_the_caret() {
    let shop = sample();
    let offer = |sql: &str| {
        let at = sql.find('|').unwrap();
        let text = sql.replacen('|', "", 1);
        let from = text[..at].rfind(|c: char| !c.is_alphanumeric() && c != '_').map_or(0, |i| i + 1);
        std::fs::write(shop.path("models/last.sql"), &text).unwrap();
        let project = Project::read(shop.root.path(), shop.root.path(), &[], &Map::new(), &mut super::super::Cache::default(), &|| true).unwrap();
        let shop = Shop { root: tempfile::tempdir().unwrap(), project };
        let path = sample_path(&shop.project);
        shop.with(|columns, _| columns.offer(&path, from..at)).map(|o| (o.columns.iter().map(|(c, w, _)| if w.is_empty() { c.clone() } else { format!("{w}.{c}") }).collect::<Vec<_>>().join(" "), o.relations.join(" ")))
    };
    let some = |columns: &str, relations: &str| Some((columns.to_owned(), relations.to_owned()));
    let all = "stg_orders.order_id stg_orders.customer stg_orders.total";
    assert_eq!(offer("select | from {{ ref('stg_orders') }}"), some(all, ""));
    assert_eq!(offer("select order_id, cu| from {{ ref('stg_orders') }}"), some(all, ""));
    assert_eq!(offer("select o.| from {{ ref('stg_orders') }} o"), some("order_id customer total", ""));
    assert_eq!(offer("select o.cu| from {{ ref('stg_orders') }} o join {{ ref('stg_payments') }} p using (order_id)"), some("order_id customer total", ""));
    assert_eq!(offer("select 1 from {{ ref('stg_orders') }} o where |"), some("o.order_id o.customer o.total", "o"));
    assert_eq!(offer("select sum(| from {{ ref('stg_orders') }} o"), some("o.order_id o.customer o.total", "o"));
    assert_eq!(offer("select case when | from {{ ref('stg_orders') }} o"), some("o.order_id o.customer o.total", "o"));
    assert_eq!(offer("with c as (select total as t from {{ ref('stg_orders') }}) select | from c"), some("c.t", "c"));
    assert_eq!(offer("with c as (select | from {{ ref('stg_orders') }}) select 1 from c"), some(all, ""));
    assert_eq!(offer("with c as (select 1 as t) select * from |"), some("", "c"));
    assert_eq!(offer("select * exclude (|) from {{ ref('stg_orders') }}"), some(all, ""));
    assert_eq!(offer("select 1 from {{ ref('stg_orders') }} o join {{ ref('stg_payments') }} p on o.order_id = p.|"), some("payment_id amount order_id", ""));
}
fn sample_path(project: &Project) -> PathBuf { project.nodes.iter().find(|n| n.name == "last").unwrap().path.clone() }

/// `shop` after what `ask` changes in it, file by file.
fn renamed(shop: &Shop, ask: impl FnOnce(&Columns, &dyn Fn(&Path) -> Option<String>) -> Result<super::super::rename::Renaming, String>) -> Result<Vec<String>, String> {
    let read = |path: &Path| super::super::read_text(path);
    let done = shop.with(|columns, _| ask(columns, &read))?;
    let mut out: Vec<String> = Vec::new();
    for e in &done.edits {
        let relative = e.at.path.strip_prefix(shop.root.path()).unwrap().to_string_lossy().replace('\\', "/");
        let line = shop.text(&relative).split('\n').nth(e.at.place.line as usize).unwrap().to_owned();
        assert_eq!(line[e.at.place.start as usize..e.at.place.end as usize], e.was);
        out.push(format!("{relative}:{} {}→{}", e.at.place.line + 1, e.was, e.text));
    }
    out.extend(done.moves.iter().map(|(a, b)| format!("{} → {}", a.file_name().unwrap().to_string_lossy(), b.file_name().unwrap().to_string_lossy())));
    out.extend(done.notes.iter().filter(|n| !n.starts_with("Names that") && !n.starts_with("The warehouse")).cloned());
    Ok(out)
}
fn column(shop: &Shop, file: &str, after: &str, to: &str) -> Result<Vec<String>, String> {
    let at = shop.text(file).find(after).unwrap() + after.len();
    renamed(shop, |columns, read| super::super::rename::column(&shop.project, columns, read, &columns.at(&shop.path(file), at).unwrap(), to))
}

#[test]
fn a_new_name_for_a_column() {
    let shop = sample();
    // Written with "as", from where it is made to all who read it.
    assert_eq!(column(&shop, "models/orders.sql", "as tw", "double").unwrap(), ["models/last.sql:1 twice→double", "models/orders.sql:3 twice→double"]);
    // Only selected: it gets a name of its own, and whoever passes it on keeps the one it had.
    assert_eq!(column(&shop, "models/orders.sql", "o.to", "sum").unwrap(), ["models/orders.sql:3 total→sum", "models/stg_orders.sql:5 total→total as sum"]);
    assert_eq!(column(&shop, "models/orders.sql", "sum(p.am", "euros").unwrap(), ["models/orders.sql:4 amount→euros", "models/stg_payments.sql:1 amount→amount as euros"]);
    assert_eq!(column(&shop, "models/last.sql", "pa", "payed").unwrap(), ["models/last.sql:1 paid→payed as paid", "models/orders.sql:4 paid→payed"]);
    // In a seed, and one that has it from a source.
    assert_eq!(column(&shop, "seeds/raw_orders.csv", "id,\"cust", "who").unwrap(), ["models/stg_orders.sql:5 customer→who as customer", "seeds/raw_orders.csv:1 customer→who"]);
    assert_eq!(column(&shop, "models/stg_payments.sql", "select id as payment_id, am", "euros").unwrap(), ["models/orders.sql:4 amount→euros", "models/stg_payments.sql:1 amount→amount as euros"]);
    assert_eq!(column(&shop, "models/stg_orders.sql", "with so", "src").unwrap(), ["models/stg_orders.sql:2 source→src", "models/stg_orders.sql:5 source→src"]);
    let refused = |file: &str, after: &str, to: &str| column(&shop, file, after, to).unwrap_err();
    assert!(refused("models/stg_orders.sql", "as ord", "nr").contains("using"));
    assert_eq!(refused("models/orders.sql", "as tw", "paid"), "There is a column paid already");
    assert!(refused("models/orders.sql", "as tw", "a b").contains("plain SQL name"));
    assert!(refused("models/stg_payments.sql", "select i", "x").contains("source"));
    assert!(refused("models/stg_orders.sql", "with so", "id").contains("already"));
}

#[test]
fn a_new_name_for_a_model_macro_source_or_text() {
    let shop = shop(&[
        ("models/a.sql", "select {{ cents('x') }} as x, 1 as n"), ("models/b.sql", "select * from {{ ref('a') }} join {{ ref(\"shop\", \"a\") }} using (x) join {{ source('raw', 'pay') }} p on true"), ("models/c.py", "def model(dbt, s):\n    return dbt.ref('a')\n"),
        ("models/s.yml", "sources:\n  - name: raw\n    tables:\n      - name: pay\n      - name: 'other'\n        identifier: x\nmodels:\n  - name: a\n    description: \"{{ doc('about') }}\"\nunit_tests:\n  - name: t\n    model: a\n    given: [{input: ref('a')}]\nmacros:\n  - name: cents\n"),
        ("models/d.md", "{% docs about %}\nText.\n{% enddocs %}\n"), ("models/other_v1.sql", "select 1 as x"), ("models/other_v2.sql", "select 1 as x"),
        ("models/v.yml", "models:\n  - name: other\n    versions: [{v: 1}, {v: 2}]\n"),
        ("macros/cents.sql", "{% macro cents(c) %}{{ adapter.dispatch('cents')(c) }}{% endmacro %}\n{% macro default__cents(c) %}{{ c }}{% endmacro %}\n{% macro duckdb__cents(c) %}{{ c }}{% endmacro %}"),
        ("selectors.yml", "selectors: [{name: a}]"),
    ]);
    let rename = |mention: Mention, to: &str| renamed(&shop, |_, read| super::super::rename::named(&shop.project, read, &mention, &shop.path("models/b.sql"), to, &|| true));
    let node = |name: &str| Mention::Ref { package: None, name: name.into(), version: None };
    assert_eq!(rename(node("a"), "first").unwrap(), ["models/b.sql:1 a→first", "models/b.sql:1 a→first", "models/c.py:2 a→first", "models/s.yml:8 a→first", "models/s.yml:12 a→first", "models/s.yml:13 a→first", "a.sql → first.sql", "selectors.yml writes a too: look there yourself."]);
    assert_eq!(rename(node("other"), "one").unwrap(), ["models/v.yml:2 other→one", "other_v1.sql → one_v1.sql", "other_v2.sql → one_v2.sql"]);
    assert_eq!(rename(node("a"), "b").unwrap_err(), "There is a model, seed or snapshot b already");
    let cents = ["macros/cents.sql:1 cents→euros", "macros/cents.sql:1 cents→euros", "macros/cents.sql:2 default__cents→default__euros", "macros/cents.sql:3 duckdb__cents→duckdb__euros", "models/a.sql:1 cents→euros", "models/s.yml:15 cents→euros"];
    let call = |name: &str| Mention::Macro { package: None, name: name.into() };
    assert_eq!(rename(call("cents"), "euros").unwrap(), cents);
    assert_eq!(rename(call("default__cents"), "default__euros").unwrap(), cents);
    assert_eq!(rename(Mention::Source { source: "raw".into(), table: "pay".into() }, "payments").unwrap(), ["models/b.sql:1 pay→payments", "models/s.yml:4 pay→payments\n        identifier: pay"]);
    assert_eq!(rename(Mention::Source { source: "raw".into(), table: "other".into() }, "x").unwrap(), ["models/s.yml:5 other→x"]);
    assert_eq!(rename(Mention::Doc { package: None, name: "about".into() }, "text").unwrap(), ["models/d.md:1 about→text", "models/s.yml:9 about→text"]);
    assert!(rename(node("nobody"), "x").is_err() && rename(node("a"), "x y").is_err() && rename(node("a"), "a").is_err());
}
