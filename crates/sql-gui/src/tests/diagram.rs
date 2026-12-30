//! The schema diagram through the pointer and the keys: a click selects a table and two open it, a drag moves a
//! table or the canvas, the wheel scrolls and with Ctrl zooms at the pointer, a heading's arrow shows and hides its
//! columns, and the find takes the typing; a large schema opens as names, whole in the canvas, at any window size.
use super::*;
use crate::diagram::Hit;
use sql_core::diagram::{CHAR, HEAD, ROW};

const STORE: &str = "create table customers(id integer primary key, name text);
    create table orders(id integer primary key, customer_id integer references customers(id), note text);
    create table items(id integer primary key, order_id integer references orders(id), qty integer);
    create table settings(key text primary key, value text);";

/// The diagram of the first connection's schema, in front.
fn open(f: &mut Fixture, table: &'static str) {
    click_row(f, 0);
    f.v.simulate_keystrokes("end right");
    settle(f, move |w, _| w.sql.panel().rows().iter().any(|r| r.label == table));
    menu(f, &Command::SchemaDiagram);
    settle(f, |w, _| w.sql.diagram().is_some());
}

fn index(f: &mut Fixture, name: &str) -> usize { read(f, |w, _| w.sql.diagram().expect("the diagram is in front").tables.iter().position(|t| t.name == name).expect("a table of the diagram")) }

/// The window's point `by` units from a table's corner.
fn spot(f: &mut Fixture, name: &str, by: (f32, f32)) -> gpui::Point<gpui::Pixels> {
    draw(&mut f.v);
    let i = index(f, name);
    read(f, |w, _| {
        let (d, view, unit) = (w.sql.diagram().unwrap(), &w.diagram, w.diagram.unit(w.font_size));
        point(view.bounds.origin.x + px(view.pan.0 + (d.at[i].0 as f32 + by.0) * unit), view.bounds.origin.y + px(view.pan.1 + (d.at[i].1 as f32 + by.1) * unit))
    })
}

/// A point of a table's heading, left of its arrow.
fn heading(f: &mut Fixture, name: &str) -> gpui::Point<gpui::Pixels> { spot(f, name, (2.0 * CHAR as f32, HEAD as f32 / 2.0)) }

/// What the core holds of the diagram, how the window shows it, and the code font's size.
fn seen<R>(f: &mut Fixture, see: impl FnOnce(&sql_core::diagram::Diagram, &crate::diagram::View, f32) -> R) -> R {
    draw(&mut f.v);
    read(f, |w, _| see(w.sql.diagram().expect("the diagram is in front"), &w.diagram, w.font_size))
}

fn wheel(f: &mut Fixture, at: gpui::Point<gpui::Pixels>, lines: (f32, f32), modifiers: Modifiers) {
    f.v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Lines(point(lines.0, lines.1)), modifiers, ..Default::default() });
}

fn press(f: &mut Fixture, at: gpui::Point<gpui::Pixels>, click_count: usize, modifiers: Modifiers) {
    f.v.simulate_event(gpui::MouseDownEvent { button: MouseButton::Left, position: at, modifiers, click_count, first_mouse: false });
    f.v.simulate_event(gpui::MouseUpEvent { button: MouseButton::Left, position: at, modifiers, click_count });
}

fn drag(f: &mut Fixture, from: gpui::Point<gpui::Pixels>, by: (f32, f32)) {
    let to = point(from.x + px(by.0), from.y + px(by.1));
    f.v.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    f.v.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    f.v.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
}

#[gpui::test]
fn the_diagram_selects_folds_moves_and_opens_tables_by_the_pointer(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(STORE));
    open(&mut f, "orders");
    for id in ["diagram-title", "diagram-find-box", "diagram-columns", "diagram-arrange", "diagram-zoom", "diagram-fit", "diagram-close", "diagram-info"] { assert!(f.v.debug_bounds(id).is_some(), "{id} is drawn"); }
    let (customers, orders) = (index(&mut f, "customers"), index(&mut f, "orders"));
    // Four tables show their columns, at the code font's size, all within the canvas.
    assert_eq!(seen(&mut f, |d, view, _| (d.collapsed.contains(&true), view.zoom)), (false, 1.0));
    let inside = |f: &mut Fixture| seen(f, |d, view, font| (0..d.tables.len()).all(|i| {
        let (unit, (x, y), (w, h)) = (view.unit(font), d.at[i], d.size(i));
        view.pan.0 + x as f32 * unit >= 0.0 && view.pan.1 + y as f32 * unit >= 0.0 && view.pan.0 + (x + w) as f32 * unit <= f32::from(view.bounds.size.width) && view.pan.1 + (y + h) as f32 * unit <= f32::from(view.bounds.size.height)
    }));
    assert!(inside(&mut f));

    // The pointer on a table lights it; a click selects it.
    let at = heading(&mut f, "orders");
    f.v.simulate_mouse_move(at, None, Modifiers::none());
    assert_eq!(seen(&mut f, |d, view, _| (view.hover, d.selected)), (Some(Hit::Table(orders)), None));
    f.v.simulate_click(at, Modifiers::none());
    assert_eq!(seen(&mut f, |d, _, _| d.selected), Some(orders));
    // Its reference's row is the link's: with Ctrl, a click goes to the table it references.
    let row = spot(&mut f, "orders", (4.0 * CHAR as f32, HEAD as f32 + 1.0 + ROW as f32 * 1.5));
    f.v.simulate_mouse_move(row, None, Modifiers::none());
    assert!(matches!(seen(&mut f, |_, view, _| view.hover), Some(Hit::Reference(t, _)) if t == orders));
    press(&mut f, row, 1, Modifiers { control: true, ..Modifiers::none() });
    assert_eq!(seen(&mut f, |d, _, _| d.selected), Some(customers));

    // The heading's arrow hides the columns and shows them again.
    let arrow = |f: &mut Fixture| { let w = seen(f, |d, _, _| d.size(orders).0) as f32; spot(f, "orders", (w - 2.0 * CHAR as f32, HEAD as f32 / 2.0)) };
    let at = arrow(&mut f);
    f.v.simulate_mouse_move(at, None, Modifiers::none());
    assert_eq!(seen(&mut f, |_, view, _| view.hover), Some(Hit::Fold(orders)));
    f.v.simulate_click(at, Modifiers::none());
    assert_eq!(seen(&mut f, |d, _, _| (d.collapsed[orders], d.selected)), (true, Some(customers)), "the arrow selects nothing");
    let at = arrow(&mut f);
    f.v.simulate_click(at, Modifiers::none());
    assert!(!seen(&mut f, |d, _, _| d.collapsed[orders]));

    // A drag moves the table by as much as the pointer, and selects it.
    let (before, unit) = seen(&mut f, |d, view, font| (d.at[orders], view.unit(font)));
    let at = heading(&mut f, "orders");
    drag(&mut f, at, (20.0 * unit, 10.0 * unit));
    assert_eq!(seen(&mut f, |d, _, _| (d.at[orders], d.selected)), ((before.0 + 20, before.1 + 10), Some(orders)));
    // From an empty place, it moves the canvas, and a click there selects no table.
    let (pan, empty) = seen(&mut f, |_, view, _| (view.pan, point(view.bounds.origin.x + px(6.0), view.bounds.origin.y + px(6.0))));
    drag(&mut f, empty, (30.0, 12.0));
    assert_eq!(seen(&mut f, |d, view, _| (view.pan, d.selected)), ((pan.0 + 30.0, pan.1 + 12.0), Some(orders)));
    f.v.simulate_click(empty, Modifiers::none());
    assert_eq!(seen(&mut f, |d, _, _| d.selected), None);

    // The wheel scrolls, sideways with Shift; with Ctrl it zooms, and what is under the pointer stays there.
    let pan = seen(&mut f, |_, view, _| view.pan);
    wheel(&mut f, empty, (0.0, -2.0), Modifiers::none());
    let down = seen(&mut f, |_, view, _| view.pan);
    assert!(down.0 == pan.0 && down.1 < pan.1, "{pan:?} {down:?}");
    wheel(&mut f, empty, (0.0, -2.0), Modifiers { shift: true, ..Modifiers::none() });
    let aside = seen(&mut f, |_, view, _| view.pan);
    assert!(aside.0 < down.0 && aside.1 == down.1, "{down:?} {aside:?}");
    let at = heading(&mut f, "items");
    let under = seen(&mut f, |_, view, font| view.units(at, font));
    wheel(&mut f, at, (0.0, 4.0), Modifiers { control: true, ..Modifiers::none() });
    let (zoom, after) = seen(&mut f, |_, view, font| (view.zoom, view.units(at, font)));
    assert!(zoom > 1.0 && (under.0 - after.0).abs() < 0.01 && (under.1 - after.1).abs() < 0.01, "{zoom} {under:?} {after:?}");
    wheel(&mut f, at, (0.0, -400.0), Modifiers { control: true, ..Modifiers::none() });
    assert_eq!(seen(&mut f, |_, view, _| view.zoom), crate::diagram::MIN_ZOOM, "the zoom has an end");
    // The heading's buttons: the size it reads at, and all of it.
    click(&mut f, "diagram-zoom");
    assert_eq!(seen(&mut f, |_, view, _| view.zoom), 1.0);
    click(&mut f, "diagram-fit");
    assert!(inside(&mut f));
    click(&mut f, "diagram-columns");
    assert!(seen(&mut f, |d, _, _| d.all_collapsed()));
    click(&mut f, "diagram-columns");
    assert!(!seen(&mut f, |d, _, _| d.collapsed.contains(&true)));

    // Two clicks open the table as a table view; the diagram is as it was the next time.
    let at = heading(&mut f, "orders");
    drag(&mut f, at, (20.0 * unit, 0.0));
    let places = seen(&mut f, |d, _, _| d.at.clone());
    let at = heading(&mut f, "orders");
    press(&mut f, at, 1, Modifiers::none());
    press(&mut f, at, 2, Modifiers::none());
    settle(&mut f, |w, cx| w.sql.results(w.session(cx)).and_then(Results::shown).is_some_and(|s| s.state == State::Done));
    assert!(read(&mut f, |w, cx| w.sql.diagram().is_none() && w.session(cx).state().active().unwrap().source().ends_with(".tables/orders.sql")));
    assert!(f.v.debug_bounds("diagram").is_none());
    menu(&mut f, &Command::SchemaDiagram);
    settle(&mut f, |w, _| w.sql.diagram().is_some());
    assert_eq!(seen(&mut f, |d, _, _| (d.at.clone(), d.selected)), (places, Some(orders)));
    click(&mut f, "diagram-close");
    assert!(read(&mut f, |w, _| w.sql.diagram().is_none()));
    // The opened table's result has its tab, with a × that closes it.
    click(&mut f, "close-result-0");
    assert!(read(&mut f, |w, cx| w.sql.results(w.session(cx)).is_none_or(|r| r.statements.is_empty())));
}

#[gpui::test]
fn the_diagram_holds_the_keys_and_its_find_takes_the_typing(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(STORE));
    open(&mut f, "orders");
    let (customers, items, orders, settings) = (index(&mut f, "customers"), index(&mut f, "items"), index(&mut f, "orders"), index(&mut f, "settings"));
    let text = text_of(&mut f);
    // The arrows go from table to table by their places; Tab marks a relation and g goes to its other end.
    f.v.simulate_keystrokes("home");
    assert_eq!(seen(&mut f, |d, _, _| d.selected), Some(customers));
    f.v.simulate_keystrokes("right");
    assert_eq!(seen(&mut f, |d, _, _| d.selected), Some(orders));
    f.v.simulate_keystrokes("tab");
    let marked = seen(&mut f, |d, _, _| d.marked().map(|l| (d.links[l].from, d.links[l].to)));
    assert_eq!(marked, Some((orders, customers)));
    f.v.simulate_keystrokes("tab g");
    assert_eq!(seen(&mut f, |d, _, _| d.selected), Some(items));
    // Space hides the selected table's columns, c every table's, a arranges them again.
    f.v.simulate_keystrokes("space");
    assert!(seen(&mut f, |d, _, _| d.collapsed[items] && !d.collapsed[orders]));
    f.v.simulate_keystrokes("c");
    assert!(seen(&mut f, |d, _, _| d.all_collapsed()));
    f.v.simulate_keystrokes("c");
    let arranged = seen(&mut f, |d, _, _| d.arranged);
    f.v.simulate_keystrokes("a");
    assert!(seen(&mut f, |d, _, _| d.arranged) > arranged);
    // The zoom's keys.
    f.v.simulate_keystrokes("=");
    let zoom = seen(&mut f, |_, view, _| view.zoom);
    assert!(zoom > 1.0);
    f.v.simulate_keystrokes("- -");
    assert!(seen(&mut f, |_, view, _| view.zoom) < 1.0);
    f.v.simulate_keystrokes("1");
    assert_eq!(seen(&mut f, |_, view, _| view.zoom), 1.0);
    f.v.simulate_keystrokes("0");

    // The find narrows the tables as it is typed in; Enter keeps what it found, Escape lets it go.
    f.v.simulate_keystrokes("/");
    assert!(seen(&mut f, |d, _, _| d.finding) && f.v.debug_bounds("diagram-find").is_some());
    f.v.simulate_input("set");
    assert_eq!(seen(&mut f, |d, _, _| (d.find.clone(), d.shown(), d.selected)), ("set".to_owned(), vec![settings], Some(settings)));
    f.v.simulate_keystrokes("backspace backspace backspace");
    f.v.simulate_input("zz");
    assert_eq!(seen(&mut f, |d, _, _| d.shown()), Vec::<usize>::new());
    f.v.simulate_keystrokes("backspace backspace");
    f.v.simulate_input("s");
    f.v.simulate_keystrokes("enter");
    assert_eq!(seen(&mut f, |d, _, _| (d.finding, d.shown())), (false, vec![customers, items, orders, settings]));
    f.v.simulate_keystrokes("escape");
    assert_eq!(seen(&mut f, |d, _, _| d.find.clone()), "");
    // A click on the find opens it too.
    click(&mut f, "diagram-find-box");
    assert!(seen(&mut f, |d, _, _| d.finding));
    f.v.simulate_keystrokes("escape");

    // The command menu opens over the diagram, with the diagram's commands; its keys are the menu's then.
    f.v.simulate_keystrokes("f7");
    assert!(matches!(dialog(&mut f), Some(Dialog::Commands { .. })));
    f.v.simulate_input("arrange tables");
    f.v.simulate_keystrokes("enter");
    assert_eq!(dialog(&mut f), None);
    assert!(read(&mut f, |w, _| w.sql.diagram().is_some()));
    // Nothing went to the file under the diagram.
    assert_eq!(text_of(&mut f), text);
    // Enter opens the selected table; Escape, with nothing found, closes the diagram.
    f.v.simulate_keystrokes("escape");
    assert!(read(&mut f, |w, _| w.sql.diagram().is_none()));
    assert!(f.v.debug_bounds("diagram").is_none());
    menu(&mut f, &Command::SchemaDiagram);
    settle(&mut f, |w, _| w.sql.diagram().is_some());
    f.v.simulate_keystrokes("home enter");
    settle(&mut f, |w, cx| w.sql.results(w.session(cx)).and_then(Results::shown).is_some_and(|s| s.state == State::Done));
    assert!(read(&mut f, |w, cx| w.sql.diagram().is_none() && w.session(cx).state().active().unwrap().source().ends_with(".tables/customers.sql")));
}

#[gpui::test]
fn a_large_schema_opens_as_names_whole_in_the_canvas_and_draws_at_any_size(cx: &mut TestAppContext) {
    // Forty tables, each referencing one before it and the first.
    let schema: String = (0..40).map(|i| match i {
        0 => "create table t00(id integer primary key, name text);".to_owned(),
        _ => format!("create table t{i:02}(id integer primary key, before_id integer references t{:02}(id), first_id integer references t00(id), note text);", (i - 1) / 3),
    }).collect();
    let mut f = fixture(cx, Some(&schema));
    open(&mut f, "t39");
    assert_eq!(seen(&mut f, |d, _, _| (d.tables.len(), d.all_collapsed(), d.hue[0])), (40, true, Some(0)));
    let whole = |f: &mut Fixture| seen(f, |d, view, font| (0..d.tables.len()).all(|i| {
        let (unit, (x, y), (w, h)) = (view.unit(font), d.at[i], d.size(i));
        view.pan.0 + x as f32 * unit >= 0.0 && view.pan.1 + y as f32 * unit >= 0.0 && view.pan.0 + (x + w) as f32 * unit <= f32::from(view.bounds.size.width) && view.pan.1 + (y + h) as f32 * unit <= f32::from(view.bounds.size.height)
    }));
    assert!(whole(&mut f) && seen(&mut f, |_, view, _| view.zoom) < 1.0);
    // Too small to read, a table is a block, and a click still selects it; its arrow is no part of it then.
    f.v.simulate_keystrokes("- - - - -");
    let at = { let w = seen(&mut f, |d, _, _| d.size(7).0) as f32; spot(&mut f, "t07", (w - 2.0 * CHAR as f32, HEAD as f32 / 2.0)) };
    f.v.simulate_mouse_move(at, None, Modifiers::none());
    assert_eq!(seen(&mut f, |_, view, _| view.hover), Some(Hit::Table(7)));
    f.v.simulate_click(at, Modifiers::none());
    assert_eq!(seen(&mut f, |d, _, _| (d.selected, d.collapsed[7])), (Some(7), true));
    // A table selected by the keys comes into view.
    f.v.simulate_keystrokes("1 end");
    let shown = seen(&mut f, |d, view, font| {
        let (i, unit) = (d.selected.unwrap(), view.unit(font));
        let (x, y) = (view.pan.0 + d.at[i].0 as f32 * unit, view.pan.1 + d.at[i].1 as f32 * unit);
        x >= 0.0 && y >= 0.0 && x < f32::from(view.bounds.size.width) && y < f32::from(view.bounds.size.height)
    });
    assert!(shown);
    // Every table's columns, then every size of window.
    f.v.simulate_keystrokes("c 0");
    assert!(!seen(&mut f, |d, _, _| d.collapsed.contains(&true)) && whole(&mut f));
    for (w, h) in [(320.0, 240.0), (120.0, 90.0), (900.0, 700.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
        f.v.simulate_keystrokes("0 tab");
        draw(&mut f.v);
    }
    assert!(whole(&mut f));
}

/// Times the diagram of schemas of 60, 300 and 1000 tables (of which it shows `DIAGRAM_TABLES` at most), without a
/// graphics card: reading it, arranging it, and frames as the pointer moves over it, with every table in view, at
/// the size the text reads at, and with every table's columns. Run with `-- --ignored --nocapture`.
#[gpui::test]
#[ignore = "a benchmark"]
fn diagram_bench(cx: &mut TestAppContext) {
    for tables in [60, 300, 1000] {
        // Modules of 15 tables: each references one of its module's first five, some another of it, some the first table.
        let (mut seed, mut schema) = (tables as u64, String::new());
        let mut pick = |below: usize| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) as usize % below };
        for i in 0..tables {
            let (module, at) = (i / 15 * 15, i % 15);
            let mut columns = vec!["id integer primary key".to_owned(), "name text".to_owned(), "note text".to_owned()];
            if at > 0 { columns.push(format!("part_id integer references t{:04}(id)", module + pick(at.min(5)))); }
            if at > 2 && pick(4) == 0 { columns.push(format!("other_id integer references t{:04}(id)", module + pick(at))); }
            if i > 0 && pick(9) == 0 { columns.push("first_id integer references t0000(id)".to_owned()); }
            schema += &format!("create table t{i:04}({});", columns.join(", "));
        }
        let mut f = fixture(cx, Some(&schema));
        f.v.simulate_resize(size(px(1440.0), px(900.0)));
        // By a console: a release build names no place to click.
        console(&mut f, "select 1;", 0);
        settle(&mut f, |w, cx| w.sql.ready(&Command::SchemaDiagram, w.session(cx)).is_ok());
        let t = std::time::Instant::now();
        f.window.update(&mut f.v, |w, window, cx| w.command(Command::SchemaDiagram, window, cx)).unwrap();
        settle(&mut f, |w, _| w.sql.diagram().is_some());
        let (shown, links, zoom) = seen(&mut f, |d, view, _| (d.tables.len(), d.links.len(), view.zoom));
        println!("BENCH diagram of {tables} tables: {shown} shown, {links} references, read and first drawn in {:.0} ms, all in view at {:.0}%", t.elapsed().as_secs_f64() * 1e3, zoom * 100.0);
        let time = |f: &mut Fixture, name: &str, act: &mut dyn FnMut(&mut Fixture, usize)| {
            let mut ms: Vec<f64> = (0..41).map(|n| { act(f, n); let t = std::time::Instant::now(); draw(&mut f.v); t.elapsed().as_secs_f64() * 1e3 }).collect();
            ms.sort_by(f64::total_cmp);
            println!("BENCH diagram of {tables} tables, {name:<34} frame median {:.2} ms, p95 {:.2}, max {:.2}", ms[20], ms[38], ms[40]);
        };
        let over = |f: &mut Fixture, n: usize| f.v.simulate_mouse_move(point(px(200.0 + n as f32 * 23.0), px(150.0 + n as f32 * 15.0)), None, Modifiers::none());
        time(&mut f, "all in view, pointer moving", &mut |f, n| over(f, n));
        f.v.simulate_keystrokes("1");
        time(&mut f, "at 100%, pointer moving", &mut |f, n| over(f, n));
        time(&mut f, "at 100%, the wheel scrolling", &mut |f, n| wheel(f, point(px(700.0), px(450.0)), (if n % 2 == 0 { -3.0 } else { 0.0 }, -2.0), Modifiers::none()));
        let command = |f: &mut Fixture, name: &str, what: sql_core::diagram::Do| {
            let mut ms: Vec<f64> = (0..11).map(|_| { let t = std::time::Instant::now(); f.window.update(&mut f.v, |w, window, cx| w.command(Command::Diagram(what.clone()), window, cx)).unwrap(); t.elapsed().as_secs_f64() * 1e3 }).collect();
            ms.sort_by(f64::total_cmp);
            println!("BENCH diagram of {tables} tables, {name:<34} median {:.2} ms, max {:.2}", ms[5], ms[10]);
        };
        command(&mut f, "Arrange Tables", sql_core::diagram::Do::Arrange);
        command(&mut f, "Show / Hide All Tables' Columns", sql_core::diagram::Do::ToggleAll);
        assert!(!seen(&mut f, |d, _, _| d.all_collapsed()));
        f.v.simulate_keystrokes("0");
        time(&mut f, "every column, all in view", &mut |f, n| over(f, n));
        f.v.simulate_keystrokes("1");
        time(&mut f, "every column, at 100%", &mut |f, n| over(f, n));
    }
}
