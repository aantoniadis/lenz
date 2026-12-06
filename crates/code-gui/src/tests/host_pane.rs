//! The hosted pane: one buffer of a host's session painted at the size the host asks for, without Lenz Code's
//! toolbar, tab bar, breadcrumbs or status bar.
use super::*;
use gpui::{Pixels, Render};

struct Host { editor: Entity<ReaderView>, size: gpui::Size<Pixels> }

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let size = self.size;
        div().size_full().child(self.editor.update(cx, |editor, cx| editor.pane(size, window, cx)))
    }
}

/// What the core and the painter saw at `size`: the text size the session was told, and each painted row's line
/// number (0: a wrapped continuation).
fn paint_at(cx: &mut TestAppContext, host: &Entity<Host>, size: gpui::Size<Pixels>) -> (Option<(usize, usize)>, Vec<u32>) {
    host.update(cx, |h, cx| { h.size = size; cx.notify(); });
    cx.run_until_parked();
    let editor = host.read_with(cx, |h, _| h.editor.clone());
    editor.read_with(cx, |v, _| (v.session().state().text_size(0), v.painted_pane_rows.clone()))
}

#[gpui::test]
fn a_hosted_pane_paints_one_buffer_at_the_requested_height(cx: &mut TestAppContext) {
    let f = fixture(cx, None);
    let editor = cx.new(|cx| ReaderView::new(Session::with_text_input((f.make)(true), true), None, cx));
    let text = (1..=12).map(|n| format!("SELECT {n};\n")).collect::<String>() + &"x".repeat(200);
    editor.update(cx, |v, cx| {
        v.dispatch(Command::NewHostBuffer { name: "Cell 1".into(), language: Some(lenz_content::highlight::Language::Sql), text: text.clone() }, cx);
    });
    let host = cx.new(|_| Host { editor: editor.clone(), size: size(px(600.0), px(0.0)) });
    cx.update(|cx| cx.open_window(Default::default(), |_, _| host.clone())).unwrap();

    let (sent, painted) = paint_at(cx, &host, size(px(600.0), px(3.0 * line_h())));
    assert_eq!(sent.map(|s| s.1), Some(3));
    assert_eq!(painted, [1, 2, 3], "three rows from the top, nothing over them");
    let (sent, painted) = paint_at(cx, &host, size(px(600.0), px(line_h() * 1.5)));
    assert_eq!((sent.map(|s| s.1), painted), (Some(1), vec![1]));
    let (sent, painted) = paint_at(cx, &host, size(px(600.0), px(0.0)));
    assert_eq!((sent.map(|s| s.1), painted), (Some(0), vec![]));

    editor.update(cx, |v, cx| {
        v.dispatch(Command::SetSoftWrap(true), cx);
        v.dispatch(Command::Scroll(12), cx);
    });
    let (sent, painted) = paint_at(cx, &host, size(px(160.0), px(4.0 * line_h())));
    let (cols, rows) = sent.unwrap();
    assert!(cols < 200 && rows == 4, "{cols} × {rows}");
    assert!(painted.contains(&13) && painted.contains(&0), "the long line wraps in the narrow pane: {painted:?}");
    editor.read_with(cx, |v, _| {
        assert_eq!(v.session().state().tabs().len(), 1, "the host's one buffer");
        assert!(!v.session().state().tab_dirty(v.session().state().active().unwrap().id()));
    });
}

#[gpui::test]
fn an_empty_hosted_pane_paints_no_welcome_screen(cx: &mut TestAppContext) {
    let f = fixture(cx, None);
    let editor = cx.new(|cx| ReaderView::new(Session::with_text_input((f.make)(true), true), None, cx));
    let host = cx.new(|_| Host { editor: editor.clone(), size: size(px(600.0), px(0.0)) });
    cx.update(|cx| cx.open_window(Default::default(), |_, _| host.clone())).unwrap();
    let (sent, painted) = paint_at(cx, &host, size(px(600.0), px(10.0 * line_h())));
    assert_eq!((sent.map(|s| s.1), painted), (Some(10), vec![]));
    editor.read_with(cx, |v, _| assert!(v.start_hits.is_empty(), "the welcome screen's targets are not in a host's pane"));
}

#[gpui::test]
fn a_hosted_pane_takes_editing_keys_and_clicks_and_leaves_code_commands_to_the_host(cx: &mut TestAppContext) {
    let f = fixture(cx, None);
    let editor = cx.new(|cx| ReaderView::new(Session::with_text_input((f.make)(true), true), None, cx));
    editor.update(cx, |v, cx| {
        v.session.enable_text_input_for_test();
        v.dispatch(Command::NewHostBuffer { name: "Cell 1".into(), language: Some(lenz_content::highlight::Language::Sql), text: "SELECT 1\nFROM t".into() }, cx);
    });
    let host = cx.new(|_| Host { editor: editor.clone(), size: size(px(600.0), px(5.0 * line_h())) });
    let window = cx.update(|cx| cx.open_window(Default::default(), |_, _| host.clone())).unwrap();
    let mut v = gpui::VisualTestContext::from_window(window.into(), cx);
    v.run_until_parked();
    let text = |v: &mut gpui::VisualTestContext| editor.read_with(v, |e, _| e.session().state().current_source().and_then(|d| d.copy_range(0..d.len_bytes())).unwrap_or_default());
    // A click on the second row gives the pane the keys and puts the caret on that line.
    v.simulate_click(gpui::point(px(400.0), px(line_h() * 1.5)), gpui::Modifiers::none());
    v.run_until_parked();
    let caret = editor.read_with(&v, |e, _| e.session().state().selection().map(|s| s.head));
    assert!(caret.is_some_and(|c| c >= "SELECT 1\n".len()), "{caret:?}");
    v.simulate_keystrokes("ctrl-end ; enter");
    assert_eq!(text(&mut v), "SELECT 1\nFROM t;\n");
    v.simulate_keystrokes("backspace shift-left ctrl-c");
    assert_eq!(v.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some(";"));
    assert_eq!(text(&mut v), "SELECT 1\nFROM t;");
    v.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&mut v), "SELECT 1\nFROM t;\n", "Undo restores the deleted line break");
    v.simulate_keystrokes("ctrl-p ctrl-n f10");
    editor.read_with(&v, |e, _| {
        assert_eq!(e.session().state().tabs().len(), 1, "Find File and New File stay with the host");
        assert!(e.modal.is_none(), "Lenz Code's command menu is not opened in the pane");
    });
}
