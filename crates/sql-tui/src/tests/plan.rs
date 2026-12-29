//! A statement's plan in the terminal: its tab, its lines and bars, and what it writes on the statement's own lines.
use super::*;
use sql_core::plan::tab::Do;

const DATA: &str = "create table o(id integer primary key, c integer, note text); create table c(id integer primary key, name text); create index oc on o(c);";
const JOIN: &str = "select c.name, o.note\nfrom c\njoin o on o.c = c.id\nwhere o.note like '%x%'\norder by o.note;\n";

fn shown(app: &App) -> &sql_core::Statement { app.sql.results(app.editor.session()).and_then(|r| r.shown()).unwrap() }
fn head(app: &App) -> usize { app.editor.session().state().selection().unwrap().head }

fn open(dir: &Path, text: &str) -> (App, PathBuf) {
    let mut app = App::new(config(dir));
    let path = app.sql.consoles().join("Numbers/console.sql");
    std::fs::write(&path, text).unwrap();
    app.editor.0.dispatch(Code::Open(path.clone()));
    let p = path.clone();
    settle_until(&mut app, move |app| app.editor.session().state().active().is_some_and(|t| t.source() == p && t.loaded())
        && app.sql.ready(&Command::Run, app.editor.session()) != Err("Still connecting"));
    (app, path)
}
fn run(app: &mut App, command: Command) {
    app.command(command);
    settle_until(app, |app| !app.sql.busy() && app.sql.results(app.editor.session()).and_then(|r| r.shown()).is_some_and(|s| s.plan.is_some() && !matches!(s.state, State::Queued | State::Running)));
}

#[test]
fn a_plan_marks_its_statement_and_its_keys_go_both_ways() {
    let dir = folder(Some(DATA));
    let (mut app, path) = open(dir.path(), JOIN);
    run(&mut app, Command::ExplainPlan);
    let rows = screen(&mut app, 150, 50);
    let line = |rows: &[String], text: &str| rows.iter().find(|r| r.contains(text)).cloned().unwrap_or_default();
    assert!(line(&rows, "from c").contains("by primary key") && line(&rows, "join o on").contains("whole table"), "{rows:#?}");
    for said in ["Not run", "In the SQL", "As text"] { assert!(shows(&rows, said), "no {said}: {rows:#?}"); }
    // Down the tree, to its place in the text, and from there back to its step.
    if app.sql.area() != Area::Results { keys(&mut app, &[KeyCode::F(6)]); }
    keys(&mut app, &[KeyCode::End, KeyCode::Char('g')]);
    let last = shown(&app).cursor.0;
    assert!(app.sql.area() == Area::Editor && head(&app) > 0 && last > 0);
    caret(&mut app, JOIN.find("join o").unwrap() + 5);
    settle(&mut app);
    assert_ne!(shown(&app).cursor.0, last, "the caret selects its step");
    // Off the text and on it again by its key and its button; the text form opens over the window.
    keys(&mut app, &[KeyCode::F(6), KeyCode::Char('n')]);
    settle(&mut app);
    assert!(!line(&screen(&mut app, 150, 50), "from c").contains("by primary key"));
    click_control(&mut app, &Command::Plan(Do::Notes));
    settle(&mut app);
    assert!(line(&screen(&mut app, 150, 50), "from c").contains("by primary key"));
    keys(&mut app, &[KeyCode::Char('t'), KeyCode::Char('n')]);
    assert!(matches!(app.sql.dialog(), Some(Dialog::Pages { title, .. }) if title == "Query Plan"));
    keys(&mut app, &[KeyCode::Esc]);
    assert!(line(&screen(&mut app, 150, 50), "from c").contains("by primary key"), "the dialog held the keys");
    for (w, h) in SIZES.iter().copied().chain([(39, 30), (60, 13), (79, 40), (24, 40)]) {
        screen(&mut app, w, h);
        press(&mut app, KeyCode::End, KeyModifiers::NONE);
        screen(&mut app, w, h);
        press(&mut app, KeyCode::Up, KeyModifiers::NONE);
        screen(&mut app, w, h);
    }
    assert_eq!((std::fs::read_to_string(path).unwrap(), active_text(&app)), (JOIN.to_owned(), JOIN.to_owned()));
}

#[test]
fn run_and_explain_draws_bars_and_what_stands_out() {
    let Ok(cli) = sql_core::duckdb::executable(None, Path::new("settings.json")) else { return eprintln!("no duckdb: skipped") };
    let dir = folder(Some(""));
    let db = dir.path().join("d.duckdb");
    assert!(std::process::Command::new(cli).args(["-no-agent", "-init", "/dev/null"]).arg(&db).arg("create table o as select i id, i % 1000 c, i % 100 total from range(300000) t(i)").status().unwrap().success());
    std::fs::write(dir.path().join("config/lenz-sql/connections.toml"), format!("[[connection]]\nname = \"Numbers\"\nkind = \"duckdb\"\npath = {:?}\n", db.display().to_string())).unwrap();
    let sql = "select c, count(*)\nfrom o\nwhere total = 7 and id > 100000\ngroup by c\norder by 2;\ndelete from o;";
    let (mut app, _) = open(dir.path(), sql);
    run(&mut app, Command::RunExplain);
    assert_eq!(states(&app), [State::Done]);
    let mut terminal = Terminal::new(TestBackend::new(150, 50)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    let rows: Vec<String> = (0..50).map(|y| (0..150).map(|x| buffer[(x, y)].symbol()).collect()).collect();
    assert!(shows(&rows, "Run once · ") && shows(&rows, "▲ Read "), "{rows:#?}");
    // A line that stands out is in the accent colour, in the pane and on the statement.
    let accent = app.editor.session().state().palette().accent;
    let accent = Color::Rgb((accent >> 16) as u8, (accent >> 8) as u8, accent as u8);
    let y = rows.iter().position(|r| r.contains("from o") && r.contains("▲ ")).unwrap() as u16;
    let x = (0..150u16).find(|x| buffer[(*x, y)].symbol() == "▲").unwrap();
    assert_eq!(buffer[(x, y)].fg, accent);
    let first = shown(&app).lines(9)[0].clone();
    assert!(first.warn);
    if let Some(opens) = first.opens { click_control(&mut app, &opens); assert!(head(&app) > 0 || shown(&app).cursor.0 > 0); }
    // A low pane keeps rows in view under the lines.
    for (w, h) in SIZES.iter().copied().chain([(100, 16), (60, 13)]) { screen(&mut app, w, h); }
    caret(&mut app, sql.len() - 3);
    settle(&mut app);
    app.command(Command::RunExplain);
    assert!(app.sql.notice().unwrap().contains("would carry out this change"));
}

/// As the window's of the same name: 500 branches of a union on lines of their own, four steps in each.
#[test]
#[ignore = "a benchmark"]
fn plan_bench() {
    let text = (0..500).map(|i| format!("select a.id from o a join c b on b.id = a.c join o d on d.c = b.id where a.id > {i}")).collect::<Vec<_>>().join("\nunion all\n") + ";\n";
    let dir = folder(Some(DATA));
    let (mut app, _) = open(dir.path(), &text);
    let mut terminal = Terminal::new(TestBackend::new(160, 50)).unwrap();
    let mut timed = |app: &mut App, name: &str, act: &dyn Fn(&mut App, usize)| {
        let mut ms: Vec<f64> = (0..60).map(|n| { let at = Instant::now(); act(app, n); app.sql.sync(&mut app.editor); terminal.draw(|frame| app.draw(frame)).unwrap(); at.elapsed().as_secs_f64() * 1000.0 }).collect();
        ms.sort_by(f64::total_cmp);
        println!("{name}: median {:.2} ms, worst {:.2}", ms[30], ms[59]);
    };
    timed(&mut app, "caret, no plan", &|app, n| caret(app, 100 + n * 90));
    let at = Instant::now();
    run(&mut app, Command::ExplainPlan);
    println!("explained in {:.0} ms: {} steps", at.elapsed().as_secs_f64() * 1000.0, shown(&app).order.len());
    if app.sql.area() != Area::Results { keys(&mut app, &[KeyCode::F(6)]); }
    timed(&mut app, "down the steps", &|app, _| keys(app, &[KeyCode::Down]));
    timed(&mut app, "a page of steps", &|app, _| keys(app, &[KeyCode::PageDown]));
    keys(&mut app, &[KeyCode::F(6)]);
    timed(&mut app, "caret, with a plan", &|app, n| caret(app, 100 + n * 90));
    caret(&mut app, text.len() - 1);
    timed(&mut app, "typing below, with a plan", &|app, _| keys(app, &[KeyCode::Char(' ')]));
    app.command(Command::CloseResult(0));
    timed(&mut app, "typing below, no plan", &|app, _| keys(app, &[KeyCode::Char(' ')]));
    // Its own memory, over and over.
    let own = || std::fs::read_to_string("/proc/self/status").ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("RssAnon:")?.trim().strip_suffix(" kB")?.trim().parse::<f64>().ok())).unwrap_or(0.0) / 1024.0;
    caret(&mut app, 0);
    print!("own MB: {:.1} before", own());
    for n in 1..=100 {
        run(&mut app, Command::ExplainPlan);
        if n == 1 { print!(", {:.1} with a plan", own()); }
        app.command(Command::CloseResult(0));
        app.sql.sync(&mut app.editor);
        if [1, 10, 50, 100].contains(&n) { print!(", {:.1} after {n}", own()); }
    }
    println!();
}
