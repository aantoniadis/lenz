//! Lenz Code's view under a host's profile (Lenz SQL's): hidden commands leave the toolbar, and the status bar keeps
//! only the host's item beside the message and position.
use super::*;
use code_core::actions::CommandGroup;

#[gpui::test]
fn gui_a_hosts_hidden_commands_leave_the_toolbar_and_its_status_bar_is_plain(cx: &mut TestAppContext) {
    let f = fixture(cx, Some(("query.sql", b"select 1;\n")));
    settle(cx, &f, |v| v.session().state().active().is_some_and(|t| t.loaded()));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(500.0)));
    draw(&mut v);
    let ids = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.nav_buttons().into_iter().map(|b| b.2).collect::<Vec<_>>());
    let all = ids(&mut v);
    assert!(all.len() > 1, "{all:?}");
    let server = f.view.read_with(&v, |r, _| item(r, frame::Slot::Server).1);
    assert!(!server.is_empty(), "Lenz Code shows its language server item");
    assert!(f.view.read_with(&v, |r, _| r.status_item(frame::Slot::Terminal).is_some()), "Lenz Code shows its panels' switches");

    let kept = all[0];
    let hidden: Vec<CommandId> = all[1..].to_vec();
    let host = code_core::host::Host { hidden_groups: vec![CommandGroup::LanguageServers, CommandGroup::Dialect, CommandGroup::Sql], hidden: hidden.clone(), plain: true, panel: false, ..Default::default() };
    f.view.update(&mut v, |r, cx| {
        r.dispatch(Command::SetHost(Some(host)), cx);
        r.dispatch(Command::SetHostStatus("Numbers · SQLite".into()), cx);
    });
    draw(&mut v);
    assert_eq!(ids(&mut v), [kept], "no hidden command is drawn as a button");
    let (server, sql) = f.view.read_with(&v, |r, _| (item(r, frame::Slot::Server), item(r, frame::Slot::Sql)));
    assert_eq!(server.1, "", "no language server item under a host");
    assert_eq!(sql.1, "Numbers · SQLite", "the host's own status item");
    assert!(f.view.read_with(&v, |r, _| r.status_items().iter().all(|i| matches!(i.slot, frame::Slot::Message | frame::Slot::Sql | frame::Slot::Position))), "no panel switch, as in the terminal");
    // The host's item is no Lenz Code control: a click on it opens nothing.
    v.simulate_click(sql.0.center(), Modifiers::none());
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none()));
    assert_eq!(std::fs::read(f.dir.path().join("query.sql")).unwrap(), b"select 1;\n");
}

#[gpui::test]
fn gui_a_host_with_its_own_bars_gets_the_text_alone(cx: &mut TestAppContext) {
    let f = fixture(cx, Some(("query.sql", b"select 1;\n")));
    settle(cx, &f, |v| v.session().state().active().is_some_and(|t| t.loaded()));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(500.0)));
    f.view.update_in(&mut v, |r, window, _| { r.host_frame(Bounds { origin: point(px(0.0), px(40.0)), size: size(px(1000.0), px(300.0)) }, 0.0, window); r.host_tabs(200.0); });
    draw(&mut v);
    f.view.read_with(&v, |r, _| {
        assert!(r.status_items().is_empty() && r.nav_buttons().is_empty() && r.commands_button().is_none(), "the host draws the bars");
        assert_eq!(r.panes[0].bar.2, 0.0, "the tabs are at the frame's top");
        assert!(r.tabs_end(&r.panes[0]) <= 800.0, "the tabs leave the host's buttons their room");
    });
    // A click on the first line, in the window's coordinates, puts the caret at its end.
    let at = f.view.read_with(&v, |r, _| point(r.panes[0].text.right() - px(20.0), px(40.0) + r.panes[0].text.top() + px(line_h() / 2.0)));
    v.simulate_click(at, Modifiers::none());
    draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| r.session.state().selection().map(|s| s.head)), Some(9));
}
