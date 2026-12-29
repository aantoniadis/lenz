//! The Language Tools page, through real clicks and keys. A stand-in `go` installs gopls and one for `curl` brings a wrong
//! file, so an install of Delve fails here; each waits while the file `hold` is there.
use super::*;
use code_core::{session::ToolsCommand, tools::ToolButton};
use std::os::unix::fs::PermissionsExt;

struct Shop { f: Fixture, root: PathBuf }

fn program(path: &Path, script: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A Go project with `main.go` open and no tool of Go's.
fn shop(cx: &mut TestAppContext) -> (Shop, VisualTestContext) {
    let f = fixture_providers(cx, None, &[]);
    let home = std::fs::canonicalize(f.dir.path()).unwrap();
    let (bin, root, none) = (home.join("bin"), home.join("shop"), home.join("none"));
    let wait = format!("while [ -e '{}/hold' ]; do /bin/sleep 0.02; done", home.display());
    program(&bin.join("go"), &format!("if [ \"$1\" = version ]; then echo go version go1.26.0 linux/amd64; exit; fi\n{wait}\n/bin/mkdir -p \"$GOBIN\"\nprintf '#!/bin/sh\\necho golang.org/x/tools/gopls v0.24.0\\n' > \"$GOBIN/gopls\"\n/bin/chmod 755 \"$GOBIN/gopls\""));
    program(&bin.join("curl"), &format!("while [ \"$1\" != --output ]; do shift; done\necho FIXTURE_DOWNLOAD\n{wait}\necho other > \"$2\""));
    let file = home.join("config/lenz-code/providers.json");
    let mut settings: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    settings["providers"]["gopls"] = serde_json::json!({ "env": { "PATH": bin, "GOBIN": none, "GOPATH": none, "HOME": home } });
    std::fs::write(&file, settings.to_string()).unwrap();
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("main.go"), "package main\n").unwrap();
    f.view.update(cx, |r, cx| { r.dispatch(Command::Tools(ToolsCommand::Open(None)), cx); r.dispatch(Command::Tools(ToolsCommand::Close), cx); r.open_root(root.clone(), cx) });
    settle(cx, &f, scanned);
    f.view.update(cx, |r, cx| r.open(root.join("main.go"), cx));
    settle(cx, &f, active_is("main.go"));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(700.0)));
    draw(&mut v);
    (Shop { f, root }, v)
}

impl Shop {
    fn open(&self, cx: &mut TestAppContext, v: &mut VisualTestContext) {
        self.f.view.update_in(v, |r, w, cx| r.run(CommandId::LanguageTools, w, cx));
        settle(cx, &self.f, |r| r.session().state().tools().is_some_and(|page| !page.looking));
        draw(v);
    }
    fn layout(&self, v: &VisualTestContext) -> crate::tools_page::ToolsLayout { self.f.view.read_with(v, |r, _| r.tools_layout().expect("drawn")) }
    /// The state as drawn, and the button, of tool `name`.
    fn drawn(&self, v: &VisualTestContext, name: &str) -> (String, Option<ToolButton>) {
        let row = self.layout(v).rows.into_iter().find(|r| r.name.starts_with(name)).unwrap();
        (row.says, row.button.map(|(_, button)| button))
    }
    fn hold(&self, on: bool) {
        let file = self.root.parent().unwrap().join("hold");
        if on { std::fs::write(file, "").unwrap() } else { std::fs::remove_file(file).unwrap() }
    }
    fn at(&self, v: &VisualTestContext) -> usize { self.f.view.read_with(v, |r, _| r.session().state().tools().unwrap().at) }
}

fn inside(outer: &Bounds<Pixels>, inner: &Bounds<Pixels>) -> bool {
    inner.left() >= outer.left() && inner.right() <= outer.right() + px(0.5) && inner.top() >= outer.top() && inner.bottom() <= outer.bottom() + px(0.5) && inner.size.width > px(0.0) && inner.size.height > px(0.0)
}

#[gpui::test]
fn the_page_opens_from_the_menu_and_keeps_the_document(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    v.simulate_keystrokes("f2 home");
    let at = shop.f.view.read_with(&v, |r, _| r.server_rows().iter().position(|(_, id)| *id == Some(CommandId::LanguageTools)).unwrap());
    for _ in 0..at { v.simulate_keystrokes("down"); }
    v.simulate_keystrokes("enter");
    settle(cx, &shop.f, |r| r.session().state().tools().is_some_and(|page| !page.looking));
    draw(&mut v);
    let l = shop.layout(&v);
    assert_eq!(l.rows.iter().map(|r| (r.heading.as_deref(), r.role, r.name.as_str())).collect::<Vec<_>>(), [(Some("Go"), "Server", "gopls 0.24.0"), (None, "Debugger", "Delve 1.28.0")]);
    // Keys of the text and of the window stay with the page.
    v.simulate_keystrokes("x ctrl-v delete backspace ctrl-s f5 ctrl-z");
    v.simulate_input("typed");
    assert!(shop.f.view.read_with(&v, |r, _| matches!(r.modal, Some(Modal::Tools { .. })) && !r.session().state().tab_dirty(r.session().state().active().unwrap().id())));
    assert_eq!(std::fs::read(shop.root.join("main.go")).unwrap(), b"package main\n");
    // The tabs, by a click and by A.
    let (all, ..) = l.tabs.iter().find(|(_, all, _)| *all).unwrap();
    v.simulate_click(all.center(), Modifiers::default());
    settle(cx, &shop.f, |r| r.session().state().tools().is_some_and(|page| page.all && !page.looking));
    draw(&mut v);
    assert!(shop.layout(&v).scroll.total > 15);
    v.simulate_keystrokes("a");
    settle(cx, &shop.f, |r| r.session().state().tools().is_some_and(|page| !page.all && !page.looking));
    draw(&mut v);
    assert_eq!(shop.layout(&v).scroll.total, 2);
    // The file's own tools have commands that lead to their rows.
    for (id, name) in [(CommandId::InstallDebugger, "Delve"), (CommandId::InstallServer, "gopls")] {
        v.simulate_keystrokes("escape f2 home");
        let at = shop.f.view.read_with(&v, |r, _| r.server_rows().iter().position(|(_, row)| *row == Some(id)).unwrap());
        for _ in 0..at { v.simulate_keystrokes("down"); }
        v.simulate_keystrokes("enter");
        settle(cx, &shop.f, |r| r.session().state().tools().is_some_and(|page| !page.looking));
        draw(&mut v);
        assert!(shop.layout(&v).rows.iter().any(|row| row.on && row.name.starts_with(name)), "{name}");
        // It says what the tool does and how it comes before anything is fetched.
        let detail = shop.layout(&v).detail.unwrap().lines.join("");
        for text in if name == "Delve" { ["debugs Go", "SHA-256"] } else { ["Go", "golang.org/x/tools/gopls@v0.24.0"] } { assert!(detail.contains(text), "{text}: {detail}"); }
    }
    assert!(shop.f.view.read_with(&v, |r, _| r.session().installing().is_none()) && !shop.root.parent().unwrap().join("config/lenz-code/servers").exists());
    // Closed by its mark, by a click outside, and by Escape.
    let closes: [&dyn Fn(&mut VisualTestContext); 3] = [
        &|v| { let at = shop.layout(v).close.center(); v.simulate_click(at, Modifiers::default()) },
        &|v| v.simulate_click(gpui::point(px(3.0), px(300.0)), Modifiers::default()),
        &|v| v.simulate_keystrokes("escape"),
    ];
    for close in closes {
        assert!(shop.f.view.read_with(&v, |r, _| r.modal.is_some()));
        close(&mut v);
        assert!(shop.f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().state().tools().is_none()));
        shop.open(cx, &mut v);
    }
}

#[gpui::test]
fn a_press_installs_and_a_click_does_too(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    shop.hold(true);
    shop.open(cx, &mut v);
    assert_eq!(shop.drawn(&v, "Delve"), ("Missing".into(), Some(ToolButton::Install)));
    v.simulate_keystrokes("end enter");
    draw(&mut v);
    assert_eq!(shop.drawn(&v, "Delve"), ("Installing…".into(), Some(ToolButton::Cancel)));
    // A row alone is only chosen; its button installs.
    let row = |v: &VisualTestContext| shop.layout(v).rows.into_iter().find(|r| r.name.starts_with("gopls")).unwrap();
    let at = row(&v).bounds.origin + gpui::point(px(6.0), px(6.0));
    v.simulate_click(at, Modifiers::default());
    assert_eq!((shop.at(&v), row(&v).says), (0, "Missing".to_owned()));
    v.simulate_keystrokes("end");
    let at = row(&v).button.unwrap().0.center();
    v.simulate_click(at, Modifiers::default());
    draw(&mut v);
    assert_eq!((shop.drawn(&v, "gopls"), shop.drawn(&v, "Delve").0), (("Waiting".into(), Some(ToolButton::Cancel)), "Installing…".to_owned()));
    shop.hold(false);
    settle(cx, &shop.f, |r| r.session().installing().is_none() && !r.session().state().tools().unwrap().looking);
    draw(&mut v);
    assert_eq!((shop.drawn(&v, "gopls"), shop.drawn(&v, "Delve")), (("Installed by Lenz".into(), None), ("Missing".into(), Some(ToolButton::Retry))));
    v.simulate_keystrokes("end");
    draw(&mut v);
    let detail = shop.layout(&v).detail.unwrap().lines.join("\n");
    assert!(detail.contains("What came is not the file Lenz expects") && detail.contains("FIXTURE_DOWNLOAD"), "{detail}");
    v.simulate_keystrokes("ctrl-c");
    assert!(v.read_from_clipboard().unwrap().text().unwrap().contains("FIXTURE_DOWNLOAD"));
    // C ends it.
    shop.hold(true);
    v.simulate_keystrokes("enter c");
    settle(cx, &shop.f, |r| r.session().installing().is_none() && !r.session().state().tools().unwrap().looking);
    draw(&mut v);
    assert_eq!(shop.drawn(&v, "Delve"), ("Missing".into(), Some(ToolButton::Install)));
}

#[gpui::test]
fn the_page_closes_and_the_status_bar_leads_back(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    shop.hold(true);
    shop.open(cx, &mut v);
    v.simulate_keystrokes("end enter escape");
    draw(&mut v);
    let (at, label) = shop.f.view.read_with(&v, |r, _| item(r, frame::Slot::Server));
    assert_eq!(label, "Installing Delve…");
    assert!(shop.f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().installing() == Some("Delve")));
    v.simulate_click(at.center(), Modifiers::default());
    settle(cx, &shop.f, |r| r.session().state().tools().is_some_and(|page| !page.looking));
    draw(&mut v);
    let l = shop.layout(&v);
    assert!(l.rows.iter().any(|r| r.on && r.name.starts_with("Delve") && r.says == "Installing…"));
    v.simulate_keystrokes("c");
}

/// Debug that misses its debugger puts the way to it into the status bar.
#[gpui::test]
fn a_click_on_what_debug_missed_opens_its_row(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    std::fs::write(shop.root.join("go.mod"), "module shop\n\ngo 1.26\n").unwrap();
    std::fs::write(shop.root.join("main.go"), "package main\n\nfunc main() {}\n").unwrap();
    v.simulate_keystrokes("f5");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while shop.f.view.read_with(&v, |r, _| r.session().state().tool_offer().is_none()) {
        assert!(std::time::Instant::now() < until, "{:?}", shop.f.view.read_with(&v, |r, _| r.session().state().notices().to_vec()));
        shop.f.view.update(&mut v, |r, cx| { r.poll(cx); r.dispatch(Command::Launch { name: "shop".into(), debug: true }, cx) });
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    draw(&mut v);
    let (at, label) = shop.f.view.read_with(&v, |r, _| item(r, frame::Slot::Server));
    assert_eq!(label, "Install Delve…");
    v.simulate_click(at.center(), Modifiers::default());
    settle(cx, &shop.f, |r| r.session().state().tools().is_some_and(|page| !page.looking));
    draw(&mut v);
    assert!(shop.layout(&v).rows.iter().any(|r| r.on && r.name.starts_with("Delve") && r.says == "Missing"));
    assert!(shop.f.view.read_with(&v, |r, _| r.session().installing().is_none()), "a click alone fetches nothing");
}

#[gpui::test]
fn a_narrow_window_shows_every_state_and_button(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    shop.open(cx, &mut v);
    v.simulate_keystrokes("a");
    settle(cx, &shop.f, |r| r.session().state().tools().is_some_and(|page| page.all && !page.looking));
    for (w, h) in [(320.0, 240.0), (170.0, 90.0), (1100.0, 700.0)] {
        v.simulate_resize(size(px(w), px(h)));
        v.simulate_keystrokes("end down up down home");
        let window = Bounds { origin: gpui::point(px(0.0), px(0.0)), size: size(px(w), px(h)) };
        let total = shop.layout(&v).scroll.total;
        for at in 0..total {
            draw(&mut v);
            let l = shop.layout(&v);
            assert_eq!(shop.at(&v), at);
            assert!(inside(&window, &l.bounds));
            let row = l.rows.iter().find(|r| r.on).unwrap_or_else(|| panic!("row {at} is not shown at {w} × {h}"));
            let says = shop.f.view.read_with(&v, |r, _| { let row = &r.session().state().tools().unwrap().rows[at]; (row.says(), row.button()) });
            assert!(row.says.starts_with(&says.0) && inside(&l.bounds, &row.bounds) && inside(&row.bounds, &row.text), "{} at {w} × {h}", row.name);
            assert_eq!(row.button.map(|(_, b)| b), says.1);
            assert!(l.scroll.total <= l.scroll.visible || row.bounds.right() <= l.bounds.right() - px(8.0), "{} at {w} × {h} is under the scrollbar", row.name);
            if let Some((b, _)) = &row.button { assert!(inside(&row.bounds, b), "{} at {w} × {h}: {b:?} in {:?}", row.name, row.bounds) }
            v.simulate_keystrokes("down");
        }
        // What is said about it is in reach, whether beside the list or in its place.
        v.simulate_keystrokes("tab");
        draw(&mut v);
        assert!(shop.layout(&v).detail.is_some_and(|d| d.visible > 0));
        v.simulate_keystrokes("escape");
        assert!(shop.f.view.read_with(&v, |r, _| r.session().state().tools().is_some_and(|page| !page.reading)), "Escape leaves the text first");
    }
    for (w, h) in [(1.0, 1.0), (170.0, 90.0)] { v.simulate_resize(size(px(w), px(h))); v.simulate_keystrokes("end up tab end up tab"); draw(&mut v); }
    v.simulate_keystrokes("escape");
    assert!(shop.f.view.read_with(&v, |r, _| r.modal.is_none()));
}

#[gpui::test]
fn long_details_scroll_and_stay_in_range(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    program(&shop.root.parent().unwrap().join("bin/curl"), "i=0; while [ $i -lt 3000 ]; do echo \"line $i of output\"; i=$((i+1)); done; exit 1");
    shop.open(cx, &mut v);
    v.simulate_keystrokes("end enter");
    settle(cx, &shop.f, |r| r.session().installing().is_none() && !r.session().state().tools().unwrap().looking);
    draw(&mut v);
    v.simulate_keystrokes("tab end");
    let detail = |v: &mut VisualTestContext| { draw(v); shop.layout(v).detail.unwrap() };
    let d = detail(&mut v);
    assert!(d.lines.len() > 500 && d.first + d.visible == d.lines.len(), "{} {} {}", d.first, d.visible, d.lines.len());
    v.simulate_keystrokes("up");
    assert_eq!(detail(&mut v).first, d.first - 1);
    // Wider, there are fewer lines; higher, more of them show.
    for (w, h) in [(330.0, 400.0), (1400.0, 1200.0), (170.0, 90.0)] {
        v.simulate_keystrokes("end");
        v.simulate_resize(size(px(w), px(h)));
        let d = detail(&mut v);
        assert!(d.first + d.visible <= d.lines.len() && d.visible > 0, "{w} × {h}");
        v.simulate_keystrokes("end up");
        let e = detail(&mut v);
        assert_eq!(e.first + e.visible + 1, e.lines.len(), "{w} × {h}");
    }
    // Another row starts at its beginning.
    v.simulate_keystrokes("tab home");
    v.simulate_resize(size(px(1100.0), px(700.0)));
    assert_eq!(detail(&mut v).first, 0);
}

/// A narrow window cuts a row's state; the text under the list has all of it.
#[gpui::test]
fn what_a_row_says_is_whole_in_the_text_under_it(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx);
    shop.f.view.update(cx, |r, cx| r.dispatch(Command::Tools(ToolsCommand::Open(Some("jdtls"))), cx));
    settle(cx, &shop.f, |r| r.session().state().tools().is_some_and(|page| !page.looking));
    draw(&mut v);
    let d = shop.layout(&v).detail.unwrap();
    let shown = d.lines[d.first..d.first + d.visible].join("");
    for part in ["There is no such file", "as `executable` for jdtls"] { assert!(shown.contains(part), "{part}: {shown}"); }
}
