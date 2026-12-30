//! Search Everywhere, its Actions (every command) and Recent Files.
use super::*;
use lenz_terminal_ui::frame::{self, fit, text};

impl App {
    /// The places of the core's rows in the order shown: as ranked, except that the whole list of commands stands under
    /// its groups, those that cannot run here last.
    pub(crate) fn navigation_order(&self) -> Vec<usize> {
        let Some(search) = self.session.state().navigation() else { return Vec::new() };
        let mut order: Vec<usize> = (0..search.rows.len()).collect();
        if search.scope == Scope::Actions && search.query.trim().is_empty() {
            let groups = code_core::actions::CommandGroup::nested();
            // A host's own commands first, by their groups.
            order.sort_by_cached_key(|i| search.rows.get(*i).map(|row| {
                let own = row.action().and_then(|id| groups.iter().position(|g| *g == id.group()));
                (row.disabled.is_some(), own, own.is_none().then(|| row.detail.clone()))
            }));
        }
        order
    }

    pub(super) fn draw_navigation(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, p: &Palette) {
        let (status, nerd, order) = (self.session.navigation_status(), self.nerd_icons(), self.navigation_order());
        let Some(search) = self.session.state().navigation() else { return };
        let Some(modal) = &mut self.modal else { return };
        let screen = self.room;
        let area = centered(screen, screen.width.saturating_sub(2).min(90), screen.height.saturating_sub(2).min(28));
        geometry.modal = area;
        geometry.navigation_revision = Some(search.revision);
        // Recent Files and the debugger's lists (Run…, Evaluate…, Threads…) are lists of their own: no tabs.
        let recent = search.scope.standalone();
        let base = frame::dialog(frame.buffer_mut(), area, if recent { search.scope.label() } else { "Search Everywhere" }, p);
        let content = inner(area);
        if content.is_empty() { return; }
        let dim = base.fg(color(p.dim));
        // The tabs, then the field.
        let mut y = content.y;
        if !recent {
            let mut x = content.x + 1;
            for scope in Scope::ALL {
                if content.width < 42 && scope != search.scope { continue; }
                let label = format!(" {} ", scope.label());
                let width = (label.width() as u16).min(content.right().saturating_sub(x));
                if width == 0 { break; }
                let on = scope == search.scope;
                text(frame.buffer_mut(), x, y, x + width, &label, if on { frame::on(p).add_modifier(Modifier::BOLD) } else { dim });
                geometry.navigation_scopes.push((scope, Rect::new(x, y, width, 1)));
                x += width + 1;
            }
            let from = content.right().saturating_sub(14);
            if from > x { frame::hints(frame.buffer_mut(), Rect::new(from, y, 13, 1), &[("Tab", "next list")], p); }
            y += 1;
        }
        if y < content.bottom() {
            let icon = if nerd { Icon::Search.label(true, "").trim_end().to_owned() } else { "›".to_owned() };
            let row = Rect::new(content.x, y, content.width, 1);
            frame::field(frame, row, &icon, search.scope.ask(), (&modal.input, Self::field_cursor(modal)), p);
            y += 1;
        }
        // A rule and the keys below the list, where the list keeps room.
        let left = content.bottom().saturating_sub(y);
        let foot = if left >= 8 { 2 } else { u16::from(left > 1) };
        let list = Rect::new(content.x, y, content.width, left - foot);
        geometry.modal_rows = list;
        let whole = search.scope == Scope::Actions && search.query.trim().is_empty();
        let heading = |row: &code_core::navigation::Row| if row.disabled.is_some() { "Not available here".to_owned() } else { row.detail.clone() };
        // The lines: a heading, or the row at a place in the order.
        let mut lines: Vec<Result<usize, String>> = Vec::with_capacity(order.len());
        for (at, row) in order.iter().enumerate().filter_map(|(at, i)| Some((at, search.rows.get(*i)?))) {
            if whole {
                let name = heading(row);
                let before = at.checked_sub(1).and_then(|at| search.rows.get(*order.get(at)?)).map(heading);
                if before.as_ref() != Some(&name) { lines.push(Err(name)); }
            }
            lines.push(Ok(at));
        }
        let visible = list.height.max(1) as usize;
        modal.at = modal.at.min(order.len().saturating_sub(1));
        if modal.reveal_selection {
            let line = lines.iter().position(|line| *line == Ok(modal.at)).unwrap_or(0);
            // The first row of a group brings its heading.
            let from = if line > 0 && lines.get(line - 1).is_some_and(Result::is_err) { line - 1 } else { line };
            modal.top = modal.top.min(from).max((line + 1).saturating_sub(visible));
            modal.reveal_selection = false;
        }
        modal.top = modal.top.min(lines.len().saturating_sub(visible));
        geometry.modal_content_rows = lines.len();
        let buf = frame.buffer_mut();
        lenz_terminal_ui::scroll_thumb(buf, list.right(), list.y, list.height, (lines.len(), modal.top, visible), base);
        for (shown, y) in lines.iter().skip(modal.top).zip(list.top()..list.bottom()) {
            let line = Rect::new(list.x, y, list.width, 1);
            geometry.modal_items.push(*shown.as_ref().unwrap_or(&usize::MAX));
            let at = match shown { Ok(at) => *at, Err(name) => { frame::section(buf, line, name, p); continue; } };
            let Some(result) = order.get(at).and_then(|i| search.rows.get(*i)) else { continue };
            let selected = at == modal.at;
            let ground = if selected { frame::current(style(p.fg, p.menu_selected(p.status_bg))) } else { base };
            let quiet = ground.fg(color(p.dim));
            fill(buf, line, ground);
            // At the right a command's keys, or why it cannot run; the name keeps two fifths of the row.
            let side = fit(result.disabled.or(result.shortcut.as_deref()).unwrap_or_default(), line.width * 3 / 5);
            let mut end = line.right().saturating_sub(1);
            // A running configuration's row ends in its Stop.
            if result.stops() && end > line.x + 8 {
                let stop = Rect::new(end - 3, y, 3, 1);
                text(buf, stop.x, y, end, " ■ ", ground.fg(color(p.readable_on(p.error, if selected { p.menu_selected(p.status_bg) } else { p.status_bg }))));
                geometry.navigation_stops.push((at, stop));
                end = stop.x;
            }
            let from = end.saturating_sub(side.width() as u16);
            text(buf, from, y, end, &side, quiet);
            let end = if side.is_empty() { end } else { from.saturating_sub(2) };
            let ink = if result.disabled.is_some() { quiet } else { ground };
            let name = if selected { ink.add_modifier(Modifier::BOLD) } else { ink };
            let x = line.x + 2;
            let x = match result.kind {
                Kind::File => {
                    let icon = lenz_content::file_icons::file(&result.label);
                    let after = text(buf, x, y, end, &icon.label(nerd, &result.label), name);
                    if nerd && x < end { buf[(x, y)].set_fg(color(icon.color_on(p, p.status_bg))); }
                    after
                }
                Kind::Symbol => text(buf, x, y, end, &Icon::Book.label(nerd, &result.label), name),
                Kind::Action if let Some(running) = result.running => { let x = text(buf, x, y, end, "● ", quiet.fg(color(p.readable_on(running.color(p), p.status_bg)))); text(buf, x, y, end, &result.label, name) }
                Kind::Action => { let mark = code_core::chrome::toggle_mark(result.on); let x = text(buf, x, y, end, if mark.is_empty() { "  " } else { mark }, name); text(buf, x, y, end, &result.label, name) }
            };
            if !whole && x + 2 < end { text(buf, x + 2, y, end, &fit(&result.detail, end - x - 2), quiet); }
            if selected { frame::mark(buf, line.x, y, p); }
        }
        if search.rows.is_empty() && list.height > 0 {
            text(buf, list.x + 2, list.y, list.right(), if search.pending { "Searching…" } else { "No matching results" }, dim);
        }
        if foot == 0 { return; }
        let row = Rect::new(content.x + 1, content.bottom() - 1, content.width.saturating_sub(2), 1);
        if foot == 2 { frame::section(buf, Rect::new(content.x, row.y - 1, content.width, 1), "", p); }
        // Why the chosen command cannot run, else what was found and what the results leave out, before the keys where both do not fit.
        let why = order.get(modal.at).and_then(|i| search.rows.get(*i)).and_then(|row| row.disabled);
        let said = fit(why.unwrap_or(&status), row.width);
        let from = row.right().saturating_sub(said.width() as u16);
        text(buf, from, row.y, row.right(), &said, dim);
        let run = match search.scope {
            Scope::Actions | Scope::Run | Scope::Dbt => "runs",
            Scope::Debug => "debugs",
            Scope::Evaluate => "evaluates",
            Scope::Watch => "watches",
            Scope::Condition | Scope::Logpoint | Scope::HitCount => "sets",
            Scope::Attach => "attaches",
            Scope::Threads | Scope::Sessions | Scope::Configurations => "chooses",
            Scope::All | Scope::Files | Scope::Symbols | Scope::Recent => "opens",
        };
        frame::hints(buf, Rect { width: from.saturating_sub(row.x + 2), ..row }, &[("Enter", run), ("↑↓", "choose"), ("Esc", "closes")], p);
    }
}
