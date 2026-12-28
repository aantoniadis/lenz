//! The Run/Debug Configurations dialog's cells; its keys and clicks are in `crate::run_dialog`.
use super::*;
use crate::app::Modal;
use crate::run_dialog::{RunFocus, RunGeometry, Tool};
use code_core::run_config::NAME;
use code_core::session::{DialogButton, DialogCommand, FieldInput, first_row, menu_rows};
use lenz_content::field_edit::Cursor;
use unicode_width::UnicodeWidthStr;

impl App {
    pub(super) fn draw_run_dialog(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, p: &Palette) {
        let Some(Modal { kind: Prompt::RunDialog { focus, adding, member, top }, editors, .. }) = self.modal.as_ref() else { return };
        let (focus, adding, member, top, cursor) = (*focus, *adding, *member, *top, editors[0]);
        let Some(d) = self.session.state().run_dialog() else { return };
        let screen = frame.area();
        let area = centered(screen, screen.width.saturating_sub(2).min(120), screen.height.saturating_sub(2).min(34));
        geometry.modal = area;
        let mut g = RunGeometry::default();
        if area.is_empty() { geometry.run_dialog = g; return }
        lenz_terminal_ui::frame::dialog(frame.buffer_mut(), area, "Run/Debug Configurations", p);
        let content = inner(area);
        if content.height < 3 || content.width < 8 { geometry.run_dialog = g; return }
        use lenz_terminal_ui::frame::{self as kit, Button};
        let ground = p.status_bg;
        let dim = style(p.dim, ground);
        // Footer: the dialog's buttons at the right with their keys, as the app's other dialogs; Import and the file at
        // the left where they fit.
        let footer = Rect::new(content.x + 1, content.bottom() - 1, content.width.saturating_sub(2), 1);
        let usable = |b: DialogButton| d.disabled(b).is_none() || b == DialogButton::Apply && d.changed();
        let spec: Vec<(&str, &str, Button)> = DialogButton::ALL.iter().map(|b| {
            let key = match b { DialogButton::Run => "Alt+R", DialogButton::Debug => "Alt+D", DialogButton::Apply => "Alt+A", DialogButton::Ok => "Enter", DialogButton::Cancel => "Esc" };
            let kind = if !usable(*b) { Button::Off } else if *b == DialogButton::Ok { Button::Main } else { Button::Plain };
            (b.label(), key, kind)
        }).collect();
        let cells = kit::buttons(frame.buffer_mut(), footer, &spec, p);
        let left_of = cells.iter().filter(|c| c.width > 0).map(|c| c.x).min().unwrap_or(footer.right());
        g.buttons.extend(cells.into_iter().zip(DialogButton::ALL).filter(|(c, _)| c.width > 0));
        let buf = frame.buffer_mut();
        let mut lx = footer.x;
        for (label, key, tool) in [("Import from RubyMine", "Alt+I", Tool::Import), ("Open run.toml", "Alt+O", Tool::File)] {
            if tool == Tool::Import && !d.offers_import() { continue }
            let w = (label.width() + 2 + if content.width >= 100 { key.width() + 1 } else { 0 }) as u16;
            if lx + w + 2 > left_of { break }
            let end = kit::text(buf, lx, footer.y, footer.right(), &format!(" {label} "), kit::look(Button::Plain, ground, p));
            if content.width >= 100 { kit::text(buf, end + 1, footer.y, footer.right(), key, dim); }
            g.tools.push((Rect::new(lx, footer.y, w, 1), tool));
            lx += w + 2;
        }
        // A rule over the footer; above it what the configuration runs, and the dialog's notice or error. A low terminal has
        // a line for the notice alone, so that a field shows.
        let low = content.height < 9;
        if !low { kit::section(buf, Rect::new(content.x, footer.y - 1, content.width, 1), "", p); }
        let body = Rect::new(content.x, content.y, content.width, content.height.saturating_sub(if low { 2 } else { 5 }));
        let status_y = content.bottom().saturating_sub(if low { 2 } else { 3 });
        let status = d.error.clone().map(|e| (e, true)).or_else(|| d.notice.clone().map(|n| (n, false)))
            // The reason of the field with the keys, else of the first that has one, by its name.
            .or_else(|| d.fields().into_iter().filter_map(|f| Some((focus != RunFocus::of(&f), f.label, f.error?))).min_by_key(|(other, ..)| *other)
                .map(|(other, label, why)| (if other { format!("{label}: {why}") } else { why.to_owned() }, true)));
        if let Some((text, error)) = status {
            line(buf, Rect::new(content.x + 1, status_y, content.width.saturating_sub(2), 1), &text, style(if error { p.readable_on(p.error, ground) } else { p.dim }, ground));
        }
        // The tree beside the fields; stacked above them when narrow.
        let narrow = content.width < 64;
        let (tree_area, fields_area) = if narrow {
            let th = (body.height / 3).max(2).min(body.height);
            (Rect::new(body.x, body.y, body.width, th), Rect::new(body.x, body.y + th, body.width, body.height - th))
        } else {
            let tw = (body.width * 3 / 10).clamp(22, 34).min(body.width);
            (Rect::new(body.x, body.y, tw, body.height), Rect::new(body.x + tw + 2, body.y, body.width.saturating_sub(tw + 3), body.height))
        };
        if !narrow {
            for y in body.y..body.bottom() { line(buf, Rect::new(tree_area.right(), y, 1, 1), "│", style(p.border, ground)); }
        }
        // Tools as buttons, then the tree: kinds as sections, the chosen one marked where the keys are.
        let mut tx = tree_area.x + 1;
        for (label, tool) in [("+ Add", Tool::Add), ("Remove", Tool::Remove), ("Copy", Tool::Copy)] {
            let w = label.width() as u16 + 2;
            if tx + w > tree_area.right() || tree_area.height == 0 { break }
            let on = match tool { Tool::Remove => d.selected().is_some(), Tool::Copy => d.kind().is_some(), Tool::Add | Tool::Import | Tool::File => true };
            kit::text(buf, tx, tree_area.y, tree_area.right(), &format!(" {label} "), kit::look(if on { Button::Plain } else { Button::Off }, ground, p));
            g.tools.push((Rect::new(tx, tree_area.y, w, 1), tool));
            tx += w + 1;
        }
        let list = Rect::new(tree_area.x, tree_area.y.saturating_add(2), tree_area.width, tree_area.height.saturating_sub(2));
        let rows = d.tree();
        let in_use = |r: &code_core::session::TreeRow| r.entry.is_some() && r.entry == d.selected() || r.tool.is_some() && r.tool == d.tool();
        let at = rows.iter().position(in_use).unwrap_or(0);
        let first = at.saturating_sub((list.height as usize).saturating_sub(1));
        for (i, r) in rows.iter().enumerate().skip(first).take(list.height as usize) {
            let y = list.y + (i - first) as u16;
            let rr = Rect::new(list.x, y, list.width, 1);
            if r.depth == 0 {
                kit::section(buf, rr, &r.label, p);
            } else {
                let selected = in_use(r);
                let base = if selected { kit::on(p) } else { style(if r.found { p.dim } else { p.fg }, ground) };
                if selected { buf.set_style(rr, base); }
                let from = rr.x + if r.tool.is_some() { 2 + 2 * r.depth } else { 2 };
                if let (Some(tool), Some(open)) = (r.tool, r.open) {
                    kit::text(buf, rr.x + 2, y, rr.right(), if open { "▾" } else { "▸" }, base);
                    g.chevrons.push((Rect::new(rr.x + 1, y, 3.min(rr.width.saturating_sub(1)), 1), tool, open));
                }
                // The mark of a change stays in view behind a long name.
                let label = kit::fit(&r.label, rr.right().saturating_sub(from + 2 * u16::from(r.changed)));
                let mut x = kit::text(buf, from, y, rr.right(), &label, if selected { base.add_modifier(Modifier::BOLD) } else { base });
                if r.changed { x = kit::text(buf, x, y, rr.right(), " •", base); }
                if r.found { kit::text(buf, x + 1, y, rr.right(), "detected", style(p.dim, if selected { p.selected_bg } else { ground })); }
                if selected && focus == RunFocus::Tree { kit::mark(buf, rr.x, y, p); }
            }
            g.tree.push((rr, r.entry.map(DialogCommand::Select).or(r.tool.map(DialogCommand::SelectTool))));
        }
        // Below the tools, which every project has.
        let below = list.y as usize + rows.len() + usize::from(!rows.is_empty());
        if rows.iter().all(|r| r.entry.is_none()) && below < list.bottom() as usize { line(buf, Rect::new(list.x + 1, below as u16, list.width.saturating_sub(1), 1), "No configurations yet: Insert adds one", dim); }
        if let Some((title, _)) = d.tool_heading() && fields_area.height > 0 {
            line(frame.buffer_mut(), Rect::new(fields_area.x, fields_area.y, fields_area.width, 1), &title, style(p.fg, ground).add_modifier(Modifier::BOLD));
        }
        // The fields: a heading, then one row each (the label dim, the value in a field), the focused one in view.
        if let Some(kind) = d.kind() && fields_area.height > 0 {
            line(frame.buffer_mut(), Rect::new(fields_area.x, fields_area.y, fields_area.width, 1), &format!("{} configuration", kind.label), style(p.fg, ground).add_modifier(Modifier::BOLD));
        }
        // An entry Lenz cannot use has no fields: its name, why, and the way to the file.
        if let Some(why) = d.broken() && fields_area.height > 0 {
            let buf = frame.buffer_mut();
            line(buf, Rect::new(fields_area.x, fields_area.y, fields_area.width, 1), d.value(NAME.key), style(p.fg, ground).add_modifier(Modifier::BOLD));
            let mut y = fields_area.y + 2;
            for (_, text) in wrap_rows(why, fields_area.width.max(1) as usize) {
                if y >= fields_area.bottom() { break }
                line(buf, Rect::new(fields_area.x, y, fields_area.width, 1), text, style(p.readable_on(p.error, ground), ground));
                y += 1;
            }
            y += 1;
            if y < fields_area.bottom() {
                let end = kit::text(buf, fields_area.x, y, fields_area.right(), " Open run.toml ", kit::look(Button::Plain, ground, p));
                g.tools.push((Rect::new(fields_area.x, y, end.saturating_sub(fields_area.x), 1), Tool::File));
            }
        }
        // A row stays free under the heading, where there are enough of them.
        let above = if fields_area.height < 4 { 1 } else { 2 };
        let rows_area = Rect::new(fields_area.x, fields_area.y.saturating_add(above), fields_area.width, fields_area.height.saturating_sub(above));
        let fields = d.fields();
        let label_w = (fields.iter().map(|f| f.label.chars().count()).max().unwrap_or(0) as u16 + 2).min(rows_area.width / 2);
        let focused = fields.iter().position(|f| focus == RunFocus::of(f)).unwrap_or(0);
        // What to know about a field stands on rows of its own, below it.
        let note_w = usize::from(rows_area.width.saturating_sub(label_w + 3)).max(1);
        let notes: Vec<Vec<&str>> = fields.iter().map(|f| f.note.iter().flat_map(|n| wrap_rows(n, note_w)).map(|(_, text)| text).collect()).collect();
        // Those above the one in use give way to it, and its own note does.
        let mut first = 0;
        while first < focused && focused - first + 1 + notes.iter().take(focused).skip(first).map(Vec::len).sum::<usize>() > usize::from(rows_area.height) { first += 1 }
        let mut next = rows_area.y;
        for (f, notes) in fields.iter().zip(&notes).skip(first) {
            if next >= rows_area.bottom() { break }
            let y = next;
            next += 1 + notes.len() as u16;
            let is_focused = focus == RunFocus::of(f);
            let label_st = style(if f.error.is_some() { p.readable_on(p.error, ground) } else if is_focused { p.fg } else { p.dim }, ground);
            line(frame.buffer_mut(), Rect::new(rows_area.x, y, label_w, 1), f.label, label_st);
            // A compound's list, down to the form's end: a tick, the name, and that it was found or why it does not start.
            if f.input == FieldInput::Members {
                let area = Rect::new(rows_area.x + label_w, y, rows_area.width.saturating_sub(label_w), rows_area.bottom() - y);
                let buf = frame.buffer_mut();
                buf.set_style(area, style(p.fg, p.bg));
                let rows = d.members();
                let (fits, at) = (area.height as usize, member.min(rows.len().saturating_sub(1)));
                let first = first_row(at, top, rows.len(), fits);
                for ((i, m), y) in rows.iter().enumerate().skip(first).zip(area.y..area.bottom()) {
                    let row = Rect::new(area.x, y, area.width, 1);
                    let on = is_focused && i == at;
                    let st = if on { kit::on(p) } else { style(if m.why.is_some() { p.dim } else { p.fg }, p.bg) };
                    buf.set_style(row, st);
                    let x = kit::text(buf, row.x + 1, y, row.right(), &format!("[{}] {}", if m.ticked { 'x' } else { ' ' }, m.label), st);
                    if let Some(note) = m.why.as_deref().or(m.found.then_some("detected")) { kit::text(buf, x + 1, y, row.right(), note, if on { st } else { style(p.dim, p.bg) }); }
                    if on { kit::mark(buf, row.x, y, p); }
                    g.members.push((row, i));
                }
                if rows.is_empty() { kit::text(buf, area.x + 1, y, area.right(), "No configurations to start yet: Insert adds one", style(p.dim, p.bg)); }
                (g.first, g.total, g.fits) = (first, rows.len(), fits);
                break;
            }
            let choice = !matches!(f.input, FieldInput::Text);
            let fw = rows_area.width.saturating_sub(label_w);
            let field = Rect::new(rows_area.x + label_w, y, fw.saturating_sub(if choice { 2 } else { 0 }), 1);
            let input = style(p.fg, p.bg);
            frame.buffer_mut().set_style(Rect::new(field.x, y, fw, 1), input);
            let text_area = Rect::new(field.x + 1, y, field.width.saturating_sub(1), 1);
            if f.input == FieldInput::Listed {
                line(frame.buffer_mut(), text_area, &f.value, input);
            } else if f.value.is_empty() && !is_focused {
                line(frame.buffer_mut(), text_area, &f.placeholder, style(p.dim, p.bg));
            } else {
                let cursor = if is_focused { cursor.unwrap_or_else(|| Cursor::at(None, false, &f.value)) } else { Cursor::at(Some(0), false, &f.value) };
                lenz_terminal_ui::paint(frame, lenz_terminal_ui::Field { text: &f.value, cursor, area: text_area, active: is_focused }, input, input.bg(lenz_terminal_ui::frame::color(p.sel_bg)));
            }
            if is_focused { kit::mark(frame.buffer_mut(), field.x, y, p); }
            let choice_rect = choice.then(|| Rect::new(field.right(), y, 2, 1));
            // ▾ opens a choice's list, … the project's folders.
            if let Some(c) = choice_rect { line(frame.buffer_mut(), c, if matches!(f.input, FieldInput::Folder) { " …" } else { " ▾" }, style(p.fg, p.bg)) }
            g.fields.push((field, f.id, choice_rect));
            for (text, y) in notes.iter().zip(y + 1..rows_area.bottom()) { line(frame.buffer_mut(), Rect::new(text_area.x, y, text_area.width, 1), text, dim); }
        }
        // What it runs, under the fields: a dim label, then the command.
        if let Some(cmd) = d.command_line() && !low {
            let y = status_y.saturating_sub(1);
            let row = Rect::new(fields_area.x, y, fields_area.width, 1);
            let x = kit::text(frame.buffer_mut(), row.x, y, row.right(), "Command", dim);
            kit::text(frame.buffer_mut(), (row.x + label_w).max(x + 1), y, row.right(), &cmd, style(p.fg, ground));
        }
        // A field's open list, under it (over it near the bottom): a filter row, then ten rows at most.
        if let Some(pk) = d.picker.as_ref() && let Some(&(field, _, choice)) = g.fields.iter().find(|(_, id, _)| *id == pk.field) {
            let buf = frame.buffer_mut();
            let shown = pk.shown();
            let versions = fields.iter().any(|f| f.id == pk.field && f.input == FieldInput::Listed);
            let visible = shown.len().clamp(1, 10) as u16 + u16::from(pk.waiting && !shown.is_empty());
            let w = (field.width + choice.map_or(0, |c| c.width)).max(24).min(content.right().saturating_sub(field.x));
            let h = visible + 3;
            let below = field.y + 1;
            let y = if below + h <= content.bottom() { below } else { field.y.saturating_sub(h).max(content.y) };
            let outer = Rect::new(field.x, y, w, h.min(content.bottom().saturating_sub(y)));
            kit::popup(buf, outer, "", p);
            let body = inner(outer);
            if body.height > 0 {
                let row = Rect::new(body.x, body.y, body.width, 1);
                let hint = if fields.iter().any(|f| f.id == pk.field && matches!(f.input, FieldInput::Folder)) { "Type to filter the folders" } else { "Type to filter" };
                let x = kit::text(buf, row.x, row.y, row.right(), "⌕ ", style(p.dim, ground));
                if pk.filter.is_empty() { kit::text(buf, x, row.y, row.right(), hint, style(p.dim, ground)); } else { kit::text(buf, x, row.y, row.right(), &pk.filter, style(p.fg, ground).add_modifier(Modifier::BOLD)); }
                let fits = (body.height - 1).saturating_sub(u16::from(pk.waiting)) as usize;
                let first = first_row(pk.at, top, shown.len(), fits);
                (g.first, g.total, g.fits) = (first, shown.len(), fits);
                for (i, o) in shown.iter().enumerate().skip(first).take(fits) {
                    let r = Rect::new(body.x, body.y + 1 + (i - first) as u16, body.width, 1);
                    let st = if i == pk.at { kit::on(p) } else { style(if o.value.is_empty() && !versions { p.dim } else { p.fg }, ground) };
                    buf.set_style(r, st);
                    let x = kit::text(buf, r.x + 1 + 2 * o.depth, r.y, r.right(), &o.label, st);
                    // Where a version comes from, at the right.
                    let room = r.right().saturating_sub(x + 3);
                    if !o.note.is_empty() && room > 0 {
                        let note = kit::fit(&o.note, room);
                        kit::text(buf, r.right() - 1 - note.width() as u16, r.y, r.right(), &note, if i == pk.at { st } else { style(p.dim, ground) });
                    }
                    g.picker_rows.push((r, i));
                }
                if pk.waiting { kit::text(buf, body.x + 1, body.bottom() - 1, body.right(), "Looking for installed versions…", dim); } else if shown.is_empty() { kit::text(buf, body.x + 1, body.y + 1, body.right(), "Nothing holds that", style(p.dim, ground)); }
            }
            g.picker = Some(outer);
        }
        // The menu of +: a menu over the tree, as the app's others, its choices under their groups' dim headings.
        if let Some(at) = adding {
            let buf = frame.buffer_mut();
            let choices = d.choices();
            let w = choices.iter().map(|c| c.label().width()).max().unwrap_or(0) as u16 + 7;
            // Below the dialog too: every language adds to it.
            let room = screen.bottom().saturating_sub(tree_area.y.saturating_add(1));
            let fits = room.saturating_sub(2) as usize;
            let (rows, first) = menu_rows(&choices, at, top, fits);
            (g.first, g.total, g.fits) = (first, rows.len(), fits);
            let outer = Rect::new(tree_area.x, tree_area.y.saturating_add(1), w.min(content.width), (rows.len() as u16 + 2).min(room));
            kit::popup(buf, outer, "", p);
            let menu = inner(outer);
            for (y, row) in (menu.y..menu.bottom()).zip(rows.into_iter().skip(first)) {
                let r = Rect::new(menu.x, y, menu.width, 1);
                match row {
                    Err(heading) => { kit::text(buf, r.x + 1, y, r.right(), heading, dim); }
                    Ok(i) => {
                        let st = if i == at { kit::on(p) } else { style(p.fg, ground) };
                        buf.set_style(r, st);
                        kit::text(buf, r.x + 3, y, r.right(), &choices[i].label(), st);
                        g.kinds.push((r, i, choices[i].clone()));
                    }
                }
            }
            g.menu = outer;
        }
        geometry.run_dialog = g;
    }
}
