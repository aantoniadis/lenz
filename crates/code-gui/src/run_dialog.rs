//! The Run/Debug Configurations dialog: the core's [`code_core::session::RunDialog`] drawn as RubyMine draws it, a
//! tree of configurations by kind with its +, − and copy tools on the left, the selected one's labelled fields on the
//! right, and Run, Debug, Cancel, Apply and OK. The caret of the focused field is the only state kept here.
use super::*;
use code_core::run_config::{Icon, Kind, NAME};
use lenz_gpui::popup::Scrolled;
use code_core::session::{Choice, DialogButton, DialogCommand, FieldId, FieldInput, FieldView, MemberRow, TreeRow, first_row, menu_rows};
use lenz_content::field_edit::Cursor;

/// The icon of a framework, wherever its configurations are listed.
pub(super) fn run_icon(icon: Icon) -> char {
    use lenz_gpui::icons as glyphs;
    match icon {
        Icon::Server => glyphs::SERVER,
        Icon::Terminal => glyphs::TERMINAL,
        Icon::Task => glyphs::RUN_ALL,
        Icon::File => glyphs::FILE_CODE,
        Icon::Tests => glyphs::PASS,
        Icon::Several => glyphs::TYPE_HIERARCHY,
    }
}

/// What has the keys in the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunFocus {
    Tree,
    Field(FieldId),
    /// A compound's list of configurations.
    Members,
}

impl RunFocus {
    fn of(field: &FieldView) -> Self {
        if field.input == FieldInput::Members { Self::Members } else { Self::Field(field.id) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tool {
    Add,
    Remove,
    Copy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Link {
    Import,
    OpenFile,
}

/// What stands over the fields: the icon, and what they are of.
enum Heading {
    Kind(Kind),
    Tool(String, crate::icons::Icon),
}

pub(super) struct FieldSlot {
    pub view: FieldView,
    pub field: Bounds<Pixels>,
    /// The ▾ of a choice field.
    pub choice: Option<Bounds<Pixels>>,
    /// What to know about its value, under it, in lines.
    pub note: Option<(Bounds<Pixels>, Vec<String>)>,
}

impl FieldSlot {
    /// Whether a click at `point` opens its list: on its ▾, or anywhere on one that takes no text.
    fn opens(&self, point: gpui::Point<Pixels>) -> bool {
        self.choice.is_some_and(|b| b.contains(&point)) || self.view.input == FieldInput::Listed && self.field.contains(&point)
    }
}

/// The width of a tree row's chevron, and how much further in each project inside another one stands.
const CHEVRON: f32 = 20.0;
const INDENT: f32 = 14.0;

pub(super) struct RunDialogLayout {
    pub bounds: Bounds<Pixels>,
    tree_pane: Bounds<Pixels>,
    pub tree: Vec<(Bounds<Pixels>, TreeRow, bool)>,
    /// Where the tree says how to add a configuration, while there is none.
    pub none: Option<Bounds<Pixels>>,
    /// The chevrons of rows with others inside them: the tool's index, and whether those show.
    pub chevrons: Vec<(Bounds<Pixels>, usize, bool)>,
    pub tools: Vec<(Bounds<Pixels>, Tool, bool)>,
    pub fields: Vec<FieldSlot>,
    pub buttons: Vec<(Bounds<Pixels>, DialogButton, Option<String>)>,
    pub links: Vec<(Bounds<Pixels>, Link)>,
    pub menu: Option<MenuLayout>,
    /// A field's open list: its box, its filter row (folders), and its rows (row, index among those shown).
    pub picker: Option<PickerLayout>,
    /// A compound's list, in its field's box.
    pub members: Option<MembersLayout>,
    heading: Option<(f32, f32, Heading)>,
    /// In place of the fields of an entry Lenz cannot use: where, its name, and why, in lines.
    pub broken: Option<(Bounds<Pixels>, String, Vec<String>)>,
    /// What it runs, in its strip under the fields.
    command_line: Option<(Bounds<Pixels>, String)>,
    status: Option<(f32, f32, String, bool)>,
    focus: RunFocus,
    cursor: Cursor,
    char_w: f32,
    /// The code font's advance, for the command line.
    code_w: f32,
    pad: f32,
    label_w: f32,
    /// Fields above and below the shown ones.
    pub hidden: (usize, usize),
}

/// The menu of +, laid out: the rows in view.
pub(super) struct MenuLayout {
    pub bounds: Bounds<Pixels>,
    pub headings: Vec<(Bounds<Pixels>, &'static str)>,
    /// Each row's choice and its index.
    pub rows: Vec<(Bounds<Pixels>, usize, Choice)>,
    /// The highlighted one.
    pub at: usize,
    scroll: Scrolled,
}

/// A compound's list, laid out: the rows in view, each with its index.
#[derive(Clone)]
pub(super) struct MembersLayout {
    pub bounds: Bounds<Pixels>,
    pub rows: Vec<(Bounds<Pixels>, usize, MemberRow)>,
    /// The highlighted one.
    pub at: usize,
    scroll: Scrolled,
}

/// A field's open list, laid out.
pub(super) struct PickerLayout {
    pub bounds: Bounds<Pixels>,
    pub filter: Option<Bounds<Pixels>>,
    pub rows: Vec<(Bounds<Pixels>, usize, code_core::session::FieldOption)>,
    pub(super) at: usize,
    scroll: Scrolled,
    /// Below them: more of them are being looked for.
    pub waiting: Option<Bounds<Pixels>>,
    filter_text: String,
    folders: bool,
    /// Its rows are versions, not values of the field.
    versions: bool,
}

pub(super) fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w.max(0.0)), px(h.max(0.0))) }
}

pub(super) fn bx(b: &Bounds<Pixels>) -> (f32, f32, f32, f32) {
    (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height))
}

impl ReaderView {
    /// Open or close the dialog with the core's.
    pub(super) fn sync_run_dialog(&mut self) {
        let open = self.session.state().run_dialog().is_some();
        match (open, &self.modal) {
            (true, None) => {
                let focus = match self.session.state().run_dialog() {
                    Some(d) if d.kind().is_some() => RunFocus::Field(NAME.key),
                    Some(d) if d.tool().is_some() => d.fields().first().map_or(RunFocus::Tree, RunFocus::of),
                    _ => RunFocus::Tree,
                };
                let cursor = self.run_field_cursor(focus, true);
                self.modal = Some(Modal::RunDialog { focus, cursor, adding: None, member: 0, top: None });
            }
            (false, Some(Modal::RunDialog { .. })) => self.modal = None,
            _ => {}
        }
    }

    fn run_field_value(&self, id: FieldId) -> String {
        self.session.state().run_dialog().and_then(|d| d.fields().into_iter().find(|f| f.id == id)).map(|f| f.value).unwrap_or_default()
    }

    fn run_field_cursor(&self, focus: RunFocus, selected: bool) -> Cursor {
        match focus {
            RunFocus::Field(id) => Cursor::at(None, selected, &self.run_field_value(id)),
            RunFocus::Tree | RunFocus::Members => Cursor::default(),
        }
    }

    /// The tab order: the tree, then the fields.
    fn run_focus_order(&self) -> Vec<RunFocus> {
        let mut order = vec![RunFocus::Tree];
        if let Some(d) = self.session.state().run_dialog() { order.extend(d.fields().iter().map(RunFocus::of)) }
        order
    }

    pub(super) fn run_dialog_layout(&self) -> Option<RunDialogLayout> {
        let Some(Modal::RunDialog { focus, cursor, adding, member, top }) = self.modal.clone() else { return None };
        let d = self.session.state().run_dialog()?;
        // The interface's font and sizes, as the app's other dialogs: rows of 24, fields of 28, buttons of 30.
        let (size, k) = (ui_size(), ui_scale(1.0));
        let lh = pop_h();
        let cw = self.pop_w().max(1.0);
        let w = (self.width - 24.0).clamp(0.0, 920.0 * k);
        let h = (self.height - 24.0).clamp(0.0, 580.0 * k);
        let (x, y) = ((self.width - w) / 2.0, (self.height - h) / 2.0);
        let pad = (if h < 320.0 { 8.0 } else { 18.0 } * k).min(w / 8.0);
        let bounds = rect(x, y, w, h);
        let fit = |r: Bounds<Pixels>| {
            let (rx, ry, rw, rh) = bx(&r);
            let left = rx.clamp(x, x + w); let top = ry.clamp(y, y + h);
            rect(left, top, (rx + rw).clamp(left, x + w) - left, (ry + rh).clamp(top, y + h) - top)
        };
        // Footer: Run, Debug, Cancel, Apply and OK at the right; Import and the file at the left where they fit.
        let button_h = (30.0 * k).max(lh + 6.0);
        let footer_y = y + h - pad - button_h;
        let button_w = |label: &str, strong: bool| (self.ui.width(label, size, strong) + 28.0 * k).max(72.0 * k);
        // Run and Debug, with the top bar's icons, stand apart from what closes the dialog.
        let icon_w = |b: DialogButton| if matches!(b, DialogButton::Run | DialogButton::Debug) { 14.0 * k } else { 0.0 };
        let mut buttons = Vec::new();
        let mut right = x + w - pad;
        for b in DialogButton::ALL.iter().rev() {
            let bw = button_w(b.label(), *b == DialogButton::Ok) + icon_w(*b);
            right -= bw;
            buttons.push((fit(rect(right, footer_y, bw, button_h)), *b, d.disabled(*b)));
            right -= if *b == DialogButton::Cancel && w >= 560.0 * k { 24.0 } else { 8.0 } * k;
        }
        buttons.reverse();
        let mut links = Vec::new();
        // Text buttons: their words, not their boxes, start at the edge.
        let mut left = x + pad - 10.0 * k;
        for (label, link) in [("Import from RubyMine…", Link::Import), ("Open run.toml", Link::OpenFile)] {
            if link == Link::Import && !d.offers_import() { continue }
            let lw = self.ui.width(label, size, false) + 20.0 * k;
            if left + lw > right - 16.0 * k { break }
            links.push((rect(left, footer_y, lw, button_h), link));
            left += lw + 2.0 * k;
        }
        // The tree column: its title and tools, then the configurations by kind.
        let title_h = lh + 14.0 * k;
        let body_y = y + pad + title_h;
        let body_bottom = footer_y - 14.0 * k;
        let tree_w = if w < 560.0 * k { (w * 0.38).max(0.0) } else { (w * 0.3).clamp(200.0 * k, 300.0 * k) };
        let tool = 26.0 * k;
        let tools: Vec<_> = [Tool::Add, Tool::Remove, Tool::Copy].iter().enumerate().map(|(i, t)| {
            let enabled = match t { Tool::Add => true, Tool::Remove => d.selected().is_some(), Tool::Copy => d.kind().is_some() };
            (fit(rect(x + pad + i as f32 * (tool + 2.0 * k), body_y, tool, tool)), *t, enabled)
        }).collect();
        let tree_pane = fit(rect(x, body_y + tool + 8.0 * k, tree_w, (body_bottom - body_y - tool - 8.0 * k).max(0.0)));
        let (_, ty, _, th) = bx(&tree_pane);
        let row_h = (24.0 * k).max(lh + 2.0);
        let rows = d.tree();
        // A kind's heading has air above it, but for the first shown.
        let high = |r: &TreeRow| if r.depth == 0 { row_h + 8.0 * k } else { row_h };
        let selected = |r: &TreeRow| r.entry.is_some() && r.entry == d.selected() || r.tool.is_some() && r.tool == d.tool();
        let at = rows.iter().position(selected).unwrap_or(0);
        let without = rows.iter().all(|r| r.entry.is_none());
        let mut first = 0;
        while first < at && rows[first..=at].iter().map(high).sum::<f32>() > th { first += 1 }
        let (mut tree, mut chevrons, mut row_y) = (Vec::new(), Vec::new(), ty);
        for (i, r) in rows.into_iter().enumerate().skip(first) {
            let rh = if i == first { row_h } else { high(&r) };
            if row_y + rh > ty + th + 0.5 && i > first { break }
            let b = rect(x + pad / 2.0, row_y + rh - row_h, tree_w - pad, row_h);
            if let (Some(tool), Some(open)) = (r.tool, r.open) { chevrons.push((rect(bx(&b).0, bx(&b).1, CHEVRON * k, row_h), tool, open)) }
            let on = selected(&r);
            tree.push((b, r, on));
            row_y += rh;
        }
        // Below the tools, which every project has.
        let below = if tree.is_empty() { row_y } else { row_y + 8.0 * k };
        let none = (without && below + row_h <= ty + th + 0.5).then(|| rect(x + pad / 2.0, below, tree_w - pad, row_h));
        // The fields, right of the tree, scrolled to keep the focused one in view.
        let fx = x + tree_w + pad;
        let fw = (x + w - pad - fx).max(0.0);
        let heading = d.kind().map(Heading::Kind).or_else(|| d.tool_heading().map(|(title, file)| Heading::Tool(title, icons::file(file)))).map(|h| (fx, body_y + (tool - lh) / 2.0, h));
        let broken = d.broken().map(|why| {
            let lines = self.wrap_prose(why, fw);
            let link = "Open run.toml";
            links.push((fit(rect(fx - 10.0 * k, body_y + tool + 20.0 * k + lines.len() as f32 * lh, self.ui.width(link, size, false) + 20.0 * k, button_h)), Link::OpenFile));
            (rect(fx, body_y + (tool - lh) / 2.0, fw, lh), d.value(NAME.key).to_owned(), lines)
        });
        let mut views = d.fields();
        // As wide as the longest label, so that none is cut while there is room.
        let longest = views.iter().map(|v| self.ui.width(v.label, size, false)).fold(0.0, f32::max);
        let label_w = (longest + 24.0 * k).max(fw * 0.25).min(fw * 0.45);
        let field_h = (28.0 * k).max(lh + 6.0);
        let fields_top = body_y + tool + 12.0 * k;
        // Below them the command's strip, and a line for what is wrong or was done.
        let strip_h = lh + 14.0 * k;
        let reserve = strip_h + lh + 26.0 * k;
        let fields_h = (body_bottom - reserve - fields_top).max(0.0);
        // A compound's list takes what the other fields leave.
        let edge = 4.0 * k;
        // A note has the form's whole width where its field is short.
        let short = fw - label_w < 260.0 * k;
        let (note_x, note_w) = if short { (fx, fw) } else { (fx + label_w, fw - label_w) };
        let notes = |v: &FieldView| v.note.as_deref().filter(|_| v.error.is_none()).map_or_else(Vec::new, |n| self.wrap_prose(n, note_w));
        let around = |v: &FieldView| 8.0 * k + if v.error.is_some() { lh } else { notes(v).len() as f32 * lh };
        let left = fields_h - views.iter().map(|v| around(v) + if v.input == FieldInput::Members { 0.0 } else { field_h }).sum::<f32>();
        let list_h = left.min(fields_h - 8.0 * k).max(row_h + 2.0 * edge);
        let high = |v: &FieldView| if v.input == FieldInput::Members { list_h } else { field_h };
        let row = |v: &FieldView| high(v) + around(v);
        let total = views.len();
        // The groups stand apart only where every field fits with the gaps.
        let groups = views.windows(2).filter(|v| v[0].part != v[1].part).count() as f32;
        let gap = if views.iter().map(row).sum::<f32>() + groups * 12.0 * k <= fields_h { 12.0 * k } else { 0.0 };
        let focused = views.iter().position(|v| focus == RunFocus::of(v)).unwrap_or(0);
        let mut first = 0;
        while first < focused && views[first..=focused].iter().map(row).sum::<f32>() > fields_h { first += 1 }
        let mut fields = Vec::new();
        let mut fy = fields_top;
        let mut shown_to = first;
        let mut group = views.get(first).map(|v| v.part);
        for v in views.drain(..).skip(first) {
            if group != Some(v.part) { fy += gap; group = Some(v.part); }
            if fy + row(&v) > fields_top + fields_h + 0.5 && !fields.is_empty() { break }
            // A port is five digits.
            let field_w = if v.narrow { (fw - label_w).min(120.0 * k) } else { fw - label_w };
            let field = fit(rect(fx + label_w, fy, field_w, high(&v)));
            let choice = matches!(v.input, FieldInput::Choice(_) | FieldInput::Folder | FieldInput::Listed).then(|| fit(rect(fx + fw - field_h, fy, field_h, field_h)));
            let lines = notes(&v);
            let note = (!lines.is_empty()).then(|| (fit(rect(note_x, fy + high(&v) + 2.0, note_w, lines.len() as f32 * lh)), lines));
            fy += row(&v);
            fields.push(FieldSlot { field, choice, note, view: v });
            shown_to += 1;
        }
        let members = fields.iter().find(|s| s.view.input == FieldInput::Members).map(|s| {
            let (mx, my, mw, mh) = bx(&s.field);
            let all = d.members();
            let fits = (((mh - 2.0 * edge) / row_h + 0.01) as usize).max(1);
            let (total, at) = (all.len(), member.min(all.len().saturating_sub(1)));
            let first = first_row(at, top, total, fits);
            let rows = all.into_iter().enumerate().skip(first).take(fits)
                .map(|(i, m)| (fit(rect(mx + edge, my + edge + (i - first) as f32 * row_h, mw - 2.0 * edge, row_h)), i, m)).collect();
            MembersLayout { bounds: s.field, rows, at, scroll: Scrolled { total, first, visible: fits } }
        });
        let command_line = d.command_line().map(|c| (fit(rect(fx, body_bottom - 12.0 * k - strip_h, fw, strip_h)), c));
        let status = d.error.clone().map(|e| (e, true)).or_else(|| d.notice.clone().map(|n| (n, false)))
            .map(|(t, e)| (fx, body_bottom - 12.0 * k - if command_line.is_some() { strip_h + 6.0 * k } else { 0.0 } - lh, t, e));
        // The menu of +, under it, as far down as the dialog goes.
        let menu = adding.map(|at| {
            let (choices, edge) = (d.choices(), 4.0 * k);
            let menu_y = body_y + tool + edge;
            let widest = choices.iter().map(|c| self.ui.width(&c.label(), size, false)).fold(0.0, f32::max);
            let mw = (widest + 55.0 * k).max(180.0 * k).min(w - 2.0 * pad);
            let room = ((y + h - pad - menu_y - 2.0 * edge) / row_h).max(1.0) as usize;
            let (mut headings, mut rows) = (Vec::new(), Vec::new());
            let (all, first) = menu_rows(&choices, at, top, room);
            let scroll = Scrolled { total: all.len(), first, visible: room };
            for (i, r) in all.into_iter().skip(first).take(room).enumerate() {
                let b = fit(rect(x + pad, menu_y + edge + i as f32 * row_h, mw, row_h));
                match r { Err(heading) => headings.push((b, heading)), Ok(i) => rows.push((b, i, choices[i].clone())) }
            }
            MenuLayout { bounds: fit(rect(x + pad, menu_y, mw, (headings.len() + rows.len()) as f32 * row_h + 2.0 * edge)), headings, rows, at, scroll }
        });
        // A field's open list, under it (over it where the dialog's bottom is near), ten rows at most and what the dialog holds.
        let picker = d.picker.as_ref().and_then(|p| {
            let slot = fields.iter().find(|s| s.view.id == p.field)?;
            let (sx, sy, sw, sh) = bx(&slot.field);
            let shown = p.shown();
            let filter_h = row_h + 6.0 * k;
            let more = usize::from(p.waiting);
            let fits = ((h - filter_h - 8.0 * k) / row_h).max(1.0) as usize;
            let visible = shown.len().clamp(1 - more, 10).min(fits.saturating_sub(more));
            let high = filter_h + (visible + more) as f32 * row_h + 8.0 * k;
            let below = sy + sh + 4.0 * k;
            let list_y = if below + high <= y + h { below } else { (sy - 4.0 * k - high).max(y) };
            let first = first_row(p.at, top, shown.len(), visible);
            let scroll = Scrolled { total: shown.len(), first, visible };
            let rows = shown.into_iter().enumerate().skip(first).take(visible).map(|(i, o)| (rect(sx, list_y + 4.0 * k + filter_h + (i - first) as f32 * row_h, sw, row_h), i, o)).collect();
            let waiting = p.waiting.then(|| rect(sx, list_y + high - 4.0 * k - row_h, sw, row_h));
            Some(PickerLayout { bounds: rect(sx, list_y, sw, high), filter: (filter_h > 0.0).then(|| rect(sx + 6.0 * k, list_y + 4.0 * k, sw - 12.0 * k, row_h)), rows, at: p.at, scroll, waiting, filter_text: p.filter.clone(), folders: matches!(slot.view.input, FieldInput::Folder), versions: slot.view.input == FieldInput::Listed })
        });
        Some(RunDialogLayout {
            bounds, tree_pane, tree, none, chevrons, tools, fields, buttons, links, menu, picker, members, heading, broken, command_line, status, focus, cursor,
            char_w: cw, code_w: self.char_w.max(1.0), pad, label_w, hidden: (first, total.saturating_sub(shown_to)),
        })
    }

    pub(super) fn run_dialog(&mut self, command: DialogCommand, cx: &mut Context<Self>) {
        // An open list shows its highlighted row again.
        if let Some(Modal::RunDialog { top, .. }) = &mut self.modal && matches!(command, DialogCommand::OpenPicker(_) | DialogCommand::PickerSelect(_) | DialogCommand::PickerFilter(_)) { *top = None }
        // Another configuration's list starts at its top.
        if matches!(command, DialogCommand::Select(_) | DialogCommand::Step(_) | DialogCommand::Add { .. } | DialogCommand::Copy | DialogCommand::Remove) { self.run_member(0, None) }
        self.dispatch(Command::RunDialog(command), cx);
    }

    /// The rows of the menu of +.
    fn run_choices(&self) -> Vec<Choice> {
        self.session.state().run_dialog().map(|d| d.choices()).unwrap_or_default()
    }

    /// Add a configuration of the menu's `choice`, its name ready to type.
    fn run_add(&mut self, choice: Choice, cx: &mut Context<Self>) {
        self.run_dialog(DialogCommand::Add { kind: choice.kind, folder: choice.folder }, cx);
        self.run_focus(RunFocus::Field(NAME.key));
    }

    /// The field that `focus` is on, where its value comes from its list alone.
    fn run_listed(&self, focus: RunFocus) -> Option<FieldId> {
        self.session.state().run_dialog()?.fields().iter().find(|f| f.input == FieldInput::Listed && RunFocus::of(f) == focus).map(|f| f.id)
    }

    /// Move the keys to `focus`, its text selected.
    fn run_focus(&mut self, focus: RunFocus) {
        let cursor = self.run_field_cursor(focus, true);
        if let Some(Modal::RunDialog { focus: f, cursor: c, .. }) = &mut self.modal { *f = focus; *c = cursor; }
    }

    /// Highlight row `at` of the compound's list, the list's first row being `first` (`None`: `at` comes into view).
    fn run_member(&mut self, at: usize, first: Option<usize>) {
        if let Some(Modal::RunDialog { member, top, .. }) = &mut self.modal { *member = at; *top = first }
    }

    /// Open the menu of + with choice `at` highlighted, or close it.
    fn run_menu(&mut self, at: Option<usize>) {
        if let Some(Modal::RunDialog { adding, top, .. }) = &mut self.modal { *adding = at; *top = None }
    }

    /// The wheel over the dialog scrolls the list in front (the menu of +, a field's choices, a compound's list), a row at a
    /// time from a trackpad's pixels: true when it is open.
    pub(super) fn run_dialog_wheel(&mut self, ev: &gpui::ScrollEvent, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.run_dialog_layout() else { return false };
        let Some(list) = l.menu.map(|m| m.scroll).or(l.picker.map(|p| p.scroll)).or(l.members.map(|m| m.scroll)) else { return true };
        let rows = self.modal_wheel.get() + match ev.delta { gpui::ScrollDelta::Pixels(p) => -f32::from(p.y) / pop_h().max(24.0 * ui_scale(1.0)), gpui::ScrollDelta::Lines(l) => -l.y * 3.0 };
        self.modal_wheel.set(rows.fract());
        let first = list.first.saturating_add_signed(rows.trunc() as isize).min(list.total.saturating_sub(list.visible));
        if let Some(Modal::RunDialog { top, .. }) = &mut self.modal { *top = Some(first) }
        cx.notify();
        true
    }

    /// Keys for the dialog: true when they were its.
    pub(super) fn run_dialog_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(Modal::RunDialog { focus, adding, .. }) = self.modal.clone() else { return false };
        let k = &ev.keystroke;
        let key = k.key.as_str();
        let ctrl = k.modifiers.control || k.modifiers.platform;
        // The kind menu of +: arrows choose, Enter adds, Escape closes it.
        if let Some(at) = adding {
            match key {
                "up" => self.run_menu(Some(at.saturating_sub(1))),
                "down" => self.run_menu(Some((at + 1).min(self.run_choices().len().saturating_sub(1)))),
                "home" => self.run_menu(Some(0)),
                "end" => self.run_menu(Some(self.run_choices().len().saturating_sub(1))),
                "enter" => { self.run_menu(None); if let Some(choice) = self.run_choices().into_iter().nth(at) { self.run_add(choice, cx) } }
                "escape" => self.run_menu(None),
                _ => {}
            }
            cx.notify();
            return true;
        }
        // A field's open list: the arrows move, Enter sets, Escape closes; typing narrows it (through the field path).
        if let Some(p) = self.session.state().run_dialog().and_then(|d| d.picker.clone()) {
            let n = p.shown().len();
            match key {
                "up" => self.run_dialog(DialogCommand::PickerSelect(p.at.saturating_sub(1)), cx),
                "down" => self.run_dialog(DialogCommand::PickerSelect((p.at + 1).min(n.saturating_sub(1))), cx),
                "pageup" => self.run_dialog(DialogCommand::PickerSelect(p.at.saturating_sub(9)), cx),
                "pagedown" => self.run_dialog(DialogCommand::PickerSelect((p.at + 9).min(n.saturating_sub(1))), cx),
                "enter" if !ev.is_held => self.run_dialog(DialogCommand::PickerChoose(None), cx),
                "escape" | "tab" => self.run_dialog(DialogCommand::ClosePicker, cx),
                _ => {}
            }
            self.run_focus(focus);
            cx.notify();
            return true;
        }
        match key {
            "escape" => { self.run_dialog(DialogCommand::Press(DialogButton::Cancel), cx); return true }
            "enter" | "space" if let Some(id) = self.run_listed(focus) => { if !ev.is_held { self.run_dialog(DialogCommand::OpenPicker(id), cx) } return true }
            "enter" if !ev.is_held => { self.run_dialog(DialogCommand::Press(DialogButton::Ok), cx); return true }
            "tab" => {
                let order = self.run_focus_order();
                let i = order.iter().position(|f| *f == focus).unwrap_or(0);
                let next = if k.modifiers.shift { (i + order.len() - 1) % order.len() } else { (i + 1) % order.len() };
                self.run_focus(order[next]);
                cx.notify();
                return true;
            }
            "insert" if k.modifiers.alt => { self.run_menu(Some(0)); cx.notify(); return true }
            "n" if ctrl => { self.run_menu(Some(0)); cx.notify(); return true }
            "d" if ctrl => { self.run_dialog(DialogCommand::Copy, cx); self.run_focus(RunFocus::Field(NAME.key)); return true }
            _ => {}
        }
        match focus {
            RunFocus::Tree => {
                let tool = self.session.state().run_dialog().and_then(|d| d.tool());
                match key {
                    "up" | "down" => self.run_dialog(DialogCommand::Step(key == "down"), cx),
                    "left" | "right" => if let Some(i) = tool { self.run_dialog(DialogCommand::Fold(i, key == "right"), cx) },
                    "delete" | "backspace" => self.run_dialog(DialogCommand::Remove, cx),
                    _ => {}
                }
            }
            RunFocus::Members => {
                let Some(m) = self.run_dialog_layout().and_then(|l| l.members) else { return true };
                let last = m.scroll.total.saturating_sub(1);
                match key {
                    "up" => self.run_member(m.at.saturating_sub(1), None),
                    "down" => self.run_member((m.at + 1).min(last), None),
                    "pageup" => self.run_member(m.at.saturating_sub(m.scroll.visible), None),
                    "pagedown" => self.run_member((m.at + m.scroll.visible).min(last), None),
                    "home" => self.run_member(0, None),
                    "end" => self.run_member(last, None),
                    "space" if !ev.is_held => self.run_dialog(DialogCommand::ToggleMember(m.at), cx),
                    _ => {}
                }
            }
            RunFocus::Field(id) => {
                let listed = self.session.state().run_dialog().and_then(|d| d.fields().into_iter().find(|f| f.id == id)).is_some_and(|f| !matches!(f.input, FieldInput::Text));
                if listed && k.modifiers.alt && key == "down" {
                    self.run_dialog(DialogCommand::OpenPicker(id), cx);
                    self.run_focus(focus);
                    return true;
                }
                if key == "up" || key == "down" {
                    let order = self.run_focus_order();
                    let i = order.iter().position(|f| *f == focus).unwrap_or(0);
                    let next = if key == "up" { i.saturating_sub(1).max(1) } else { (i + 1).min(order.len() - 1) };
                    self.run_focus(order[next]);
                    cx.notify();
                    return true;
                }
                // Text goes through the popup field path (keys and the platform's text input alike).
            }
        }
        cx.notify();
        true
    }

    /// A click in the dialog: true when it was there.
    pub(super) fn run_dialog_click(&mut self, point: gpui::Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.run_dialog_layout() else { return false };
        if let Some(menu) = l.menu {
            let hit = menu.rows.into_iter().find(|(b, ..)| b.contains(&point)).map(|(.., choice)| choice);
            // A heading does nothing; outside, the menu closes.
            if hit.is_none() && menu.bounds.contains(&point) { return true }
            self.run_menu(None);
            if let Some(choice) = hit { self.run_add(choice, cx) }
            cx.notify();
            return true;
        }
        if let Some(p) = &l.picker {
            if let Some((_, i, _)) = p.rows.iter().find(|(b, ..)| b.contains(&point)) { self.run_dialog(DialogCommand::PickerChoose(Some(*i)), cx); return true }
            if p.bounds.contains(&point) { return true }
            let field = self.session.state().run_dialog().and_then(|d| d.picker.as_ref()).map(|p| p.field);
            self.run_dialog(DialogCommand::ClosePicker, cx);
            // The field that opened it closes it.
            if l.fields.iter().any(|s| Some(s.view.id) == field && s.opens(point)) { return true }
        }
        if let Some((_, b, disabled)) = l.buttons.iter().find(|(b, _, _)| b.contains(&point)) {
            if disabled.is_none() || *b == DialogButton::Apply { self.run_dialog(DialogCommand::Press(*b), cx) }
            return true;
        }
        if let Some((_, link)) = l.links.iter().find(|(b, _)| b.contains(&point)) {
            self.run_dialog(match link { Link::Import => DialogCommand::ImportRubyMine, Link::OpenFile => DialogCommand::OpenFile }, cx);
            return true;
        }
        if let Some((_, tool, enabled)) = l.tools.iter().find(|(b, _, _)| b.contains(&point)) {
            match (tool, enabled) {
                (Tool::Add, _) => self.run_menu(Some(0)),
                (Tool::Remove, true) => self.run_dialog(DialogCommand::Remove, cx),
                (Tool::Copy, true) => { self.run_dialog(DialogCommand::Copy, cx); self.run_focus(RunFocus::Field(NAME.key)) }
                _ => {}
            }
            cx.notify();
            return true;
        }
        if let Some(&(_, tool, open)) = l.chevrons.iter().find(|(b, ..)| b.contains(&point)) {
            self.run_dialog(DialogCommand::Fold(tool, !open), cx);
            self.run_focus(RunFocus::Tree);
            cx.notify();
            return true;
        }
        if let Some((_, row, _)) = l.tree.iter().find(|(b, _, _)| b.contains(&point)) {
            if let Some(command) = row.entry.map(DialogCommand::Select).or(row.tool.map(DialogCommand::SelectTool)) { self.run_dialog(command, cx) }
            self.run_focus(RunFocus::Tree);
            cx.notify();
            return true;
        }
        if let Some(m) = l.members.filter(|m| m.bounds.contains(&point)) {
            if let Some((_, i, _)) = m.rows.iter().find(|(b, ..)| b.contains(&point)) {
                self.run_dialog(DialogCommand::ToggleMember(*i), cx);
                self.run_member(*i, Some(m.scroll.first));
            }
            self.run_focus(RunFocus::Members);
            cx.notify();
            return true;
        }
        for slot in &l.fields {
            if slot.opens(point) {
                self.run_dialog(DialogCommand::OpenPicker(slot.view.id), cx);
                self.run_focus(RunFocus::Field(slot.view.id));
                cx.notify();
                return true;
            }
            if slot.field.contains(&point) {
                let text = slot.view.value.clone();
                let (fx, fy, fw, _) = bx(&slot.field);
                let (k, lh) = (ui_scale(1.0), pop_h());
                let view = lenz_gpui::field::View { text: &text, cursor: Cursor::at(None, false, &text), bounds: rect(fx + 10.0 * k, fy + (bx(&slot.field).3 - lh) / 2.0, (fw - 20.0 * k).max(0.0), lh), char_w: l.char_w, active: true };
                let at = lenz_gpui::field::hit_test(view, point, window, popup_metrics(&self.ui));
                if let Some(Modal::RunDialog { focus, cursor, .. }) = &mut self.modal {
                    *focus = RunFocus::Field(slot.view.id);
                    *cursor = Cursor { caret: Some(at), anchor: None };
                }
                cx.notify();
                return true;
            }
        }
        // Inside, nothing to do; outside, the dialog stays as RubyMine's does: Cancel closes it.
        let _ = l.bounds.contains(&point);
        true
    }
}

impl RunDialogLayout {
    /// Where the icon of `row` starts, from its left edge.
    pub fn icon_x(row: &TreeRow) -> f32 {
        ui_scale(if row.tool.is_some() { CHEVRON + f32::from(row.depth.saturating_sub(1)) * INDENT } else { 8.0 })
    }

    /// Drawn as the app's other dialogs: the interface's font, its fields and buttons; the command it runs in the code's.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App, ui: &lenz_gpui::ui::Ui, code: Metrics, p: &lenz_content::theme::Palette, x0: f32, y0: f32, nerd: Option<&gpui::Font>, logos: &Logos) {
        use lenz_gpui::icons as glyphs;
        let o = |b: &Bounds<Pixels>| { let (x, y, w, h) = bx(b); (x0 + x, y0 + y, w, h) };
        let (x, y, w, h) = o(&self.bounds);
        let (bg, border) = p.raised();
        let ink = p.ink(bg);
        let (size, small, k) = (ui_size(), ui_scale(12.0), ui_scale(1.0));
        let m = popup_metrics(ui);
        let lh = m.line_h;
        let pad = self.pad;
        let mouse = window.mouse_position();
        lenz_gpui::popup::surface(window, x, y, w, h, p);
        window.with_content_mask(Some(gpui::ContentMask { bounds: rect(x, y, w, h) }), |window| {
            ui.text(window, cx, x + pad, y + pad, lh, &ui.fit("Run/Debug Configurations", size, true, w - 2.0 * pad), size, true, ink.strong);
            // The tree column: a second layer, its tools above it.
            let (px0, py0, pw, ph) = o(&self.tree_pane);
            let column = lenz_content::theme::mix(bg, p.bg, 0.45);
            let top = o(&self.tools[0].0).1 - 8.0 * k;
            lenz_gpui::fill(window, x, top, pw, py0 + ph - top, column);
            lenz_gpui::fill(window, x + pw, top, 1.0, py0 + ph - top, border);
            for (b, tool, enabled) in &self.tools {
                let (tx, ty, tw, th) = o(b);
                let hover = *enabled && rect(tx, ty, tw, th).contains(&mouse);
                if hover { lenz_gpui::ui::round(window, tx, ty, tw, th, 5.0, lenz_content::theme::mix(column, p.fg, 0.10)) }
                let glyph = match tool { Tool::Add => glyphs::ADD, Tool::Remove => glyphs::TRASH, Tool::Copy => glyphs::COPY };
                let icon = 16.0 * k;
                ui.icon(window, cx, tx + (tw - icon) / 2.0, ty, th, glyph, icon, if *enabled { ink.normal } else { ink.disabled });
            }
            let tree_ink = p.ink(column);
            window.with_content_mask(Some(gpui::ContentMask { bounds: rect(px0, py0, pw, ph) }), |window| {
                for (b, row, selected) in &self.tree {
                    let (rx, ry, rw, rh) = o(b);
                    if *selected {
                        let fill = if self.focus == RunFocus::Tree { p.menu_selected(column) } else { lenz_content::theme::mix(column, p.fg, 0.10) };
                        lenz_gpui::ui::round(window, rx, ry + 1.0, rw, rh - 2.0, 5.0, fill);
                    }
                    if row.depth == 0 {
                        // A kind: a small heading over its configurations.
                        ui.text(window, cx, rx + 8.0 * k, ry, rh, &ui.fit(&row.label, small, true, rw - 16.0 * k), small, true, tree_ink.secondary);
                        continue;
                    }
                    let icon = Self::icon_x(row);
                    let indent = icon + 22.0 * k;
                    match (row.kind, row.file) {
                        (Some(kind), _) => ui.icon(window, cx, rx + icon, ry, rh, run_icon(kind.icon), 15.0 * k, if *selected { tree_ink.normal } else { tree_ink.secondary }),
                        (_, Some(file)) => paint_icon(window, cx, nerd, logos, rect(px0, py0, pw, ph), p, icons::file(file), rx + icon, ry, rh),
                        _ => ui.icon(window, cx, rx + icon, ry, rh, glyphs::WARNING, 15.0 * k, p.readable_on(p.error, column)),
                    }
                    // The mark of a change stays in view behind a long name.
                    let mark = if row.changed { " •" } else { "" };
                    let name = format!("{}{mark}", ui.fit(&row.label, size, false, rw - indent - 8.0 * k - ui.width(mark, size, false)));
                    ui.text(window, cx, rx + indent, ry, rh, &name, size, false, if row.found { tree_ink.secondary } else { tree_ink.strong });
                    if row.found {
                        let after = rx + indent + ui.width(&name, size, false) + 8.0 * k;
                        ui.text(window, cx, after, ry, rh, &ui.fit("detected", small, false, rx + rw - after - 4.0 * k), small, false, tree_ink.secondary);
                    }
                }
                for (b, _, open) in &self.chevrons {
                    let (cx0, cy, cw, ch) = o(b);
                    let side = 12.0 * k;
                    ui.icon(window, cx, cx0 + (cw - side) / 2.0, cy, ch, if *open { glyphs::CHEVRON_DOWN } else { glyphs::CHEVRON_RIGHT }, side, tree_ink.secondary);
                }
                if let Some(at) = &self.none {
                    let (nx, ny, nw, nh) = o(at);
                    ui.text(window, cx, nx + 8.0 * k, ny, nh, &ui.fit("No configurations yet: + adds one", size, false, nw - 16.0 * k), size, false, tree_ink.secondary);
                }
            });
            // The fields.
            if let Some((hx, hy, heading)) = &self.heading {
                let label = match heading {
                    Heading::Kind(kind) => { ui.icon(window, cx, x0 + hx, y0 + hy, lh, run_icon(kind.icon), 16.0 * k, ink.normal); kind.label }
                    Heading::Tool(title, icon) => { paint_icon(window, cx, nerd, logos, rect(x, y, w, h), p, *icon, x0 + hx, y0 + hy, lh); title }
                };
                let at = x0 + hx + 24.0 * k;
                ui.text(window, cx, at, y0 + hy, lh, &ui.fit(label, size, true, x + w - pad - at), size, true, ink.strong);
            }
            if let Some((at, name, why)) = &self.broken {
                let (bx0, by, bw, _) = o(at);
                ui.icon(window, cx, bx0, by, lh, glyphs::WARNING, 16.0 * k, p.readable_on(p.error, bg));
                ui.text(window, cx, bx0 + 24.0 * k, by, lh, &ui.fit(name, size, true, bw - 24.0 * k), size, true, ink.strong);
                for (i, line) in why.iter().enumerate() {
                    ui.text(window, cx, bx0, by + lh + 14.0 * k + i as f32 * lh, lh, line.trim_end(), size, false, p.readable_on(p.error, bg));
                }
            }
            for slot in &self.fields {
                let (fx, fy, fw, fh) = o(&slot.field);
                let focused = self.focus == RunFocus::of(&slot.view);
                let label = ui.fit(slot.view.label, size, false, self.label_w - 12.0 * k);
                // A list's label stands beside its first row.
                let label_h = if slot.view.input == FieldInput::Members { fh.min(28.0 * k) } else { fh };
                ui.text(window, cx, fx - self.label_w, fy, label_h, &label, size, false, if slot.view.error.is_some() { p.readable_on(p.error, bg) } else { ink.normal });
                let edge = if slot.view.error.is_some() { p.error } else if focused { p.accent } else { border };
                lenz_gpui::popup::field(window, fx, fy, fw, fh, edge, p.bg);
                let text_w = (fw - 20.0 * k - if slot.choice.is_some() { fh } else { 0.0 }).max(0.0);
                let text_y = fy + (fh - lh) / 2.0;
                if slot.view.input == FieldInput::Members {
                    if let Some(m) = &self.members { m.paint(window, cx, ui, p, (x0, y0), focused) }
                } else if slot.view.input == FieldInput::Listed {
                    ui.text(window, cx, fx + 10.0 * k, fy, fh, &ui.fit(&slot.view.value, size, false, text_w), size, false, p.ink(p.bg).strong);
                } else if slot.view.value.is_empty() && !focused {
                    ui.text(window, cx, fx + 10.0 * k, fy, fh, &ui.fit(&slot.view.placeholder, size, false, text_w), size, false, p.ink(p.bg).secondary);
                } else {
                    let cursor = if focused { self.cursor } else { Cursor::at(Some(0), false, &slot.view.value) };
                    lenz_gpui::field::paint(lenz_gpui::field::View { text: &slot.view.value, cursor, bounds: rect(fx + 10.0 * k, text_y, text_w, lh), char_w: self.char_w, active: focused }, window, cx, m, p);
                }
                if let Some(c) = &slot.choice {
                    let (cx0, cy, cw0, ch) = o(c);
                    let icon = 14.0 * k;
                    if c.contains(&mouse) { lenz_gpui::ui::round(window, cx0 + 2.0, cy + 2.0, cw0 - 4.0, ch - 4.0, 4.0, lenz_content::theme::mix(p.bg, p.fg, 0.10)) }
                    let glyph = if matches!(slot.view.input, FieldInput::Folder) { glyphs::FOLDER_OPENED } else { glyphs::CHEVRON_DOWN };
                    ui.icon(window, cx, cx0 + (cw0 - icon) / 2.0, cy, ch, glyph, icon, p.ink(p.bg).secondary);
                }
                if let Some(e) = slot.view.error {
                    ui.text(window, cx, fx, fy + fh + 2.0, lh, &ui.fit(e, small, false, fw), small, false, p.readable_on(p.error, bg));
                }
                if let Some((b, lines)) = &slot.note {
                    let (nx, ny, nw, _) = o(b);
                    for (i, line) in lines.iter().enumerate() { ui.text(window, cx, nx, ny + i as f32 * lh, lh, &ui.fit(line.trim_end(), small, false, nw), small, false, ink.secondary); }
                }
            }
            if (self.hidden.0 > 0 || self.hidden.1 > 0)
                && let Some(last) = self.fields.last() {
                    let (fx, fy, fw, fh) = o(&last.field);
                    let n = self.hidden.0 + self.hidden.1;
                    let more = format!("{n} more field{} · Tab", if n == 1 { "" } else { "s" });
                    let mw = ui.width(&more, small, false);
                    ui.text(window, cx, fx + fw - mw, fy + fh + 2.0 + if last.view.error.is_some() { lh } else { 0.0 }, lh, &more, small, false, ink.secondary);
                }
            // What it runs, as the terminal would have it: a recessed strip under the fields, nothing to type in.
            if let Some((b, line)) = &self.command_line {
                let (sx, sy, sw, sh) = o(b);
                let ground = lenz_content::theme::mix(bg, p.sidebar_bg, 0.6);
                lenz_gpui::ui::round(window, sx, sy, sw, sh, 5.0, ground);
                ui.icon(window, cx, sx + 10.0 * k, sy, sh, glyphs::TERMINAL, 14.0 * k, p.ink(ground).secondary);
                let at = sx + 32.0 * k;
                let shown = code_core::chrome::ellipsize(line, ((sx + sw - 10.0 * k - at) / self.code_w).max(0.0) as usize);
                lenz_gpui::text(window, cx, code, at, sy + (sh - code.line_h) / 2.0, &shown, p.ink(ground).normal);
            }
            if let Some((sx, sy, text, error)) = &self.status {
                let color = if *error { p.readable_on(p.error, bg) } else { ink.secondary };
                ui.text(window, cx, x0 + sx, y0 + sy, lh, &ui.fit(text, size, false, x + w - pad - (x0 + sx)), size, false, color);
            }
            // Footer: a line above it, Import and the file at the left, the dialog's buttons at the right.
            if let Some((b, _, _)) = self.buttons.first() {
                let line_y = o(b).1 - 14.0 * k;
                lenz_gpui::fill(window, x, line_y, w, 1.0, border);
            }
            for (b, link) in &self.links {
                let label = match link { Link::Import => "Import from RubyMine…", Link::OpenFile => "Open run.toml" };
                let (lx, ly, lw, lh2) = o(b);
                if rect(lx, ly, lw, lh2).contains(&mouse) { lenz_gpui::ui::round(window, lx, ly, lw, lh2, 5.0, lenz_content::theme::mix(bg, p.fg, 0.10)) }
                ui.text(window, cx, lx + 10.0 * k, ly, lh2, label, size, false, ink.normal);
            }
            for (b, button, disabled) in &self.buttons {
                let (bx0, by, bw, bh) = o(b);
                let press = match (*button, disabled.is_none()) {
                    (_, false) => lenz_gpui::ui::Press::Disabled,
                    (DialogButton::Ok, true) => lenz_gpui::ui::Press::Main,
                    _ => lenz_gpui::ui::Press::Plain,
                };
                let glyph = match button { DialogButton::Run => Some(glyphs::PLAY), DialogButton::Debug => Some(glyphs::BUG), DialogButton::Cancel | DialogButton::Apply | DialogButton::Ok => None };
                lenz_gpui::ui::dialog_button(ui, window, cx, p, rect(bx0, by, bw, bh), if glyph.is_some() { "" } else { button.label() }, size, press);
                if let Some(glyph) = glyph {
                    let label = button.label();
                    let from = bx0 + (bw - ui.width(label, size, false) - 20.0 * k) / 2.0;
                    let on = disabled.is_none();
                    ui.icon(window, cx, from, by, bh, glyph, 14.0 * k, if on { p.readable_on(p.status[0], bg) } else { ink.disabled });
                    ui.text(window, cx, from + 20.0 * k, by, bh, label, size, false, if on { ink.normal } else { ink.disabled });
                }
            }
            // A field's open list: a menu as the app's others, folders indented under their parents.
            if let Some(pk) = &self.picker {
                let (lx, ly, lw, lh2) = o(&pk.bounds);
                lenz_gpui::popup::surface(window, lx, ly, lw, lh2, p);
                if let Some(f) = &pk.filter {
                    let (fx, fy, fw, fh) = o(f);
                    lenz_gpui::popup::field(window, fx, fy, fw, fh, p.accent, p.bg);
                    ui.icon(window, cx, fx + 8.0 * k, fy, fh, glyphs::SEARCH, 13.0 * k, p.ink(p.bg).secondary);
                    let hint = if pk.folders { "Type to filter the folders" } else { "Type to filter" };
                    let (shown, tint) = if pk.filter_text.is_empty() { (hint, p.ink(p.bg).disabled) } else { (pk.filter_text.as_str(), p.ink(p.bg).strong) };
                    ui.text(window, cx, fx + 28.0 * k, fy, fh, &ui.fit(shown, size, false, fw - 36.0 * k), size, false, tint);
                }
                for (b, i, opt) in &pk.rows {
                    let (rx, ry, rw, rh) = o(b);
                    if *i == pk.at || rect(rx, ry, rw, rh).contains(&mouse) { lenz_gpui::popup::row(window, rx, ry, rw, rh, p.menu_selected(bg)) }
                    let mut tx = rx + 12.0 * k + opt.depth as f32 * 14.0 * k;
                    if pk.folders && !opt.value.is_empty() {
                        ui.icon(window, cx, tx, ry, rh, glyphs::FOLDER, 14.0 * k, ink.secondary);
                        tx += 20.0 * k;
                    }
                    let tone = if opt.value.is_empty() && !pk.versions { ink.secondary } else { ink.strong };
                    let label = ui.fit(&opt.label, size, false, rx + rw - tx - 8.0 * k);
                    ui.text(window, cx, tx, ry, rh, &label, size, false, tone);
                    // Where a version comes from, at the right.
                    if !opt.note.is_empty() {
                        let from = tx + ui.width(&label, size, false) + 16.0 * k;
                        let note = ui.fit(&opt.note, small, false, rx + rw - 12.0 * k - from);
                        ui.text(window, cx, rx + rw - 12.0 * k - ui.width(&note, small, false), ry, rh, &note, small, false, ink.secondary);
                    }
                }
                // Beside the rows, under the filter.
                let below = pk.filter.map_or(0.0, |f| { let (_, fy, _, fh) = o(&f); fy + fh - ly });
                lenz_gpui::popup::scrollbar(window, lx, ly + below, lw, lh2 - below, pk.scroll, p);
                if let Some(b) = &pk.waiting {
                    let (wx, wy, ww, wh) = o(b);
                    ui.text(window, cx, wx + 12.0 * k, wy, wh, &ui.fit("Looking for installed versions…", small, false, ww - 20.0 * k), small, false, ink.secondary);
                } else if pk.rows.is_empty() {
                    ui.text(window, cx, lx + 12.0 * k, ly + lh2 - pop_h() - 6.0 * k, pop_h(), if pk.folders { "No folder holds that" } else { "Nothing holds that" }, size, false, ink.secondary);
                }
            }
            // The menu of +: a menu as the app's others, its groups under small headings.
            if let Some(menu) = &self.menu {
                let (mx, my, mw, mh) = o(&menu.bounds);
                lenz_gpui::popup::surface(window, mx, my, mw, mh, p);
                for (b, heading) in &menu.headings {
                    let (rx, ry, rw, rh) = o(b);
                    ui.text(window, cx, rx + 12.0 * k, ry, rh, &ui.fit(heading, small, true, rw - 20.0 * k), small, true, ink.secondary);
                }
                for (b, i, choice) in &menu.rows {
                    let (rx, ry, rw, rh) = o(b);
                    if *i == menu.at || rect(rx, ry, rw, rh).contains(&mouse) { lenz_gpui::popup::row(window, rx, ry, rw, rh, p.menu_selected(bg)) }
                    ui.icon(window, cx, rx + 12.0 * k, ry, rh, run_icon(choice.kind.icon), 15.0 * k, ink.secondary);
                    ui.text(window, cx, rx + 35.0 * k, ry, rh, &ui.fit(&choice.label(), size, false, rw - 43.0 * k), size, false, ink.strong);
                }
                lenz_gpui::popup::scrollbar(window, mx, my, mw, mh, menu.scroll, p);
            }
        });
    }
}

impl MembersLayout {
    /// Its rows: a tick, the framework's icon, the name, and that it was found or why the compound does not start it.
    fn paint(&self, window: &mut Window, cx: &mut App, ui: &lenz_gpui::ui::Ui, p: &lenz_content::theme::Palette, (x0, y0): (f32, f32), focused: bool) {
        use lenz_gpui::icons as glyphs;
        let (size, small, k) = (ui_size(), ui_scale(12.0), ui_scale(1.0));
        let ink = p.ink(p.bg);
        let mouse = window.mouse_position();
        for (b, i, m) in &self.rows {
            let (x, y, w, h) = bx(b);
            let (x, y) = (x0 + x, y0 + y);
            let hover = rect(x, y, w, h).contains(&mouse);
            if *i == self.at && focused || hover { lenz_gpui::popup::row(window, x, y, w, h, if *i == self.at && focused { p.menu_selected(p.bg) } else { lenz_content::theme::mix(p.bg, p.fg, 0.06) }) }
            let side = 14.0 * k;
            let edge = if m.ticked { p.accent } else { lenz_content::theme::mix(p.bg, p.fg, 0.45) };
            lenz_gpui::ui::outline(window, x + 6.0 * k, y + (h - side) / 2.0, side, side, 3.0, if m.ticked { p.accent } else { p.bg }, edge);
            if m.ticked { ui.icon(window, cx, x + 7.0 * k, y, h, glyphs::CHECK, side - 2.0 * k, p.bg) }
            let (glyph, tint) = match (m.kind, &m.why) {
                (Some(kind), None) => (run_icon(kind.icon), ink.secondary),
                (_, _) => (glyphs::WARNING, p.readable_on(p.error, p.bg)),
            };
            ui.icon(window, cx, x + 28.0 * k, y, h, glyph, 15.0 * k, tint);
            let at = x + 50.0 * k;
            let name = ui.fit(&m.label, size, false, x + w - at - 8.0 * k);
            ui.text(window, cx, at, y, h, &name, size, false, if m.why.is_none() { ink.strong } else { ink.secondary });
            if let Some(note) = m.why.as_deref().or(m.found.then_some("detected")) {
                let after = at + ui.width(&name, size, false) + 8.0 * k;
                ui.text(window, cx, after, y, h, &ui.fit(note, small, false, x + w - after - 8.0 * k), small, false, ink.secondary);
            }
        }
        if self.scroll.total == 0 {
            let (x, y, w, _) = bx(&self.bounds);
            ui.text(window, cx, x0 + x + 10.0 * k, y0 + y, 28.0 * k, &ui.fit("No configurations to start yet: add them with +", size, false, w - 20.0 * k), size, false, ink.secondary);
        }
        let (x, y, w, h) = bx(&self.bounds);
        lenz_gpui::popup::scrollbar(window, x0 + x, y0 + y, w, h, self.scroll, p);
    }
}
