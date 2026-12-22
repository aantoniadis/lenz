//! Frame parts the terminal apps share: a panel's heading, the keyboard's row, the status bar's switches and keys.
use lenz_content::{display::field_text, theme::{Palette, blend}};
use ratatui::{buffer::Buffer, layout::Rect, style::{Color, Modifier, Style}, widgets::{Block, BorderType, Clear, Widget}};
use std::sync::OnceLock;
use unicode_width::UnicodeWidthStr;

pub fn color(rgb: u32) -> Color { Color::Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8) }
fn ink(fg: u32, bg: u32) -> Style { Style::default().fg(color(fg)).bg(color(bg)) }

fn no_color() -> bool {
    static SET: OnceLock<bool> = OnceLock::new();
    *SET.get_or_init(|| std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()))
}

/// Last in every frame: under `NO_COLOR` no cell keeps a colour. Crossterm writes each colour change as a full reset
/// there, which would also end the bold and underline that then carry the meaning.
pub fn finish(frame: &mut ratatui::Frame) { if no_color() { strip(frame.buffer_mut()); } }
fn strip(buf: &mut Buffer) { for cell in &mut buf.content { cell.fg = Color::Reset; cell.bg = Color::Reset; } }

/// A changed line's sign in the gutter: a bar in the change's colour, its `letter` where there is no colour to tell by.
pub fn bar(letter: &'static str) -> &'static str { if no_color() { letter } else { "▎" } }

/// `style` for a current item, underlined when `NO_COLOR` takes its fill away.
pub fn current(style: Style) -> Style { if no_color() { style.add_modifier(Modifier::UNDERLINED) } else { style } }

/// The filled look of a switch that is on.
pub fn on(p: &Palette) -> Style { current(ink(p.fg, p.selected_bg)) }

/// `text` in at most `width` cells, its end as `…` when it does not fit.
pub fn fit(text: &str, width: u16) -> String {
    let text = field_text(text);
    if text.width() <= usize::from(width) { return text.into_owned(); }
    let mut out = String::new();
    for c in text.chars() {
        out.push(c);
        if out.width() >= usize::from(width) { out.pop(); break; }
    }
    if width > 0 { out.push('…'); }
    out
}

/// A run of styled text at `x`, cut at `end`; the column after it.
pub fn text(buf: &mut Buffer, x: u16, y: u16, end: u16, text: &str, style: Style) -> u16 {
    if x >= end { return x; }
    buf.set_stringn(x, y, field_text(text), usize::from(end - x), style).0
}

/// A panel's heading row: the bold name (in the accent where the keyboard is), then what it holds. The column after it.
pub fn heading(buf: &mut Buffer, row: Rect, title: &str, about: &str, focused: bool, p: &Palette) -> u16 {
    if row.width == 0 || row.height == 0 { return row.x; }
    let base = ink(p.dim, p.header_bg);
    buf.set_style(Rect { height: 1, ..row }, base);
    let ink = color(if focused { p.readable_on(p.accent, p.header_bg) } else { p.fg });
    let title = fit(title, row.width.saturating_sub(2));
    let x = text(buf, row.x + 1, row.y, row.right(), &title, base.fg(ink).add_modifier(Modifier::BOLD));
    if about.is_empty() { x } else { text(buf, x + 2, row.y, row.right(), &fit(about, row.right().saturating_sub(x + 3)), base) }
}

/// The keyboard's row: a bar at its left edge, over the row's own fill.
pub fn mark(buf: &mut Buffer, x: u16, y: u16, p: &Palette) {
    if let Some(cell) = buf.cell_mut((x, y)) { cell.set_symbol("▎").set_fg(color(p.accent)); }
}

/// Panel switches from the left of `row` (label, shown, usable), each a cell to click; those that do not fit are left out.
pub fn switches<'a>(buf: &mut Buffer, row: Rect, cells: impl IntoIterator<Item = (&'a str, bool, bool)>, p: &Palette) -> Vec<Rect> {
    let mut x = row.x;
    let mut out = Vec::new();
    for (label, shown, usable) in cells {
        let w = label.width() as u16 + 2;
        if x + w > row.right() { break; }
        let style = if shown { on(p) } else { ink(if usable { p.fg } else { p.dim }, p.header_bg) };
        text(buf, x, row.y, x + w, &format!(" {label} "), style);
        out.push(Rect::new(x, row.y, w, 1));
        x += w + 1;
    }
    out
}

/// Key hints at the right end of `row`: the key in the text colour, what it does dimmed. What does not fit is left out,
/// the last two (the menu and help) last of all. The cells of each hint, empty where it was left out.
pub fn keys(buf: &mut Buffer, row: Rect, keys: &[(&str, &str)], p: &Palette) -> Vec<Rect> {
    let width = |(key, does): &(&str, &str)| (key.width() + 1 + does.width()) as u16;
    let mut shown = vec![true; keys.len()];
    let total = |shown: &[bool]| {
        let parts = || keys.iter().zip(shown).filter(|(_, on)| **on);
        parts().map(|(k, _)| width(k)).sum::<u16>() + 3 * (parts().count() as u16).saturating_sub(1)
    };
    let last_two = keys.len().saturating_sub(2);
    for i in (0..last_two).rev().chain((last_two..keys.len()).rev()) {
        if total(&shown) < row.width { break; }
        if let Some(on) = shown.get_mut(i) { *on = false; }
    }
    let mut x = row.right().saturating_sub(total(&shown) + 1);
    keys.iter().zip(&shown).map(|(k, on)| {
        if !on { return Rect::default(); }
        let from = x;
        let at = text(buf, x, row.y, row.right(), k.0, ink(p.fg, p.header_bg));
        x = text(buf, at + 1, row.y, row.right(), k.1, ink(p.dim, p.header_bg)) + 3;
        Rect::new(from, row.y, x - 3 - from, 1)
    }).collect()
}

/// The page behind a dialog, darker; a light page less so, which already contrasts with it.
pub fn dim(buf: &mut Buffer, area: Rect, p: &Palette) {
    let keep = if p.bg >> 8 & 255 > 127 { 78 } else { 55 };
    let down = |c| match c { Color::Rgb(r, g, b) => { let d = |v: u8| (u16::from(v) * keep / 100) as u8; Color::Rgb(d(r), d(g), d(b)) } other => other };
    let area = area.intersection(buf.area);
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() { let cell = &mut buf[(x, y)]; cell.fg = down(cell.fg); cell.bg = down(cell.bg); }
    }
}

/// An empty box over the page, for a menu or a dialog: a thin round border with `title` bold in it. The style of its text.
pub fn popup(buf: &mut Buffer, rect: Rect, title: &str, p: &Palette) -> Style {
    let base = ink(p.fg, p.status_bg);
    let rect = rect.intersection(buf.area);
    Clear.render(rect, buf);
    Block::bordered().border_type(BorderType::Rounded).border_style(base.fg(color(blend(p.dim, p.status_bg, 60)))).style(base).render(rect, buf);
    if !title.is_empty() && rect.width > 6 {
        text(buf, rect.x + 2, rect.y, rect.right() - 1, &format!(" {} ", fit(title, rect.width - 6)), base.add_modifier(Modifier::BOLD));
    }
    base
}

/// [`popup`] over a dimmed page: a question or a form, which takes all input.
pub fn dialog(buf: &mut Buffer, rect: Rect, title: &str, p: &Palette) -> Style { dim(buf, buf.area, p); popup(buf, rect, title, p) }

/// What a dialog's button does: something harmless, what the dialog is for, or something that cannot be undone.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Button { Plain, Main, Danger, /// Cannot run now.
    Off }

/// A button's style on `bg`.
pub fn look(kind: Button, bg: u32, p: &Palette) -> Style {
    let fill = match kind { Button::Plain | Button::Off => blend(p.fg, bg, 16), Button::Main => p.accent, Button::Danger => p.error };
    let style = ink(match kind { Button::Off => p.dim, Button::Plain => p.readable_on(p.fg, fill), _ => p.readable_on(p.bg, fill) }, fill);
    if matches!(kind, Button::Plain | Button::Off) { style } else { style.add_modifier(Modifier::BOLD) }
}

/// A dialog's buttons at the right end of `row`, each with its key after it; without the keys where they do not fit, and
/// where the buttons do not either, the keys and what they do from the last, cut at the end.
/// The cells of each, empty where the row is too short.
pub fn buttons(buf: &mut Buffer, row: Rect, buttons: &[(&str, &str, Button)], p: &Palette) -> Vec<Rect> {
    let width = |keys: bool| buttons.iter().map(|(label, key, _)| (label.width() + 3 + if keys && !key.is_empty() { key.width() + 3 } else { 0 }) as u16).sum::<u16>().saturating_sub(1);
    let keys = width(true) <= row.width;
    if width(false) > row.width {
        let mut x = row.x;
        let mut cells: Vec<_> = buttons.iter().rev().map(|(label, key, _)| {
            let from = x;
            x = text(buf, x, row.y, row.right(), &format!("{key} {label}"), ink(p.fg, p.status_bg));
            let cell = Rect::new(from, row.y, x - from, u16::from(x > from));
            x = (x + 2).min(row.right());
            cell
        }).collect();
        cells.reverse();
        return cells;
    }
    let mut x = row.right().saturating_sub(width(keys)).max(row.x);
    buttons.iter().map(|(label, key, kind)| {
        let from = x;
        x = text(buf, x, row.y, row.right(), &format!(" {label} "), look(*kind, p.status_bg, p));
        if keys && !key.is_empty() { x = text(buf, x + 1, row.y, row.right(), key, ink(p.dim, p.status_bg)) + 1; }
        x = x.min(row.right());
        let cell = Rect::new(from, row.y, x.saturating_sub(from), u16::from(x > from));
        x = (x + 1).min(row.right());
        cell
    }).collect()
}

/// A popup's key hints, from the left of `row`; what does not fit is left out from the end.
pub fn hints(buf: &mut Buffer, row: Rect, hints: &[(&str, &str)], p: &Palette) {
    let mut x = row.x;
    for (key, does) in hints {
        if x + (key.width() + 1 + does.width()) as u16 > row.right() { return; }
        x = text(buf, x, row.y, row.right(), key, ink(p.fg, p.status_bg));
        x = text(buf, x + 1, row.y, row.right(), does, ink(p.dim, p.status_bg)) + 3;
    }
}

/// A group's name in a list, then a thin rule to the end of `row`; the rule alone without a name.
pub fn section(buf: &mut Buffer, row: Rect, name: &str, p: &Palette) {
    let base = ink(p.dim, p.status_bg);
    let x = if name.is_empty() { row.x } else { text(buf, row.x + 1, row.y, row.right(), name.trim(), base) + 1 };
    text(buf, x, row.y, row.right().saturating_sub(u16::from(!name.is_empty())), &"─".repeat(usize::from(row.width)), base.fg(color(blend(p.dim, p.status_bg, 40))));
}

/// A popup's text field filling `row`: `icon` (or nothing) before it, `hint` in it while it is empty.
pub fn field(frame: &mut ratatui::Frame, row: Rect, icon: &str, hint: &str, (input, cursor): (&str, crate::Cursor), p: &Palette) {
    if row.width == 0 || row.height == 0 { return; }
    let base = ink(p.fg, p.bg);
    frame.buffer_mut().set_style(row, base);
    // A tiny field is all text.
    let area = if row.width < 12 { row } else {
        let start = text(frame.buffer_mut(), row.x + 1, row.y, row.right(), icon, base.fg(color(p.dim))) + u16::from(!icon.is_empty());
        Rect { x: start, width: row.right().saturating_sub(start + 1), ..row }
    };
    crate::paint(frame, crate::Field { text: input, cursor, area, active: true }, base, base.bg(color(p.sel_bg)));
    if input.is_empty() { text(frame.buffer_mut(), area.x + 1, area.y, area.right(), hint, base.fg(color(p.dim))); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lenz_content::theme::DARCULA as P;
    fn row(buf: &Buffer) -> String { (0..buf.area.width).map(|x| buf[(x, 0)].symbol()).collect() }

    #[test]
    fn hints_leave_from_before_the_menu_and_help_and_tiny_rows_hold_nothing() {
        let hints = [("n/p", "change"), ("/", "find"), ("F10", "commands"), ("?", "help")];
        let shown = |w| { let mut b = Buffer::empty(Rect::new(0, 0, w, 1)); let cells = keys(&mut b, Rect::new(0, 0, w, 1), &hints, &P); (row(&b), cells) };
        assert_eq!(shown(50).0.trim(), "n/p change   / find   F10 commands   ? help");
        assert_eq!(shown(30).0.trim(), "F10 commands   ? help");
        assert_eq!(shown(14).0.trim(), "F10 commands");
        assert_eq!(shown(14).1[2], Rect::new(1, 0, 12, 1));
        for w in 0..6 { assert_eq!(shown(w).0.trim(), ""); }
    }

    #[test]
    fn popups_and_their_buttons_fit_any_size() {
        for (w, h) in [(0, 0), (1, 1), (3, 2), (7, 3), (20, 5), (60, 9)] {
            let mut b = Buffer::empty(Rect::new(0, 0, 60, 9));
            let r = Rect::new(0, 0, w, h);
            dialog(&mut b, r, "Delete 漢字 entries", &P);
            let cells = buttons(&mut b, Rect::new(0, 0, w, h.min(1)), &[("Cancel", "Esc", Button::Plain), ("Delete", "Enter", Button::Danger)], &P);
            assert!(cells.iter().all(|c| c.right() <= w), "{w}: {cells:?}");
            hints(&mut b, r, &[("Enter", "run")], &P);
        }
        let mut b = Buffer::empty(Rect::new(0, 0, 40, 1));
        let cells = buttons(&mut b, Rect::new(0, 0, 40, 1), &[("Cancel", "Esc", Button::Plain), ("Delete", "Enter", Button::Danger)], &P);
        assert_eq!(row(&b).trim(), "Cancel  Esc   Delete  Enter");
        assert_eq!(cells.iter().map(|c| c.width).collect::<Vec<_>>(), [13, 15]);
    }

    #[test]
    fn switches_and_headings_stay_inside_their_row() {
        for w in 0..30 {
            let mut b = Buffer::empty(Rect::new(0, 0, 40, 1));
            let r = Rect::new(0, 0, w, 1);
            for c in switches(&mut b, r, [("Files", true, true), ("Branches", false, true), ("History", false, false)], &P) { assert!(c.right() <= w); }
            heading(&mut b, r, "a long 漢字 name\u{202e}.rs", "src/deep", true, &P);
            assert!(row(&b).chars().skip(usize::from(w)).all(|c| c == ' '), "{w}: {}", row(&b));
        }
        assert_eq!(fit("漢字漢字", 5), "漢字…");
        assert_eq!(fit("abc", 3), "abc");
    }

    #[test]
    fn a_stripped_frame_keeps_bold_and_underline() {
        let mut b = Buffer::empty(Rect::new(0, 0, 4, 1));
        text(&mut b, 0, 0, 4, "abcd", ink(1, 2).add_modifier(Modifier::UNDERLINED));
        strip(&mut b);
        assert!(b.content.iter().all(|c| c.fg == Color::Reset && c.bg == Color::Reset && c.modifier == Modifier::UNDERLINED));
    }
}
