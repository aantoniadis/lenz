//! A statement's plan in the window: its tab, its lines and bars, and what it writes on the statement's own lines.
use super::*;
use sql_core::plan::tab::Do;

const DATA: &str = "create table o(id integer primary key, c integer, note text); create table c(id integer primary key, name text); create index oc on o(c);";
const JOIN: &str = "select c.name, o.note\nfrom c\njoin o on o.c = c.id\nwhere o.note like '%x%'\norder by o.note;\n";

fn keys(f: &mut Fixture, keys: &str) { f.v.simulate_keystrokes(keys); settle(f, |_, _| true); draw(&mut f.v); }
fn run(f: &mut Fixture, command: Command) {
    f.window.update(&mut f.v, |w, window, cx| w.command(command, window, cx)).unwrap();
    settle(f, |w, cx| w.sql.results(w.session(cx)).and_then(Results::shown).is_some_and(|s| s.plan.is_some() && !matches!(s.state, State::Queued | State::Running)));
    draw(&mut f.v);
}
fn inline(f: &mut Fixture) -> Vec<(usize, String, u32)> { draw(&mut f.v); read(f, |w, cx| w.editor.read(cx).inline_for_test()) }
fn cursor(f: &mut Fixture) -> usize { read(f, |w, cx| w.sql.results(w.session(cx)).and_then(Results::shown).unwrap().cursor.0) }
fn caret(f: &mut Fixture) -> usize { read(f, |w, cx| w.session(cx).state().selection().unwrap().head) }

#[gpui::test]
fn a_plan_marks_its_statement_and_its_keys_go_both_ways(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(DATA));
    f.v.simulate_resize(size(px(1100.0), px(900.0)));
    let path = console(&mut f, JOIN, 0);
    assert_eq!(inline(&mut f), []);
    run(&mut f, Command::ExplainPlan);
    assert_eq!(states(&mut f), [State::Done]);
    let said = inline(&mut f);
    assert_eq!(said.iter().map(|n| n.0).collect::<Vec<_>>(), [1, 2, 4], "{said:?}");
    assert!(said.iter().any(|n| n.1 == "whole table") && said.iter().any(|n| n.1 == "by primary key"), "{said:?}");
    let dim = read(&mut f, |w, cx| w.session(cx).state().palette().dim);
    assert!(said.iter().all(|n| n.2 == dim), "nothing stands out");
    for id in ["diff-chips", "value-0-0"] { assert!(f.v.debug_bounds(id).is_some(), "{id} is drawn"); }
    // Down the tree, to its place in the text, and from there back to its step.
    keys(&mut f, "end g");
    assert_eq!(read(&mut f, |w, _| w.sql.area()), Area::Editor);
    let last = cursor(&mut f);
    assert!(caret(&mut f) > 0 && last > 0);
    editor(&mut f, Code::Select(Selection { anchor: JOIN.find("join o").unwrap() + 5, head: JOIN.find("join o").unwrap() + 5 }));
    settle(&mut f, |_, _| true);
    assert_ne!(cursor(&mut f), last, "the caret selects its step");
    // Off the text and on it again by its key and its button; the text form opens over the window.
    keys(&mut f, "f6 n");
    assert_eq!(inline(&mut f), []);
    let on = read(&mut f, |w, cx| w.sql.results(w.session(cx)).unwrap().shown().unwrap().chips().iter().position(|c| c.command == Some(Command::Plan(Do::Notes)))).unwrap();
    click(&mut f, &format!("diff-chip-{on}"));
    settle(&mut f, |_, _| true);
    assert_eq!(inline(&mut f).len(), 3);
    keys(&mut f, "t");
    assert!(matches!(dialog(&mut f), Some(Dialog::Pages { title, .. }) if title == "Query Plan"));
    keys(&mut f, "n");
    assert_eq!(inline(&mut f).len(), 3, "the dialog holds the keys");
    keys(&mut f, "escape");
    // At any size, with the wheel over it.
    for (w, h) in [(120.0, 90.0), (320.0, 240.0), (700.0, 260.0), (420.0, 900.0), (2200.0, 500.0), (900.0, 700.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
        let Some(at) = f.v.debug_bounds("value-0-0") else { continue };
        f.v.simulate_event(gpui::ScrollEvent { position: at.center(), delta: gpui::ScrollDelta::Lines(point(-30.0, -30.0)), ..Default::default() });
        draw(&mut f.v);
        // What stands at the end of a line never runs out of the text.
        for (line, text, _) in inline(&mut f) { assert!(!text.is_empty(), "{line} at {w}×{h}"); }
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), JOIN, "no file byte changed");
    assert_eq!(text_of(&mut f), JOIN);
}

#[gpui::test]
fn run_and_explain_draws_bars_and_what_stands_out(cx: &mut TestAppContext) {
    let Ok(cli) = sql_core::duckdb::executable(None, Path::new("settings.json")) else { return eprintln!("no duckdb: skipped") };
    let mut f = fixture(cx, Some(""));
    let db = f._dir.path().join("d.duckdb");
    assert!(std::process::Command::new(cli).args(["-no-agent", "-init", "/dev/null"]).arg(&db).arg("create table o as select i id, i % 1000 c, i % 100 total from range(300000) t(i)").status().unwrap().success());
    std::fs::write(f._dir.path().join("config/lenz-sql/connections.toml"), format!("[[connection]]\nname = \"Numbers\"\nkind = \"duckdb\"\npath = {:?}\n", db.display().to_string())).unwrap();
    f.window.update(&mut f.v, |w, window, cx| w.command(Command::Reload, window, cx)).unwrap();
    f.v.simulate_resize(size(px(1100.0), px(900.0)));
    let sql = "select c, count(*)\nfrom o\nwhere total = 7 and id > 100000\ngroup by c\norder by 2;\ndelete from o;";
    console(&mut f, sql, 0);
    settle(&mut f, |w, cx| w.sql.ready(&Command::RunExplain, w.session(cx)).is_ok());
    run(&mut f, Command::RunExplain);
    assert_eq!(states(&mut f), [State::Done]);
    let bars = (0..40).filter(|n| f.v.debug_bounds(Box::leak(format!("bar-{n}").into_boxed_str())).is_some()).count();
    assert!(bars > 0, "the slow steps have bars");
    // The first line goes to its place, which its line stands out for.
    let accent = read(&mut f, |w, cx| w.session(cx).state().palette().accent);
    let said = inline(&mut f);
    let first = read(&mut f, |w, cx| w.sql.results(w.session(cx)).unwrap().shown().unwrap().lines(9)[0].clone());
    assert!(first.warn && said.iter().any(|n| n.1.starts_with("▲ ") && n.2 == accent), "{first:?} {said:?}");
    if first.opens.is_some() {
        click(&mut f, "answer");
        settle(&mut f, |_, _| true);
        assert!(caret(&mut f) > 0 || cursor(&mut f) > 0);
    }
    // A low pane keeps rows in view under the lines.
    f.v.simulate_resize(size(px(900.0), px(420.0)));
    draw(&mut f.v);
    if read(&mut f, |w, _| w.sql.area()) == Area::Editor { keys(&mut f, "f6"); }
    keys(&mut f, "home end");
    let (last, pane) = (cursor(&mut f), f.v.debug_bounds("pane").unwrap());
    let at = f.v.debug_bounds(Box::leak(format!("value-{last}-0").into_boxed_str())).expect("the last step");
    assert!(at.bottom() <= pane.bottom(), "{at:?} in {pane:?}");
    // A change is refused by name.
    editor(&mut f, Code::Select(Selection { anchor: sql.len() - 3, head: sql.len() - 3 }));
    settle(&mut f, |_, _| true);
    f.window.update(&mut f.v, |w, window, cx| w.command(Command::RunExplain, window, cx)).unwrap();
    assert!(read(&mut f, |w, _| w.sql.notice().unwrap().to_owned()).contains("would carry out this change"));
}

/// 500 branches of a union on lines of their own, four steps in each.
fn huge() -> String { (0..500).map(|i| format!("select a.id from o a join c b on b.id = a.c join o d on d.c = b.id where a.id > {i}")).collect::<Vec<_>>().join("\nunion all\n") + ";\n" }

/// Opens, scrolls and types beside the largest plan, and the same without it: `-- --ignored --nocapture` in release.
#[gpui::test]
#[ignore = "a benchmark"]
fn plan_bench(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(DATA));
    f.v.simulate_resize(size(px(1440.0), px(900.0)));
    console(&mut f, &huge(), 0);
    let timed = |f: &mut Fixture, name: &str, mut act: Box<dyn FnMut(&mut Fixture, usize)>| {
        let mut ms: Vec<f64> = (0..60).map(|n| { let at = std::time::Instant::now(); act(f, n); draw(&mut f.v); at.elapsed().as_secs_f64() * 1000.0 }).collect();
        ms.sort_by(f64::total_cmp);
        println!("{name}: median {:.2} ms, worst {:.2}", ms[30], ms[59]);
    };
    let typing = || Box::new(|f: &mut Fixture, _: usize| { f.v.simulate_input(" "); }) as Box<dyn FnMut(&mut Fixture, usize)>;
    let moving = || Box::new(|f: &mut Fixture, n: usize| editor(f, Code::Select(Selection { anchor: 100 + n * 90, head: 100 + n * 90 }))) as Box<dyn FnMut(&mut Fixture, usize)>;
    timed(&mut f, "caret, no plan", moving());
    let at = std::time::Instant::now();
    run(&mut f, Command::ExplainPlan);
    println!("explained in {:.0} ms: {} steps, {} noted lines", at.elapsed().as_secs_f64() * 1000.0, read(&mut f, |w, cx| w.sql.results(w.session(cx)).unwrap().shown().unwrap().order.len()),
        read(&mut f, |w, cx| { let s = w.session(cx).state(); s.host_notes(s.active().unwrap()).len() }));
    timed(&mut f, "down the steps", Box::new(|f, _| f.v.simulate_keystrokes("down")));
    timed(&mut f, "a page of steps", Box::new(|f, _| f.v.simulate_keystrokes("pagedown")));
    keys(&mut f, "f6");
    timed(&mut f, "caret, with a plan", moving());
    let end = huge().len() - 1;
    editor(&mut f, Code::Select(Selection { anchor: end, head: end }));
    timed(&mut f, "typing below, with a plan", typing());
    f.window.update(&mut f.v, |w, window, cx| w.command(Command::CloseResult(0), window, cx)).unwrap();
    timed(&mut f, "typing below, no plan", typing());
    timed(&mut f, "caret, no plan or tab", moving());
    let path = read(&mut f, |w, cx| w.session(cx).state().active().unwrap().source().to_path_buf());
    let notes = (0..999).map(|line| code_core::host::HostNote { line, text: "▲ 40 times · read 2,400,000 · kept about 1,200 · 129 ms, 100%".into(), loud: line % 7 == 0 }).collect();
    editor(&mut f, Code::SetHostNotes { path, notes });
    timed(&mut f, "caret, a note on each of 999 lines", moving());
}
