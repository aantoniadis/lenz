//! The schema diagram: where the tables stand, and what its commands do, through the command seam.
use super::*;
use crate::connections::Kind;
use crate::dash::board::Side;
use crate::diagram::{Diagram, Do, layout};
use lenz_content::field_edit::Command as FieldEdit;

/// A table named `name` with an `id` key and a column per reference, (column, table): to that table's `id`.
fn table(kind: Kind, name: &str, references: &[(&str, &str)]) -> Arc<meta::TableInfo> {
    let column = |name: &str| meta::ColumnInfo { name: name.into(), data_type: "INTEGER".into(), not_null: false, default: None };
    Arc::new(meta::TableInfo {
        table: meta::TableRef::of_catalog(kind, name),
        columns: std::iter::once("id").chain(references.iter().map(|r| r.0)).map(column).collect(),
        primary_key: vec!["id".into()],
        foreign_keys: references.iter().map(|(column, to)| meta::ForeignKey { name: format!("fk_{column}"), columns: vec![(*column).into()], table: (*to).into(), references: vec!["id".into()] }).collect(),
        ..meta::TableInfo::default()
    })
}

fn diagram(kind: Kind, tables: &[(&str, &[(&str, &str)])]) -> Diagram {
    let tables: Vec<_> = tables.iter().map(|(name, references)| table(kind, name, references)).collect();
    Diagram::new("Schema".into(), "c", kind, &tables, String::new())
}

fn index(d: &Diagram, name: &str) -> usize { d.tables.iter().position(|t| t.name == name).unwrap_or_else(|| panic!("no table {name}")) }

/// Two tables that cover each other, if any.
fn overlap(at: &[(i32, i32)], sizes: &[(i32, i32)]) -> Option<(usize, usize)> {
    (0..at.len()).flat_map(|a| (a + 1..at.len()).map(move |b| (a, b))).find(|&(a, b)| {
        at[a].0 < at[b].0 + sizes[b].0 && at[b].0 < at[a].0 + sizes[a].0 && at[a].1 < at[b].1 + sizes[b].1 && at[b].1 < at[a].1 + sizes[a].1
    })
}

fn sizes(d: &Diagram) -> Vec<(i32, i32)> { (0..d.tables.len()).map(|i| d.size(i)).collect() }

fn apart(d: &Diagram, a: usize, b: usize) -> f32 {
    let middle = |i: usize| (d.at[i].0 as f32 + d.size(i).0 as f32 / 2.0, d.at[i].1 as f32 + d.size(i).1 as f32 / 2.0);
    (middle(a).0 - middle(b).0).hypot(middle(a).1 - middle(b).1)
}

/// Numbers that look random and are the same each time.
fn numbers(mut seed: u64) -> impl FnMut(usize) -> usize {
    move |below| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) as usize % below }
}

#[test]
fn the_layout_is_the_same_each_time_and_no_two_tables_overlap() {
    // 300 tables of many sizes: most reference one or two others, some themselves, rings among them, and 20 none.
    let mut next = numbers(7);
    let sizes: Vec<(i32, i32)> = (0..300).map(|_| (24 + 2 * next(30) as i32, 7 + 5 * next(12) as i32)).collect();
    let mut edges: Vec<(usize, usize)> = (0..280).flat_map(|i| { let to = [next(280), next(280)]; to.into_iter().take(1 + i % 2).map(move |to| (i, to)) }).filter(|(a, b)| a != b).collect();
    edges.sort_unstable();
    edges.dedup();
    let at = layout(&sizes, &edges);
    assert_eq!(at, layout(&sizes, &edges));
    assert_eq!(overlap(&at, &sizes), None);
    assert!(at.iter().all(|&(x, y)| x >= 0 && y >= 0), "from the top left corner");
    // The tables with no link stand under all the others.
    let low = (0..280).map(|i| at[i].1 + sizes[i].1).max().unwrap();
    assert!((280..300).all(|i| at[i].1 > low));
}

#[test]
fn a_table_stands_right_of_what_it_references_and_nearer_to_it_than_to_the_rest() {
    // Three shops that know nothing of each other: a customer's orders, their items, and what was paid.
    let names: Vec<String> = (0..3).flat_map(|n| ["customers", "orders", "items", "payments", "refunds"].map(|t| format!("{t}_{n}"))).collect();
    let references: Vec<Vec<(&str, &str)>> = (0..15).map(|i| match i % 5 { 0 => vec![], 1 => vec![("customer_id", names[i - 1].as_str())], 2 | 3 => vec![("order_id", names[i / 5 * 5 + 1].as_str())], _ => vec![("payment_id", names[i - 1].as_str())] }).collect();
    let tables: Vec<(&str, &[(&str, &str)])> = names.iter().zip(&references).map(|(n, r)| (n.as_str(), r.as_slice())).collect();
    let d = diagram(Kind::Sqlite, &tables);
    assert_eq!(d.links.len(), 12);
    assert_eq!(overlap(&d.at, &sizes(&d)), None);
    for l in &d.links { assert!(d.at[l.from].0 >= d.at[l.to].0 + d.size(l.to).0, "{} is right of {}", d.tables[l.from].name, d.tables[l.to].name); }
    let related: Vec<f32> = d.links.iter().map(|l| apart(&d, l.from, l.to)).collect();
    let shop = |i: usize| d.tables[i].name.rsplit('_').next().map(str::to_owned);
    let strangers: Vec<f32> = (0..15).flat_map(|a| (0..15).map(move |b| (a, b))).filter(|&(a, b)| shop(a) != shop(b)).map(|(a, b)| apart(&d, a, b)).collect();
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    assert!(mean(&related) * 1.5 < mean(&strangers), "related {} apart, strangers {}", mean(&related), mean(&strangers));
    // Each shop's tables are one group: no other shop's table stands among them.
    let span = |n: &str| { let own: Vec<usize> = (0..15).filter(|&i| shop(i).as_deref() == Some(n)).collect(); (own.iter().map(|&i| d.at[i].0).min().unwrap(), own.iter().map(|&i| d.at[i].0 + d.size(i).0).max().unwrap(), own.iter().map(|&i| d.at[i].1).min().unwrap(), own.iter().map(|&i| d.at[i].1 + d.size(i).1).max().unwrap()) };
    let (a, b) = (span("0"), span("1"));
    assert!(a.1 <= b.0 || b.1 <= a.0 || a.3 <= b.2 || b.3 <= a.2, "{a:?} and {b:?} are apart");
}

#[test]
fn rings_self_references_tables_alone_and_no_table_at_all_get_places() {
    assert_eq!(layout(&[], &[]), []);
    assert_eq!(layout(&[(30, 12)], &[]), [(0, 0)]);
    // A ring of three, a pair that reference each other, and a table that references itself.
    let d = diagram(Kind::Sqlite, &[("a", &[("b_id", "b")]), ("b", &[("c_id", "c")]), ("c", &[("a_id", "a")]), ("left", &[("right_id", "right")]), ("right", &[("left_id", "left")]), ("tree", &[("parent_id", "tree")]), ("alone", &[])]);
    assert_eq!(d.links.len(), 6);
    assert_eq!(overlap(&d.at, &sizes(&d)), None);
    let (tree, alone, low) = (index(&d, "tree"), index(&d, "alone"), ["a", "b", "c", "left", "right"].map(|n| index(&d, n)).iter().map(|&i| d.at[i].1 + d.size(i).1).max().unwrap());
    assert!(d.at[tree].1 > low && d.at[alone].1 > low, "a table related to itself alone stands with those related to none");
    assert_eq!(d.relations(tree), [(d.links.iter().position(|l| l.from == tree).unwrap(), tree, true)]);
    // Thirty tables and no link: rows of them, not one line.
    let at = layout(&[(40, 7); 30], &[]);
    assert_eq!(overlap(&at, &[(40, 7); 30]), None);
    let (columns, rows) = (at.iter().map(|p| p.0).collect::<std::collections::BTreeSet<_>>().len(), at.iter().map(|p| p.1).collect::<std::collections::BTreeSet<_>>().len());
    assert!(columns > 2 && rows > 2, "{columns} columns, {rows} rows");
}

#[test]
fn a_reference_finds_its_table_by_schema_and_links_every_column_of_its_key() {
    // Two schemas with the same names: a reference by name alone means the table beside the referencing one.
    let d = diagram(Kind::Duckdb, &[("a.users", &[]), ("b.users", &[]), ("a.orders", &[("user_id", "users")]), ("b.orders", &[("user_id", "users")]), ("b.notes", &[("order_id", "a.orders"), ("gone_id", "gone")])]);
    let link = |from: &str, to: &str| d.links.iter().any(|l| l.from == index(&d, from) && l.to == index(&d, to));
    assert!(link("a.orders", "a.users") && link("b.orders", "b.users") && link("b.notes", "a.orders"));
    assert_eq!(d.links.len(), 3, "a reference to a table that is not shown has no link");
    let key = meta::ForeignKey { name: "fk".into(), columns: vec!["year".into(), "number".into()], table: "invoices".into(), references: vec!["year".into(), "no".into()] };
    let lines = Arc::new(meta::TableInfo { foreign_keys: vec![key], ..(*table(Kind::Sqlite, "lines", &[])).clone() });
    let d = Diagram::new("Schema".into(), "c", Kind::Sqlite, &[table(Kind::Sqlite, "invoices", &[]), lines], String::new());
    assert_eq!(d.links[0].columns, [("year".into(), "year".into()), ("number".into(), "no".into())]);
    assert_eq!(d.link_text(0), "lines.(year, number) → invoices.(year, no)");
}

#[test]
fn the_most_referenced_tables_have_colours_and_a_large_schema_opens_as_names() {
    let names: Vec<String> = (0..30).map(|i| format!("t{i:02}")).collect();
    // Each table references the first; every third the second too.
    let references: Vec<Vec<(&str, &str)>> = (0..30).map(|i| match i { 0 | 1 => vec![], i if i % 3 == 0 => vec![("a_id", "t00"), ("b_id", "t01")], _ => vec![("a_id", "t00")] }).collect();
    let all: Vec<(&str, &[(&str, &str)])> = names.iter().zip(&references).map(|(n, r)| (n.as_str(), r.as_slice())).collect();
    let d = diagram(Kind::Sqlite, &all);
    assert_eq!((d.hue[0], d.hue[1], d.hue[2]), (Some(0), Some(1), None));
    assert!(d.all_collapsed(), "30 tables open as their names");
    assert_eq!(d.size(0).1, crate::diagram::HEAD);
    let d = diagram(Kind::Sqlite, &all[..24]);
    assert!(d.collapsed.iter().all(|c| !c), "24 open with their columns");
    assert_eq!(d.size(2), (crate::diagram::CHAR * 19, crate::diagram::HEAD + 2 * crate::diagram::ROW + 2), "a_id INTEGER, its marks and its edges");
    assert_eq!(d.summary(3), "t03 · 3 columns · references t00, t01");
    assert_eq!(d.summary(1), "t01 · 1 column · referenced by t03, t06, t09, t12 and 3 more");
    assert_eq!(d.counts(), "24 tables · 29 references");
}

const STORE: &str = "create table customers(id integer primary key, name text);
    create table orders(id integer primary key, customer_id integer references customers(id), placed text);
    create table products(id integer primary key, name text);
    create table items(order_id integer references orders(id), product_id integer references products(id), n integer, primary key(order_id, product_id));
    create table notes(id integer primary key, body text);";

/// The store's diagram in front: customers 0, items 1, notes 2, orders 3, products 4.
fn store() -> Fixture {
    let mut f = fixture(&[("store", STORE)]);
    assert_eq!(f.sql.ready(&Command::SchemaDiagram, &f.editor), Err("Select a connection in the Database panel first"));
    assert_eq!(f.sql.ready(&Command::Diagram(Do::Arrange), &f.editor), Err("Open the Schema Diagram first"));
    f.run(Command::FocusPanel);
    f.run(Command::PanelToggle(row_at(&f.sql, "store")));
    f.run(Command::PanelToggle(row_at(&f.sql, "Schema")));
    f.settle(|s, _| s.panel().rows().iter().any(|r| r.label == "orders"));
    f.run(Command::SchemaDiagram);
    f.settle(|s, _| s.diagram().is_some());
    f
}

impl Fixture {
    fn diagram(&self) -> &Diagram { self.sql.diagram().expect("the diagram in front") }
    fn does(&mut self, what: Do) { self.run(Command::Diagram(what)); }
}

#[test]
fn the_schema_diagram_reads_tables_keys_and_references_and_holds_the_commands() {
    let mut f = store();
    let d = f.diagram().clone();
    assert_eq!((d.title.as_str(), d.note.as_str(), f.sql.dialog()), ("Schema of store", "", None));
    assert_eq!(d.tables.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["customers", "items", "notes", "orders", "products"]);
    assert_eq!(d.tables[3].columns[0], ("id".into(), "INTEGER".into(), true, false));
    assert_eq!(d.tables[3].columns[1], ("customer_id".into(), "INTEGER".into(), false, true));
    let mut links: Vec<String> = (0..d.links.len()).map(|l| d.link_text(l)).collect();
    links.sort();
    assert_eq!(links, ["items.order_id → orders.id", "items.product_id → products.id", "orders.customer_id → customers.id"]);
    assert_eq!((d.selected, d.collapsed.contains(&true), overlap(&d.at, &sizes(&d))), (None, false, None));
    // Its own commands lead the menu, and what it covers waits until it is closed.
    let menu = f.sql.menu(&f.editor);
    assert_eq!(menu.iter().take(crate::diagram::MENU.len()).map(|m| m.0.clone()).collect::<Vec<_>>(), crate::diagram::MENU);
    assert_eq!(menu.iter().find(|m| m.0 == Command::Diagram(Do::Open)).unwrap().1, Err("Select a table first"));
    assert_eq!(menu.iter().find(|m| m.0 == Command::Diagram(Do::Arrange)).unwrap().1, Ok(()));
    assert_eq!(f.sql.availability(&Command::NewConsole, &f.editor), Err("Close the Schema Diagram first"));
    assert_eq!(f.sql.run(Command::TogglePanel, &mut f.editor), Err("Close the Schema Diagram first"));
    assert_eq!(menu_group(&Command::Diagram(Do::Arrange)), "Schema Diagram");
    // Chosen from the menu, a command of the diagram runs on it.
    f.does(Do::Select(Some(3)));
    f.run(Command::ShowCommands);
    let at = f.sql.menu(&f.editor).iter().position(|m| m.0 == Command::Diagram(Do::Toggle(None))).unwrap();
    f.run(Command::MenuPick(at));
    assert_eq!((f.sql.dialog(), f.diagram().collapsed[3]), (None, true));
    // Schema Diagram again closes it; Esc does too.
    f.run(Command::SchemaDiagram);
    assert!(f.sql.diagram().is_none());
    assert_eq!(f.sql.availability(&Command::NewConsole, &f.editor), Ok(()));
    f.run(Command::SchemaDiagram);
    f.settle(|s, _| s.diagram().is_some());
    f.does(Do::Back);
    assert!(f.sql.diagram().is_none());
}

#[test]
fn the_diagram_moves_between_tables_follows_references_and_opens_one() {
    let mut f = store();
    // The arrows go to the nearest table that way; with none selected, to the first.
    f.does(Do::Go(Side::Right));
    assert_eq!(f.diagram().selected, Some(0));
    f.does(Do::Go(Side::Right));
    assert_eq!(f.diagram().selected, Some(3), "orders stand right of customers");
    f.does(Do::Go(Side::Left));
    assert_eq!(f.diagram().selected, Some(0));
    // By name: the next, the last, the first.
    f.does(Do::Step(Move::Down));
    f.does(Do::Step(Move::Last));
    assert_eq!(f.diagram().selected, Some(4));
    f.does(Do::Step(Move::Down));
    assert_eq!(f.diagram().selected, Some(4));
    f.does(Do::Step(Move::First));
    assert_eq!(f.diagram().selected, Some(0));
    // A table's related tables: those it references, then those that reference it.
    f.does(Do::Select(Some(3)));
    let related: Vec<(usize, bool)> = f.diagram().relations(3).iter().map(|r| (r.1, r.2)).collect();
    assert_eq!(related, [(0, true), (1, false)]);
    assert_eq!(f.diagram().marked(), None);
    f.does(Do::Relation(true));
    assert_eq!(f.diagram().marked().map(|l| f.diagram().link_text(l)).as_deref(), Some("orders.customer_id → customers.id"));
    f.does(Do::Relation(true));
    f.does(Do::Relation(true));
    f.does(Do::Relation(false));
    assert_eq!(f.diagram().relation, Some(1), "around, and back");
    f.does(Do::Follow(None));
    assert_eq!((f.diagram().selected, f.diagram().relation), (Some(1), None));
    // A reference's own column goes to the other end.
    let to_products = f.diagram().links.iter().position(|l| l.to == 4).unwrap();
    f.does(Do::Follow(Some(to_products)));
    assert_eq!(f.diagram().selected, Some(4));
    f.does(Do::Follow(Some(to_products)));
    assert_eq!(f.diagram().selected, Some(1), "from the referenced table, back to the one that references it");
    f.does(Do::Select(Some(2)));
    assert_eq!(f.sql.availability(&Command::Diagram(Do::Follow(None)), &f.editor), Err("This table references no other, and none references it"));
    f.does(Do::Select(None));
    assert_eq!(f.sql.availability(&Command::Diagram(Do::Relation(true)), &f.editor), Err("Select a table first"));
    assert_eq!(f.sql.availability(&Command::Diagram(Do::Select(Some(9))), &f.editor), Err("No such table"));
    // Enter opens the selected table as a table view, under the diagram, which closes.
    f.does(Do::Select(Some(1)));
    f.does(Do::Open);
    f.settle(|s, e| s.results(e).and_then(Results::shown).is_some_and(|r| r.state == State::Done) && !s.busy());
    assert!(f.sql.diagram().is_none());
    assert!(active_file(&f.editor).unwrap().ends_with(".tables/items.sql"));
}

#[test]
fn tables_collapse_make_room_move_and_stay_where_they_were_left() {
    let mut f = store();
    let open = sizes(f.diagram());
    f.does(Do::Toggle(Some(3)));
    assert_eq!((f.diagram().collapsed[3], f.diagram().size(3).1), (true, crate::diagram::HEAD));
    f.does(Do::Select(Some(3)));
    f.does(Do::Toggle(None));
    assert_eq!(sizes(f.diagram()), open);
    // All at once: names alone, arranged anew; then every column again.
    let arranged = f.diagram().arranged;
    f.does(Do::ToggleAll);
    assert!(f.diagram().all_collapsed() && f.diagram().arranged == arranged + 1);
    assert_eq!(overlap(&f.diagram().at, &sizes(f.diagram())), None);
    // A table dragged onto another: opening that one moves the dragged one out of its way.
    let (orders, size) = (f.diagram().at[3], f.diagram().size(3));
    f.does(Do::Move { table: 2, to: (orders.0, orders.1 + size.1 + 1) });
    f.does(Do::Toggle(Some(3)));
    assert_eq!(overlap(&f.diagram().at, &sizes(f.diagram())), None);
    assert!(f.diagram().at[2].1 >= orders.1 + f.diagram().size(3).1, "under the opened table");
    // Moved tables stay through Show / Hide All, and through closing; Arrange places them anew.
    f.does(Do::Move { table: 2, to: (900, 700) });
    f.does(Do::ToggleAll);
    f.does(Do::ToggleAll);
    f.does(Do::Toggle(Some(0)));
    assert_eq!((f.diagram().at[2], f.diagram().arranged), ((900, 700), arranged + 1));
    f.does(Do::Close);
    f.run(Command::SchemaDiagram);
    f.settle(|s, _| s.diagram().is_some());
    assert_eq!((f.diagram().at[2], f.diagram().collapsed.as_slice(), f.diagram().selected), ((900, 700), [true, false, false, false, false].as_slice(), Some(3)));
    f.does(Do::Arrange);
    assert_ne!(f.diagram().at[2], (900, 700));
    assert_eq!((f.diagram().arranged, overlap(&f.diagram().at, &sizes(f.diagram()))), (arranged + 2, None));
}

#[test]
fn finding_narrows_the_moves_to_the_tables_whose_name_holds_the_text() {
    let mut f = store();
    assert!(f.sql.text_field(&f.editor).is_none());
    f.does(Do::Find);
    assert_eq!(f.sql.text_field(&f.editor).map(|t| t.field), Some(TextField::DiagramFind));
    f.run(Command::Edit(FieldEdit::Insert("OR".into())));
    let d = f.diagram().clone();
    assert_eq!((d.find.as_str(), d.shown(), d.selected), ("OR", vec![3], Some(3)), "case ignored; the first found is selected");
    f.run(Command::Edit(FieldEdit::Edit { edit: lenz_content::line_edit::Edit::Backspace, extend: false }));
    assert_eq!(f.diagram().shown(), [0, 2, 3, 4], "customers, notes, orders, products");
    f.does(Do::EndFind);
    assert!(f.sql.text_field(&f.editor).is_none() && f.diagram().find == "O");
    f.does(Do::Step(Move::First));
    f.does(Do::Step(Move::Down));
    assert_eq!(f.diagram().selected, Some(2), "items is passed over");
    f.does(Do::Step(Move::Last));
    assert_eq!(f.diagram().selected, Some(4));
    f.does(Do::Find);
    f.run(Command::Edit(FieldEdit::Insert("x".into())));
    assert_eq!(f.sql.availability(&Command::Diagram(Do::Step(Move::Down)), &f.editor), Err("No table's name holds this"));
    assert_eq!(f.diagram().selected, Some(4), "nothing found leaves the selection");
    // Esc leaves the find first, then the diagram.
    f.does(Do::Back);
    assert!(f.sql.diagram().is_some_and(|d| d.find.is_empty() && !d.finding));
    f.does(Do::Back);
    assert!(f.sql.diagram().is_none());
}

/// Times placing 60, 300, 1000 and 3000 tables, with their names alone and with six columns each: run with
/// `-- --ignored --nocapture`.
#[test]
#[ignore = "a benchmark"]
fn layout_bench() {
    for n in [60, 300, 1000, 3000] {
        // Modules of 15 tables: each references one of its module's first five, some another of it, some the first table.
        let mut pick = numbers(n as u64);
        let mut edges = Vec::new();
        for i in 1..n {
            let (module, at) = (i / 15 * 15, i % 15);
            if at > 0 { edges.push((i, module + pick(at.min(5)))); }
            if at > 2 && pick(4) == 0 { edges.push((i, module + pick(at))); }
            if pick(9) == 0 { edges.push((i, 0)); }
        }
        for (what, size) in [("names", (40, 7)), ("columns", (56, 39))] {
            let sizes = vec![size; n];
            let mut ms: Vec<f64> = (0..11).map(|_| { let t = std::time::Instant::now(); std::hint::black_box(layout(&sizes, &edges)); t.elapsed().as_secs_f64() * 1e3 }).collect();
            ms.sort_by(f64::total_cmp);
            assert_eq!(overlap(&layout(&sizes, &edges), &sizes), None);
            println!("BENCH layout of {n:>4} tables, {:>4} references, {what:<7} median {:.2} ms, max {:.2}", edges.len(), ms[5], ms[10]);
        }
    }
}
