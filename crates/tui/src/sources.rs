//! The Branches and History panels' cells.
use lenz::{history::RefKind, pane_search::PaneSearch, repository_session::{Picker, SourceAction, SourceIcon, SourceRow}, theme::{Palette, blend}};
use lenz_terminal_ui::frame::{current, fit, heading, mark, text};
use ratatui::{buffer::Buffer, layout::Rect, style::{Modifier, Style}};
use unicode_width::UnicodeWidthStr;
use crate::{chrome::{color, style_with}, icons::Icons};

const LANES: [u32; 7] = [0x6A9FD8, 0x629755, 0xCC7832, 0x9876AA, 0xE0C46C, 0x20999D, 0xD25252];

fn glyph(icon: SourceIcon, nerd: bool) -> &'static str {
    match (icon, nerd) {
        (SourceIcon::Open, _) => "▾",
        (SourceIcon::Closed, _) => "▸",
        (SourceIcon::Changes, _) => "±",
        (SourceIcon::Current, false) => "●",
        (SourceIcon::Current, true) => "\u{f00c}",
        (SourceIcon::Branch, false) => "⎇",
        (SourceIcon::Branch, true) => "\u{f126}",
        (SourceIcon::Tag, false) => "◆",
        (SourceIcon::Tag, true) => "\u{f02b}",
        (SourceIcon::Folder, false) => "⧉",
        (SourceIcon::Folder, true) => "\u{f07b}",
        (SourceIcon::PullRequest, false) => " ",
        (SourceIcon::PullRequest, true) => "\u{f407}",
        (SourceIcon::Conflicts, false) => "⚠",
        (SourceIcon::Conflicts, true) => "\u{f071}",
    }
}

/// The Branches panel: its heading, a row for each source with its count at the end, and the panel's edge. `cursor` is
/// the keyboard's row while the panel has it.
#[allow(clippy::too_many_arguments)] // what to draw, then where and how
pub(crate) fn branches(buf: &mut Buffer, area: Rect, rows: &[SourceRow], first: usize, about: &str, cursor: Option<usize>, icons: Icons, p: &Palette) {
    let ground = style_with(p).bg(color(p.sidebar_bg));
    let list = Rect { width: area.width - 1, ..area };
    buf.set_style(area, ground);
    for y in area.y..area.bottom() { for x in area.x..area.right() { if let Some(cell) = buf.cell_mut((x, y)) { cell.set_symbol(" "); } } }
    heading(buf, Rect { height: area.height.min(1), ..list }, "Branches", about, cursor.is_some(), p);
    for ((at, row), y) in rows.iter().enumerate().skip(first).zip(area.y + 1..area.bottom()) {
        let on = row.current || cursor == Some(at);
        let fill = if on { p.selected_bg } else { p.sidebar_bg };
        let style = style_with(p).bg(color(fill));
        let style = if on { current(style) } else { style };
        buf.set_style(Rect::new(list.x, y, list.width, 1), style);
        let (icon, label, count) = row.look();
        let dim = style.fg(color(p.dim));
        let ink = match icon { Some(SourceIcon::Current) => p.status[0], Some(SourceIcon::Conflicts) => row.color, _ => p.dim };
        // a section's marker and Local changes start the row, the sources sit under them
        let x = list.x + if row.quiet() || matches!(row.action, Some(SourceAction::Local | SourceAction::Conflicts)) { 1 } else { 2 };
        if let Some(icon) = icon { text(buf, x, y, list.right(), glyph(icon, icons.nerd()), style.fg(color(p.readable_on(ink, fill)))); }
        let end = list.right().saturating_sub(if count.is_empty() { 1 } else { count.width() as u16 + 2 });
        let label_style = if row.quiet() { dim } else if icon == Some(SourceIcon::Current) { style.add_modifier(Modifier::BOLD) } else { style };
        text(buf, x + 2, y, end, &fit(&label, end.saturating_sub(x + 2)), label_style);
        if !count.is_empty() { text(buf, end + 1, y, list.right(), &count, dim); }
        if cursor == Some(at) { mark(buf, list.x, y, p); }
    }
    for y in area.y..area.bottom() { text(buf, area.right() - 1, y, area.right(), "│", ground.fg(color(p.border))); }
}

/// The History panel as drawn: a restarted log keeps the last one up for a moment.
pub(crate) struct History { pub name: String, pub about: String, pub walked: String, pub rows: Vec<Commit> }

#[derive(Default)]
pub(crate) struct Commit { graph: String, refs: Vec<(String, RefKind)>, subject: String, author: String, sha: String, date: String, on: bool, cursor: bool, uncommitted: bool }

/// One row of the log, `lanes` graph lanes wide at most.
pub(crate) fn commit(picker: &Picker, row: u32, lanes: usize) -> Commit {
    let candidate = picker.pane_search.current();
    let on = candidate.map_or_else(|| picker.selected(row), |c| c == row as usize);
    let cursor = candidate.unwrap_or(picker.second.unwrap_or(picker.anchor) as usize) == row as usize;
    let Some(at) = picker.log_row(row) else {
        let n = picker.sources.local;
        let date = if n == 0 || picker.sources.details_loading { String::new() } else { format!("{n} file{}", if n == 1 { "" } else { "s" }) };
        return Commit { subject: "Uncommitted changes".into(), date, on, cursor, uncommitted: true, ..Default::default() };
    };
    let id = picker.log.id(at);
    let (author, email) = picker.log.author(at);
    let mut subject = picker.log.subject(at).to_string();
    // what matched but is not on the row is said before the subject
    let query = picker.pane_search.query();
    if !query.is_empty() {
        if lenz::pane_search::contains(email, query) { subject = format!("{email} · {subject}"); }
        if lenz::pane_search::contains(&id, query) { subject = format!("{id} · {subject}"); }
    }
    Commit {
        graph: if picker.matches.is_none() { graph_row(&picker.log, at, lanes) } else { String::new() },
        refs: picker.refs.as_ref().map_or_else(Vec::new, |refs| refs.at(&id).iter().map(|r| (r.name.clone(), r.kind)).collect()),
        subject, author: author.into(), sha: id.chars().take(8).collect(), date: picker.log.stamp(at), on, cursor, uncommitted: false,
    }
}

impl History {
    pub(crate) fn draw(&self, buf: &mut Buffer, area: Rect, focused: bool, search: &PaneSearch, icons: Icons, p: &Palette) {
        let ground = style_with(p).bg(color(p.sidebar_bg));
        buf.set_style(area, ground);
        for y in area.y..area.bottom() { for x in area.x..area.right() { if let Some(cell) = buf.cell_mut((x, y)) { cell.set_symbol(" "); } } }
        // which branches are listed, at the heading's end while there is room for it
        let walked = icons.label(crate::icons::Icon::Branch, &self.walked).into_owned();
        let used = (self.name.width() + self.about.width() + 6) as u16;
        let x = heading(buf, Rect { height: area.height.min(1), ..area }, &self.name, &self.about, focused, p);
        if !self.walked.is_empty() && used + walked.width() as u16 + 2 <= area.width && x < area.right() {
            text(buf, area.right() - walked.width() as u16 - 1, area.y, area.right(), &walked, style_with(p).bg(color(p.header_bg)).fg(color(p.dim)));
        }
        // columns leave from the right as the panel narrows
        let [author, sha, date] = [area.width >= 60, area.width >= 76, area.width >= 100];
        let graph = self.rows.iter().map(|r| r.graph.width() as u16).max().unwrap_or(0);
        for (row, y) in self.rows.iter().zip(area.y + 1..area.bottom().saturating_sub(1)) {
            let fill = if row.on { p.selected_bg } else { p.sidebar_bg };
            let style = style_with(p).bg(color(fill));
            let style = if row.on { current(style) } else { style };
            let dim = style.fg(color(p.dim));
            buf.set_style(Rect::new(area.x, y, area.width, 1), style);
            let mut end = area.right().saturating_sub(1);
            let mut cell = |buf: &mut Buffer, shown: bool, w: u16, text: &str, style: Style| {
                if !shown { return; }
                let from = end.saturating_sub(w);
                buf.set_line(from, y, &crate::pane_search::line(fit(text, w), search, style, p), w);
                end = from.saturating_sub(2);
            };
            if row.uncommitted {
                cell(buf, author, row.date.width() as u16, &row.date, dim);
            } else {
                cell(buf, date, 16, &row.date, dim);
                cell(buf, sha, 8, &row.sha, dim);
                cell(buf, author, 14, &row.author, dim);
            }
            for (i, c) in row.graph.chars().enumerate() {
                let lane = LANES.get(i / 2 % LANES.len()).copied().unwrap_or(p.dim);
                text(buf, area.x + 1 + i as u16, y, end, c.encode_utf8(&mut [0; 4]), style.fg(color(p.readable_on(lane, fill))));
            }
            let mut x = area.x + 1 + if graph == 0 { 0 } else { graph + 1 };
            // the labels leave at least half of the row to the subject
            let limit = x + end.saturating_sub(x) / 2;
            for (i, (name, kind)) in row.refs.iter().enumerate() {
                let w = name.width() as u16 + 2;
                let chip = blend(p.fg, p.sidebar_bg, 10);
                if x + w > limit { x = text(buf, x, y, end, &format!("+{}", row.refs.len() - i), dim) + 1; break; }
                let ink = match kind { RefKind::Head => 0xE0C46C, RefKind::Branch => 0x6A9FD8, RefKind::Remote => 0x9876AA, RefKind::Tag => 0x6A8759 };
                buf.set_line(x, y, &crate::pane_search::line(format!(" {name} "), search, style.bg(color(chip)).fg(color(p.readable_on(ink, chip))), p), w);
                x += w + 1;
            }
            let bold = if row.uncommitted || row.on { style.add_modifier(Modifier::BOLD) } else { style };
            let room = end.saturating_sub(x);
            buf.set_line(x, y, &crate::pane_search::line(fit(&row.subject, room), search, bold, p), room);
            if focused && row.cursor { mark(buf, area.x, y, p); }
        }
    }
}

/// Cell topology from the shared history's edges; horizontal joins keep merge parents distinguishable.
fn graph_row(log: &lenz::history::Log, row: u32, lanes: usize) -> String {
    let lanes = lanes.min(log.width() as usize);
    if lanes == 0 {
        return String::new();
    }
    let mut cells = vec![0u8; lanes * 2 - 1];
    let mut arrows = Vec::new();
    for edge in log.edges(row..row + 1) {
        let lane = edge.lane as usize * 2;
        let endpoint = if edge.child == row {
            Some((edge.child_col, 2u8))
        } else if edge.parent == Some(row) {
            Some((edge.parent_col, 1u8))
        } else {
            None
        };
        if let Some((column, vertical)) = endpoint {
            if let Some(cell) = cells.get_mut(lane) {
                *cell |= vertical;
            }
            let column = column as usize * 2;
            let (from, to) = (column.min(lane), column.max(lane));
            for position in from..=to.min(cells.len() - 1) {
                if position > from {
                    cells[position] |= 4;
                }
                if position < to {
                    cells[position] |= 8;
                }
            }
            if edge.stub {
                arrows.push((lane, if vertical == 2 { '↧' } else { '↥' }));
            }
        } else if !edge.stub
            && let Some(cell) = cells.get_mut(lane)
        {
            *cell |= 3;
        }
    }
    let mut cells: Vec<char> = cells
        .into_iter()
        .map(|bits| match bits {
            0 => ' ',
            1..=3 => '│',
            4 | 8 | 12 => '─',
            5 => '┘',
            9 => '└',
            6 => '┐',
            10 => '┌',
            7 => '┤',
            11 => '├',
            13 => '┴',
            14 => '┬',
            _ => '┼',
        })
        .collect();
    for (lane, arrow) in arrows {
        if let Some(cell) = cells.get_mut(lane) {
            *cell = arrow;
        }
    }
    if let Some(cell) = cells.get_mut(log.column(row) as usize * 2) {
        *cell = '●';
    }
    cells.into_iter().collect()
}
