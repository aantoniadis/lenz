//! The results pane's edge and the chart side bar's edge, dragged and double-clicked through real pointer input, their
//! menu commands through the keys, tiny windows, and the embedded icons.

use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Point, Pixels, TestAppContext, point, px, size};
use lenz_gpui::testing::PressTimes as _;
use sql_core::{Command, MENU, layout};

use super::{Fixture, SALES, click, console, draw, fixture, read, settle};

fn drag(f: &mut Fixture, from: Point<Pixels>, to: Point<Pixels>) {
    f.v.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    f.v.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    f.v.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    draw(&mut f.v);
}

fn double_click(f: &mut Fixture, at: Point<Pixels>) {
    for click_count in [1, 2] {
        f.v.simulate_event(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::none(), click_count, first_mouse: false });
        f.v.simulate_event(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::none(), click_count });
    }
    draw(&mut f.v);
}

/// A command from the SQL Commands menu by the keys: F7, down to its row, Enter.
fn from_menu(f: &mut Fixture, command: Command) {
    let at = MENU.iter().position(|c| *c == command).expect("listed");
    f.v.simulate_keystrokes("f7");
    f.v.press_times("down", at);
    f.v.simulate_keystrokes("enter");
    draw(&mut f.v);
}

fn ran(cx: &mut TestAppContext) -> Fixture {
    let mut f = fixture(cx, Some(SALES));
    console(&mut f, "select day, total, city from d;", 0);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |w, cx| w.sql.results(w.session(cx)).is_some_and(|r| r.shown().is_some_and(|s| s.rows.len() == 60)));
    draw(&mut f.v);
    f
}

#[gpui::test]
fn the_pane_edge_grabs_beside_its_line_resets_on_a_double_click_and_steps_from_the_menu(cx: &mut TestAppContext) {
    let mut f = ran(cx);
    let pane_h = |f: &mut Fixture| read(f, |w, _| w.pane_h);
    let share = |f: &mut Fixture| read(f, |w, _| w.sql.layout().share);
    let handle = f.v.debug_bounds("pane-edge").expect("the pane's edge handle");
    assert!(handle.size.height >= px(12.0), "the handle is taller than the line: {handle:?}");
    // Pressed just above the line, over Lenz Code's view: the handle takes it, and the pane follows the pointer.
    let before = pane_h(&mut f);
    let from = point(handle.center().x, handle.center().y - px(5.0));
    drag(&mut f, from, point(from.x, from.y - px(90.0)));
    let after = pane_h(&mut f);
    assert!((after - before - 90.0).abs() < 1.5, "{after} after {before}");
    assert!(share(&mut f).is_some());
    // A double click on it gives the pane its default height again.
    let at = f.v.debug_bounds("pane-edge").unwrap().center();
    double_click(&mut f, at);
    assert_eq!(share(&mut f), None);
    assert!((pane_h(&mut f) - before).abs() < 0.5);
    // The menu's Taller and Shorter step by tenths; Reset comes back.
    from_menu(&mut f, Command::TallerPane);
    assert_eq!(share(&mut f), Some(layout::DEFAULT_SHARE + layout::STEP));
    assert!(pane_h(&mut f) > before + 20.0);
    from_menu(&mut f, Command::ShorterPane);
    from_menu(&mut f, Command::ShorterPane);
    assert_eq!(share(&mut f), Some(layout::DEFAULT_SHARE - layout::STEP));
    from_menu(&mut f, Command::ResetPane);
    assert_eq!(share(&mut f), None);
}

#[gpui::test]
fn after_a_drag_and_a_resize_to_a_tiny_window_the_grid_keeps_end_then_up_in_view(cx: &mut TestAppContext) {
    let mut f = ran(cx);
    let handle = f.v.debug_bounds("pane-edge").unwrap().center();
    drag(&mut f, handle, point(handle.x, handle.y - px(400.0)));
    let line = read(&mut f, |w, _| w.line_h());
    for (w, h) in [(300.0, 200.0), (220.0, 120.0), (900.0, 700.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
        let (pane_h, room) = read(&mut f, |w, _| (w.pane_h, w.pane_room));
        assert!(pane_h >= (3.0 * line).min(room) - 0.5 && pane_h <= room + 0.5, "{pane_h} in {room}");
        if h < 300.0 { continue; }
        click(&mut f, "value-0-0");
        f.v.simulate_keystrokes("end up");
        draw(&mut f.v);
        let at = read(&mut f, |w, cx| w.sql.results(w.session(cx)).and_then(|r| r.shown()).map(|s| s.cursor.0));
        assert_eq!(at, Some(58));
        let (cell, pane) = (f.v.debug_bounds("value-58-0").expect("the cursor's row is drawn"), f.v.debug_bounds("pane").unwrap());
        assert!(cell.bottom() <= pane.bottom() + px(1.0), "{cell:?} below {pane:?}");
    }
    // Tiny: Escape and the menu still work.
    f.v.simulate_resize(size(px(160.0), px(90.0)));
    draw(&mut f.v);
    from_menu(&mut f, Command::TallerPane);
    f.v.simulate_resize(size(px(900.0), px(700.0)));
    draw(&mut f.v);
}

#[gpui::test]
fn the_chart_bar_resizes_from_its_edge_resets_on_a_double_click_and_hides_from_the_menu(cx: &mut TestAppContext) {
    let mut f = ran(cx);
    click(&mut f, "view-chart");
    draw(&mut f.v);
    let char_w = read(&mut f, |w, _| lenz_gpui::cell_w(w.font_size));
    let bar_w = |f: &mut Fixture| f.v.debug_bounds("chart-bar").map(|b| f32::from(b.size.width));
    let before = bar_w(&mut f).expect("the side bar beside the chart");
    assert!((before - f32::from(layout::DEFAULT_BAR) * char_w).abs() < 1.0);
    let edge = f.v.debug_bounds("chart-bar-edge").expect("the bar's edge").center();
    drag(&mut f, edge, point(edge.x - px(10.0 * char_w), edge.y));
    assert_eq!(read(&mut f, |w, _| w.sql.layout().bar), layout::DEFAULT_BAR + 10);
    assert!((bar_w(&mut f).unwrap() - before - 10.0 * char_w).abs() < 1.0);
    // Dragged far right: the bar keeps its minimum; far left: the chart keeps its room.
    let edge = f.v.debug_bounds("chart-bar-edge").unwrap().center();
    drag(&mut f, edge, point(px(895.0), edge.y));
    assert_eq!(read(&mut f, |w, _| w.sql.layout().bar), layout::MIN_BAR);
    let edge = f.v.debug_bounds("chart-bar-edge").unwrap().center();
    drag(&mut f, edge, point(px(0.0), edge.y));
    let (pane, bar) = (f.v.debug_bounds("pane").unwrap(), f.v.debug_bounds("chart-bar").unwrap());
    assert!(f32::from(bar.left() - pane.left()) >= f32::from(layout::MIN_CHART) * char_w - 1.0, "the chart keeps its room: {bar:?} in {pane:?}");
    let at = f.v.debug_bounds("chart-bar-edge").unwrap().center();
    double_click(&mut f, at);
    assert_eq!(read(&mut f, |w, _| w.sql.layout().bar), layout::DEFAULT_BAR);
    // Hidden from the menu, the chart takes the pane; shown again.
    from_menu(&mut f, Command::ToggleChartBar);
    assert!(f.v.debug_bounds("chart-bar").is_none() && f.v.debug_bounds("chart-bar-edge").is_none());
    from_menu(&mut f, Command::ToggleChartBar);
    assert!(f.v.debug_bounds("chart-bar").is_some());
}

/// Every glyph the panel, the pane's heading, the chart kinds and the find widget draw in Lenz Icons.
fn drawn_icons() -> Vec<char> {
    use lenz_content::find::FindOption;
    use lenz_gpui::find::Control;
    // The panel's from its source, so a row added there cannot be left out here.
    let panel: Vec<char> = include_str!("../../../sql-core/src/panel.rs").split("#[cfg(test)]").next().unwrap_or("").split("'\\u{").skip(1).filter_map(|s| char::from_u32(u32::from_str_radix(s.split('}').next()?, 16).ok()?))
        .filter(|c| ('\u{e000}'..'\u{f8ff}').contains(c)).collect();
    assert!(panel.contains(&'\u{eacd}') && panel.len() > 15, "{panel:?}");
    let controls = [Control::Option(FindOption::Case), Control::Option(FindOption::Word), Control::Option(FindOption::Regex), Control::Previous,
        Control::Next, Control::InSelection, Control::Close, Control::PreserveCase, Control::Replace, Control::ReplaceAll];
    let find = controls.iter().map(|c| c.glyph(false).0).chain([Control::ToggleReplace.glyph(true).0, Control::ToggleReplace.glyph(false).0]);
    let pane = [crate::chart::TABLE, crate::chart::CHART, crate::glyphs::EXPORT].into_iter().chain(sql_core::chart::Kind::ALL.map(crate::chart::kind_glyph));
    panel.into_iter().chain(find).chain(pane).chain(crate::EDIT_GLYPH.chars()).chain(crate::glyphs::ALL.iter().copied()).collect()
}

const LENZ_ICONS: &[u8] = include_bytes!("../../../../assets/fonts/LenzIcons.ttf");

/// The window's icons come from the embedded Lenz Icons whatever is installed (an old Nerd Font or none): every
/// glyph it draws is in its character map. GPUI's test platform has no fonts, so the map is read from the file.
#[test]
fn every_icon_the_window_draws_is_in_the_embedded_font() {
    use skrifa::MetadataProvider;
    let font = skrifa::FontRef::new(LENZ_ICONS).expect("a font");
    let missing: Vec<char> = drawn_icons().into_iter().filter(|g| font.charmap().map(*g).is_none()).collect();
    assert!(missing.is_empty(), "{missing:?}");
    let kinds: std::collections::BTreeSet<char> = sql_core::chart::Kind::ALL.map(crate::chart::kind_glyph).into_iter().collect();
    assert_eq!(kinds.len(), sql_core::chart::Kind::ALL.len(), "a glyph of its own for each kind");
}

/// On the Linux text system itself, with no installed fonts but a text face, Lenz Icons resolves as a font of its own
/// and shapes every icon from its own glyphs. It takes a face as a primary font only when it maps 'm'; without one,
/// every icon came from fallback, so a font with the same code point drew it (a system font's U+E000 drew a diamond
/// in place of the histogram).
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[test]
fn the_linux_text_system_shapes_every_icon_from_the_embedded_font() {
    use gpui::{FontRun, PlatformTextSystem};
    let system = gpui_renderer_wgpu::CosmicTextSystem::new_without_system_fonts("IBM Plex Sans");
    let plex: &[u8] = include_bytes!("../../../../assets/fonts/IBMPlexSans-Regular.ttf");
    system.add_fonts(vec![plex.into(), LENZ_ICONS.into()]).expect("fonts added");
    let id = system.font_id(&gpui::font("Lenz Icons")).expect("Lenz Icons is a font of its own");
    let text: String = drawn_icons().into_iter().collect();
    let line = system.layout_line(&text, px(16.0), &[FontRun { len: text.len(), font_id: id }]);
    let glyphs: Vec<_> = line.runs.iter().flat_map(|r| r.glyphs.iter().map(move |g| (r.font_id, g.id.0))).collect();
    assert_eq!(glyphs.len(), text.chars().count());
    let elsewhere: Vec<_> = text.chars().zip(&glyphs).filter(|(_, (font, glyph))| *font != id || *glyph == 0).map(|(c, _)| c).collect();
    assert!(elsewhere.is_empty(), "drawn from another font or missing: {elsewhere:?}");
}
