//! A dashboard's page in the terminal: drawn from real databases, and moved, picked and laid out by keys and the pointer.
use super::*;
use sql_core::dash::{Dash, board::Board};

pub(crate) const SALES: &str = "create table orders(id integer primary key, placed_at text, country text, total real);
    with recursive k(i) as (select 0 union all select i + 1 from k where i < 1199)
    insert into orders select i, date('2026-01-01', '+' || (i % 240) || ' days'), case i % 3 when 0 then 'Greece' when 1 then 'Spain' else 'Japan' end, 100 + i * 7 % 90 + i % 240 from k;";
const FILES: &[(&str, &str)] = &[
    ("area", "-- chart: Revenue by country\n-- area, x placed_at by month, y sum total, series country, stacked\nselect placed_at, country, total from orders order by id;\n"),
    ("bars", "-- chart: Countries\n-- horizontal bar, x country, y sum amount\nselect country, sum(total) as amount from orders group by 1 order by 1;\n"),
    ("line", "-- chart: Orders\n-- line, x day by week, y sum orders\nselect placed_at as day, count(*) as orders from orders group by 1;\n"),
    ("kpis", "-- chart: Figures\n-- line, x month by month, y sum revenue\nselect date(placed_at, 'start of month') as month, sum(total) as revenue, count(*) as orders from orders group by 1;\n"),
    ("last", "select id, placed_at, country, total from orders order by id desc;\n"),
];
const PAGE: &str = "[lenz-dashboard]\ntitle = \"Shop sales\"\n\n[[chart]]\nfile = \"../consoles/Numbers/charts/area.sql\"\nwidth = 7\nheight = 12\n\n[[chart]]\nfile = \"../consoles/Numbers/charts/line.sql\"\nplace = \"below\"\nheight = 8\n\n\
    [[chart]]\nfile = \"../consoles/Numbers/charts/kpis.sql\"\nshow = \"figures\"\nwidth = 5\nheight = 6\n\n[[chart]]\nfile = \"../consoles/Numbers/charts/bars.sql\"\nplace = \"below\"\nheight = 7\n\n\
    [[chart]]\nfile = \"../consoles/Numbers/charts/last.sql\"\ntitle = \"Last orders\"\nshow = \"table\"\nplace = \"below\"\nheight = 6\n";

/// A folder of a shop with five saved charts and a dashboard of them, which is returned.
pub(crate) fn shop() -> (tempfile::TempDir, PathBuf) {
    let dir = folder(Some(SALES));
    let own = dir.path().join("data/lenz-sql");
    for (name, text) in FILES {
        let path = own.join(format!("consoles/Numbers/charts/{name}.sql"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let page = own.join("dashboards/Shop sales.toml");
    std::fs::create_dir_all(page.parent().unwrap()).unwrap();
    std::fs::write(&page, PAGE).unwrap();
    (dir, page)
}

fn opened() -> (tempfile::TempDir, App, PathBuf) {
    let (dir, page) = shop();
    let mut app = App::new(config(dir.path()));
    app.editor.0.dispatch(Code::Open(page.clone()));
    settle_until(&mut app, read);
    (dir, app, page)
}

/// Every chart of the page has its rows.
pub(crate) fn read(app: &App) -> bool { app.sql.board(app.editor.session()).is_some_and(|b| b.cells.iter().all(|c| c.shown.is_some() && !c.reading)) }

fn at(rows: &[String], text: &str) -> (u16, u16) {
    let y = rows.iter().position(|r| r.contains(text)).unwrap_or_else(|| panic!("no {text} in {rows:#?}"));
    (rows[y][..rows[y].find(text).unwrap()].chars().count() as u16, y as u16)
}

fn mouse(app: &mut App, kind: MouseEventKind, (column, row): (u16, u16)) { app.handle(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE })); }
fn click(app: &mut App, at: (u16, u16)) { mouse(app, MouseEventKind::Down(MouseButton::Left), at); mouse(app, MouseEventKind::Up(MouseButton::Left), at); }
fn drag(app: &mut App, from: (u16, u16), to: (u16, u16)) { mouse(app, MouseEventKind::Down(MouseButton::Left), from); mouse(app, MouseEventKind::Drag(MouseButton::Left), to); mouse(app, MouseEventKind::Up(MouseButton::Left), to); }
fn board(app: &App) -> &Board { app.sql.board(app.editor.session()).expect("a dashboard") }
fn text(app: &App) -> String {
    let state = app.editor.session().state();
    let snapshot = state.active().and_then(|t| state.view(t.id())).unwrap().snapshot();
    snapshot.copy_range(0..snapshot.len_bytes()).unwrap()
}

#[test]
fn a_dashboard_is_drawn_in_place_of_its_file_and_marks_a_date_in_every_chart() {
    let (_dir, mut app, _) = opened();
    let rows = screen(&mut app, 140, 44);
    let all = rows.join("\n");
    for said in ["Shop sales", "Refresh", "Edit Layout", "Revenue by country", "■ Greece", "Countries", "Last orders  1,200 rows", "2026-08, change from 2026-07", "arrows charts"] { assert!(all.contains(said), "no {said}\n{all}"); }
    assert!(!all.contains("[lenz-dashboard]") && !all.contains("outside the project") && !all.contains("Run"), "{all}");
    // A date pointed at in one is in the others, and in the figures.
    mouse(&mut app, MouseEventKind::Moved, (30, 12));
    let all = screen(&mut app, 140, 44).join("\n");
    assert!(all.contains("2026-04, change from 2026-03") && all.contains("2026-W18 · "), "{all}");
    // The pointer elsewhere, nothing is marked.
    mouse(&mut app, MouseEventKind::Moved, (30, 0));
    assert!(screen(&mut app, 140, 44).join("\n").contains("2026-08, change from 2026-07"));
}

#[test]
fn a_dashboard_draws_at_any_size_in_every_state() {
    let (_dir, mut app, _) = opened();
    let at_sizes = |app: &mut App| for (w, h) in SIZES.iter().copied().chain([(39, 30), (60, 13), (79, 40), (81, 14), (160, 50)]) {
        screen(app, w, h);
        for at in [(0, 0), (w / 2, h / 2), (w.saturating_sub(1), h.saturating_sub(1))] { mouse(app, MouseEventKind::Moved, at); }
        mouse(app, MouseEventKind::ScrollDown, (w / 3, h / 2));
        screen(app, w, h);
        mouse(app, MouseEventKind::Moved, (0, 0));
    };
    at_sizes(&mut app);
    for d in [Dash::EditLayout, Dash::EditLayout, Dash::Full, Dash::Rows, Dash::Back, Dash::Text, Dash::Text] { app.command(Command::Dash(d.clone())); at_sizes(&mut app); }
    for i in 0..5 { for d in [Dash::Select(i), Dash::Full, Dash::Back, Dash::Rows, Dash::Back] { app.command(Command::Dash(d)); at_sizes(&mut app); } }
}

#[test]
fn a_click_filters_the_other_charts_and_escape_shows_all_again() {
    let (_dir, mut app, _) = opened();
    let rows = screen(&mut app, 140, 44);
    // Spain, in the bars.
    let (x, y) = at(&rows, "Spain ███");
    click(&mut app, (x + 10, y));
    settle_until(&mut app, |a| read(a) && !board(a).picks.is_empty());
    let rows = screen(&mut app, 140, 44);
    assert_eq!(board(&app).picks.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Spain"]);
    assert!(rows[2].contains(" Spain × "), "{}", rows[2]);
    assert!(rows.iter().any(|r| r.contains("Last orders  400 ")), "{rows:#?}");
    // Its button drops it, and so does Escape.
    click(&mut app, at(&rows, "Spain ×"));
    assert!(board(&app).picks.is_empty());
    // A name over a chart is its series.
    let rows = screen(&mut app, 140, 44);
    click(&mut app, at(&rows, "■ Japan"));
    assert_eq!(board(&app).picks[0].name, "Japan");
    keys(&mut app, &[KeyCode::Esc]);
    assert!(board(&app).picks.is_empty());
    // Dragged over, a range of dates.
    drag(&mut app, (20, 12), (40, 12));
    assert_eq!(board(&app).picks.len(), 1);
    assert!(board(&app).picks[0].name.contains('–'), "{}", board(&app).picks[0].name);
    screen(&mut app, 140, 44);
}

#[test]
fn the_keys_reach_everything_on_a_dashboard() {
    let (_dir, mut app, path) = opened();
    screen(&mut app, 140, 44);
    assert_eq!((app.sql.area(), board(&app).selected), (Area::Results, 0));
    keys(&mut app, &[KeyCode::Right]);
    assert_eq!(board(&app).cells[board(&app).selected].title, "Figures");
    keys(&mut app, &[KeyCode::Left]);
    keys(&mut app, &[KeyCode::Enter]);
    let rows = screen(&mut app, 140, 44);
    assert!(board(&app).full == Some(false) && rows[2].contains("Revenue by country") && !rows.join("\n").contains("Last orders"), "{rows:#?}");
    // Its places by the arrows, one of them picked.
    keys(&mut app, &[KeyCode::Right]);
    assert!(board(&app).at.is_some());
    keys(&mut app, &[KeyCode::Char(' ')]);
    assert_eq!(board(&app).picks.len(), 1);
    keys(&mut app, &[KeyCode::Char('r')]);
    let rows = screen(&mut app, 140, 44);
    assert!(board(&app).full == Some(true) && rows[4].contains("placed_at") && rows[5].contains("2026-"), "{rows:#?}");
    keys(&mut app, &[KeyCode::End]);
    screen(&mut app, 140, 44);
    keys(&mut app, &[KeyCode::Up]);
    screen(&mut app, 140, 44);
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(board(&app).full, None);
    keys(&mut app, &[KeyCode::Esc]);
    assert!(board(&app).picks.is_empty());

    // The layout by keys: undone byte for byte, saved.
    let was = text(&app);
    keys(&mut app, &[KeyCode::Char('e')]);
    assert!(board(&app).editing && screen(&mut app, 140, 44)[2].contains("Done"));
    keys(&mut app, &[KeyCode::Char('-')]);
    press(&mut app, KeyCode::Down, KeyModifiers::SHIFT);
    assert_ne!(text(&app), was);
    press(&mut app, KeyCode::Char('z'), KeyModifiers::CONTROL);
    press(&mut app, KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert_eq!(text(&app), was);
    press(&mut app, KeyCode::Char('y'), KeyModifiers::CONTROL);
    let now = text(&app);
    press(&mut app, KeyCode::Char('s'), KeyModifiers::CONTROL);
    settle_until(&mut app, |_| std::fs::read_to_string(&path).is_ok_and(|t| t == now));
    // Typing never reaches the file under the page.
    keys(&mut app, &['q', 'z', '1', 'd'].map(KeyCode::Char));
    press(&mut app, KeyCode::Char('d'), KeyModifiers::CONTROL);
    keys(&mut app, &[KeyCode::Backspace]);
    assert_eq!(text(&app), now);
    // Its text beside it, and the page alone again.
    keys(&mut app, &[KeyCode::Char('e')]);
    keys(&mut app, &[KeyCode::Char('t')]);
    let all = screen(&mut app, 140, 44).join("\n");
    assert!(all.contains("[lenz-dashboard]") && all.contains("Edit Layout"), "{all}");
}

#[test]
fn a_dashboard_is_laid_out_with_the_pointer() {
    let (_dir, mut app, _) = opened();
    screen(&mut app, 140, 44);
    app.command(Command::Dash(Dash::EditLayout));
    let rows = screen(&mut app, 140, 44);
    let width = |a: &App, i: usize| board(a).slots.iter().find(|s| s.tile == i).unwrap().width;
    let height = |a: &App, i: usize| board(a).slots.iter().find(|s| s.tile == i).unwrap().height;
    // The first chart's right edge to the left, then its lower one down.
    let edge = (rows[8].chars().position(|c| c == '▕').expect("an edge") as u16, 8);
    let was = (width(&app, 0), height(&app, 0));
    drag(&mut app, edge, (edge.0 - 18, edge.1));
    assert_eq!(width(&app, 0), was.0 - 2);
    let rows = screen(&mut app, 140, 44);
    let lower = (6, rows.iter().position(|r| r.chars().nth(6) == Some('▔')).expect("a lower edge") as u16);
    drag(&mut app, lower, (lower.0, lower.1 + 3));
    assert_eq!(height(&app, 0), was.1 + 3);
    // The figures by their title to the middle of the first: they change places.
    let rows = screen(&mut app, 140, 44);
    let (from, to) = (at(&rows, "Figures"), at(&rows, "Revenue"));
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), from);
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), (to.0 + 20, to.1 + 7));
    screen(&mut app, 140, 44);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), (to.0 + 20, to.1 + 7));
    assert_eq!(board(&app).cells[0].title, "Figures");
    let rows = screen(&mut app, 140, 44);
    assert!(at(&rows, "Figures").0 < at(&rows, "Revenue by country").0, "{rows:#?}");
}

#[test]
fn colours_are_chosen_from_a_list_that_shows_them() {
    let (_dir, page) = shop();
    let mut app = App::new(config(_dir.path()));
    app.editor.0.dispatch(Code::Open(page));
    settle_until(&mut app, read);
    screen(&mut app, 140, 45);
    keys(&mut app, &[KeyCode::Char('c')]);
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    let rows = screen(&mut app, 140, 45);
    assert!(rows.iter().any(|r| r.contains("■■■■■■■ Warm  Reds, golds and browns")) && rows.iter().any(|r| r.contains("■       Greece")), "{rows:#?}");
    keys(&mut app, &[KeyCode::Down, KeyCode::Down, KeyCode::Down, KeyCode::Enter]);
    settle_until(&mut app, read);
    let warm = sql_core::colors::Colors::Warm.list(app.editor.session().state().palette())[1];
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 45)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let drawn = terminal.backend().buffer().content.iter().filter(|c| c.fg == ratatui::style::Color::from_u32(warm) || c.bg == ratatui::style::Color::from_u32(warm)).count();
    assert!(drawn > 20, "{drawn} cells in the second colour");
}

/// A dashboard of 20 charts of 10,000 rows each, drawn as the pointer moves over a chart, a series is picked and the page
/// scrolls. Run in release, `-- --ignored --nocapture`.
#[test]
#[ignore = "a benchmark"]
fn dashboard_bench() {
    let dir = folder(Some(SALES));
    let own = dir.path().join("data/lenz-sql");
    std::fs::create_dir_all(own.join("consoles/Numbers/charts")).unwrap();
    std::fs::create_dir_all(own.join("dashboards")).unwrap();
    let lines = ["area, x day by month, y sum v, series few, stacked", "line, x day by day, y sum v", "horizontal bar, x few, y sum v", "bar, x day by week, y sum v, series few, stacked", "scatter, x day, y v"];
    let mut page = String::from("[lenz-dashboard]\ntitle = \"Large\"\n");
    for i in 0..20 {
        let sql = format!("-- chart: C{i}\n-- {}\nwith recursive n(i) as (select 0 union all select i + 1 from n where i < 9999) select date('2025-01-01', '+' || (i % 700) || ' days') as day, (i * 7919 + {i}) % 1000 as v, 'k' || (i % 6) as few from n;\n", lines[i % 5]);
        std::fs::write(own.join(format!("consoles/Numbers/charts/c{i}.sql")), sql).unwrap();
        page += &format!("\n[[chart]]\nfile = \"../consoles/Numbers/charts/c{i}.sql\"\nheight = 8\n");
    }
    let file = own.join("dashboards/Large.toml");
    std::fs::write(&file, page).unwrap();
    let mut app = App::new(config(dir.path()));
    app.editor.0.dispatch(Code::Open(file));
    settle_until(&mut app, |a| read(a) && a.sql.board(a.editor.session()).is_some_and(|b| b.cells.len() == 20));
    for (w, h) in [(160, 50), (240, 120)] {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        for what in ["point", "pick", "scroll"] {
            let mut ms: Vec<f64> = (0..41).map(|n| {
                let t = std::time::Instant::now();
                match what {
                    "point" => { app.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: 12 + n, row: 8, modifiers: KeyModifiers::NONE })); }
                    "pick" => app.command(Command::Dash(Dash::PickSeries { tile: 0, series: usize::from(n) % 6, add: false })),
                    _ => app.command(Command::Dash(Dash::Scroll(n))),
                }
                terminal.draw(|frame| app.draw(frame)).unwrap();
                t.elapsed().as_secs_f64() * 1e3
            }).collect();
            ms.sort_by(f64::total_cmp);
            println!("BENCH dashboard in {w} x {h}, {what:<7} median {:.2} ms, p95 {:.2}, max {:.2}", ms[20], ms[38], ms[40]);
        }
    }
}

fn shift_twice(app: &mut App) {
    for kind in [KeyEventKind::Press, KeyEventKind::Release, KeyEventKind::Press, KeyEventKind::Release] {
        app.handle(Event::Key(KeyEvent::new_with_kind(KeyCode::Modifier(crossterm::event::ModifierKeyCode::LeftShift), KeyModifiers::SHIFT, kind)));
    }
}

#[test]
fn shift_twice_on_a_dashboard_finds_dashboards_and_runs_lenz_sqls_commands() {
    let (_dir, mut app, page) = opened();
    screen(&mut app, 120, 40);
    let found = |app: &App, label: &str| app.editor.session().state().navigation().is_some_and(|n| !n.pending && n.rows.first().is_some_and(|r| r.label == label));
    // A key between two taps makes them single ones.
    let tap = |app: &mut App| for kind in [KeyEventKind::Press, KeyEventKind::Release] { app.handle(Event::Key(KeyEvent::new_with_kind(KeyCode::Modifier(crossterm::event::ModifierKeyCode::LeftShift), KeyModifiers::SHIFT, kind))); };
    tap(&mut app);
    press(&mut app, KeyCode::Right, KeyModifiers::NONE);
    tap(&mut app);
    assert!(app.editor.session().state().navigation().is_none());
    press(&mut app, KeyCode::Right, KeyModifiers::NONE);
    shift_twice(&mut app);
    assert!(app.editor.session().state().navigation().is_some(), "it opens over the page");
    for c in "shop sales".chars() { press(&mut app, KeyCode::Char(c), KeyModifiers::NONE); }
    settle_until(&mut app, |app| found(app, "Shop sales.toml"));
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    settle_until(&mut app, read);
    assert_eq!(app.editor.session().state().active().map(|t| t.source().to_path_buf()), Some(page));
    shift_twice(&mut app);
    for c in "add connection".chars() { press(&mut app, KeyCode::Char(c), KeyModifiers::NONE); }
    settle_until(&mut app, |app| found(app, Command::AddConnection.label()));
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(app.sql.dialog().is_some() && app.editor.session().state().navigation().is_none());
}

#[test]
fn a_dashboard_beside_its_own_code_stays_where_it_is() {
    let (_dir, mut app, _) = opened();
    app.editor.0.dispatch(Code::Split(code_core::session::Split::Columns));
    settle_until(&mut app, read);
    screen(&mut app, 160, 40);
    let place = |app: &App| (app.sql.page_covers(app.editor.session()), app.page.at);
    let (covers, area) = place(&app);
    let covers = covers.expect("the page shows");
    assert!(area.width < 100, "it has one pane: {area:?}");
    for pane in [1 - covers, covers, 1 - covers] {
        app.editor.0.dispatch(Code::FocusPane(pane));
        settle_until(&mut app, |_| true);
        let rows = screen(&mut app, 160, 40);
        assert_eq!(place(&app), (Some(covers), area), "{rows:#?}");
        assert!(rows.iter().any(|r| r.contains("[lenz-dashboard]")), "its code shows beside it: {rows:#?}");
    }
    // The code takes typing; a click on the page brings the page to the front.
    assert_eq!(app.sql.area(), Area::Editor);
    press(&mut app, KeyCode::Char('#'), KeyModifiers::NONE);
    assert!(text(&app).contains('#'));
    click(&mut app, (area.x + area.width / 2, area.y + area.height / 2));
    assert_eq!((app.editor.session().state().focused_pane(), app.sql.area()), (covers, Area::Results));
}

#[test]
fn a_dashboards_heading_shows_and_hides_its_code() {
    let (_dir, mut app, _) = opened();
    let rows = screen(&mut app, 140, 40);
    let spot = at(&rows, "Code");
    click(&mut app, spot);
    let rows = screen(&mut app, 140, 40);
    assert!(board(&app).text_shown && rows.iter().any(|r| r.contains("[lenz-dashboard]")), "{rows:#?}");
    let spot = at(&rows, "Hide Code");
    click(&mut app, spot);
    assert!(!board(&app).text_shown);
}
