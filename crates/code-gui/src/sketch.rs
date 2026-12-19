//! A Sketch in the window, and the Case picker. What stands where on a Sketch's page comes from the core
//! ([`code_core::agent::canvas::chart::code`]), as does what a press does; its header, its fonts and its colours are those of
//! every canvas ([`super::canvas`]). Here are its painting and the picker that `Other…` opens, which lists the proposed Cases and
//! a typed one.
use super::canvas::{Brush, CanvasLayout, Letters, mark, stroke};
use super::*;
use code_core::agent::canvas::chart::code::{Board, FOLDED, Layer, Pane, Part, board};
use code_core::agent::canvas::chart::{Area, Plate, Sheet};
use code_core::agent::sketch::page::Page;
use code_core::agent::sketch::{Picker, SketchView};
use code_core::session::{PickerCommand, SketchCommand};
use gpui::{BorderStyle, point, size};
use lenz_content::theme::mix;
use lenz_gpui::markdown::{READING_SANS, panel, rounded};
use std::rc::Rc;
use std::time::Duration;

pub(super) fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds { origin: point(px(x), px(y)), size: size(px(w.max(0.0)), px(h.max(0.0))) }
}

/// What the pointer is over, in the window.
type Spot = (f32, f32, f32, f32);

/// The page of a Sketch as a pane shows it: how far its parts are scrolled, and since when its Agent works.
pub(super) struct Sketched { pub board: Rc<Board>, pub scrolls: [f32; 3], since: Duration }

impl Sketched {
    pub fn new(view: &SketchView, l: &CanvasLayout, m: &Letters, page: &mut Page) -> Sketched {
        let size = [l.body.size.width, l.body.size.height].map(f32::from);
        // The page ends a little above the pane.
        let size = [size[0], (size[1] - 14. * m.zoom).max(1.)];
        let board = page.board(view, [size[0], size[1], m.zoom, m.char_w], || board(view, size, &Sheet::window(m.zoom), m));
        Sketched { board, scrolls: page.scrolls(), since: view.since().elapsed() }
    }

    /// Paints the page into `body`; `hot` is what the pointer raises.
    pub fn paint(&self, window: &mut Window, cx: &mut App, b: &mut Brush<'_>, (x, y, w, h): (f32, f32, f32, f32), focused: bool, hot: Option<Spot>) {
        let (board, inks) = (&self.board, b.inks);
        window.with_content_mask(Some(gpui::ContentMask { bounds: rect(x, y - 5. * b.zoom, w, h + 19. * b.zoom) }), |window| {
            self.layer(window, cx, b, &board.still, (x, y), [f32::MIN, f32::MAX], (None, focused, hot));
            for ((part, pane), scroll) in board.panes().into_iter().zip(self.scrolls) {
                let Pane { area, high, layer, .. } = pane;
                if area.h <= 0. || *high <= 0. { continue; }
                let (left, top) = (x + area.x, y + area.y);
                // The ring about a Case with the keys stands a little outside it.
                let out = if part == Part::Cases { 5. * b.zoom } else { 0. };
                window.with_content_mask(Some(gpui::ContentMask { bounds: rect(left - out, top - out, area.w + 2. * out, area.h + 2. * out) }), |window| {
                    self.layer(window, cx, b, layer, (x, top - scroll), [scroll, scroll + area.h], (Some(part), focused, hot));
                });
                if scroll > 0. && part != Part::Cases { lenz_gpui::fill(window, left + 1., top, area.w - 2., 1., inks.h.edge); }
                if *high > area.h + 0.5 { lenz_gpui::popup::scrollbar(window, left, top, area.w - 2., area.h, lenz_gpui::popup::Scrolled { total: *high as usize, first: scroll as usize, visible: area.h as usize }, &inks.p); }
            }
        });
    }

    /// What stands on one ground at `(x, y)`, as far as it shows `from` there `to` there. `part` is none for what stays in place.
    #[allow(clippy::too_many_arguments)]
    fn layer(&self, window: &mut Window, cx: &mut App, b: &mut Brush<'_>, layer: &Layer, (x, y): (f32, f32), [from, to]: [f32; 2], (part, focused, hot): (Option<Part>, bool, Option<Spot>)) {
        let (inks, z) = (b.inks, b.zoom);
        let (h, p) = (&inks.h, &inks.p);
        let shown = |a: &Area| a.y + a.h >= from && a.y <= to;
        let at = |a: &Area| (x + a.x, y + a.y, a.w, a.h);
        let raised = |a: &Area| hot.is_some_and(|hot| { let a = at(a); (hot.0 - a.0).abs() < 0.5 && (hot.1 - a.1).abs() < 0.5 && (hot.2 - a.2).abs() < 0.5 });
        // The line under the pointer, of the code or of those that run.
        if let Some((a, _)) = layer.hits.iter().find(|(a, c)| matches!(c, SketchCommand::Select { .. }) && raised(a)) {
            let (x, y, w, high) = at(a);
            if part == Some(Part::Code) { lenz_gpui::fill(window, x + 1., y, w - 2., high, mix(p.bg, h.ink, 0.06)); } else { rounded(window, x, y, w, high, 8. * z, mix(h.raised, h.ink, 0.07)); }
        }
        let quad = |window: &mut Window, (x, y, w, high): (f32, f32, f32, f32), radius: f32, fill: Option<u32>, wide: f32, edge: u32, style: BorderStyle| {
            window.paint_quad(gpui::quad(rect(x, y, w, high), px(radius), fill.map_or(gpui::transparent_black(), |c| gpui::Hsla::from(rgb(c))), px(wide), rgb(edge), style));
        };
        let chip = |a: &Area| if raised(a) { mix(h.raised, h.ink, 0.12) } else { h.raised };
        for (a, plate) in layer.plates.iter().filter(|(a, _)| shown(a)) {
            let place @ (x, y, w, high) = at(a);
            match plate {
                Plate::Card => panel(window, x, y, w, high, 12. * z, h.raised, Some(h.edge)),
                // The code under its head, to the card's edge; a piece of it under a line has a box of its own.
                Plate::Code if part.is_none() => window.paint_quad(gpui::quad(rect(x + 1., y, w - 2., high - 1.), gpui::Corners { bottom_left: px(11. * z), bottom_right: px(11. * z), ..Default::default() }, rgb(p.bg), px(0.), gpui::transparent_black(), BorderStyle::Solid)),
                Plate::Code => panel(window, x, y, w, high, 8. * z, p.bg, Some(h.edge)),
                Plate::Lit => lenz_gpui::fill(window, x + 1., y, w - 2., high, h.lit),
                Plate::Picked => rounded(window, x, y, w, high, 8. * z, h.lit),
                Plate::Fold => lenz_gpui::fill(window, x + 1., y, w - 2., high, mix(p.bg, h.ink, if raised(a) { 2. * FOLDED } else { FOLDED })),
                Plate::Case(hue) => match hue.and_then(|hue| h.line.get(usize::from(hue))) {
                    Some(line) => quad(window, place, 8. * z, Some(chip(a)), 2. * z, *line, BorderStyle::Solid),
                    None => quad(window, place, 8. * z, Some(chip(a)), 1., h.edge, BorderStyle::Solid),
                },
                Plate::Other => quad(window, place, 8. * z, raised(a).then(|| chip(a)), 1., mix(h.edge, h.ink, 0.25), BorderStyle::Dashed),
                Plate::Keys => if focused { let out = 4. * z; quad(window, (x - out, y - out, w + 2. * out, high + 2. * out), 12. * z, None, 2. * z, h.ink, BorderStyle::Solid); },
                Plate::Way(thick) => { let wide = if *thick { 7. } else { 2.5 } * z; rounded(window, x, y + (high - wide) / 2., w, wide, wide / 2., h.line[0]); }
                Plate::Example => { let ground = layer.ground(a, part, inks); panel(window, x, y, w, high, 6. * z, ground, Some(mix(h.edge, ground, 0.1))); }
                Plate::Recorded | Plate::Wrong | Plate::Asked => {}
            }
        }
        for r in layer.rails.iter().filter(|r| r.end >= from && r.top <= to) {
            let wide = if r.thick { 7. } else { 2.5 } * z;
            let color = h.line.get(usize::from(r.hue)).copied().unwrap_or(h.soft);
            lenz_gpui::fill(window, x + r.x - wide / 2., y + r.top, wide, r.end - r.top, color);
        }
        for m in layer.marks.iter().filter(|m| shown(&m.area)) { mark(window, inks, (x, y), m, false, focused, z); }
        for (a, hue) in layer.dots.iter().filter(|(a, _)| shown(a)) {
            let (x, y, w, high) = at(a);
            rounded(window, x, y, w, high, high / 2., h.line.get(usize::from(*hue)).copied().unwrap_or(h.soft));
        }
        for (a, open) in layer.folds.iter().filter(|(a, _)| shown(a)) {
            let (x, y, w, high) = at(a);
            let (cx, cy, r) = (x + w / 2., y + high / 2., 3.2 * z);
            let way = if *open { [(cx - r, cy - r / 2.), (cx, cy + r / 2.), (cx + r, cy - r / 2.)] } else { [(cx - r / 2., cy - r), (cx + r / 2., cy), (cx - r / 2., cy + r)] };
            stroke(window, &way, 1.7 * z, h.soft);
        }
        for (n, piece) in layer.pieces.iter().enumerate().filter(|(_, p)| shown(&p.area)) {
            let (x, y, ..) = at(&piece.area);
            let ground = layer.ground(&piece.area, part, inks);
            if part == Some(Part::Runs) && self.board.live == Some(n) {
                let (size, line_h) = piece.face.size();
                chat::paint_light(window, cx, Metrics { font: &gpui::font(READING_SANS), font_size: size * z, line_h: line_h * z, num_w: 0. }, p, (x, y), &piece.text, ground, self.since);
            } else { b.piece(window, cx, (x, y), piece, ground); }
        }
    }

}

impl CanvasLayout {
    fn spot(&self, at: gpui::Point<Pixels>) -> (f32, f32) { (f32::from(at.x - self.body.left()), f32::from(at.y - self.body.top())) }

    /// The part of a Sketch the wheel moves at `at`.
    pub(super) fn part(&self, at: gpui::Point<Pixels>) -> Option<Part> { let (x, y) = self.spot(at); Some(self.sketch.as_ref()?.board.part(x, y)) }

    /// What a press on a Sketch at `at` does, and where that stands.
    pub(super) fn command(&self, at: gpui::Point<Pixels>) -> Option<(Bounds<Pixels>, SketchCommand)> {
        let shown = self.sketch.as_ref().filter(|_| self.body.contains(&at))?;
        let (x, y) = self.spot(at);
        let (a, command) = shown.board.hit(x, y, shown.scrolls)?;
        Some((rect(f32::from(self.body.left()) + a.x, f32::from(self.body.top()) + a.y, a.w, a.h), command.clone()))
    }
}

/// The Case picker as laid out: its box, the rows of the proposals on screen (`None`: the typed Case's row) and the buttons. A
/// long name goes on in further rows, and the proposals scroll by these.
pub(super) struct PickerLayout {
    pub bounds: Bounds<Pixels>,
    pub title: String,
    pub heading: String,
    pub rows: Vec<(Bounds<Pixels>, Option<usize>)>,
    pub lines: Vec<(usize, String)>,
    pub typed_row: usize,
    pub selected: usize,
    pub typed: String,
    /// The typed row's label: `Other Case: `, `Other State: `.
    pub typed_label: &'static str,
    pub cursor: lenz_content::field_edit::Cursor,
    /// Where the typed Case's field starts on its row.
    pub field_x: f32,
    pub keys: Option<f32>,
    pub buttons: Vec<(Bounds<Pixels>, PickerCommand, &'static str, bool)>,
    pub first: usize,
    pub visible: usize,
    pub max_scroll: usize,
    pub pad: f32,
    pub char_w: f32,
}

impl ReaderView {
    /// The core opened or closed the Case picker: so does the modal.
    pub(super) fn sync_case_picker(&mut self) {
        match (self.session.state().case_picker().is_some(), &self.modal) {
            (true, None) => {
                self.modal_scroll.set(0);
                self.modal = Some(Modal::CasePicker);
            }
            (false, Some(Modal::CasePicker)) => {
                self.modal = None;
                self.modal_seen.set(None);
            }
            _ => {}
        }
    }

    pub(super) fn picker_layout(&self) -> Option<PickerLayout> {
        if !matches!(self.modal, Some(Modal::CasePicker)) { return None; }
        let picker = self.session.state().case_picker()?;
        let lh = line_h();
        let w = (self.width - 16.0).clamp(0.0, 640.0);
        let compact = self.height <= 240.0;
        let pad = (if compact { 4.0_f32 } else { 16.0 }).min(w / 4.0);
        let title_h = lh + if compact { 0.0 } else { 8.0 };
        let button_h = lh + if compact { 0.0 } else { 8.0 };
        let keys_h = if compact { 0.0 } else { lh + 4.0 };
        // The heading, the proposals, the typed Case's row, the keys, then the buttons.
        let lines = picker.lines(((w - 2.0 * pad) / self.char_w).max(0.0) as usize);
        let needed = pad + title_h + lh + (lines.len() + 1) as f32 * lh + 8.0 + keys_h + button_h + pad;
        let h = needed.min((self.height - 16.0).max(0.0));
        let (x, y) = ((self.width - w) / 2.0, (self.height - h) / 2.0);
        let footer_y = (y + h - pad - button_h).max(y);
        let keys_y = footer_y - keys_h;
        let heading_y = y + pad + title_h;
        let body_y = (heading_y + lh).min(keys_y);
        let rows_room = (((keys_y - 4.0 - body_y).max(0.0) / lh).floor() as usize).saturating_sub(1);
        let visible = rows_room.min(lines.len());
        let of = |i: usize| lines.iter().position(|l| l.0 == i);
        let start = of(picker.selected).unwrap_or(lines.len().saturating_sub(1));
        let end = of(picker.selected + 1).unwrap_or(lines.len());
        let first = self.modal_first(picker.selected, start..end.min(start + visible.max(1)), lines.len(), visible);
        let clip = |ry: f32| ry + lh <= y + h;
        let mut rows = Vec::new();
        for (i, (proposal, _)) in lines.iter().skip(first).take(visible).enumerate() {
            let ry = body_y + i as f32 * lh;
            if clip(ry) { rows.push((rect(x + pad / 2.0, ry, w - pad, lh), Some(*proposal))); }
        }
        let typed_y = body_y + visible as f32 * lh;
        if typed_y + lh <= keys_y.max(body_y + lh) && clip(typed_y) { rows.push((rect(x + pad / 2.0, typed_y, w - pad, lh), None)); }
        let (choose, enabled) = picker.choose();
        let mut buttons = Vec::new();
        let mut bx = x + pad;
        for (label, command, enabled) in [(choose, PickerCommand::Choose, enabled.is_ok()), ("Cancel", PickerCommand::Dismiss, true)] {
            let bw = ((lenz_content::wrap::width(label) + 4) as f32 * self.char_w).min((x + w - pad - bx).max(0.0));
            if bw > 0.0 && clip(footer_y) { buttons.push((rect(bx, footer_y, bw, button_h), command, label, enabled)); }
            bx += bw + 8.0;
        }
        Some(PickerLayout { bounds: rect(x, y, w, h), title: picker.title(), heading: picker.heading(), rows, typed_row: picker.typed_row(), selected: picker.selected,
            typed: picker.typed.clone(), typed_label: picker.typed_label(), cursor: picker.cursor,
            field_x: x + pad + lenz_content::wrap::width(picker.typed_label()) as f32 * self.char_w,
            keys: (!compact).then_some(keys_y), buttons, first, visible, max_scroll: lines.len().saturating_sub(visible), lines, pad, char_w: self.char_w })
    }

    /// A click in the picker: a button runs, a row is selected, and a click on the selected proposal (or a double
    /// click) asks it. Clicks outside keep the picker and what was typed.
    pub(super) fn picker_click(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(l) = self.picker_layout() else { return };
        if let Some((_, command, ..)) = l.buttons.iter().find(|(b, ..)| b.contains(&ev.position)) {
            self.dispatch(Command::Sketch(SketchCommand::Picker(command.clone())), cx);
            return cx.notify();
        }
        let Some(&(_, index)) = l.rows.iter().find(|(b, _)| b.contains(&ev.position)) else { return };
        let row = index.unwrap_or(l.typed_row);
        let again = l.selected == row || ev.click_count >= 2;
        self.dispatch(Command::Sketch(SketchCommand::Picker(PickerCommand::Row(row))), cx);
        if again && index.is_some() { self.dispatch(Command::Sketch(SketchCommand::Picker(PickerCommand::Choose)), cx); }
        cx.notify();
    }

    /// The picker's keys, mapped by the core; a paste brings the clipboard's text.
    pub(super) fn picker_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let name = k.key.to_ascii_lowercase();
        let key = lenz_content::field_edit::Key { name: &name, text: k.key_char.as_deref(), control: k.modifiers.control, command: k.modifiers.platform, alt: k.modifiers.alt, shift: k.modifiers.shift };
        let Some(command) = self.session.case_picker_key(&key) else { return };
        let paste = Command::Sketch(SketchCommand::Picker(PickerCommand::Edit(lenz_content::field_edit::Command::Paste)));
        let command = if command == paste {
            match cx.read_from_clipboard().and_then(|c| c.text()).filter(|t| !t.is_empty()) {
                Some(text) => Command::Sketch(SketchCommand::Picker(PickerCommand::Edit(lenz_content::field_edit::Command::Insert(text)))),
                None => return,
            }
        } else { command };
        self.dispatch(command, cx);
        cx.notify();
    }
}

impl PickerLayout {
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App, m: Metrics, p: &lenz_content::theme::Palette, x0: f32, y0: f32) {
        let (x, y, w, h) = (x0 + f32::from(self.bounds.origin.x), y0 + f32::from(self.bounds.origin.y), f32::from(self.bounds.size.width), f32::from(self.bounds.size.height));
        let (pad, lh) = (self.pad, line_h());
        let (bg, border) = p.raised();
        lenz_gpui::popup::surface(window, x, y, w, h, p);
        let cols = ((w - 2.0 * pad) / self.char_w).max(0.0) as usize;
        window.with_content_mask(Some(gpui::ContentMask { bounds: rect(x, y, w, h) }), |window| {
            let bold = Font { weight: gpui::FontWeight::BOLD, ..m.font.clone() };
            lenz_gpui::text(window, cx, Metrics { font: &bold, ..m }, x + pad, y + pad, &code_core::chrome::ellipsize(&self.title, cols), p.fg);
            let heading_y = self.rows.first().map_or(y + pad + lh, |(b, _)| y0 + f32::from(b.origin.y) - lh);
            lenz_gpui::text(window, cx, m, x + pad, heading_y, &code_core::chrome::ellipsize(&self.heading, cols), p.dim);
            for (n, (b, index)) in self.rows.iter().enumerate() {
                let (rx, ry, rw) = (x0 + f32::from(b.origin.x), y0 + f32::from(b.origin.y), f32::from(b.size.width));
                let row = index.unwrap_or(self.typed_row);
                let selected = row == self.selected;
                if selected { lenz_gpui::fill(window, rx, ry, rw, lh, p.menu_selected(bg)); }
                match index {
                    Some(_) => lenz_gpui::text(window, cx, m, x + pad, ry, self.lines.get(self.first + n).map_or("", |l| &l.1), p.fg),
                    None => {
                        lenz_gpui::text(window, cx, m, x + pad, ry, self.typed_label, p.dim);
                        let fw = (x + w - pad - self.field_x).max(0.0);
                        if selected {
                            lenz_gpui::popup::field(window, self.field_x - 4.0, ry, fw + 4.0, lh, p.accent, p.bg);
                            lenz_gpui::field::paint(lenz_gpui::field::View { text: &self.typed, cursor: self.cursor, bounds: rect(self.field_x, ry, (fw - 8.0).max(0.0), lh), char_w: self.char_w, active: true }, window, cx, m, p);
                        } else {
                            let (text, color) = if self.typed.is_empty() { ("subject = value", p.dim) } else { (self.typed.as_str(), p.fg) };
                            lenz_gpui::text(window, cx, m, self.field_x, ry, text, color);
                        }
                    }
                }
            }
            if let Some((b, _)) = self.rows.iter().find(|(_, i)| i.is_some()) {
                lenz_gpui::popup::scrollbar(window, x, y0 + f32::from(b.origin.y), w, self.visible as f32 * lh,
                    lenz_gpui::popup::Scrolled { total: self.lines.len(), first: self.first, visible: self.visible }, p);
            }
            if let Some(ky) = self.keys { lenz_gpui::text(window, cx, m, x + pad, y0 + ky + 2.0, &code_core::chrome::ellipsize(Picker::KEYS, cols), p.dim); }
            for (b, _, label, enabled) in &self.buttons {
                let (bx, by, bw, bh) = (x0 + f32::from(b.origin.x), y0 + f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
                let hover = *enabled && rect(bx, by, bw, bh).contains(&window.mouse_position());
                lenz_gpui::popup::field(window, bx, by, bw, bh, if *enabled { border } else { p.dim }, if hover { p.menu_selected(bg) } else { bg });
                let tx = bx + ((bw - lenz_content::wrap::width(label) as f32 * self.char_w) / 2.0).max(0.0);
                window.with_content_mask(Some(gpui::ContentMask { bounds: rect(bx, by, bw, bh) }), |window| {
                    lenz_gpui::text(window, cx, m, tx, by + ((bh - lh) / 2.0).max(0.0), label, if *enabled { p.fg } else { p.dim });
                });
            }
        });
    }
}
