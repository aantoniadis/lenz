//! The terminal tree component: a tree panel's rows ([`lenz_content::tree::Row`]) painted into cells with chevrons,
//! icons, speed search matches and end decorations, and its keys mapped to [`Key`] and [`SearchInput`]. The panel
//! keeps its own selection and scroll ([`lenz_content::tree::scroll`]) and paints its title and background.
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use lenz_content::{theme::Palette, tree::{Key, Row, SearchInput}};
use ratatui::{buffer::Buffer, layout::Rect, style::{Color, Modifier, Style}};
use unicode_width::UnicodeWidthStr;

/// The tree key `code` stands for.
pub fn key(code: KeyCode) -> Option<Key> {
    Some(match code {
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::Enter => Key::Enter,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        _ => return None,
    })
}

/// The speed-search input `key` gives, with `active` a query typed; `None` leaves the key to the tree. Typing starts a
/// search, except Space, which the tree keeps; while one runs, Esc, Backspace, Up, Down and Enter are its.
pub fn search_input(key: KeyEvent, active: bool) -> Option<SearchInput> {
    if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) { return None; }
    Some(match key.code {
        KeyCode::Esc if active => SearchInput::Clear,
        KeyCode::Backspace if active => SearchInput::Backspace,
        KeyCode::Up if active => SearchInput::Step { forward: false },
        KeyCode::Down if active => SearchInput::Step { forward: true },
        KeyCode::Enter if active => SearchInput::Activate,
        KeyCode::Char(' ') if !active => return None,
        KeyCode::Char(c) if !c.is_control() => SearchInput::Text(c.to_string()),
        _ => return None,
    })
}

fn color(rgb: u32) -> Color { Color::Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8) }
fn style(fg: u32, bg: u32) -> Style { Style::default().fg(color(fg)).bg(color(bg)) }

/// Deeper rows stop indenting here, so a narrow panel still shows their names.
const MAX_INDENT: usize = 20;

/// The cells before a row's label: a space, two per level, the chevron and a space, then the icon and its space with
/// `nerd` (Nerd Font glyphs) on.
pub fn label_x(row: &Row, nerd: bool) -> u16 {
    (3 + 2 * row.depth.min(MAX_INDENT) + if nerd { row.icon.label(true, "").width() } else { 0 }) as u16
}

/// Paint `rows` one per line of `area`, from its top; the row selected shows only while the panel has the keys
/// (`focus`), bold. `nerd` draws file-type glyphs before the labels.
pub fn paint<'a>(buf: &mut Buffer, area: Rect, rows: impl IntoIterator<Item = Row<'a>>, p: &Palette, focus: bool, nerd: bool) {
    for (i, entry) in rows.into_iter().take(area.height as usize).enumerate() {
        let lit = entry.selected && focus;
        let bg = if lit { p.selected_bg } else if entry.marked { p.fold_bg } else { p.sidebar_bg };
        let r = Rect::new(area.x, area.y + i as u16, area.width, 1);
        buf.set_style(r, style(p.fg, bg));
        let mark = match entry.expanded {
            Some(true) => "▾",
            Some(false) => "▸",
            None => " ",
        };
        let indent = "  ".repeat(entry.depth.min(MAX_INDENT));
        let tone = if entry.disabled.is_some() { p.dim } else { entry.tone };
        let bold = if lit { Modifier::BOLD } else { Modifier::empty() };
        if lit { buf.set_style(r, crate::frame::current(style(p.fg, bg))); }
        buf.set_stringn(r.x, r.y, format!(" {indent}{mark} {}", entry.icon.label(nerd, entry.label)), r.width as usize, style(tone, bg).add_modifier(bold));
        let name_x = r.x.saturating_add(label_x(&entry, nerd));
        for range in entry.highlight {
            let Some(matched) = entry.label.get(range.clone()) else { continue };
            let x = name_x.saturating_add(entry.label.get(..range.start).unwrap_or_default().width() as u16);
            if x < r.right() {
                buf.set_stringn(x, r.y, matched, (r.right() - x) as usize, style(p.bg, p.accent).add_modifier(Modifier::BOLD));
            }
        }
        // At the row's end, right to left, the decorations; each keeps a blank cell on both sides, so a long name never
        // runs into or past it.
        // (signed: a panel a few cells wide runs out of room before its decorations do)
        let mut at = i32::from(r.right()) - 2;
        let mut drawn = false;
        for (symbol, fg) in entry.ends.into_iter().flatten() {
            if at <= i32::from(r.x) {
                break;
            }
            if let Some(cell) = buf.cell_mut((at as u16, r.y)) { cell.set_symbol(symbol).set_style(style(fg, bg)); }
            if let Some(cell) = buf.cell_mut((at as u16 + 1, r.y)) { cell.set_symbol(" "); }
            drawn = true;
            at -= 2;
        }
        if drawn && at + 1 > i32::from(r.x) && let Some(cell) = buf.cell_mut(((at + 1) as u16, r.y)) {
            cell.set_symbol(" ");
        }
        let icon_x = r.x.saturating_add(3 + 2 * entry.depth.min(MAX_INDENT) as u16);
        if nerd && icon_x < r.right() && let Some(cell) = buf.cell_mut((icon_x, r.y)) {
            cell.set_fg(color(entry.icon.color_on(p, bg)));
        }
        if lit { crate::frame::mark(buf, r.x, r.y, p); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lenz_content::{file_icons, theme, tree::{self, Action, Found, Search}};
    use std::sync::Arc;

    fn row<'a>(depth: usize, label: &'a str, expanded: Option<bool>) -> Row<'a> {
        Row {
            id: label, depth, label, icon: expanded.map_or_else(|| file_icons::file(label), file_icons::folder), expanded, tone: 0x123456,
            highlight: &[], selected: false, marked: false, ends: [None; 4], disabled: None,
        }
    }

    fn text(buf: &Buffer, y: u16) -> String {
        (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect()
    }

    #[test]
    fn keys_map_to_the_tree_and_its_search() {
        assert_eq!([KeyCode::Up, KeyCode::PageDown, KeyCode::Enter, KeyCode::Left, KeyCode::Tab].map(key),
            [Some(Key::Up), Some(Key::PageDown), Some(Key::Enter), Some(Key::Left), None]);
        let k = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert_eq!(search_input(k(KeyCode::Char('é')), false), Some(SearchInput::Text("é".into())));
        assert_eq!(search_input(k(KeyCode::Char(' ')), false), None, "Space stays the tree's");
        assert_eq!(search_input(k(KeyCode::Char(' ')), true), Some(SearchInput::Text(" ".into())));
        assert_eq!((search_input(k(KeyCode::Esc), true), search_input(k(KeyCode::Esc), false)), (Some(SearchInput::Clear), None));
        assert_eq!((search_input(k(KeyCode::Up), true), search_input(k(KeyCode::Up), false)), (Some(SearchInput::Step { forward: false }), None));
        assert_eq!(search_input(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL), false), None);
    }

    #[test]
    fn rows_paint_indented_with_chevrons_matches_and_decorations_at_any_width() {
        let p = theme::DARCULA;
        let mut src = row(0, "src", Some(true));
        src.selected = true;
        let mut file = row(1, "main.rs", None);
        let found = std::slice::from_ref(&(1..3));
        file.highlight = found;
        file.ends = [Some(("✓", p.fg)), None, Some(("●", p.accent)), None];
        let mut locked = row(1, "locked", None);
        locked.disabled = Some("Needs a driver");
        let rows = || [src.clone(), file.clone(), row(1, "deep", Some(false)), locked.clone()];
        let mut buf = Buffer::empty(Rect::new(0, 0, 20, 3));
        let area = buf.area;
        paint(&mut buf, area, rows(), &p, true, false);
        assert_eq!([text(&buf, 0), text(&buf, 1), text(&buf, 2)], ["▎▾ src              ", "     main.rs    ● ✓ ", "   ▸ deep           "], "three of four rows fit");
        assert_eq!(buf[(3, 0)].style().bg, Some(color(p.selected_bg)));
        assert!(buf[(3, 0)].style().add_modifier.contains(Modifier::BOLD), "the selection is bold with the keys");
        assert_eq!((buf[(6, 1)].style().bg, buf[(8, 1)].style().bg), (Some(color(p.accent)), Some(color(p.sidebar_bg))), "\"ai\" matched");
        assert_eq!((buf[(18, 1)].style().fg, buf[(16, 1)].style().fg), (Some(color(p.fg)), Some(color(p.accent))), "the first decoration rightmost");
        let mut buf = Buffer::empty(Rect::new(0, 0, 20, 4));
        let area = buf.area;
        paint(&mut buf, area, rows(), &p, false, false);
        assert_eq!(buf[(3, 0)].style().bg, Some(color(p.sidebar_bg)), "no selection without the keys");
        assert_eq!(buf[(5, 3)].style().fg, Some(color(p.dim)), "a disabled row is dimmed");
        let mut buf = Buffer::empty(Rect::new(0, 0, 20, 1));
        let area = buf.area;
        paint(&mut buf, area, rows(), &p, true, true);
        assert_eq!(label_x(&rows()[0], true), 5);
        assert_eq!(buf[(3, 0)].style().fg, Some(color(src.icon.color_on(&p, p.selected_bg))), "the icon in its colour");
        for width in 0..5 {
            let mut buf = Buffer::empty(Rect::new(0, 0, width, 2));
            let area = buf.area;
        paint(&mut buf, area, rows(), &p, true, true);
        }
        let mut buf = Buffer::empty(Rect::new(0, 0, 0, 0));
        let area = buf.area;
        paint(&mut buf, area, rows(), &p, true, true);
    }

    /// Keys, speed search and reveal walk a synthetic tree, which then paints from its revealed row.
    #[test]
    fn keys_walk_search_and_reveal_a_synthetic_tree() {
        let rows = [row(0, "src", Some(true)), row(1, "main.rs", None), row(1, "deep", Some(false)), row(0, "notes.md", None)];
        let mut at = 0;
        let mut done = Vec::new();
        for code in [KeyCode::Down, KeyCode::PageDown, KeyCode::Up, KeyCode::Right, KeyCode::Left, KeyCode::End, KeyCode::Enter] {
            match tree::action(rows.iter(), at, key(code).unwrap(), 2) {
                Action::Select(i) => at = i,
                action => done.push(action),
            }
        }
        assert_eq!(done, [Action::Toggle(2), Action::Parent(0), Action::Open(3)]);
        let mut search = Search::default();
        let mut selected = Some(Arc::<str>::from("src"));
        for code in [KeyCode::Char('n'), KeyCode::Down] {
            let input = search_input(KeyEvent::new(code, KeyModifiers::NONE), !search.query().is_empty()).unwrap();
            if let Found::Show(id) = search.input(input, rows.iter(), selected.clone()) { selected = Some(id); }
        }
        assert_eq!(selected.as_deref(), Some("notes.md"), "n finds main.rs, Down steps to notes.md");
        let ranges: Vec<_> = search.ranges("notes.md").collect();
        let at = rows.iter().position(|r| Some(r.id) == selected.as_deref()).unwrap();
        let top = tree::scroll(0, at, rows.len(), 2, true);
        assert_eq!(top, 2, "revealed at the bottom of two rows");
        let mut shown: Vec<_> = rows[top..].to_vec();
        shown[1].selected = true;
        shown[1].highlight = &ranges;
        let p = theme::DARCULA;
        let mut buf = Buffer::empty(Rect::new(0, 0, 12, 2));
        let area = buf.area;
        paint(&mut buf, area, shown, &p, true, false);
        assert_eq!([text(&buf, 0), text(&buf, 1)], ["   ▸ deep   ", "▎  notes.md "]);
        assert_eq!(buf[(3, 1)].style().bg, Some(color(p.accent)), "the match");
    }
}
