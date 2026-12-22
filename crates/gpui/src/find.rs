//! In-document find and replace presentation, laid out as VS Code's find widget: a query row (the replace row's
//! chevron, the query field with its option toggles at its right end, the counter, previous, next, find in selection
//! and close) and an optional replace row (the replacement field with Preserve Case, then Replace and Replace All).
//! Applications supply core state, dispatch the control a click lands on, and name the hovered control's tooltip.
use crate::{Metrics, popup, text, ui::Ui};
use gpui::{App, Bounds, ContentMask, Pixels, Window, point, px, size};
use lenz_content::{find::FindOption, theme::{Palette, mix}};

/// A clickable part of the find box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    ToggleReplace,
    Option(FindOption),
    Previous,
    Next,
    InSelection,
    Close,
    PreserveCase,
    Replace,
    ReplaceAll,
    /// The counter: its tooltip carries an invalid expression's whole reason.
    Counter,
}

impl Control {
    /// The codicon glyph, and the plain mark drawn without one.
    pub fn glyph(self, open: bool) -> (char, &'static str) {
        match self {
            Self::ToggleReplace if open => ('\u{eab4}', "▾"),
            Self::ToggleReplace => ('\u{eab6}', "▸"),
            Self::Option(FindOption::Case) => ('\u{eab1}', "Aa"),
            Self::Option(FindOption::Word) => ('\u{eb7e}', "ab"),
            Self::Option(FindOption::Regex) => ('\u{eb38}', ".*"),
            Self::Previous => ('\u{eaa1}', "↑"),
            Self::Next => ('\u{ea9a}', "↓"),
            Self::InSelection => ('\u{eb85}', "≡"),
            Self::Close => ('\u{ea76}', "×"),
            Self::PreserveCase => ('\u{eb2e}', "AB"),
            Self::Replace => ('\u{eb3d}', "Replace"),
            Self::ReplaceAll => ('\u{eb3c}', "All"),
            Self::Counter => (' ', ""),
        }
    }
}

#[derive(Clone, Debug)]
pub struct FindBox {
    pub bounds: Bounds<Pixels>,
    /// The option toggles inside the query field's right end (zero-sized when the box leaves no room for them).
    pub toggles: [(FindOption, Bounds<Pixels>); 3],
    pub on: [bool; 3],
    pub query: String,
    pub query_cursor: lenz_content::field_edit::Cursor,
    pub replace_cursor: lenz_content::field_edit::Cursor,
    /// "3 of 19", "No results", or why the query cannot be matched.
    pub counter: String,
    /// The counter reads as a problem (an invalid expression, or no results): it and the query's outline take the
    /// error colour.
    pub error: bool,
    pub focused: bool,
    /// Whether the replacement row is offered at all (the reader has replace; Diff's find bar does not).
    pub show_replace: bool,
    /// The replacement row shows (its chevron points down).
    pub replace_open: bool,
    /// The replacement field's placeholder (the core's Replace label).
    pub replace_label: String,
    /// The text Replace and Replace All write, in the row below the query.
    pub replace: String,
    /// The replace row has the typed keys.
    pub replace_focused: bool,
    /// The replace row's bounds (empty when it is closed or the pane leaves no room for it).
    pub replace_row: Bounds<Pixels>,
    /// Find in Selection and Preserve Case, when offered: whether each is on.
    pub in_selection: Option<bool>,
    pub preserve_case: Option<bool>,
    /// Controls that cannot run now: drawn faint, their tooltip says why.
    pub disabled: Vec<Control>,
    pub hovered: Option<Control>,
    pub pressed: Option<Control>,
    /// The hovered control's tooltip, drawn below it.
    pub tooltip: Option<String>,
    /// Draw codicons (in [`crate::icon_font`]); else the plain marks.
    pub icons: bool,
    /// The buttons and the counter, laid out (the option toggles are in `toggles`).
    pub controls: Vec<(Control, Bounds<Pixels>)>,
    /// The two text fields' boxes, and the pane the box stays in.
    pub query_field: Bounds<Pixels>,
    pub replace_field: Bounds<Pixels>,
    pub pane: Bounds<Pixels>,
}

impl Default for FindBox {
    fn default() -> Self {
        Self {
            bounds: Bounds::default(),
            toggles: [(FindOption::Case, Bounds::default()), (FindOption::Word, Bounds::default()), (FindOption::Regex, Bounds::default())],
            on: [false; 3], query: String::new(), query_cursor: Default::default(), replace_cursor: Default::default(), counter: String::new(),
            error: false, focused: false, show_replace: false, replace_open: false, replace_label: String::new(), replace: String::new(),
            replace_focused: false, replace_row: Bounds::default(), in_selection: None, preserve_case: None, disabled: Vec::new(), hovered: None,
            pressed: None, tooltip: None, icons: false, controls: Vec::new(), query_field: Bounds::default(), replace_field: Bounds::default(),
            pane: Bounds::default(),
        }
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds { origin: point(px(x), px(y)), size: size(px(w.max(0.0)), px(h.max(0.0))) }
}

impl FindBox {
    /// The counter's width in columns: one width for "No results", a short problem and any count up to "10,000+", so
    /// neither stepping nor typing moves a button or the box; a longer problem is cut short (its tooltip has it whole).
    fn counter_chars(&self) -> usize {
        const COUNTER: usize = 18;
        match self.counter.split_once(" of ") {
            Some((_, total)) => (2 * total.chars().count() + 4).max(COUNTER),
            None => COUNTER,
        }
    }

    /// A replace-row button's width: an icon is square, a plain word as wide as it is.
    fn button_w(&self, control: Control, square: f32, char_w: f32) -> f32 {
        if self.icons { return square; }
        (control.glyph(false).1.chars().count() as f32 * char_w + 8.0).max(square)
    }

    /// Geometry stays within the pane. In a narrow pane the query keeps priority: the option toggles (and the
    /// chevron) go first, then the buttons, then the counter.
    pub fn layout(mut self, pane: Bounds<Pixels>, line_h: f32, char_w: f32) -> Self {
        self.pane = pane;
        let (x, y, w, h) = (
            f32::from(pane.origin.x),
            f32::from(pane.origin.y),
            f32::from(pane.size.width).max(0.0),
            f32::from(pane.size.height).max(0.0),
        );
        let margin = 8.0_f32.min(w / 2.0);
        let row_h = (line_h + 8.0).min(h);
        let pad = 4.0;
        let button = (row_h - 4.0).max(0.0);
        let toggle = (2.0 * char_w + 6.0).max(button - 4.0);
        let chevron = (char_w + 6.0).max(button * 0.7);
        let counter_w = self.counter_chars() as f32 * char_w + 12.0;
        let nav: Vec<Control> = [Control::Previous, Control::Next].into_iter().chain(self.in_selection.map(|_| Control::InSelection)).chain([Control::Close]).collect();
        let nav_w = nav.len() as f32 * button;
        let toggles_w = 3.0 * toggle + 4.0 + if self.show_replace { chevron + 2.0 } else { 0.0 };
        let min_field = 8.0 * char_w + 12.0;
        let avail = (w - 2.0 * margin).max(0.0);
        let need = |counter: bool, buttons: bool, toggles: bool| {
            2.0 * pad + min_field + if counter { counter_w + 4.0 } else { 0.0 } + if buttons { nav_w } else { 0.0 } + if toggles { toggles_w } else { 0.0 }
        };
        let usable = row_h >= 8.0;
        let has_counter = usable && need(true, false, false) <= avail;
        let has_buttons = has_counter && need(true, true, false) <= avail;
        let has_toggles = has_buttons && need(true, true, true) <= avail;
        // The field keeps one width, 34 columns when the pane has the room, so typing never moves the box or its
        // buttons; a longer query scrolls inside it.
        let field_pref = 34.0 * char_w + 12.0;
        let bw = (need(has_counter, has_buttons, has_toggles) - min_field + field_pref).min(avail);
        let two_rows = self.show_replace && self.replace_open && usable && h >= row_h * 2.0;
        let bh = if two_rows { row_h * 2.0 } else { row_h };
        let bx = x + w - margin - bw;
        let by = y + 4.0_f32.min((h - bh).max(0.0));
        self.bounds = rect(bx, by, bw, bh);
        self.controls.clear();
        let mut left = bx + pad;
        if has_toggles && self.show_replace {
            self.controls.push((Control::ToggleReplace, rect(left, by + 2.0, chevron, row_h - 4.0)));
            left += chevron + 2.0;
        }
        let mut right = bx + bw - pad;
        if has_buttons {
            for control in nav.into_iter().rev() {
                right -= button;
                self.controls.push((control, rect(right, by + 2.0, button, row_h - 4.0)));
            }
        }
        if has_counter {
            right -= counter_w;
            self.controls.push((Control::Counter, rect(right, by, counter_w, row_h)));
        }
        let field_end = if has_counter { right - 4.0 } else { right };
        self.query_field = if usable { rect(left, by + 2.0, field_end - left, row_h - 4.0) } else { Bounds::default() };
        let order = [FindOption::Case, FindOption::Word, FindOption::Regex];
        self.toggles = std::array::from_fn(|i| {
            let at = field_end - 2.0 - (3 - i) as f32 * toggle;
            (order[i], if has_toggles { rect(at, by + 4.0, toggle, row_h - 8.0) } else { Bounds::default() })
        });
        self.replace_row = if two_rows { rect(bx, by + row_h, bw, row_h) } else { Bounds::default() };
        self.replace_field = Bounds::default();
        if two_rows {
            let ry = by + row_h;
            let mut end = bx + bw - pad;
            // Replace and Replace All take the counter's and buttons' place; with no room the field keeps it.
            let buttons = [Control::ReplaceAll, Control::Replace];
            let buttons_w: f32 = buttons.iter().map(|c| self.button_w(*c, button, char_w)).sum::<f32>() + 4.0;
            if end - buttons_w - left >= min_field {
                for control in buttons {
                    let width = self.button_w(control, button, char_w);
                    end -= width;
                    self.controls.push((control, rect(end, ry + 2.0, width, row_h - 4.0)));
                }
                end -= 4.0;
            }
            self.replace_field = rect(left, ry + 2.0, end.min(field_end) - left, row_h - 4.0);
            if has_toggles && self.preserve_case.is_some() {
                let at = f32::from(self.replace_field.right()) - 2.0 - toggle;
                self.controls.push((Control::PreserveCase, rect(at, ry + 4.0, toggle, row_h - 8.0)));
            }
        }
        self
    }

    /// The text area of the query field (inside its box, left of the toggles), offset as `paint` offsets it.
    pub fn query_bounds(&self, offset: gpui::Point<Pixels>, _char_w: f32) -> Bounds<Pixels> {
        let f = self.query_field;
        let end = self.toggles.iter().find(|(_, b)| b.size.width > px(0.0)).map_or(f.right() - px(6.0), |(_, b)| b.origin.x - px(4.0));
        Bounds { origin: point(f.origin.x + px(6.0) + offset.x, f.origin.y + offset.y), size: size((end - f.origin.x - px(6.0)).max(px(0.0)), f.size.height) }
    }

    /// The text area of the replacement field, left of Preserve Case.
    pub fn replace_bounds(&self, offset: gpui::Point<Pixels>) -> Bounds<Pixels> {
        let f = self.replace_field;
        let end = self.control(Control::PreserveCase).map_or(f.right() - px(6.0), |b| b.origin.x - px(4.0));
        Bounds { origin: point(f.origin.x + px(6.0) + offset.x, f.origin.y + offset.y), size: size((end - f.origin.x - px(6.0)).max(px(0.0)), f.size.height) }
    }

    /// Where `control` is, when it shows.
    pub fn control(&self, control: Control) -> Option<Bounds<Pixels>> {
        if let Control::Option(option) = control {
            return self.toggles.iter().find(|(o, b)| *o == option && b.size.width > px(0.0)).map(|(_, b)| *b);
        }
        self.controls.iter().find(|(c, b)| *c == control && b.size.width > px(0.0)).map(|(_, b)| *b)
    }

    pub fn option_at(&self, p: gpui::Point<Pixels>) -> Option<FindOption> {
        self.toggles
            .iter()
            .find(|(_, b)| b.size.width > px(0.0) && b.contains(&p))
            .map(|(o, _)| *o)
    }

    /// The control under `p`: an option toggle or a button (the counter included).
    pub fn control_at(&self, p: gpui::Point<Pixels>) -> Option<Control> {
        self.option_at(p).map(Control::Option)
            .or_else(|| self.controls.iter().find(|(_, b)| b.size.width > px(0.0) && b.contains(&p)).map(|(c, _)| *c))
    }

    /// Whether `p` is in the replace row, which then takes the typed keys.
    pub fn replace_at(&self, p: gpui::Point<Pixels>) -> bool {
        self.replace_row.size.height > px(0.0) && self.replace_row.contains(&p)
    }

    fn on(&self, control: Control) -> bool {
        match control {
            Control::Option(o) => self.on[match o { FindOption::Case => 0, FindOption::Word => 1, FindOption::Regex => 2 }],
            Control::InSelection => self.in_selection == Some(true),
            Control::PreserveCase => self.preserve_case == Some(true),
            _ => false,
        }
    }

    /// One toggle or button: an option that is on is tinted and outlined in the accent, a hovered or pressed one
    /// filled, a disabled one faint.
    #[allow(clippy::too_many_arguments)]
    fn paint_control(&self, window: &mut Window, cx: &mut App, m: Metrics, ui: &Ui, palette: &Palette, control: Control, b: Bounds<Pixels>) {
        let (x, y, w, h) = (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
        let (bg, _) = popup::colors(palette);
        let disabled = self.disabled.contains(&control);
        let on = self.on(control);
        let pressed = !disabled && self.pressed == Some(control);
        let hovered = !disabled && self.hovered == Some(control);
        if on {
            popup::field(window, x, y, w, h, palette.accent, mix(palette.accent, bg, 0.78));
        } else if pressed || hovered {
            let fill = if pressed { popup::selected(palette) } else { mix(palette.fg, bg, 0.88) };
            popup::field(window, x, y, w, h, fill, fill);
        }
        // Enabled marks in the text's ink, softened; disabled ones faint, so the two read apart.
        let ink = if disabled { mix(palette.dim, bg, 0.55) } else if on || pressed || hovered { palette.fg } else { mix(palette.fg, bg, 0.2) };
        let (glyph, plain) = control.glyph(self.replace_open);
        let ty = y + (h - m.line_h) / 2.0;
        let cw = m.font_size * 0.6;
        match self.icons.then_some(&ui.icons) {
            // Lenz Icons draws a codicon an em wide: a little larger than the text reads as the editor's other icons do.
            Some(font) => {
                let icon = Metrics { font, font_size: m.font_size * 1.15, line_h: m.line_h * 1.15, ..m };
                text(window, cx, icon, x + (w - icon.font_size) / 2.0, y + (h - icon.line_h) / 2.0, &glyph.to_string(), ink)
            }
            None => text(window, cx, m, x + (w - plain.chars().count() as f32 * cw) / 2.0, ty, plain, ink),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &self,
        window: &mut Window,
        cx: &mut App,
        m: Metrics,
        palette: &Palette,
        offset: gpui::Point<Pixels>,
        char_w: f32,
        ui: &Ui,
    ) {
        let shift = |b: Bounds<Pixels>| Bounds { origin: b.origin + offset, size: b.size };
        let bounds = shift(self.bounds);
        let (x, y, w, h) = (
            f32::from(bounds.origin.x),
            f32::from(bounds.origin.y),
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
        );
        if w <= 2.0 || h <= 2.0 {
            return;
        }
        let (_, edge) = popup::colors(palette);
        popup::surface(window, x, y, w, h, palette);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            // The fields: the one with the keys outlined in the accent, a query without results in the error colour.
            for (field, replace) in [(self.query_field, false), (self.replace_field, true)] {
                if field.size.width <= px(0.0) { continue; }
                let f = shift(field);
                let has_keys = self.focused && self.replace_focused == replace;
                let outline = if has_keys { palette.accent } else if self.error && !replace { palette.error } else { edge };
                popup::field(window, f32::from(f.origin.x), f32::from(f.origin.y), f32::from(f.size.width), f32::from(f.size.height), outline, palette.bg);
                let (value, cursor, area) = if replace {
                    (&self.replace, self.replace_cursor, self.replace_bounds(offset))
                } else {
                    (&self.query, self.query_cursor, self.query_bounds(offset, char_w))
                };
                let text_y = f32::from(area.origin.y) + (f32::from(area.size.height) - m.line_h) / 2.0;
                let area = Bounds { origin: point(area.origin.x, px(text_y)), size: size(area.size.width, px(m.line_h)) };
                if value.is_empty() && !has_keys {
                    let placeholder = if replace { self.replace_label.as_str() } else { "Find" };
                    window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                        ui.text(window, cx, f32::from(area.origin.x), text_y, m.line_h, placeholder, m.font_size, false, palette.dim);
                    });
                } else {
                    crate::field::paint(crate::field::View { text: value, cursor, bounds: area, char_w, active: has_keys }, window, cx, m, palette);
                }
            }
            for (option, b) in self.toggles {
                if b.size.width > px(0.0) {
                    self.paint_control(window, cx, m, ui, palette, Control::Option(option), shift(b));
                }
            }
            for (control, b) in &self.controls {
                if b.size.width <= px(0.0) { continue; }
                if *control != Control::Counter {
                    self.paint_control(window, cx, m, ui, palette, *control, shift(*b));
                    continue;
                }
                let c = shift(*b);
                window.with_content_mask(Some(ContentMask { bounds: c }), |window| {
                    let ty = f32::from(c.origin.y) + (f32::from(c.size.height) - m.line_h) / 2.0;
                    ui.text(window, cx, f32::from(c.origin.x) + 6.0, ty, m.line_h, &self.counter, m.font_size, false, if self.error { palette.error } else { palette.dim });
                });
            }
        });
        // The hovered control's tooltip, below it, kept inside the pane.
        if let (Some(tip), Some(at)) = (self.tooltip.as_deref(), self.hovered.and_then(|c| self.control(c))) {
            let at = shift(at);
            let pane = shift(self.pane);
            let tw = (ui.width(tip, m.font_size, false) + 16.0).min(f32::from(pane.size.width).max(0.0));
            let tx = (f32::from(at.origin.x) + f32::from(at.size.width) / 2.0 - tw / 2.0)
                .min(f32::from(pane.right()) - tw - 2.0).max(f32::from(pane.origin.x) + 2.0);
            let ty = f32::from(at.bottom()) + 6.0;
            popup::surface(window, tx, ty, tw, m.line_h + 8.0, palette);
            window.with_content_mask(Some(ContentMask { bounds: rect(tx, ty, tw, m.line_h + 8.0) }), |window| {
                ui.text(window, cx, tx + 8.0, ty + 4.0, m.line_h, tip, m.font_size, false, palette.fg);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn boxed(query: &str, replace: &str) -> FindBox {
        FindBox {
            query: query.into(),
            counter: "invalid expression ".repeat(50),
            error: true,
            focused: true,
            show_replace: true,
            replace_open: true,
            replace_label: "Replace".into(),
            replace: replace.into(),
            replace_focused: true,
            in_selection: Some(false),
            preserve_case: Some(false),
            ..FindBox::default()
        }
    }
    fn pane(width: f32, height: f32) -> Bounds<Pixels> {
        Bounds { origin: point(px(0.0), px(0.0)), size: size(px(width), px(height)) }
    }

    #[test]
    fn tiny_and_narrow_find_stays_inside_pane() {
        for char_w in [5.0, 9.6, 19.0, 32.0] {
            for height in [0.0, 1.0, 20.0, 49.0, 100.0] {
                for width in [0.0, 1.0, 16.0, 80.0, 240.0, 600.0, 1400.0] {
                    for counter in ["invalid expression ".repeat(50), "3 of 19".into(), "No results".into()] {
                        let pane = Bounds { origin: point(px(12.0), px(7.0)), size: size(px(width), px(height)) };
                        let b = FindBox { counter, ..boxed(&"long query ".repeat(50), &"replacement ".repeat(50)) }.layout(pane, 24.0, char_w);
                        assert!(b.bounds.origin.x >= pane.origin.x);
                        assert!(b.bounds.right() <= pane.right());
                        assert!(b.bounds.bottom() <= pane.bottom());
                        let inside = |t: Bounds<Pixels>| t.origin.x >= b.bounds.origin.x && t.right() <= b.bounds.right() && t.bottom() <= b.bounds.bottom();
                        for (option, t) in b.toggles {
                            if t.size.width > px(0.0) {
                                assert!(inside(t) && t.origin.x >= b.query_field.origin.x && t.right() <= b.query_field.right());
                                assert_eq!(b.option_at(t.center()), Some(option));
                            }
                        }
                        for (control, t) in &b.controls {
                            assert!(inside(*t), "{control:?} {t:?} outside {:?}", b.bounds);
                            assert_eq!(b.control_at(t.center()), Some(*control));
                            assert!(!t.intersects(&b.query_field), "{control:?} over the query field");
                        }
                        // The replace row is inside the box when it shows, and absent when the pane is too short.
                        if b.replace_row.size.height > px(0.0) {
                            assert_eq!(b.replace_row.origin.x, b.bounds.origin.x);
                            assert!(b.replace_row.right() <= b.bounds.right());
                            assert!(b.replace_row.bottom() <= b.bounds.bottom());
                            if b.replace_row.size.width > px(0.0) {
                                assert!(b.replace_at(b.replace_row.center()));
                                assert!(!b.replace_at(b.bounds.origin + point(px(1.0), px(1.0))), "the query row is above it");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_narrowing_pane_drops_the_toggles_then_the_buttons_then_the_counter_and_keeps_the_query() {
        let at = |width: f32| {
            let b = FindBox { counter: "3 of 19".into(), error: false, ..boxed("alpha", "") }.layout(pane(width, 200.0), 20.0, 8.0);
            let has = |c: Control| b.control(c).is_some();
            (b.toggles.iter().all(|(_, t)| t.size.width > px(0.0)), has(Control::Next) && has(Control::Close), has(Control::Counter),
                f32::from(b.query_bounds(point(px(0.0), px(0.0)), 8.0).size.width))
        };
        let mut last = (true, true, true);
        for width in (40..900).rev().step_by(7) {
            let (toggles, buttons, counter, field) = at(width as f32);
            assert!(field >= 8.0 * 8.0 - 1.0 || width < 100, "{width}: the query keeps room ({field})");
            assert!(!toggles || buttons, "{width}: toggles outlast the buttons");
            assert!(!buttons || counter, "{width}: buttons outlast the counter");
            assert!(!(toggles && !last.0) && !(buttons && !last.1) && !(counter && !last.2), "{width}: nothing returns as the pane narrows");
            last = (toggles, buttons, counter);
        }
        let wide = at(900.0);
        assert!(wide.0 && wide.1 && wide.2, "a wide pane shows every control");
        assert!(!at(100.0).2, "a 100 px pane shows the query alone");
    }

    #[test]
    fn the_counter_keeps_its_width_and_the_buttons_their_place_while_stepping() {
        let place = |counter: &str| {
            let b = FindBox { counter: counter.into(), ..boxed("alpha", "") }.layout(pane(800.0, 200.0), 20.0, 8.0);
            (b.control(Control::Next), b.control(Control::Counter).map(|c| c.size.width))
        };
        assert_eq!(place("9 of 19"), place("10 of 19"));
        assert_eq!(place("1 of 10,000+"), place("10,000 of 10,000+"));
        // Typing changes neither the counter's width nor the box's: no results, a problem, a count.
        let width = |query: &str, counter: &str| FindBox { counter: counter.into(), ..boxed(query, "") }.layout(pane(800.0, 200.0), 20.0, 8.0).bounds;
        assert_eq!(width("a", "No results"), width("a much longer query than before", "1 of 3"));
        assert_eq!(width("a", "No results"), width("(", "Unclosed group"));
    }

    #[test]
    fn diff_s_box_offers_its_buttons_without_replace_or_in_selection() {
        let b = FindBox { counter: "1 of 2".into(), ..FindBox::default() }.layout(pane(800.0, 200.0), 20.0, 8.0);
        let shown: Vec<Control> = b.controls.iter().map(|(c, _)| *c).collect();
        assert_eq!(shown, [Control::Close, Control::Next, Control::Previous, Control::Counter]);
        assert_eq!(b.replace_row, Bounds::default());
        let closed = FindBox { replace_open: false, ..boxed("q", "") }.layout(pane(800.0, 200.0), 20.0, 8.0);
        assert_eq!(closed.replace_row, Bounds::default(), "a closed replace row takes no room");
        assert!(closed.control(Control::ToggleReplace).is_some());
        assert!(closed.control(Control::Replace).is_none());
        let open = FindBox { replace_open: true, ..closed }.layout(pane(800.0, 200.0), 20.0, 8.0);
        for control in [Control::Replace, Control::ReplaceAll, Control::PreserveCase, Control::InSelection] {
            assert!(open.control(control).is_some(), "{control:?}");
        }
    }
}
