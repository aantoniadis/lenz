use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowHandle, point, px, size};
use sql_core::{Config, Dialog};

use crate::{SqlWindow, open_window};

struct Fixture {
    _dir: tempfile::TempDir,
    window: WindowHandle<SqlWindow>,
    v: VisualTestContext,
}

/// The production window, its settings in a disposable folder.
fn fixture(cx: &mut TestAppContext) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().to_owned();
    let make = move |dark| Config {
        themes: lenz_content::theme::ThemePaths::shared_under(&base.join("config"), &base.join("state")),
        overrides: Default::default(),
        dark,
        connections: Some(base.join("config/lenz-sql/connections.toml")),
    };
    let window = cx.update(|cx| open_window(cx, make, Default::default())).unwrap();
    let v = VisualTestContext::from_window(window.into(), cx);
    Fixture { _dir: dir, window, v }
}

fn draw(v: &mut VisualTestContext) {
    v.update(|w, cx| {
        let _ = w.draw(cx);
    });
}

fn dialog(f: &mut Fixture) -> Option<Dialog> {
    f.window.read_with(&f.v, |w, _| w.sql.dialog()).unwrap()
}

fn notice(f: &mut Fixture) -> Option<String> {
    f.window.read_with(&f.v, |w, _| w.sql.notice().map(str::to_owned)).unwrap()
}

#[gpui::test]
fn the_empty_window_draws_runs_reload_and_the_menu_without_a_connection(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    for (w, h) in [(800.0, 600.0), (240.0, 160.0), (80.0, 40.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
    }
    f.v.simulate_keystrokes("ctrl-r");
    assert_eq!(notice(&mut f).as_deref(), Some("Reloaded: no connections"));
    f.v.simulate_keystrokes("f10");
    assert_eq!(dialog(&mut f), Some(Dialog::Commands { selected: 0 }));
    draw(&mut f.v);
    // Enter on the disabled Connect row keeps the menu and says why; the menu holds Reload's key.
    f.v.simulate_keystrokes("enter ctrl-r");
    assert_eq!(dialog(&mut f), Some(Dialog::Commands { selected: 0 }));
    assert_eq!(notice(&mut f).as_deref(), Some("No connections yet: add one to connections.toml"));
    f.v.simulate_keystrokes("end up enter");
    assert_eq!(dialog(&mut f), Some(Dialog::About));
    f.v.simulate_keystrokes("escape");
    assert_eq!(dialog(&mut f), None);
    draw(&mut f.v);
}

#[gpui::test]
fn about_scrolls_in_a_narrow_window_and_closes_from_a_scrolled_position(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    f.v.simulate_resize(size(px(220.0), px(120.0)));
    f.v.simulate_keystrokes("f10 end up enter");
    assert_eq!(dialog(&mut f), Some(Dialog::About));
    draw(&mut f.v);
    let top = |f: &mut Fixture| f.window.read_with(&f.v, |w, _| f32::from(w.about.offset().y)).unwrap();
    assert_eq!(top(&mut f), 0.0);
    f.v.simulate_keystrokes("end");
    draw(&mut f.v);
    let end = top(&mut f);
    assert!(end < 0.0, "End scrolls About in a short window");
    f.v.simulate_keystrokes("end up");
    draw(&mut f.v);
    assert!(top(&mut f) > end, "Up after End moves at once");
    f.v.simulate_keystrokes("escape");
    assert_eq!(dialog(&mut f), None);
    // Reopened, About starts at its top.
    f.v.simulate_keystrokes("f10 end up enter");
    draw(&mut f.v);
    assert_eq!(top(&mut f), 0.0);
    f.v.simulate_resize(size(px(800.0), px(600.0)));
    draw(&mut f.v);
    f.v.simulate_keystrokes("enter");
    assert_eq!(dialog(&mut f), None);
}

#[gpui::test]
fn quit_closes_the_window_from_the_menu(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    f.v.simulate_keystrokes("f10 end enter");
    cx.run_until_parked();
    assert!(cx.update(|cx| cx.windows().is_empty()), "Quit closed the window");
}

fn click(f: &mut Fixture, selector: &'static str) {
    draw(&mut f.v);
    let bounds = f.v.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
    f.v.simulate_click(bounds.center(), Modifiers::none());
}

#[gpui::test]
fn clicks_reach_the_same_commands(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    f.v.simulate_resize(size(px(640.0), px(480.0)));
    click(&mut f, "Reload");
    assert_eq!(notice(&mut f).as_deref(), Some("Reloaded: no connections"));
    click(&mut f, "Commands");
    assert_eq!(dialog(&mut f), Some(Dialog::Commands { selected: 0 }));
    click(&mut f, "command-0");
    assert_eq!(dialog(&mut f), Some(Dialog::Commands { selected: 0 }), "a disabled row stays");
    click(&mut f, "command-2");
    assert_eq!(dialog(&mut f), Some(Dialog::About));
    click(&mut f, "Close");
    assert_eq!(dialog(&mut f), None);
    click(&mut f, "Commands");
    // Beside the box, not on it.
    draw(&mut f.v);
    f.v.simulate_click(point(px(2.0), px(470.0)), Modifiers::none());
    assert_eq!(dialog(&mut f), None);
}
