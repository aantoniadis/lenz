//! The frame around the content, the same in Lenz Diff, Lenz Code and Lenz SQL: a top bar, panel headers and a
//! status bar, set in the embedded Inter, as IntelliJ's is. Code, diffs and values stay in the monospace font.
//!
//! Labels are not cells here: [`Ui::width`] measures them without a window, so a layout and its hit-testing agree.

use std::borrow::Cow;
use std::sync::Arc;

use gpui::{App, Bounds, Font, FontId, FontWeight, Hsla, SharedString, TextAlign, TextRun, TextSystem, Window, point, prelude::*, px, quad, size};
use lenz_content::theme::{Ink, Palette, mix};

use crate::{color, icons};

/// The interface font, embedded unmodified (SIL OFL 1.1; see `LICENSE-FONTS`).
pub const FAMILY: &str = "Inter";

/// Give the text system the interface font, once per process.
fn register(system: &TextSystem) {
    static DONE: std::sync::Once = std::sync::Once::new();
    let files: [&[u8]; 2] = [include_bytes!("../../../assets/fonts/Inter-Regular.otf"), include_bytes!("../../../assets/fonts/Inter-SemiBold.otf")];
    DONE.call_once(|| { let _ = system.add_fonts(files.into_iter().map(Cow::Borrowed).collect()); });
}

/// Heights at a 13 px font; they scale with it.
pub const TOP_BAR_H: f32 = 40.0;
pub const PANEL_HEADER_H: f32 = 32.0;
pub const STATUS_BAR_H: f32 = 28.0;
/// A row of a file, branch or commit list.
pub const LIST_ROW_H: f32 = 24.0;
/// A top bar button, and one inside a panel header or a segmented switch.
pub const BUTTON_H: f32 = 26.0;
pub const SMALL_BUTTON_H: f32 = 22.0;
/// Space left and right of a button's label, and between its icon and label.
pub const BUTTON_PAD: f32 = 9.0;
pub const ICON_PAD: f32 = 5.0;
pub const ICON_GAP: f32 = 6.0;

/// Prepare the fonts a window's first frame draws, `code` among them, on another thread while the window is made. The
/// Linux text system goes through every installed face at the first use of each font, which the frame would wait for.
pub fn prewarm(cx: &mut App, code: &Font) {
    let sans = gpui::font(FAMILY);
    let fonts = [code.clone(), sans.clone(), Font { weight: FontWeight::SEMIBOLD, ..sans }, crate::icon_font(cx)];
    let system = cx.text_system().clone();
    register(&system);
    // one at a time: the text system is locked meanwhile
    cx.background_executor().spawn(async move { for f in fonts { system.prewarm_fonts(&[f]); } }).detach();
}

/// The interface font at the window's size.
#[derive(Clone)]
pub struct Ui {
    pub font: Font,
    pub strong: Font,
    pub icons: Font,
    system: Arc<TextSystem>,
    ids: [FontId; 2],
    /// Advances of the printable ASCII letters per pixel of font size, regular then semibold.
    ascii: Arc<[[f32; 95]; 2]>,
}

impl Ui {
    pub fn new(cx: &mut App) -> Self {
        let icons = crate::icon_font(cx);
        let system = cx.text_system().clone();
        register(&system);
        let font = gpui::font(FAMILY);
        let strong = Font { weight: FontWeight::SEMIBOLD, ..font.clone() };
        let ids = [system.resolve_font(&font), system.resolve_font(&strong)];
        let ascii = ids.map(|id| std::array::from_fn(|i| advance(&system, id, (b' ' + i as u8) as char)));
        Self { font, strong, icons, system, ids, ascii: Arc::new(ascii) }
    }

    /// The drawn width of `s` at `size` (kerning aside, which only narrows it).
    pub fn width(&self, s: &str, size: f32, strong: bool) -> f32 {
        let table = &self.ascii[usize::from(strong)];
        let em: f32 = s.chars().map(|c| match c {
            ' '..='~' => table[c as usize - 32],
            _ => advance(&self.system, self.ids[usize::from(strong)], c),
        }).sum();
        em * size
    }

    /// `s` cut to `w` pixels with an ellipsis, whole when it fits, empty when not even one letter does.
    pub fn fit<'a>(&self, s: &'a str, size: f32, strong: bool, w: f32) -> Cow<'a, str> {
        if self.width(s, size, strong) <= w { return Cow::Borrowed(s); }
        let mut room = w - self.width("…", size, strong);
        let head: String = s.chars().take_while(|c| { room -= self.width(c.encode_utf8(&mut [0; 4]), size, strong); room >= 0.0 }).collect();
        if head.is_empty() { Cow::Borrowed("") } else { Cow::Owned(format!("{}…", head.trim_end())) }
    }

    /// Paint one line of `s`, its row's top at `y` and height `h`.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&self, window: &mut Window, cx: &mut App, x: f32, y: f32, h: f32, s: &str, size: f32, strong: bool, c: u32) {
        line(window, cx, if strong { &self.strong } else { &self.font }, x, y, h, s, size, c);
    }

    /// Paint icon `glyph` with its left edge at `x`, centred in the row `y..y + h`.
    #[allow(clippy::too_many_arguments)]
    pub fn icon(&self, window: &mut Window, cx: &mut App, x: f32, y: f32, h: f32, glyph: char, size: f32, c: u32) {
        line(window, cx, &self.icons, x, y, h, glyph.encode_utf8(&mut [0; 4]), size, c);
    }
}

/// One letter's advance per pixel of font size; a letter the font lacks comes from a fallback about an em wide.
fn advance(system: &TextSystem, id: FontId, c: char) -> f32 {
    system.advance(id, px(1.0), c).map_or(1.0, |s| f32::from(s.width))
}

#[allow(clippy::too_many_arguments)]
fn line(window: &mut Window, cx: &mut App, font: &Font, x: f32, y: f32, h: f32, s: &str, size: f32, c: u32) {
    if s.is_empty() { return; }
    let s = lenz_content::display::show_bidi(&lenz_content::display::cap_marks(s)).into_owned();
    let run = TextRun { len: s.len(), font: font.clone(), color: color(c), background_color: None, underline: None, strikethrough: None };
    let shaped = window.text_system().shape_line(SharedString::from(s), px(size), &[run], None);
    let _ = shaped.paint(point(px(x), px(y)), px(h), TextAlign::Left, None, window, cx);
}

/// A rounded fill: a button's, a chip's, a selected segment's.
pub fn round(window: &mut Window, x: f32, y: f32, w: f32, h: f32, radius: f32, fill: u32) {
    window.paint_quad(quad(
        Bounds { origin: point(px(x), px(y)), size: size(px(w.max(0.0)), px(h.max(0.0))) },
        px(radius), color(fill), px(0.0), gpui::transparent_black(), Default::default(),
    ));
}

/// A rounded outline, drawn inside `x, y, w, h`.
#[allow(clippy::too_many_arguments)]
pub fn outline(window: &mut Window, x: f32, y: f32, w: f32, h: f32, radius: f32, fill: u32, edge: u32) {
    window.paint_quad(quad(
        Bounds { origin: point(px(x), px(y)), size: size(px(w.max(0.0)), px(h.max(0.0))) },
        px(radius), color(fill), px(1.0), color(edge), Default::default(),
    ));
}

/// What a painted dialog button does: the one Enter runs, one that loses work, any other, or one that cannot run now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press { Main, Destructive, Plain, Disabled }

/// Paint a dialog's button on a floating box: the main one filled, the others outlined, `label` centred at `size`.
#[allow(clippy::too_many_arguments)]
pub fn dialog_button(ui: &Ui, window: &mut Window, cx: &mut App, p: &Palette, b: Bounds<gpui::Pixels>, label: &str, size: f32, press: Press) {
    let (x, y, w, h) = (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
    let (bg, border) = p.raised();
    let ground = if press != Press::Disabled && b.contains(&window.mouse_position()) { p.menu_selected(bg) } else { bg };
    let (fill, edge, text) = match press {
        Press::Main => { let (fill, text) = p.primary(); (fill, fill, text) }
        Press::Destructive => (ground, p.error, p.readable_on(p.error, ground)),
        Press::Plain => (ground, border, p.ink(ground).normal),
        Press::Disabled => (ground, border, p.ink(ground).disabled),
    };
    let strong = press == Press::Main;
    outline(window, x, y, w, h, 5.0, fill, edge);
    let label = ui.fit(label, size, strong, w - 12.0);
    ui.text(window, cx, x + ((w - ui.width(&label, size, strong)) / 2.0).max(0.0), y, h, &label, size, strong, text);
}

/// The frame's colours for one theme: text levels on the bars, and the fills of its controls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chrome {
    pub bar: u32,
    pub line: u32,
    pub ink: Ink,
    /// Under the pointer, and a control that is on.
    pub hover: u32,
    pub on: u32,
}

impl Chrome {
    pub fn new(p: &Palette) -> Self {
        Self { bar: p.header_bg, line: p.border, ink: p.ink(p.header_bg), hover: mix(p.header_bg, p.fg, 0.10), on: mix(p.header_bg, p.fg, 0.17) }
    }
}

/// How a bar's button looks now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub on: bool,
    pub disabled: bool,
    /// The one action a view is for: filled.
    pub primary: bool,
    /// In a panel header, a segment or the status bar.
    pub small: bool,
}

/// A bar's button as an element: `icon`, `label` or both. `scale` is the window's font size over 13.
#[allow(clippy::too_many_arguments)]
pub fn button(ui: &Ui, chrome: &Chrome, palette: &Palette, scale: f32, id: &'static str, icon: Option<char>, label: SharedString, look: Look) -> gpui::Stateful<gpui::Div> {
    let (fill, text) = if look.primary && !look.disabled { palette.primary() } else { (chrome.on, if look.disabled { chrome.ink.disabled } else if look.on { chrome.ink.strong } else { chrome.ink.normal }) };
    let hover = if look.on || look.primary { fill } else { chrome.hover };
    let text: Hsla = color(text);
    let h = if look.small { SMALL_BUTTON_H } else { BUTTON_H };
    gpui::div().id(id).debug_selector(move || id.into()).h(px(h * scale)).px(px(if label.is_empty() { ICON_PAD } else { BUTTON_PAD } * scale))
        .flex().flex_shrink_0().items_center().justify_center().gap(px(ICON_GAP * scale)).rounded(px(5.0)).whitespace_nowrap().text_color(text)
        .when(look.on || look.primary && !look.disabled, |d| d.bg(color(fill)))
        .when(!look.disabled, |d| d.cursor_pointer().hover(|d| d.bg(color(hover))))
        .when_some(icon, |d, c| d.child(glyph(ui, scale, c, 16.0)))
        .when(!label.is_empty(), |d| d.child(label))
}

/// An icon as an element, `at_13` pixels large at a 13 px font.
pub fn glyph(ui: &Ui, scale: f32, c: char, at_13: f32) -> gpui::Div {
    gpui::div().flex_shrink_0().font(ui.icons.clone()).text_size(px(at_13 * scale)).line_height(px(at_13 * scale)).child(SharedString::from(c.to_string()))
}

/// The top bar's search field: one click from every command. It opens the command palette, which takes the typing.
pub fn command_field(ui: &Ui, chrome: &Chrome, palette: &Palette, scale: f32, w: f32, label: &'static str, key: &'static str) -> gpui::Stateful<gpui::Div> {
    let ink = palette.ink(palette.bg);
    gpui::div().id("command-field").debug_selector(|| "command-field".into()).w(px(w)).h(px(BUTTON_H * scale)).px(px(BUTTON_PAD * scale)).flex().flex_shrink_0().items_center()
        .gap(px(7.0 * scale)).rounded(px(6.0)).border_1().border_color(color(chrome.line)).bg(color(palette.bg)).text_color(color(ink.secondary))
        .cursor_pointer().hover(|d| d.text_color(color(ink.normal)).border_color(color(mix(chrome.line, palette.fg, 0.3))))
        .child(glyph(ui, scale, icons::SEARCH, 14.0))
        .child(gpui::div().flex_1().overflow_hidden().whitespace_nowrap().child(label))
        .when(!key.is_empty(), |d| d.child(gpui::div().flex_shrink_0().text_size(px(12.0 * scale)).child(key)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn labels_are_measured_and_cut_to_the_room_they_have(cx: &mut gpui::TestAppContext) {
        let ui = cx.update(Ui::new);
        let w = ui.width("Changes", 13.0, true);
        assert!(w > 0.0 && ui.width("Changes in", 13.0, true) > w);
        assert!((ui.width("Changes", 26.0, true) - 2.0 * w).abs() < 0.01, "widths scale with the size");
        assert_eq!(ui.fit("Changes", 13.0, true, w), "Changes");
        let cut = ui.fit("Changes", 13.0, true, w - 1.0);
        assert!(cut.ends_with('…') && ui.width(&cut, 13.0, true) <= w - 1.0, "{cut}");
        assert_eq!(ui.fit("Changes", 13.0, true, 2.0), "");
        assert!(!ui.fit("é界.rs and more", 13.0, false, 60.0).is_empty(), "letters outside ASCII are cut whole");
    }
}
