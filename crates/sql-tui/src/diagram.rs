//! The schema diagram in the terminal: a list in place of the window's canvas. Each table is a row (▸ with its
//! columns hidden, ▾ with them under it), the most referenced ones in their colours; under the selected table stand
//! its relations, → what it references and ← what references it, of which Tab marks one for g to go to. The core
//! holds the selection, the find and which tables show their columns, as for the window. A terminal has no canvas:
//! nothing here zooms, scrolls sideways or moves a table.
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use lenz_content::theme::Palette;
use lenz_terminal_ui::frame::heading;
use ratatui::{buffer::Buffer, layout::Rect, style::Modifier, text::{Line, Span}, widgets::{Paragraph, Widget}};
use sql_core::{Command, Move, TextField, diagram::{Do, hues}};
use unicode_width::UnicodeWidthStr;

use crate::{App, bars::current, clip, count_click, fill, host_command, put, row, style};

/// The diagram's keys for the status bar, where the first and the last two stay as it narrows.
pub(crate) const KEYS: &[(&str, &str)] = &[("Enter", "opens"), ("Space", "columns"), ("c", "all columns"), ("Tab", "relation"), ("g", "goes there"), ("/", "finds"), ("Esc", "closes")];
pub(crate) const FIND_KEYS: &[(&str, &str)] = &[("↑↓", "choose"), ("Enter", "keeps"), ("Esc", "lets go")];
/// The find's cells at the heading's right end.
const FIND: u16 = 24;

/// How the terminal shows the diagram's list.
#[derive(Default)]
pub(crate) struct View {
    /// The first shown line, and the lines the list had room for at the last draw.
    top: usize,
    page: usize,
    /// The selected table the list last followed, and a table to keep on its screen row: the one a click selected.
    seen: Option<usize>,
    pin: Option<(usize, u16)>,
    /// Where the last draw put the tables and the selected one's relations, and the find.
    pub(crate) at: Vec<(Rect, Do)>,
    find_at: Rect,
}

impl App {
    /// The diagram over `area`, while it is in front.
    pub(crate) fn draw_diagram(&mut self, buf: &mut Buffer, area: Rect, p: &Palette) {
        self.diagram.at.clear();
        self.diagram.find_at = Rect::default();
        let Some(d) = self.sql.diagram() else { return self.diagram.seen = None };
        if area.is_empty() { return; }
        let (base, dim, width) = (style(p.fg, p.bg), style(p.dim, p.bg), usize::from(area.width));
        fill(buf, area, base);
        // The heading: what the diagram shows, and the find at its right end.
        let head = row(area, 0);
        let about = if d.note.is_empty() { d.counts() } else { format!("{} · {}", d.counts(), d.note) };
        let find_w = FIND.min(area.width / 2);
        heading(buf, Rect { width: area.width - find_w, ..head }, &d.title, &about, true, p);
        let find = Rect { x: head.right() - find_w, width: find_w, ..head };
        let shown = d.shown();
        if find_w >= 8 {
            fill(buf, find, base);
            put(buf, find, " /", dim);
            let field = Rect { x: find.x + 3, width: find_w - 3, ..find };
            if d.finding && self.sql.text_field(self.editor.session()).is_some_and(|v| v.field == TextField::DiagramFind) {
                self.field_at = field;
            } else if d.find.is_empty() {
                put(buf, field, "finds a table", dim);
            } else {
                let count = format!(" {} of {}", shown.len(), d.tables.len());
                let room = usize::from(field.width).saturating_sub(count.width());
                put(buf, field, &clip(&d.find, room), base);
                put(buf, Rect { x: field.right().saturating_sub(count.width() as u16).max(field.x), ..field }, &count, dim);
            }
            self.diagram.find_at = find;
        }
        // The list: a row for each table, the selected one's relations under it, then the columns it shows.
        let colours = hues(p);
        let mut lines: Vec<(Line, Option<Do>)> = Vec::new();
        let mut chosen = 0..0;
        for &i in &shown {
            let (t, start, relations) = (&d.tables[i], lines.len(), d.relations(i));
            let out = relations.iter().filter(|r| r.2).count();
            let arrow = if t.columns.is_empty() { " " } else if d.collapsed[i] { "▸" } else { "▾" };
            let tone = d.hue[i].map_or(p.fg, |h| colours[usize::from(h) % colours.len()]);
            let mut about = format!("  {} columns", t.columns.len());
            if out > 0 { about += &format!("  → {out}"); }
            if relations.len() > out { about += &format!("  ← {}", relations.len() - out); }
            let name = clip(&t.name, width.saturating_sub(4)).into_owned();
            lines.push((Line::from(vec![Span::styled(format!(" {arrow} "), dim), Span::styled(name, style(tone, p.bg).add_modifier(Modifier::BOLD)), Span::styled(about, dim)]), Some(Do::Select(Some(i)))));
            if d.selected == Some(i) {
                let name_w = relations.iter().map(|r| d.tables[r.1].name.width()).max().unwrap_or(0).min(28);
                for (n, &(link, other, outgoing)) in relations.iter().enumerate() {
                    let text = format!("     {} {:name_w$}  {}", if outgoing { "→" } else { "←" }, clip(&d.tables[other].name, name_w), d.link_text(link));
                    let look = if d.relation == Some(n) { style(p.accent, p.bg).add_modifier(Modifier::BOLD) } else { base };
                    lines.push((Line::styled(clip(&text, width).into_owned(), look), Some(Do::Follow(Some(link)))));
                }
            }
            if !d.collapsed[i] {
                let name_w = t.columns.iter().map(|c| c.0.width()).max().unwrap_or(0).min(28);
                for (name, kind, key, reference) in &t.columns {
                    let mark = if *key { "⚷" } else if *reference { "→" } else { " " };
                    let text = format!("     {mark} {:name_w$}  {kind}", clip(name, name_w));
                    lines.push((Line::styled(clip(&text, width).into_owned(), if *key { base.add_modifier(Modifier::BOLD) } else { dim }), None));
                }
            }
            if d.selected == Some(i) { chosen = start..lines.len(); }
        }
        if shown.is_empty() { lines.push((Line::styled(format!(" No table's name holds “{}”", d.find), dim), None)); }
        // The selected table stays in view when the keys select it, and on its row when a click does.
        let list = Rect { y: area.y + 1, height: area.height - 1, ..area };
        let (room, view) = (usize::from(list.height), &mut self.diagram);
        if let Some((_, y)) = view.pin.take().filter(|(table, _)| d.selected == Some(*table)) {
            view.top = chosen.start.saturating_sub(usize::from(y.saturating_sub(list.y)));
        } else if view.seen != d.selected && !chosen.is_empty() {
            view.top = view.top.max(chosen.end.saturating_sub(room)).min(chosen.start);
        }
        (view.seen, view.page) = (d.selected, room);
        view.top = view.top.min(lines.len().saturating_sub(room));
        let top = view.top;
        let (text, commands): (Vec<Line>, Vec<Option<Do>>) = lines.into_iter().skip(top).take(room).unzip();
        Paragraph::new(text).style(base).render(list, buf);
        if !chosen.is_empty() && chosen.start >= top { current(buf, list, chosen.start - top..chosen.start - top + 1, p); }
        view.at = commands.into_iter().enumerate().filter_map(|(n, what)| Some((Rect { y: list.y + n as u16, height: 1, ..list }, what?))).collect();
    }

    /// The diagram's keys: the find's while it is typed in; else the arrows through the tables (Left hides the
    /// selected one's columns, Right shows them), Tab through its relations, and the letters the window has too.
    pub(crate) fn diagram_key(&mut self, key: KeyEvent) {
        let Some(d) = self.sql.diagram() else { return };
        let (finding, hidden) = (d.finding, d.selected.map(|i| d.collapsed[i]));
        // The command menu and Stop as everywhere; any other of Lenz SQL's keys says what it waits for.
        if let Some(command) = host_command(key).filter(|c| !finding || matches!(c, Command::ShowCommands | Command::Stop)) { return self.command(command); }
        let (ctrl, shift) = (key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT), key.modifiers.contains(KeyModifiers::SHIFT));
        let what = if finding {
            match key.code {
                KeyCode::Enter => Do::EndFind,
                KeyCode::Esc => Do::Back,
                KeyCode::Up => Do::Step(Move::Up),
                KeyCode::Down => Do::Step(Move::Down),
                _ => return if let Some(edit) = lenz_terminal_ui::command(key) { self.command(Command::Edit(edit)) },
            }
        } else {
            match key.code {
                KeyCode::Char('f') if key.modifiers == KeyModifiers::CONTROL => Do::Find,
                _ if ctrl => return,
                KeyCode::Char('/') => Do::Find,
                KeyCode::Esc => Do::Back,
                KeyCode::Up => Do::Step(Move::Up),
                KeyCode::Down => Do::Step(Move::Down),
                KeyCode::Home => Do::Step(Move::First),
                KeyCode::End => Do::Step(Move::Last),
                KeyCode::PageUp | KeyCode::PageDown => {
                    let step = if key.code == KeyCode::PageUp { Move::Up } else { Move::Down };
                    for _ in 0..self.diagram.page.max(1) { self.command(Command::Diagram(Do::Step(step))); }
                    return;
                }
                KeyCode::Left if hidden == Some(false) => Do::Toggle(None),
                KeyCode::Right if hidden == Some(true) => Do::Toggle(None),
                KeyCode::Tab => Do::Relation(!shift),
                KeyCode::BackTab => Do::Relation(false),
                KeyCode::Enter => Do::Open,
                KeyCode::Char(' ') => Do::Toggle(None),
                KeyCode::Char('g') => Do::Follow(None),
                KeyCode::Char('c') => Do::ToggleAll,
                _ => return,
            }
        };
        self.command(Command::Diagram(what));
    }

    /// The pointer on the diagram: a press on a table's arrow shows or hides its columns, elsewhere on its row
    /// selects it, and a second opens it; one on a relation goes to its other end; the wheel scrolls the list.
    pub(crate) fn diagram_mouse(&mut self, mouse: MouseEvent) {
        let Some(d) = self.sql.diagram() else { return };
        let (finding, selected) = (d.finding, d.selected);
        let on = |r: &Rect| mouse.row == r.y && (r.x..r.right()).contains(&mouse.column);
        match mouse.kind {
            // The next draw keeps it within the list.
            MouseEventKind::ScrollDown => self.diagram.top += 3,
            MouseEventKind::ScrollUp => self.diagram.top = self.diagram.top.saturating_sub(3),
            MouseEventKind::Down(MouseButton::Left) => {
                if finding { self.command(Command::Diagram(Do::EndFind)); }
                if on(&self.diagram.find_at) { return self.command(Command::Diagram(Do::Find)); }
                let Some((at, what)) = self.diagram.at.iter().find(|(r, _)| on(r)).cloned() else { return };
                match what {
                    Do::Select(Some(i)) if mouse.column < at.x + 3 => self.command(Command::Diagram(Do::Toggle(Some(i)))),
                    Do::Select(Some(i)) => {
                        let twice = count_click(&mut self.field_clicks, mouse.row) == 2 && selected == Some(i);
                        self.diagram.pin = Some((i, mouse.row));
                        if selected != Some(i) { self.command(Command::Diagram(Do::Select(Some(i)))); }
                        if twice { self.command(Command::Diagram(Do::Open)); }
                    }
                    what => self.command(Command::Diagram(what)),
                }
            }
            _ => {}
        }
    }
}
