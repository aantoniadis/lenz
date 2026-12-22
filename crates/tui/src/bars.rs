//! The comparison's heading row and the window's status bar.
use ratatui::{buffer::Buffer, layout::Rect, style::{Modifier, Style}, widgets::Clear};
use lenz::{catalog::{Action, Availability, RepoAction}, commands::Command, layout::LayoutCommand, theme::Palette, view::Side};
use lenz_terminal_ui::frame::{fit, heading, keys, switches, text};
use unicode_width::UnicodeWidthStr;
use crate::{app::{App, HEAD, Prompt}, chrome::{color, style_with}};

fn header(p: &Palette) -> Style { style_with(p).bg(color(p.header_bg)) }

/// Back and forth arrows ending at `end`, what they walk between them. Each is a cell to click, dimmed where it can do
/// nothing. The column they start at.
fn arrows(app: &mut App, buf: &mut Buffer, end: u16, y: u16, steps: [(&str, Command); 2], between: &str) -> u16 {
    let p = app.palette.clone();
    let start = end.saturating_sub(between.width() as u16 + 4);
    let [back, on] = steps;
    for ((sign, command), x) in [(back, start), (on, end.saturating_sub(2))] {
        let action = Action::Comparison(command);
        let ink = if Availability::disabled(app, action).is_none() { p.fg } else { p.border };
        let cell = Rect::new(x, y, 2, 1);
        text(buf, x, y, end, &if x == start { format!("{sign} ") } else { format!(" {sign}") }, header(&p).fg(color(ink)));
        app.panel_switch.push((cell, action));
    }
    text(buf, start + 2, y, end, between, header(&p));
    start
}

/// The Files heading's arrows, at its right end.
pub(crate) fn files_arrows(app: &mut App, buf: &mut Buffer) {
    let area = app.navigator.area;
    if area.width < 18 || app.navigator.search.active() || app.session.comparisons().len() < 2 { return; }
    arrows(app, buf, area.right() - 2, area.y, [("‹", Command::PreviousFile), ("›", Command::NextFile)], "");
}

/// Each pane's file and version, the way through the changes at the end of the left one, and the Markdown or image modes
/// at the end of the right one.
pub(crate) fn headings(app: &mut App, buf: &mut Buffer, panes: &[(Side, Rect)], focused: bool) {
    let p = app.palette.clone();
    let area = app.diff_area;
    let row = Rect::new(area.x, area.y, area.width, 1);
    buf.set_style(row, header(&p));
    let Some(comparison) = app.session.comparisons().get(app.session.current()) else {
        heading(buf, row, if app.session.loading() { "Loading…" } else { "Nothing to compare" }, "", focused, &p);
        return;
    };
    let badge = lenz::navigator::badge(&comparison.status);
    let missing = [badge == "A", badge == "D"];
    let (left, right) = app.session.labels();
    let names = [left.to_string(), right.to_string()];
    let encodings = [Side::Left, Side::Right].map(|s| app.session.document().and_then(|d| d.encoding(s)).map(|e| e.to_string()));
    let versions = lenz::selection_title::sides(app.session.spec(), app.repository.as_ref().and_then(|r| r.core.picker.refs.as_ref()));
    // one column that holds both sides names both versions
    let both = panes.len() == 1 && (app.unified() || app.markdown_inline());
    let mut modes = mode_switch(app, buf, row);
    if let [_, (_, right)] = panes { text(buf, right.x - 1, row.y, right.x, "│", header(&p).fg(color(p.border))); }
    for (i, &(side, pane)) in panes.iter().enumerate() {
        let last = i + 1 == panes.len();
        let mut end = if last { modes.min(pane.right()) } else { pane.right() }.saturating_sub(1);
        if i == 0 { end = walk(app, buf, pane, end); }
        if last { modes = end; }
        let at = side as usize;
        let [Some(name), other] = [names.get(at), names.get(1 - at)] else { continue };
        let (dir, file) = name.rsplit_once('/').unwrap_or(("", name));
        let renamed = both && names[0] != names[1] && !missing.contains(&true);
        let file = match other { Some(other) if renamed => format!("{} → {file}", other.rsplit('/').next().unwrap_or(other)), _ => file.to_string() };
        let absent = !both && missing[at];
        let chip = versions.as_ref().map(|v| if both { format!(" {} → {} ", v[0], v[1]) } else { format!(" {} ", v[at]) });
        let mut x = heading(buf, Rect::new(pane.x, pane.y - HEAD, end.saturating_sub(pane.x), 1), &file, "", focused && (both || side == app.focus), &p);
        // the version outranks the folder, which Files shows too
        let chip_w = chip.as_ref().map_or(0, |c| c.width() as u16 + 2);
        let about = if absent && at == 0 { "not there yet" } else if absent { "deleted" } else { dir };
        let dim = header(&p).fg(color(p.dim));
        if !about.is_empty() && x + 2 + about.width() as u16 + chip_w <= end { x = text(buf, x + 2, row.y, end, about, dim); }
        if let Some(chip) = chip && x + chip_w <= end { x = text(buf, x + 2, row.y, end, &chip, dim.bg(color(lenz::theme::blend(p.fg, p.header_bg, 10)))); }
        if let Some(Some(e)) = encodings.get(at) && x + 2 + e.width() as u16 <= end { text(buf, x + 2, row.y, end, e, dim); }
    }
}

/// `‹ 1/3 ›` through the files while their list is hidden, then `↑ 1 of 7 ↓` through the changes. The column before them.
fn walk(app: &mut App, buf: &mut Buffer, pane: Rect, mut end: u16) -> u16 {
    let y = pane.y - HEAD;
    let shown = app.visual.image().is_none() && !app.session.loading() && app.session.document().is_some_and(|d| d.placeholder_kind().is_none());
    let count = app.session.view().change_count();
    if shown && count > 0 && pane.width >= 30 {
        // one width for every state, so that nothing moves while scrolling
        let digits = count.to_string().len();
        let at = app.session.view().current_change().map_or("–".into(), |i| (i + 1).to_string());
        end = arrows(app, buf, end, y, [("↑", Command::PreviousChange), ("↓", Command::NextChange)], &format!("{at:>digits$} of {count}")).saturating_sub(2);
    } else if shown && count == 0 && pane.width >= 40 {
        let x = end.saturating_sub(10);
        text(buf, x, y, end, "No changes", header(&app.palette).fg(color(app.palette.dim)));
        end = x.saturating_sub(2);
    }
    let files = app.session.comparisons().len();
    if files > 1 && !app.navigator.shown() && pane.width >= 50 {
        let digits = files.to_string().len();
        let between = format!("{:>digits$}/{files}", app.session.current() + 1);
        end = arrows(app, buf, end, y, [("‹", Command::PreviousFile), ("›", Command::NextFile)], &between).saturating_sub(2);
    }
    end
}

/// Source | Inline | Side by side, or the image modes, at the heading's right end. Clicks run them. The column they
/// start at.
fn mode_switch(app: &mut App, buf: &mut Buffer, row: Rect) -> u16 {
    let p = app.palette.clone();
    let entries = lenz::catalog::header_switch(&app.scope());
    let total = entries.iter().map(|e| e.label.width() as u16 + 2).sum::<u16>();
    // too narrow: the command list still has them
    if entries.is_empty() || total + 12 > row.width { return row.right(); }
    let start = row.right() - total;
    let mut x = start;
    for entry in entries {
        let cell = Rect::new(x, row.y, entry.label.width() as u16 + 2, 1);
        let style = if entry.current { lenz_terminal_ui::frame::on(&p) } else { header(&p).fg(color(p.dim)) };
        x = text(buf, x, row.y, row.right(), &format!(" {} ", entry.label), style);
        app.header_switch.push((cell, entry.action));
    }
    start
}

/// The full-width bottom row: the panel switches, what there is to say (else how many changes of each kind), and the
/// keys. Find and Go to line are typed here.
pub(crate) fn status(app: &mut App, frame: &mut ratatui::Frame) {
    let p = app.palette.clone();
    let whole = app.popup_area;
    let bar = Rect::new(whole.x, whole.bottom().saturating_sub(1), whole.width, whole.height.min(1));
    app.status_row = bar;
    app.palette_hint = Rect::default();
    if bar.width == 0 || bar.height == 0 { return; }
    frame.buffer_mut().set_style(bar, header(&p));
    let core = app.repository.as_ref().map(|r| &r.core);
    let panels = app.layout.panels(core);
    let mut cells = vec![("Files", app.navigator.shown(), Action::Layout(LayoutCommand::ToggleFiles))];
    if core.is_some() {
        cells.extend([("Branches", panels.branches, Action::Layout(LayoutCommand::ToggleBranches)), ("History", panels.history, Action::Layout(LayoutCommand::ToggleHistory))]);
    }
    if app.layout.focused(core) && let Some(r) = core.filter(|r| r.message_panel().is_some()) {
        cells.push((lenz::catalog::COMMIT_PANEL_LABEL, !r.message_collapsed(), Action::Repository(RepoAction::ToggleMessage)));
    }
    let drawn = switches(frame.buffer_mut(), bar, cells.iter().map(|&(name, shown, action)| (name, shown, Availability::disabled(app, action).is_none())), &p);
    let from = drawn.last().map_or(bar.x, |c| c.right());
    app.panel_switch.extend(drawn.into_iter().zip(cells.iter().map(|c| c.2)));
    if let Some(kind @ (Prompt::Search | Prompt::Line)) = app.prompt { return prompt(app, frame, bar, from, kind); }

    let lists = app.navigator.focused || app.repository.as_ref().is_some_and(|r| r.core.picker.shown && r.core.picker.focus == lenz::repository_session::Pane::Log);
    let quit = if app.views.is_some() { ("Ctrl-Q", "close view") } else if lists { ("Ctrl-Q", "quit") } else { ("q", "quit") };
    let mut hints = if lists { vec![("Type", "to find"), ("↑↓", "choose"), ("Enter", "open"), ("Esc", "cancel"), quit, ("F10", "commands")] }
        else { vec![("n/p", "change"), ("[ ]", "file"), ("/", "find"), ("Alt-Shift-←→", "apply"), quit, ("F10", "commands"), ("?", "help")] };
    if let Some(view) = &app.views { hints.insert(0, ("F8", view)); }
    let said = crate::render::status_text(app);
    let quiet = said.is_empty();
    let said = if quiet && !app.pr_details_shown() && app.session.folders.summary().is_none() { app.session.view().change_kinds().join("  ") } else { said };
    app.palette_hint = message(frame.buffer_mut(), bar, from + 2, &said, quiet, hints, &p);
}

/// The status bar's text at `from` (`quiet`: dimmed, and the first thing to go) and the keys at its end. Where
/// "F10 commands" is.
pub(crate) fn message(buf: &mut Buffer, bar: Rect, from: u16, said: &str, quiet: bool, mut hints: Vec<(&str, &str)>, p: &Palette) -> Rect {
    let room = bar.right().saturating_sub(from);
    // a message comes before the keys; one that is cut says where the rest is
    let menu = 14;
    let cut = !quiet && said.width() as u16 + menu > room;
    if cut { hints = vec![("F2", "details"), ("F10", "commands")]; }
    let limit = if cut { room.saturating_sub(if room >= 60 { 28 } else { 13 }) } else { room };
    let mut x = from;
    if !said.is_empty() && (!quiet || said.width() as u16 + menu <= room) {
        x = text(buf, from, bar.y, bar.right(), &fit(said, limit), header(p).fg(color(if quiet { p.dim } else { p.readable_on(p.accent, p.header_bg) })));
    }
    let drawn = keys(buf, Rect::new(x + 1, bar.y, bar.right().saturating_sub(x + 1), 1), &hints, p);
    hints.iter().zip(drawn).find(|(k, _)| k.0 == "F10").map(|(_, cell)| cell).unwrap_or_default()
}

fn prompt(app: &App, frame: &mut ratatui::Frame, bar: Rect, from: u16, kind: Prompt) {
    let label = match kind { Prompt::Search => format!("Find{}", crate::render::option_marks(app.session.find_options())), _ => "Go to line".into() };
    let found = if kind == Prompt::Search { app.session.find().map_or_else(String::new, |f| f.counter()) } else { String::new() };
    let hints: &[(&str, &str)] = if kind == Prompt::Search { &[("Enter", "done"), ("Esc", "clear")] } else { &[("Enter", "go"), ("Esc", "close")] };
    typed(frame, bar, from, &label, (&app.input, app.field_inputs.cursor(kind as u64, 0).unwrap_or_default()), &found, hints, &app.palette);
}

/// A field typed in the status bar after `from`: its name, the text with its cursor, the two keys that end it, a count.
#[allow(clippy::too_many_arguments)] // where, what, then the colours
pub(crate) fn typed(frame: &mut ratatui::Frame, bar: Rect, from: u16, label: &str, (input, cursor): (&str, lenz::field_edit::Cursor), found: &str, hints: &[(&str, &str)], p: &Palette) {
    // a narrow bar is the field's alone
    let row = if bar.right().saturating_sub(from) >= 40 { Rect::new(from, bar.y, bar.right() - from, 1) } else { bar };
    let base = header(p);
    frame.render_widget(Clear, row);
    frame.buffer_mut().set_style(row, base);
    let x = text(frame.buffer_mut(), row.x + 1, row.y, row.right(), label, base.fg(color(p.readable_on(p.accent, p.header_bg))).add_modifier(Modifier::BOLD)) + 1;
    let after = found.width() as u16 + 2;
    let end = if row.right().saturating_sub(x) >= after + 12 { text(frame.buffer_mut(), row.right() - after + 1, row.y, row.right(), found, base); row.right() - after } else { row.right() };
    // the keys take part of a wide row only
    let end = if end.saturating_sub(x) >= 60 { keys(frame.buffer_mut(), Rect::new(end - 24, row.y, 24, 1), hints, p); end - 24 } else { end };
    let field = Rect::new(x, row.y, end.saturating_sub(x), 1);
    lenz_terminal_ui::paint(frame, lenz_terminal_ui::Field { text: input, cursor, area: field, active: true }, style_with(p), base.bg(color(p.sel_bg)));
}
