//! The Language Tools page's cells; its keys and clicks are in `crate::tools_page`.
use super::*;
use crate::app::Modal;
use crate::tools_page::{ToolRow, ToolsGeometry};
use code_core::session::first_row;
use code_core::tools::{ToolButton, ToolState};
use lenz_terminal_ui::frame::{self as kit, Button};
use unicode_width::UnicodeWidthStr;

impl App {
    pub(super) fn draw_tools(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, p: &Palette) {
        let Some(Modal { kind: Prompt::Tools { top, line: from }, .. }) = self.modal.as_ref() else { return };
        let (top, from) = (*top, *from);
        let Some(page) = self.session.state().tools() else { return };
        let screen = frame.area();
        // A small terminal is all page.
        let small = screen.width < 50 || screen.height < 14;
        let area = if small { screen } else { centered(screen, (screen.width - 2).min(110), (screen.height - 2).min(30)) };
        geometry.modal = area;
        let mut g = ToolsGeometry { area, ..Default::default() };
        if area.is_empty() { geometry.tools = g; return }
        kit::dialog(frame.buffer_mut(), area, "Language Tools", p);
        let content = inner(area);
        if content.height == 0 || content.width < 4 { geometry.tools = g; return }
        let buf = frame.buffer_mut();
        let ground = p.status_bg;
        let dim = style(p.dim, ground);
        // Whose lists there are; below them the rows, the text about one, and the keys.
        let head = Rect::new(content.x, content.y, content.width, u16::from(content.height > 2));
        let mut x = head.x;
        for (all, label) in [(false, "This project"), (true, "All languages")] {
            let label = kit::fit(label, (head.width / 2).saturating_sub(3));
            let w = (label.width() as u16 + 2).min(head.right().saturating_sub(x));
            if head.height == 0 || w == 0 { break }
            let on = page.all == all;
            kit::text(buf, x, head.y, x + w, &format!(" {label} "), if on { kit::on(p).add_modifier(Modifier::BOLD) } else { dim });
            g.tabs.push((Rect::new(x, head.y, w, 1), all));
            x += w + 1;
        }
        let spaced = !small && content.height > 12;
        let foot = Rect::new(content.x + 1, content.bottom() - 1, content.width.saturating_sub(2), u16::from(content.height > 6));
        let body = Rect::new(content.x, head.bottom() + u16::from(spaced), content.width, 0);
        let body = Rect { height: content.bottom().saturating_sub(body.y + foot.height), ..body };
        let wide = content.width >= 62;
        let row_h = if wide { 1 } else { 2 };
        // Under the rows, or in their place while it has the keys.
        let both = screen.height >= 12 && body.height >= 2 * row_h + 3;
        // A third for the text, and up to half where the rows leave it.
        let left = usize::from(body.height).saturating_sub(page.rows.len() * usize::from(row_h)) as u16;
        let detail_h = if both { left.min(body.height / 2).max(body.height / 3 + 1).max(3) } else if page.reading { body.height } else { 0 };
        let list = Rect { height: body.height - detail_h, ..body };
        g.fits = usize::from(list.height / row_h);
        let total = page.rows.len();
        g.first = first_row(page.at, top, total, g.fits);
        let named = |row: &code_core::tools::Row| match &row.version { Some(version) => format!("{} {version}", row.tool.name), None => row.tool.name.to_owned() };
        let widest = |texts: &mut dyn Iterator<Item = usize>| texts.max().unwrap_or(0) as u16 + 2;
        // Where role, name and state start in a row of one line.
        let role = 1 + widest(&mut page.rows.iter().map(|r| r.heading().width())).min(list.width / 4);
        let name = role + 10;
        let state = name + widest(&mut page.rows.iter().map(|r| named(r).width())).min(list.width * 35 / 100);
        let looks = |on: bool, b: ToolButton| kit::look(if on && b != ToolButton::Cancel { Button::Main } else { Button::Plain }, ground, p);
        for (i, row) in page.rows.iter().enumerate().skip(g.first).take(g.fits) {
            let y = list.y + (i - g.first) as u16 * row_h;
            let cell = Rect::new(list.x, y, list.width, row_h);
            let on = i == page.at;
            let base = if on { kit::on(p) } else { style(p.fg, ground) };
            let bg = if on { p.selected_bg } else { ground };
            let quiet = style(p.dim, bg);
            if on { buf.set_style(cell, base) }
            let (called, mut says) = (named(row), row.says());
            let button = row.button().map(|b| {
                let label = kit::fit(b.label(), (cell.width / 2).saturating_sub(2).max(4));
                let w = label.width() as u16 + 2;
                let at = Rect::new(cell.right().saturating_sub(w + 1).max(cell.x), y, w.min(cell.width), 1);
                kit::text(buf, at.x, y, at.right(), &format!(" {label} "), looks(on, b));
                (at, b)
            });
            let end = button.map_or(cell.right() - 1, |(at, _)| at.x.saturating_sub(1));
            let settled = matches!(row.state, ToolState::Own(_) | ToolState::Chosen(_) | ToolState::Installed | ToolState::Found(_));
            let tint = if row.failed.is_some() { style(p.readable_on(p.error, bg), bg) } else if settled { quiet } else { base };
            let put = |buf: &mut Buffer, x: u16, y: u16, end: u16, text: &str, st: Style| { let x = cell.x + x; kit::text(buf, x, y, end, &kit::fit(text, end.saturating_sub(x)), st); };
            if wide {
                if i == g.first || page.rows.get(i - 1).is_none_or(|before| before.heading() != row.heading()) { put(buf, 1, y, cell.x + role - 1, &row.heading(), base.add_modifier(Modifier::BOLD)) }
                put(buf, role, y, end, row.tool.role.label(), quiet);
                put(buf, name, y, cell.x + state - 1, &called, base);
                put(buf, state, y, end, &says, tint);
            } else {
                says = format!("{says} · {}", row.heading());
                put(buf, 1, y, end, &called, base.add_modifier(Modifier::BOLD));
                put(buf, 1, y + 1, cell.right(), &says, tint);
            }
            if on && !page.reading { for y in cell.y..cell.bottom() { kit::mark(buf, cell.x, y, p) } }
            g.rows.push(ToolRow { area: cell, index: i, button, #[cfg(test)] drawn: (on, called, says) });
        }
        if total == 0 && list.height > 0 {
            let empty = if page.looking { "Looking for tools…" } else { "No language here has a tool that Lenz knows. All languages lists them." };
            for (i, text) in wrap_text(empty, usize::from(list.width.saturating_sub(2).max(1))).iter().take(usize::from(list.height)).enumerate() { line(buf, Rect::new(list.x + 1, list.y + i as u16, list.width.saturating_sub(1), 1), text, dim) }
        }
        lenz_terminal_ui::scroll_thumb(buf, content.right(), list.y, list.height, (total, g.first, g.fits), style(p.fg, ground));
        if detail_h > 0 {
            let rule = Rect::new(body.x, list.bottom(), body.width, u16::from(both));
            if both { kit::section(buf, rule, "", p) }
            g.detail = Rect::new(body.x, list.bottom() + rule.height, body.width, detail_h - rule.height);
            let lines = wrap_text(&page.detail, usize::from(g.detail.width.saturating_sub(2).max(1)));
            (g.lines, g.visible) = (lines.len(), usize::from(g.detail.height).min(lines.len()));
            g.line = from.min(g.lines - g.visible);
            for (i, text) in lines.iter().enumerate().skip(g.line).take(g.visible) {
                let y = g.detail.y + (i - g.line) as u16;
                line(buf, Rect::new(g.detail.x + 1, y, g.detail.width.saturating_sub(1), 1), text, if i == 0 { style(p.fg, ground).add_modifier(Modifier::BOLD) } else { style(p.fg, ground) });
                if page.reading { kit::mark(buf, g.detail.x, y, p) }
            }
            lenz_terminal_ui::scroll_thumb(buf, content.right(), g.detail.y, g.detail.height, (g.lines, g.line, g.visible), style(p.fg, ground));
        }
        if foot.height > 0 {
            let chosen = page.rows.get(page.at);
            let press = chosen.and_then(|row| row.button()).map_or("", |b| b.label());
            let runs = chosen.is_some_and(|row| row.group.provider == "jdtls" || row.button() == Some(ToolButton::Runtime));
            let mut keys = vec![("Esc", if page.reading { "to the list" } else { "close" })];
            if !press.is_empty() { keys.insert(0, ("Enter", press)) }
            keys.extend([("Tab", if page.reading { "list" } else { "read" }), ("A", if page.all { "this project" } else { "all languages" })]);
            if runs { keys.push(("R", "Choose Runtime")) }
            keys.push(("Ctrl+C", "copy"));
            kit::hints(buf, foot, &keys, p);
        }
        let line = g.line;
        geometry.tools = g;
        // What was drawn is where the next key starts from.
        self.tools_scroll(top, line);
    }
}
