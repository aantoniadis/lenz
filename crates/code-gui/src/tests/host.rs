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
    let server = f.view.read_with(&v, |r, _| r.status_segments().0.1);
    assert!(!server.is_empty(), "Lenz Code shows its language server item");
    assert!(f.view.read_with(&v, |r, _| r.activity_button().is_some()), "Lenz Code shows its log button");

    let kept = all[0];
    let hidden: Vec<CommandId> = all[1..].to_vec();
    let host = code_core::host::Host { hidden_groups: vec![CommandGroup::LanguageServers, CommandGroup::Dialect, CommandGroup::Sql], hidden: hidden.clone(), plain: true, panel: false };
    f.view.update(&mut v, |r, cx| {
        r.dispatch(Command::SetHost(Some(host)), cx);
        r.dispatch(Command::SetHostStatus("Numbers · SQLite".into()), cx);
    });
    draw(&mut v);
    assert_eq!(ids(&mut v), [kept], "no hidden command is drawn as a button");
    let (server, sql) = f.view.read_with(&v, |r, _| { let (server, _, _, sql, _) = r.status_segments(); (server, sql) });
    assert_eq!(server.1, "", "no language server item under a host");
    assert_eq!(sql.1, "Numbers · SQLite", "the host's own status item");
    assert!(f.view.read_with(&v, |r, _| r.activity_button().is_none() && r.details_button().is_none()), "no log or details button, as in the terminal");
    // The host's item is no Lenz Code control: a click on it opens nothing.
    v.simulate_click(sql.0.center(), Modifiers::none());
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none()));
    assert_eq!(std::fs::read(f.dir.path().join("query.sql")).unwrap(), b"select 1;\n");
}

#[gpui::test]
fn gui_a_hosts_frame_holds_the_views_status_bar(cx: &mut TestAppContext) {
    let f = fixture(cx, Some(("query.sql", b"select 1;\n")));
    settle(cx, &f, |v| v.session().state().active().is_some_and(|t| t.loaded()));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(500.0)));
    f.view.update(&mut v, |r, _| r.host_frame(Bounds { origin: point(px(0.0), px(0.0)), size: size(px(1200.0), px(300.0)) }));
    draw(&mut v);
    let (position, _, _, _, _) = f.view.read_with(&v, |r, _| r.status_segments());
    assert!(f32::from(position.0.bottom()) <= 300.0, "the status bar ends inside the host's frame: {:?}", position.0);
    assert!(f.view.read_with(&v, |r, _| r.commands_button().is_some_and(|(b, _)| f32::from(b.bottom()) <= 300.0)));
}
