//! The GPUI tree component: a tree panel's rows ([`lenz_content::tree::Row`]) painted with chevrons, icons, speed
//! search matches and end decorations, and its keys mapped to [`Key`] and [`SearchInput`]. The panel keeps its own
//! selection and scroll ([`lenz_content::tree::scroll`]) and paints its title and background.
use std::ops::Range;

use gpui::{App, Font, Keystroke, Window};
use lenz_content::{theme::Palette, tree::{Key, Row, SearchInput}};

use crate::{Metrics, colored_text, fill, icons, text};

/// The tree key `name` (as GPUI names keys) stands for.
pub fn key(name: &str) -> Option<Key> {
    Some(match name {
        "up" => Key::Up,
        "down" => Key::Down,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "home" => Key::Home,
        "end" => Key::End,
        "enter" => Key::Enter,
        "left" => Key::Left,
        "right" => Key::Right,
        _ => return None,
    })
}

/// The speed-search input keystroke `k` gives, with `active` a query typed; `None` leaves the key to the tree. Typing
/// starts a search, except Space, which the tree keeps; while one runs, Esc, Backspace, Up, Down and Enter are its.
pub fn search_input(k: &Keystroke, active: bool) -> Option<SearchInput> {
    if k.modifiers.control || k.modifiers.platform || k.modifiers.alt { return None; }
    Some(match k.key.as_str() {
        "escape" if active => SearchInput::Clear,
        "backspace" if active => SearchInput::Backspace,
        "up" if active => SearchInput::Step { forward: false },
        "down" if active => SearchInput::Step { forward: true },
        "enter" if active => SearchInput::Activate,
        "space" if !active => return None,
        _ => SearchInput::Text(k.key_char.clone().filter(|text| !text.is_empty() && !text.chars().any(char::is_control))?),
    })
}

/// Where and how the rows are painted.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// The panel's left edge and its first row's top.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    /// The unit the rows are laid out in, about a letter: a level of depth is two, a chevron one and a half.
    pub char_w: f32,
    /// The panel has the keys: its selected row takes the selection colour, else the fold colour.
    pub focus: bool,
    /// An icon's width and its gap before the label; 0 paints no icons.
    pub icon_w: f32,
    /// Speed search's match background and text colours.
    pub matched: (u32, u32),
}

/// Where a row's parts go across the panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub chevron: f32,
    pub icon: f32,
    pub label: f32,
    /// Each decoration's x, right to left, for the ones the row has.
    pub ends: [Option<f32>; 4],
}

/// The chevron's x for a row at `depth`, from the panel's left edge; a click within `chevron..chevron + 1.5 × char_w`
/// toggles a folder.
pub fn chevron(depth: usize, char_w: f32) -> Range<f32> {
    let x = 6.0 + depth as f32 * 2.0 * char_w;
    x..x + 1.5 * char_w
}

pub fn geometry<I>(row: &Row<'_, I>, f: &Frame) -> Geometry {
    let chevron = f.x + chevron(row.depth, f.char_w).start;
    let mut ends = [None; 4];
    let mut at = f.x + f.width - 2.0 * f.char_w;
    for (slot, _) in ends.iter_mut().zip(row.ends.iter().flatten()) {
        *slot = Some(at);
        at -= 2.0 * f.char_w;
    }
    Geometry { chevron, icon: chevron + 1.5 * f.char_w, label: chevron + 1.5 * f.char_w + f.icon_w, ends }
}

/// A row's background: the selection's (the fold colour without the keys), a mark's, else none over the panel's.
pub fn background<I>(row: &Row<'_, I>, focus: bool, p: &Palette) -> Option<u32> {
    if row.selected { Some(if focus { p.selected_bg } else { p.fold_bg }) } else if row.marked { Some(p.fold_bg) } else { None }
}

/// Paint `rows` top down from `f.y`, one per `m.line_h`, inside the caller's clip, their chevrons from `glyphs`; `icon` paints an icon at (x, y)
/// (the adapter's own icon type `I`) when `f.icon_w` is set.
#[allow(clippy::too_many_arguments)]
pub fn paint<'a, I>(window: &mut Window, cx: &mut App, m: Metrics, glyphs: &Font, p: &Palette, f: &Frame, rows: impl IntoIterator<Item = Row<'a, I>>, mut icon: impl FnMut(&mut Window, &mut App, I, f32, f32)) {
    for (i, row) in rows.into_iter().enumerate() {
        let y = f.y + i as f32 * m.line_h;
        let bg = background(&row, f.focus, p);
        if let Some(bg) = bg { fill(window, f.x, y, f.width, m.line_h, bg); }
        // Chevron, icon and label, indented by depth.
        let g = geometry(&row, f);
        if let Some(open) = row.expanded {
            let mut chevron = [0; 4];
            text(window, cx, Metrics { font: glyphs, ..m }, g.chevron, y, if open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }.encode_utf8(&mut chevron), p.dim);
        }
        if f.icon_w > 0.0 { icon(window, cx, row.icon, g.icon, y); }
        let (match_bg, match_fg) = f.matched;
        let back: Vec<_> = row.highlight.iter().map(|range| (range.clone(), match_bg)).collect();
        let fore: Vec<_> = row.highlight.iter().map(|range| (range.clone(), match_fg)).collect();
        let tone = if row.disabled.is_some() { p.dim } else { row.tone };
        colored_text(window, cx, m, tone, g.label, y, row.label, &fore, &back);
        // The decorations, each over the label if it is long.
        let row_bg = bg.unwrap_or(p.sidebar_bg);
        for (at, (symbol, color)) in g.ends.into_iter().flatten().zip(row.ends.into_iter().flatten()) {
            fill(window, at - f.char_w * 0.5, y, f.char_w * 2.0, m.line_h, row_bg);
            text(window, cx, m, at, y, symbol, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lenz_content::{file_icons, theme, tree::{self, Action, Found, Search}};
    use std::{cell::RefCell, rc::Rc, sync::Arc};

    fn row<'a>(depth: usize, label: &'a str, expanded: Option<bool>) -> Row<'a> {
        Row {
            id: label, depth, label, icon: file_icons::file(label), expanded, tone: 0x123456, highlight: &[], selected: false, marked: false,
            ends: [None; 4], disabled: None,
        }
    }

    #[test]
    fn keys_map_to_the_tree_and_its_search() {
        assert_eq!(["up", "pagedown", "enter", "left", "x"].map(key), [Some(Key::Up), Some(Key::PageDown), Some(Key::Enter), Some(Key::Left), None]);
        let stroke = |s: &'static str| Keystroke::parse(s).unwrap();
        let typed = |s: &'static str, c: &str| Keystroke { key_char: Some(c.into()), ..stroke(s) };
        assert_eq!(search_input(&typed("a", "a"), false), Some(SearchInput::Text("a".into())));
        assert_eq!(search_input(&typed("é", "é"), true), Some(SearchInput::Text("é".into())));
        assert_eq!(search_input(&typed("space", " "), false), None, "Space stays the tree's");
        assert_eq!(search_input(&typed("space", " "), true), Some(SearchInput::Text(" ".into())));
        assert_eq!(search_input(&stroke("escape"), true), Some(SearchInput::Clear));
        assert_eq!(search_input(&stroke("escape"), false), None);
        assert_eq!(search_input(&stroke("down"), true), Some(SearchInput::Step { forward: true }));
        assert_eq!(search_input(&stroke("down"), false), None, "Down moves the tree without a search");
        assert_eq!(search_input(&typed("ctrl-a", "a"), false), None);
    }

    #[test]
    fn rows_indent_place_their_parts_and_take_their_backgrounds() {
        let f = Frame { x: 10.0, y: 0.0, width: 200.0, char_w: 8.0, focus: true, icon_w: 22.0, matched: (0, 0) };
        let mut r = row(2, "a.rs", None);
        r.ends = [Some(("✓", 1)), None, Some(("●", 2)), None];
        let g = geometry(&r, &f);
        assert_eq!((g.chevron, g.icon, g.label), (10.0 + 6.0 + 32.0, 60.0, 82.0));
        assert_eq!(g.ends, [Some(194.0), Some(178.0), None, None], "decorations pack from the right edge");
        assert_eq!(chevron(1, 8.0), 22.0..34.0);
        let p = theme::DARCULA;
        assert_eq!(background(&r, true, &p), None);
        r.marked = true;
        assert_eq!(background(&r, true, &p), Some(p.fold_bg));
        r.selected = true;
        assert_eq!((background(&r, true, &p), background(&r, false, &p)), (Some(p.selected_bg), Some(p.fold_bg)));
    }

    /// A synthetic tree: `src/` open holding `main.rs` and closed `deep/`, then `notes.md`.
    fn synthetic() -> Vec<Row<'static, &'static str>> {
        let row = |id, depth, label, expanded| Row {
            id, depth, label, icon: label, expanded, tone: 0x123456, highlight: &[], selected: false, marked: false, ends: [None; 4], disabled: None,
        };
        vec![row("src", 0, "src", Some(true)), row("src/main.rs", 1, "main.rs", None), row("src/deep", 1, "deep", Some(false)), row("notes.md", 0, "notes.md", None)]
    }

    #[test]
    fn keystrokes_walk_search_and_reveal_a_synthetic_tree() {
        let rows = synthetic();
        let mut at = 0;
        let mut done = Vec::new();
        for name in ["down", "down", "right", "end", "up", "left", "home", "enter"] {
            match tree::action(rows.iter(), at, key(name).unwrap(), 2) {
                Action::Select(i) => at = i,
                action => done.push(action),
            }
        }
        assert_eq!(done, [Action::Toggle(2), Action::Parent(0), Action::Toggle(0)]);
        let mut search = Search::default();
        let typed = |c: &'static str| Keystroke { key_char: Some(c.into()), ..Keystroke::parse(c).unwrap() };
        let mut selected = Some(Arc::<str>::from("src"));
        for stroke in [typed("n"), Keystroke::parse("down").unwrap()] {
            let input = search_input(&stroke, !search.query().is_empty()).unwrap();
            if let Found::Show(id) = search.input(input, rows.iter(), selected.clone()) { selected = Some(id); }
        }
        assert_eq!(selected.as_deref(), Some("notes.md"), "n finds main.rs, Down steps to notes.md");
        let at = rows.iter().position(|r| Some(r.id) == selected.as_deref()).unwrap();
        assert_eq!(tree::scroll(0, at, rows.len(), 2, true), 2, "revealed at the bottom of two rows");
    }

    /// The component paints synthetic rows in a real window, each icon where its geometry puts it.
    #[gpui::test]
    fn a_synthetic_tree_paints_in_a_window(cx: &mut gpui::TestAppContext) {
        use gpui::{IntoElement, ParentElement, Render, Styled, canvas, div};
        type Painted = Rc<RefCell<Vec<(&'static str, f32, f32)>>>;
        struct Panel(Painted, f32);
        impl Render for Panel {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let (painted, icon_w) = (self.0.clone(), self.1);
                div().size_full().child(canvas(|_, _, _| (), move |_, _, window, cx| {
                    let font = gpui::font("monospace");
                    let m = Metrics { font: &font, font_size: 13.0, line_h: 20.0, num_w: 0.0 };
                    let f = Frame { x: 0.0, y: 30.0, width: 120.0, char_w: 8.0, focus: true, icon_w, matched: (0, 0xffffff) };
                    let found = std::slice::from_ref(&(0..2));
                    let mut rows = synthetic();
                    rows[1].selected = true;
                    rows[1].highlight = found;
                    rows[3].ends = [Some(("M", 0xff0000)), Some(("•", 0x00ff00)), None, None];
                    rows[3].disabled = Some("Locked");
                    painted.borrow_mut().clear();
                    paint(window, cx, m, &font, &theme::DARCULA, &f, rows, |_, _, icon, x, y| painted.borrow_mut().push((icon, x, y)));
                }).size_full())
            }
        }
        for icon_w in [22.0, 0.0] {
            let painted = Painted::default();
            let window = cx.add_window(|_, _| Panel(painted.clone(), icon_w));
            let mut v = gpui::VisualTestContext::from_window(window.into(), cx);
            v.update(|window, cx| { let _ = window.draw(cx); });
            let expected: Vec<_> = synthetic().iter().enumerate().map(|(i, r)| (r.label, chevron(r.depth, 8.0).end, 30.0 + i as f32 * 20.0)).collect();
            assert_eq!(*painted.borrow(), if icon_w > 0.0 { expected } else { Vec::new() }, "icon width {icon_w}");
        }
    }
}
