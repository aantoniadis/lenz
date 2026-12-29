//! Lenz SQL's terminal adapter: Lenz Code's whole view on the consoles folder in the top rows, the results pane
//! below. Lenz SQL's keys are looked at first, then Lenz Code's view takes the rest; both change state only through
//! their commands. The `lenz-sql-tui` binary runs [`main`]. No GUI dependency.
#![forbid(unsafe_code)]

use std::{
    ffi::OsString,
    io::{self, IsTerminal, Write},
    pin::Pin,
    process::ExitCode,
    task::Poll,
    time::{Duration, Instant},
};

use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use futures_lite::{StreamExt, future::block_on};
use lenz_content::theme::{Palette, mix};
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::Line,
    widgets::Paragraph,
};
use lenz_content::tree::Row;
use lenz_content::field_edit::Command as FieldEdit;
use lenz_terminal_ui::{frame::{self as parts, Button, fit, heading, look}, tree};
use bars::{current, rule};
use sql_core::{PickKind, Area, Command, Config, Dialog, Effect, Field, GridMove, MENU, Move, Probe, Sql, State, Statement, Stop, TextField, Tx, connections::Kind, mark::Marked, panel::Item};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

mod bars;
mod chart;
mod dash;
#[cfg(test)]
mod tests;
#[cfg(all(test, feature = "gui-test"))]
mod parity_tests;

const HELP: &str = "Usage: lenz-sql-tui [FILE.sql]
       lenz-sql-tui --help | --version
lenz sql --tui takes the same arguments.";

/// How often the run timer repaints while something runs; never when idle.
const TICK: Duration = Duration::from_millis(100);
/// A connection row's Edit mark in a Nerd Font (codicon `edit`).
const EDIT_GLYPH: &str = "\u{ea73}";
/// The narrowest Database panel whose title shows (and takes clicks on) its + and ×.
const TITLE_BUTTONS: u16 = 14;
/// The narrowest Database panel whose title shows all of [`PANEL_TOOLS`].
const ALL_TOOLS: u16 = 22;
/// The Database panel's title buttons, each a cell wide and a cell apart: Refresh Schema, Collapse All, the filter,
/// Add Connection, hide. A narrow panel shows the last three.
const PANEL_TOOLS: [(&str, Command); 5] = [
    ("↻", Command::RefreshSchema), ("⊟", Command::CollapseAll), ("/", Command::FilterPanel), ("+", Command::AddConnection), ("×", Command::TogglePanel),
];

/// The title buttons a panel `width` cells wide shows.
fn panel_tools(width: u16) -> &'static [(&'static str, Command)] {
    if width >= ALL_TOOLS { &PANEL_TOOLS } else if width >= TITLE_BUTTONS { &PANEL_TOOLS[2..] } else { &[] }
}

pub fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if lenz_content::about::wants_version(&args) {
        println!("{}", lenz_content::about::version_line("lenz-sql-tui"));
        return ExitCode::SUCCESS;
    }
    let path = match args.as_slice() {
        [] => None,
        [a] if a == "--help" || a == "-h" => {
            println!("{} terminal\n{HELP}", sql_core::APP_NAME);
            return ExitCode::SUCCESS;
        }
        [a] if !a.to_string_lossy().starts_with('-') => Some(std::path::PathBuf::from(a)),
        _ => {
            eprintln!("lenz-sql-tui: unexpected arguments\n{HELP}");
            return ExitCode::from(2);
        }
    };
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!("lenz sql --tui needs an interactive terminal on stdin and stdout");
        return ExitCode::from(2);
    }
    // Lenz Diff opens in this terminal too.
    let mut app = App::new(Config { terminal: true, ..Config::from_env(true) });
    if let Some(path) = path {
        // Relative to where it was started, as Lenz Code opens it.
        app.editor.0.dispatch(code_core::session::Command::Open(std::path::absolute(&path).unwrap_or(path)));
    }
    match run(app) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("lenz-sql-tui: {e}");
            ExitCode::from(2)
        }
    }
}

enum Wake {
    Input(io::Result<Event>),
    Sql(sql_core::Event),
    Editor(code_core::session::Completion),
    Theme(lenz_content::theme::ThemeUpdate),
    Tick,
    Closed,
}

/// Wait for input, a database reply, the editor's background work or theme, or the next timer: the editor's own
/// deadline, and the run timer while something runs.
async fn wait(input: &mut EventStream, app: &App) -> Wake {
    let session = app.editor.session();
    let (sql, editor, themes) = (app.sql.events(), session.completions(), session.theme_updates());
    let tick = app.sql.busy().then(|| Instant::now() + TICK);
    let deadline = [tick, app.editor.0.next_deadline()].into_iter().flatten().min();
    let mut pending: Vec<Pin<Box<dyn Future<Output = Wake> + '_>>> = vec![
        Box::pin(async { input.next().await.map_or(Wake::Closed, Wake::Input) }),
        Box::pin(async move { match sql.recv().await { Ok(e) => Wake::Sql(e), Err(_) => std::future::pending().await } }),
        Box::pin(async move { match editor.recv().await { Ok(c) => Wake::Editor(c), Err(_) => std::future::pending().await } }),
        Box::pin(async move { match themes.recv().await { Ok(t) => Wake::Theme(t), Err(_) => std::future::pending().await } }),
    ];
    if let Some(at) = deadline {
        pending.push(Box::pin(async move {
            async_io::Timer::at(at).await;
            Wake::Tick
        }));
    }
    std::future::poll_fn(|cx| {
        for task in &mut pending {
            if let Poll::Ready(wake) = task.as_mut().poll(cx) { return Poll::Ready(wake); }
        }
        Poll::Pending
    }).await
}

/// Draw only after something changed, then wait: idle, nothing polls or repaints.
fn run(mut app: App) -> io::Result<()> {
    let (mut terminal, _restore) = code_tui::take_terminal()?;
    let mut input = EventStream::new();
    let (mut draw, mut pointer_text) = (true, false);
    loop {
        if draw {
            terminal.draw(|frame| { app.draw(frame); lenz_terminal_ui::frame::finish(frame); })?;
            app.editor.0.start_themes();
        }
        app.editor.0.flush_clipboard(&mut io::stdout().lock())?;
        if app.editor.0.pointer_text() != pointer_text {
            pointer_text = app.editor.0.pointer_text();
            code_tui::pointer(&mut io::stdout(), pointer_text)?;
        }
        draw = match block_on(wait(&mut input, &app)) {
            Wake::Input(event) => {
                if app.handle(event?) { return Ok(()); }
                true
            }
            Wake::Sql(event) => { app.sql.receive(event, &mut app.editor); true }
            // Background work for the editor: drawn only when it changed what shows.
            Wake::Editor(c) => {
                let shown = app.editor.0.apply(c);
                app.sql.sync(&mut app.editor);
                shown
            }
            Wake::Theme(t) => app.editor.0.apply(code_core::session::Completion::Theme(Box::new(t))),
            Wake::Tick => app.editor.0.tick(Instant::now()) || app.sql.busy(),
            Wake::Closed => return Ok(()),
        };
        draw |= app.sql.drain(&mut app.editor);
        if let Some(launch) = app.sql.take_launch() {
            // Lenz Diff's terminal app reads the keys until it quits.
            drop(input);
            if let Some(message) = code_tui::run_in_terminal(&mut terminal, &launch)? { app.sql.report(message); }
            input = EventStream::new();
            draw = true;
            continue;
        }
        io::stdout().flush()?;
    }
}

/// Lenz Code's terminal view as Lenz SQL's core reaches it.
pub struct View(pub code_tui::Editor);

impl sql_core::Editor for View {
    fn session(&self) -> &code_core::session::Session { self.0.session() }
    fn dispatch(&mut self, command: code_core::session::Command) { self.0.dispatch(command); }
    fn modal(&self) -> bool { self.0.modal() }
}

impl View {
    pub fn session(&self) -> &code_core::session::Session { self.0.session() }
}

/// The terminal app: the core, Lenz Code's view, and the results pane's layout.
pub struct App {
    pub(crate) sql: Sql,
    pub(crate) editor: View,
    /// The grid's first shown row and column, for the statement they were last clamped for, and the cursor then:
    /// the rows follow the cursor when it moves, and the wheel scrolls them alone.
    grid: (u64, usize, usize, (usize, usize)),
    /// Where the last draw put the grid's values, row numbers and headers, for the pointer.
    cells_at: Vec<(Rect, Cell)>,
    /// A drag over the grid extends its selection.
    selecting: bool,
    /// Rows of the grid at the last draw (Page Up/Down).
    grid_page: usize,
    /// A dialog's first shown line, the largest that still fills its box, and its height at the last draw.
    dialog_top: usize,
    dialog_max: usize,
    dialog_page: usize,
    /// The rows the pane shares with Lenz Code's view at the last draw (its share is the core's).
    pane_room: u16,
    /// The pane at the last draw, its result tabs' columns, whether its heading is being dragged, the pointer is
    /// over it, and its last press (time, column) for a double click.
    pane_at: Rect,
    tabs_at: Vec<(std::ops::Range<u16>, usize)>,
    dragging: bool,
    head_hover: bool,
    head_down: Option<(std::time::Instant, u16)>,
    /// The chart side bar's edge at the last draw, and whether it is being dragged.
    bar_edge: Rect,
    bar_drag: bool,
    /// The frame's cells at the last draw and what a click on each does, its two rows, and the start screen's chosen row.
    bars_at: Vec<(Rect, bars::Press)>,
    rows_at: Vec<u16>,
    start_at: usize,
    /// The Database panel at the last draw (title row included), its first shown row, the reveal count it last
    /// scrolled for, its rows in view, and whether its edge is being dragged.
    panel_at: Rect,
    panel_top: usize,
    panel_seen: u64,
    panel_page: usize,
    panel_drag: bool,
    /// The panel's row under the pointer, where its row menu was asked for (a right-click's cell; `None` from a key,
    /// under the selected row) and the menu's box at the last draw.
    panel_hover: Option<usize>,
    menu_at: Option<(u16, u16)>,
    menu_box: Rect,
    /// The write transaction's bar at the last draw, with its Commit and Rollback buttons' columns.
    tx_at: (Rect, Vec<(std::ops::Range<u16>, Command)>),
    /// The results heading's toggle and CSV button and the chart's side bar at the last draw, each with its command.
    controls_at: Vec<(Rect, Command)>,
    /// Where the last draw put the chart's plot, and the X value under the pointer there.
    plot_at: chart::PlotAt,
    /// The first line of a chart that scrolls, kept within it as it is drawn.
    chart_first: sql_core::mark::Corner,
    hover: Option<sql_core::chart::Spot>,
    /// Whether a mark on the chart is being dragged.
    marking: bool,
    /// The dashboard's page.
    page: dash::Page,
    /// The panel's filter field, where the last draw put it.
    panel_field_at: Rect,
    /// The text field taking the keys at the last draw, where the last clicks in it were and how many, and the
    /// selection's anchor while a drag from it lasts.
    field_at: Rect,
    field_clicks: Option<(Instant, u16, u8)>,
    field_drag: Option<usize>,
    /// The connection form's stops at the last draw: each row, each text field's cells with the caret drawn there,
    /// and the buttons.
    form_at: Vec<(Rect, Stop, Option<lenz_content::field_edit::Cursor>)>,
    /// The open list's or form's rows and buttons as drawn, and what a click on each runs.
    dialog_at: Vec<(Rect, Command)>,
    /// The open dialog's × at the last draw.
    close_at: Rect,
    /// The last highlighted dialog text and its spans, kept while the text stays the same.
    spans: std::cell::RefCell<(String, sql_core::highlight::Spans)>,
}

impl App {
    pub fn new(config: Config) -> Self {
        let (sql, session) = Sql::new(config);
        let root = sql.consoles().to_path_buf();
        let mut app = Self {
            sql,
            editor: View(code_tui::Editor::with_session(session, Some(root))),
            grid: (0, 0, 0, (0, 0)),
            cells_at: Vec::new(),
            selecting: false,
            grid_page: 1,
            dialog_top: 0,
            dialog_max: 0,
            dialog_page: 1,
            pane_room: 0,
            head_hover: false,
            head_down: None,
            bar_edge: Rect::default(),
            bar_drag: false,
            pane_at: Rect::default(),
            tabs_at: Vec::new(),
            dragging: false,
            bars_at: Vec::new(),
            rows_at: Vec::new(),
            start_at: 0,
            panel_at: Rect::default(),
            panel_top: 0,
            panel_seen: 0,
            panel_page: 1,
            panel_drag: false,
            panel_hover: None,
            menu_at: None,
            menu_box: Rect::default(),
            tx_at: (Rect::default(), Vec::new()),
            controls_at: Vec::new(),
            plot_at: None,
            chart_first: Default::default(),
            hover: None,
            marking: false,
            page: dash::Page::default(),
            field_at: Rect::default(),
            panel_field_at: Rect::default(),
            field_clicks: None,
            field_drag: None,
            form_at: Vec::new(),
            dialog_at: Vec::new(),
            close_at: Rect::default(),
            spans: std::cell::RefCell::default(),
        };
        app.sql.sync(&mut app.editor);
        app
    }

    fn command(&mut self, command: Command) {
        // A refused command leaves its reason as the core's notice.
        if self.sql.run(command, &mut self.editor) == Ok(Effect::Quit) { self.editor.0.begin_quit(); }
        if let Some(text) = self.sql.take_clipboard() { self.editor.0.copy(text); }
    }

    /// Terminal input: returns whether the app quits now.
    pub fn handle(&mut self, event: Event) -> bool {
        match event {
            Event::Key(key) => self.key(key),
            // A paste goes where the keys go: Lenz Code's question or view, or the grid's filter; the grid and the
            // panel take none, as in the window.
            Event::Paste(text) if self.sql.dialog().is_none() && self.editor.0.modal() => { self.editor.0.handle(Event::Paste(text)); }
            // A paste goes in at the caret of the text field taking the keys, on one line.
            Event::Paste(text) if self.sql.text_field(self.editor.session()).is_some() => self.command(Command::Edit(FieldEdit::Insert(text))),
            Event::Paste(text) if self.sql.dialog().is_none() && self.sql.area() == Area::Editor => { self.editor.0.handle(Event::Paste(text)); }
            Event::Paste(_) => {}
            Event::Mouse(mouse) => self.mouse(mouse),
            event => { self.editor.0.handle(event); }
        }
        self.sql.sync(&mut self.editor);
        if self.editor.0.take_quit() { self.editor.0.begin_quit(); }
        self.editor.0.closing() == Some(true)
    }

    /// Route a key to Lenz SQL's dialog, then to Lenz Code's, then to Lenz SQL's keys, then to the results grid or
    /// Lenz Code's view.
    pub fn key(&mut self, key: KeyEvent) {
        if key.kind == KeyEventKind::Release {
            if self.sql.dialog().is_none() { self.editor.0.handle(Event::Key(key)); }
            return;
        }
        if let Some(dialog) = self.sql.dialog().cloned() {
            // Stop reaches a run through any dialog of Lenz SQL's.
            if host_command(key) == Some(Command::Stop) { return self.command(Command::Stop); }
            // Run Statement again runs the choice it offered, as Enter does.
            if matches!(dialog, Dialog::RunTargets { .. }) && host_command(key) == Some(Command::Run) { return self.command(Command::MenuRun); }
            return self.dialog_key(&dialog, key);
        }
        if self.editor.0.modal() { self.editor.0.handle(Event::Key(key)); return; }
        if self.sql.filtering(self.editor.session()).is_some() {
            match key.code {
                KeyCode::Esc | KeyCode::Enter => self.command(Command::EndFilter),
                _ => if let Some(edit) = lenz_terminal_ui::command(key) { self.command(Command::Edit(edit)); },
            }
            return;
        }
        // A grid cell being typed in: Enter keeps the value, Tab keeps it and moves right, Escape drops it; Ctrl+S
        // and the run key apply the edits.
        if self.sql.typing(self.editor.session()).is_some() {
            let apply = (key.code == KeyCode::Char('s') && key.modifiers.contains(KeyModifiers::CONTROL)) || host_command(key) == Some(Command::Run);
            match key.code {
                _ if apply => self.command(Command::ApplyEdits),
                KeyCode::Enter => self.command(Command::CommitCell),
                KeyCode::Tab => { self.command(Command::CommitCell); self.command(Command::MoveValue(GridMove::Right)); }
                KeyCode::Up | KeyCode::Down => {
                    self.command(Command::CommitCell);
                    self.command(Command::MoveValue(if key.code == KeyCode::Up { GridMove::Up } else { GridMove::Down }));
                }
                KeyCode::Esc => self.command(Command::CancelCell),
                _ => if let Some(edit) = lenz_terminal_ui::command(key) { self.command(Command::Edit(edit)); },
            }
            return;
        }
        // In a grid with edits, the run key applies them.
        let agent = self.sql.area() == Area::Editor && self.editor.session().state().terminal().focused();
        if let Some(command) = host_command(key).filter(|c| !agent || c.from_terminal()) { return self.command(if command == Command::Run { self.sql.run_key(self.editor.session()) } else { command }); }
        match self.sql.area() {
            Area::Results if self.sql.board(self.editor.session()).is_some() => self.page_key(key),
            Area::Results => self.result_key(key),
            Area::Panel => self.panel_key(key),
            Area::Editor => if !self.start_key(key) { self.editor.0.handle(Event::Key(key)); },
        }
    }

    /// The Database panel's keys: Ctrl+F or typing opens its filter, which then takes the text keys while Up, Down,
    /// Page Up, Page Down and Enter move in and open its rows and Esc clears it; the tree's moves, F2 edits the selected
    /// connection, Shift+F10 or the Menu key opens its row's menu, Esc back to Lenz Code's view.
    fn panel_key(&mut self, key: KeyEvent) {
        let selected = self.sql.panel().selected();
        let plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        if key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT) && matches!(key.code, KeyCode::Char('f' | 'F')) {
            return self.command(Command::FilterPanel);
        }
        if self.sql.panel().filter().is_some() {
            let command = match key.code {
                KeyCode::Esc => Some(Command::ClearPanelFilter),
                KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Enter if plain => tree::key(key.code).map(|k| Command::PanelKey(k, self.panel_page)),
                KeyCode::F(_) | KeyCode::Menu | KeyCode::Tab | KeyCode::BackTab => None,
                _ => lenz_terminal_ui::command(key).map(Command::Edit),
            };
            if let Some(command) = command { return self.command(command); }
        } else if let KeyCode::Char(c) = key.code && plain && !c.is_whitespace() && !c.is_control() {
            // Typing in the panel starts its filter with what was typed.
            self.command(Command::FilterPanel);
            return self.command(Command::Edit(FieldEdit::Insert(c.to_string())));
        }
        let command = if let (Some(i), true, KeyCode::F(2)) = (selected, plain && !shift, key.code) { Command::PanelEdit(i) }
            else if plain && !shift && key.code == KeyCode::F(4) { Command::OpenTable }
            else if plain && !shift && key.code == KeyCode::F(3) { Command::ObjectDetails }
            else if let (Some(i), true, KeyCode::F(10) | KeyCode::Menu) = (selected, plain, key.code) && (shift || key.code == KeyCode::Menu) {
                self.menu_at = None;
                Command::PanelMenu(i)
            }
            else if key.code == KeyCode::Esc { Command::SwitchArea }
            else if let Some(k) = tree::key(key.code).filter(|_| !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)) { Command::PanelKey(k, self.panel_page) }
            else { return };
        self.command(command);
    }

    /// The column of a connection row's Edit mark, at the row's end left of its problem's mark if it has one.
    fn edit_mark(&self, problem: bool) -> u16 {
        self.panel_at.right().saturating_sub(if problem { 4 } else { 2 })
    }

    /// The pointer over an open row menu: a click on a row runs it, one beside the box closes it.
    fn menu_mouse(&mut self, mouse: crossterm::event::MouseEvent) {
        let b = self.menu_box;
        let inside = mouse.column >= b.x && mouse.column < b.right() && mouse.row >= b.y && mouse.row < b.bottom();
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) if inside => {
                // The rows scroll to keep the selected one in view, as drawn.
                let Some(Dialog::RowMenu { selected } | Dialog::GridMenu { selected }) = self.sql.dialog() else { return };
                let first = (selected + 1).saturating_sub(usize::from(b.height.saturating_sub(2)));
                if mouse.row > b.y && mouse.row + 1 < b.bottom() { self.command(Command::MenuPick(first + usize::from(mouse.row - b.y - 1))); }
            }
            MouseEventKind::Down(_) => self.command(Command::Dismiss),
            _ => {}
        }
    }

    /// The pointer over the Database panel, docked on the right: its title's + and ×, a row (a chevron expands or
    /// collapses, a connection's Edit mark edits it, a node or console opens, another row is selected; a right-click
    /// opens its connection's menu), the wheel, and its edge (the line on its left), dragged to resize it. Returns
    /// whether it was the panel's.
    fn panel_mouse(&mut self, mouse: crossterm::event::MouseEvent) -> bool {
        let at = self.panel_at;
        // A release ends an edge drag even when a dialog opened or the panel hid since it began.
        if mouse.kind == MouseEventKind::Up(MouseButton::Left) && self.panel_drag { self.panel_drag = false; return true; }
        if at.is_empty() || self.sql.dialog().is_some() { return false; }
        let edge = mouse.column + 1 == at.x && mouse.row >= at.y && mouse.row < at.bottom();
        match mouse.kind {
            MouseEventKind::Drag(MouseButton::Left) if self.panel_drag => {
                // The line follows the pointer: leftwards widens the panel.
                self.command(Command::PanelWidth(at.right().saturating_sub(mouse.column + 1)));
                return true;
            }
            MouseEventKind::Down(MouseButton::Left) if edge => { self.panel_drag = true; return true; }
            _ => {}
        }
        let inside = mouse.column >= at.x && mouse.column < at.right() && mouse.row >= at.y && mouse.row < at.bottom();
        // The title, then the filter while it is open, above the rows.
        let head = if self.sql.panel().filter().is_some() { 2 } else { 1 };
        let hover = (inside && mouse.row >= at.y + head).then(|| self.panel_top + usize::from(mouse.row - at.y - head)).filter(|i| *i < self.sql.panel().rows().len());
        self.panel_hover = hover;
        if !inside { return false; }
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Right) => if let Some(i) = hover {
                self.menu_at = Some((mouse.column, mouse.row));
                self.command(Command::PanelMenu(i));
            },
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let len = self.sql.panel().rows().len();
                let top = if mouse.kind == MouseEventKind::ScrollDown { self.panel_top + 3 } else { self.panel_top.saturating_sub(3) };
                self.panel_top = top.min(len.saturating_sub(self.panel_page));
            }
            MouseEventKind::Down(MouseButton::Left) if mouse.row == at.y => {
                let tools = panel_tools(at.width);
                let first = at.right().saturating_sub(2 * tools.len() as u16);
                if mouse.column >= first && (mouse.column - first).is_multiple_of(2) && let Some((_, command)) = tools.get(usize::from((mouse.column - first) / 2)) {
                    self.command(command.clone());
                }
            }
            // The filter's row: × clears it; elsewhere it takes the keys (a click in its field, once it has them, places
            // the caret).
            MouseEventKind::Down(MouseButton::Left) if head == 2 && mouse.row == at.y + 1 => {
                if mouse.column + 2 == at.right() { self.command(Command::ClearPanelFilter); } else { self.command(Command::FilterPanel); }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let i = self.panel_top + usize::from(mouse.row - at.y - head);
                let Some(row) = self.sql.panel().rows().get(i) else { return true };
                // The chevron's cell, as the tree component paints it.
                let chevron = mouse.column == at.x + 1 + 2 * row.depth.min(20) as u16;
                let mark = self.edit_mark(row.problem.is_some());
                // A second click on a table or view opens it as a table view.
                let twice = count_click(&mut self.field_clicks, mouse.row) == 2;
                if twice && matches!(row.item, Item::Relation(_) | Item::View(_)) && !chevron {
                    self.command(Command::PanelSelect(i));
                    self.command(Command::OpenTable);
                    return true;
                }
                let command = match &row.item {
                    Item::Connection(_) if mouse.column == mark && mark > at.x + 1 => Command::PanelEdit(i),
                    _ if row.expanded.is_some() && chevron => Command::PanelToggle(i),
                    _ if row.expanded.is_some() => Command::PanelActivate(i),
                    Item::Console(_) | Item::Chart(_) | Item::Dashboard(_) | Item::AddConnection | Item::Problem => Command::PanelActivate(i),
                    _ => Command::PanelSelect(i),
                };
                self.command(command);
            }
            _ => {}
        }
        true
    }

    /// The lines of the shown chart, if it is one that scrolls.
    fn chart_lines(&self) -> Option<usize> {
        self.shown_chart()?.1.down()
    }

    /// The shown result with its chart, when that is what is shown.
    fn shown_chart(&self) -> Option<(&Statement, &std::sync::Arc<sql_core::chart::Plot>)> {
        let s = self.sql.results(self.editor.session())?.shown()?;
        Some((s, s.plot.as_ref()?))
    }

    fn result_key(&mut self, key: KeyEvent) {
        let Some(s_cursor) = self.sql.results(self.editor.session()).and_then(|r| r.shown()).map(|s| s.cursor) else { return };
        let column = s_cursor.1;
        let page = self.grid_page;
        let to = match key.code {
            KeyCode::Up => Some(GridMove::Up),
            KeyCode::Down => Some(GridMove::Down),
            KeyCode::PageUp => Some(GridMove::PageUp(page)),
            KeyCode::PageDown => Some(GridMove::PageDown(page)),
            KeyCode::Home => Some(GridMove::First),
            KeyCode::End => Some(GridMove::Last),
            KeyCode::Left => Some(GridMove::Left),
            KeyCode::Right => Some(GridMove::Right),
            _ => None,
        };
        let (ctrl, shift) = (key.modifiers.contains(KeyModifiers::CONTROL), key.modifiers.contains(KeyModifiers::SHIFT));
        // The arrows move the chart's mark, which a chart that scrolls follows.
        if let Some(to @ (GridMove::Up | GridMove::Down | GridMove::Left | GridMove::Right)) = to && !ctrl {
            let step = Command::MoveMark { to, extend: shift };
            if self.sql.ready(&step, self.editor.session()).is_ok() {
                self.command(step);
                if let Some((s, plot)) = self.shown_chart() && let (Some(mark), Some(shown)) = (&s.mark, chart::shown(self.plot_at)) { self.chart_first = self.chart_first.follow(plot, shown, mark.0.to); }
                self.hover = None;
                return;
            }
        }
        // A chart that scrolls takes the keys that would move in the table it covers.
        if let (Some(to), Some(lines), false) = (to, self.chart_lines(), ctrl || shift) && let Some(first) = sql_core::chart::scroll(self.chart_first.line, lines, to) {
            self.chart_first.line = first;
            return;
        }
        let command = match key.code {
            KeyCode::Char('c' | 'C') if ctrl => if shift { Command::CopyWithHeaders } else { Command::Copy },
            KeyCode::Char('a' | 'A') if ctrl => Command::SelectAllValues,
            KeyCode::Char('s') if ctrl => Command::ApplyEdits,
            _ if ctrl => return,
            KeyCode::F(2) => Command::EditCell,
            KeyCode::Delete => Command::DeleteRows,
            KeyCode::Insert => Command::InsertRow,
            // Shift+F10 or the Menu key: the grid's menu under the cursor's cell.
            KeyCode::F(10) if shift => { self.menu_at = None; Command::GridMenu { row: s_cursor.0, column } }
            KeyCode::Menu => { self.menu_at = None; Command::GridMenu { row: s_cursor.0, column } }
            KeyCode::Enter if self.sql.ready(&Command::EditCell, self.editor.session()).is_ok() => Command::EditCell,
            KeyCode::Char(c) if let Some(command) = self.sql.plan_key(c, self.editor.session()) => command,
            KeyCode::Char('v') => Command::ViewValue,
            KeyCode::Char('n') => Command::SetNull,
            KeyCode::Char('u') => Command::RevertEdits,
            KeyCode::Char('g') => Command::FollowReference,
            KeyCode::Char('#') => Command::CountRows,
            KeyCode::Char('A') => Command::FetchAll,
            KeyCode::Char('D') => Command::DuplicateRow,
            KeyCode::Char('P') => Command::PreviewChanges,
            KeyCode::Char('F') => Command::FilterColumn,
            KeyCode::Char('=') => Command::FilterByValue,
            KeyCode::Char('y') => Command::Copy,
            KeyCode::Char('Y') => Command::CopyWithHeaders,
            KeyCode::Esc if self.sql.ready(&Command::MarkChart(None), self.editor.session()).is_ok() => Command::MarkChart(None),
            KeyCode::Esc => Command::SwitchArea,
            _ if shift && to.is_some() => Command::ExtendSelection(to.unwrap_or(GridMove::Up)),
            _ if to.is_some() => Command::MoveValue(to.unwrap_or(GridMove::Up)),
            // The chart's settings as a list for the keys; the table's value in full.
            KeyCode::Enter if self.sql.ready(&Command::ShowTable, self.editor.session()).is_ok() => Command::ChartResult,
            KeyCode::Enter => Command::ViewValue,
            KeyCode::Char('s') if self.sql.ready(&Command::SortLines, self.editor.session()).is_ok() => Command::SortLines,
            KeyCode::Char(' ') => Command::FoldLine,
            KeyCode::Char('p') => Command::ShowPivot,
            KeyCode::Char('s') => Command::Sort(column),
            KeyCode::Char('c') if self.sql.ready(&Command::ShowTable, self.editor.session()).is_ok() => Command::ShowTable,
            KeyCode::Char('c') => Command::ShowChart,
            KeyCode::Char('e') => Command::ExportResult,
            KeyCode::Char('k') => Command::KeepResult,
            KeyCode::Char('d') => self.sql.diff_key(self.editor.session()),
            KeyCode::Char('m') => Command::Diff(sql_core::diff::Step::Match),
            KeyCode::Char('r') => Command::ShowTheseRows,
            KeyCode::Char('S') => Command::SaveChart,
            KeyCode::Char('f') => Command::FetchMore,
            KeyCode::Char('/') => Command::EditFilter,
            KeyCode::Char('[') => Command::PreviousResult,
            KeyCode::Char(']') => Command::NextResult,
            _ => return,
        };
        self.command(command);
    }

    /// A drag of the pane's heading: the pane's top follows the pointer; the release ends it.
    fn pane_drag(&mut self, mouse: crossterm::event::MouseEvent) {
        if mouse.kind == MouseEventKind::Up(MouseButton::Left) { self.dragging = false; return; }
        let rows = self.pane_at.bottom().saturating_sub(mouse.row);
        let share = sql_core::layout::Layout::share_of(f32::from(rows), f32::from(self.pane_room));
        if self.sql.layout().share != Some(share) { self.command(Command::PaneShare(share)); }
    }

    /// The place of the shown chart under the pointer.
    fn chart_under(&self, mouse: crossterm::event::MouseEvent) -> Option<sql_core::chart::Spot> {
        chart::hovered(self.shown_chart()?.1, self.plot_at, mouse.column, mouse.row)
    }

    /// The pane's heading drags its size, its tabs show a result, its grid takes the keys; elsewhere Lenz Code's
    /// view takes the pointer, and the keys back.
    fn mouse(&mut self, mouse: crossterm::event::MouseEvent) {
        // Lenz Code's question holds the pointer as it holds the keys: nothing of Lenz SQL's acts under it.
        if self.editor.0.modal() {
            if mouse.kind == MouseEventKind::Up(MouseButton::Left) { (self.panel_drag, self.dragging, self.selecting, self.bar_drag) = (false, false, false, false); }
            // A press on the top bar closes it, as on Lenz Code's own.
            if mouse.kind == MouseEventKind::Down(MouseButton::Left) && self.rows_at.first() == Some(&mouse.row) {
                self.editor.0.handle(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
            } else if self.sql.dialog().is_none() { self.editor.0.handle(Event::Mouse(mouse)); }
            return;
        }
        if self.field_mouse(mouse) || self.form_mouse(mouse) || self.bars_mouse(mouse) { return; }
        // A dialog's × closes it.
        let close = self.close_at;
        if mouse.kind == MouseEventKind::Down(MouseButton::Left) && self.sql.dialog().is_some() && mouse.row == close.y && (close.x..close.right()).contains(&mouse.column) {
            self.dialog_top = 0;
            return self.command(Command::Dismiss);
        }
        // A click on a list's row, a form's row or button, or a page's tab.
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && matches!(self.sql.dialog(), Some(Dialog::Pick(_) | Dialog::Prompt(_) | Dialog::Commands { .. } | Dialog::Pages { .. } | Dialog::Diagram(_)))
            && let Some((_, command)) = self.dialog_at.iter().find(|(r, _)| mouse.row == r.y && (r.x..r.right()).contains(&mouse.column)) {
            let mut command = command.clone();
            if matches!(command, Command::ShowPage(_)) { self.dialog_top = 0; }
            // A table of the diagram: a click selects it, a second opens it.
            if let Command::MenuSelect(i) = command && count_click(&mut self.field_clicks, mouse.row) == 2 { command = Command::MenuPick(i); }
            return self.command(command);
        }
        // The wheel scrolls a dialog of text.
        if matches!(self.sql.dialog(), Some(Dialog::Pages { .. } | Dialog::Value { .. } | Dialog::About)) {
            match mouse.kind {
                MouseEventKind::ScrollDown => self.dialog_top = (self.dialog_top + 3).min(self.dialog_max),
                MouseEventKind::ScrollUp => self.dialog_top = self.dialog_top.saturating_sub(3),
                _ => {}
            }
            return;
        }
        if matches!(self.sql.dialog(), Some(Dialog::RowMenu { .. } | Dialog::GridMenu { .. })) { return self.menu_mouse(mouse); }
        // A drag of the chart side bar's edge or the pane's heading keeps the pointer, also over the panel.
        match mouse.kind {
            MouseEventKind::Drag(MouseButton::Left) if self.bar_drag => {
                return self.command(Command::ChartBarWidth(self.pane_at.right().saturating_sub(mouse.column + 1)));
            }
            MouseEventKind::Up(MouseButton::Left) if self.bar_drag => { self.bar_drag = false; return; }
            MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left) if self.dragging => return self.pane_drag(mouse),
            _ => {}
        }
        if self.panel_mouse(mouse) { return; }
        // A page in the pane leaves its heading's free part to the pane's size.
        let grip = mouse.row == self.pane_at.y && !self.controls_at.iter().any(|(r, _)| r.contains((mouse.column, mouse.row).into()));
        if self.sql.dialog().is_none() && !self.dragging && !grip && self.page_mouse(mouse) { return; }
        // The transaction bar's Commit and Rollback.
        let (bar, buttons) = &self.tx_at;
        if self.sql.dialog().is_none() && !bar.is_empty() && mouse.row == bar.y && mouse.column >= bar.x && mouse.column < bar.right() {
            if mouse.kind == MouseEventKind::Down(MouseButton::Left) && let Some((_, command)) = buttons.iter().find(|(x, _)| x.contains(&mouse.column)) {
                self.command(command.clone());
            }
            return;
        }
        let pane = self.pane_at;
        let inside = !pane.is_empty() && mouse.row >= pane.y && mouse.row < pane.bottom() && mouse.column >= pane.x && mouse.column < pane.right();
        // The chart side bar's edge: pressed, a drag begins.
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) if self.sql.dialog().is_none() && self.bar_edge.width > 0 && mouse.column == self.bar_edge.x
                && mouse.row >= self.bar_edge.y && mouse.row < self.bar_edge.bottom() => { self.bar_drag = true; return; }
            _ => {}
        }
        // The heading is the pane's edge: lit under the pointer, so its drag shows.
        if let MouseEventKind::Moved = mouse.kind {
            self.head_hover = inside && mouse.row == pane.y && self.sql.dialog().is_none()
                && !self.controls_at.iter().any(|(r, _)| r.y == mouse.row && mouse.column >= r.x && mouse.column < r.right());
        }
        // The heading's toggle and CSV button, the chart's side bar, and the pointer over the chart.
        if inside && self.sql.dialog().is_none() && !self.dragging && !self.selecting {
            let control = self.controls_at.iter().find(|(r, _)| mouse.row >= r.y && mouse.row < r.bottom() && mouse.column >= r.x && mouse.column < r.right());
            if let (MouseEventKind::Down(MouseButton::Left), Some((_, command))) = (mouse.kind, control) {
                return self.command(command.clone());
            }
            if let MouseEventKind::Moved = mouse.kind {
                self.hover = self.chart_under(mouse);
                return;
            }
            // A click marks a place on the chart, or none; Shift+click and a drag mark up to there.
            if mouse.kind == MouseEventKind::Down(MouseButton::Left) && mouse.row > pane.y && let Some(mark) = self.shown_chart().map(|(s, _)| s.mark.as_ref().map(|m| m.0)) {
                if self.sql.area() == Area::Editor { self.command(Command::SwitchArea); }
                let spot = self.chart_under(mouse);
                match (spot, mark) {
                    (Some(to), Some(m)) if mouse.modifiers.contains(KeyModifiers::SHIFT) => self.command(Command::MarkChart(Some(Marked { to, ..m }))),
                    (Some(at), _) => self.command(Command::MarkChart(Some(Marked::at(at)))),
                    (None, _) if let Some(command) = self.shown_chart().and_then(|(_, plot)| chart::part(plot, self.plot_at, mouse.column, mouse.row)).map(|(t, part)| t.press(part)) => self.command(command),
                    (None, Some(_)) => self.command(Command::MarkChart(None)),
                    (None, None) => {}
                }
                self.marking = spot.is_some();
                return;
            }
        }
        match mouse.kind {
            MouseEventKind::Up(MouseButton::Left) if self.marking => { self.marking = false; return; }
            MouseEventKind::Drag(MouseButton::Left) if self.marking => {
                let mark = self.shown_chart().and_then(|(s, _)| Some(s.mark.as_ref()?.0));
                if let (Some(to), Some(m)) = (self.chart_under(mouse), mark) && m.to != to { self.command(Command::MarkChart(Some(Marked { to, ..m }))); }
                return;
            }
            MouseEventKind::Up(MouseButton::Left) if self.selecting => { self.selecting = false; return; }
            MouseEventKind::Drag(MouseButton::Left) if self.selecting => {
                if let Some(Cell::Value(row, column)) = self.cell_at(mouse) {
                    let at = self.sql.results(self.editor.session()).and_then(|r| r.shown()).map(|s| s.cursor);
                    if at != Some((row, column)) { self.command(Command::ExtendTo { row, column }); }
                }
                return;
            }
            MouseEventKind::ScrollLeft | MouseEventKind::ScrollRight if inside && self.sql.dialog().is_none() && self.chart_lines().is_some() =>
                return dash::slide(&mut self.chart_first, mouse.kind == MouseEventKind::ScrollRight, true),
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp if inside && self.sql.dialog().is_none() => {
                if self.chart_lines().is_some() {
                    dash::slide(&mut self.chart_first, mouse.kind == MouseEventKind::ScrollDown, mouse.modifiers.contains(KeyModifiers::SHIFT));
                    return;
                }
                let len = self.sql.results(self.editor.session()).and_then(|r| r.shown()).map_or(0, |s| s.order.len());
                let top = if mouse.kind == MouseEventKind::ScrollDown { self.grid.1 + 3 } else { self.grid.1.saturating_sub(3) };
                self.grid.1 = top.min(len.saturating_sub(self.grid_page));
                // Scrolling to the last fetched rows asks for the next page, as moving there does.
                if top + self.grid_page >= len && self.sql.ready(&Command::FetchMore, self.editor.session()).is_ok() { self.command(Command::FetchMore); }
                return;
            }
            // A right-click on a value: the grid's menu there.
            MouseEventKind::Down(MouseButton::Right) if inside && self.sql.dialog().is_none() => {
                if let Some(Cell::Value(row, column)) = self.cell_at(mouse) {
                    self.menu_at = Some((mouse.column, mouse.row));
                    self.command(Command::GridMenu { row, column });
                }
                return;
            }
            MouseEventKind::Down(MouseButton::Left) if inside && self.sql.dialog().is_none() && self.cell_at(mouse).is_some() => {
                let shift = mouse.modifiers.contains(KeyModifiers::SHIFT);
                match self.cell_at(mouse) {
                    Some(Cell::Value(row, column)) => {
                        self.selecting = true;
                        self.command(if shift { Command::ExtendTo { row, column } } else { Command::SelectValue { row, column } });
                    }
                    Some(Cell::Row(row)) => self.command(Command::SelectRow(row)),
                    Some(Cell::Head(column)) => self.command(Command::Sort(column)),
                    None => {}
                }
                return;
            }
            MouseEventKind::Down(MouseButton::Left) if inside && self.sql.dialog().is_none() => {
                if mouse.row == pane.y {
                    // A tab shows its result; the heading also drags the pane's size, and a double click on it gives
                    // the pane its default height.
                    let now = std::time::Instant::now();
                    let tab = self.tabs_at.iter().find(|(x, _)| x.contains(&mouse.column)).map(|(_, i)| *i);
                    let double = tab.is_none() && self.head_down.is_some_and(|(at, x)| now.duration_since(at).as_millis() < 500 && x.abs_diff(mouse.column) <= 1);
                    self.head_down = if double { None } else { Some((now, mouse.column)) };
                    if let Some(i) = tab { self.command(Command::ShowResult(i)); }
                    if double {
                        if self.sql.ready(&Command::ResetPane, self.editor.session()).is_ok() { self.command(Command::ResetPane); }
                    } else {
                        self.dragging = true;
                    }
                } else if self.sql.area() == Area::Editor && self.sql.ready(&Command::SwitchArea, self.editor.session()).is_ok() {
                    self.command(Command::SwitchArea);
                }
                return;
            }
            _ if inside => return,
            MouseEventKind::Down(_) if self.sql.area() != Area::Editor && self.sql.dialog().is_none() => self.command(Command::SwitchArea),
            _ => {}
        }
        if self.sql.dialog().is_none() { self.editor.0.handle(Event::Mouse(mouse)); }
    }

    /// A click in the connection form, as in the window: on a text field it focuses it with the caret at the click
    /// (two clicks select a word, a drag selects), on a row it focuses its stop, on the focused Kind or choice row
    /// it takes the next value, and on a button it presses it.
    fn form_mouse(&mut self, mouse: crossterm::event::MouseEvent) -> bool {
        let Some(Dialog::Form(form)) = self.sql.dialog() else { return false };
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) { return false; }
        let Some(&(at, stop, painted)) = self.form_at.iter().rev()
            .find(|(r, ..)| mouse.row == r.y && (r.x..r.right()).contains(&mouse.column)) else { return false };
        let command = match stop {
            Stop::Test => Command::FormTest,
            Stop::Save => Command::FormSave,
            Stop::Cancel => Command::Dismiss,
            Stop::Kind if form.focus == stop => {
                let next = Kind::ALL.iter().position(|k| *k == form.kind).map_or(0, |i| (i + 1) % Kind::ALL.len());
                Command::FormKind(Kind::ALL[next])
            }
            Stop::Field(f) if form.focus == stop => match form.cycled(f, true) { Some(value) => Command::FormText(value), None => return true },
            _ => Command::FormFocus(stop),
        };
        let clicked = match (painted, stop) {
            (Some(cursor), Stop::Field(f)) => Some(field_byte(&form.shown(f), cursor, at.width, mouse.column - at.x)),
            _ => None,
        };
        self.command(command);
        let Some(byte) = clicked else { return true };
        let Some(view) = self.sql.text_field(self.editor.session()).filter(|v| Some(v.field) == match stop { Stop::Field(f) => Some(TextField::Form(f)), _ => None }) else { return true };
        let clicks = count_click(&mut self.field_clicks, mouse.column);
        let edit = view.cursor.click(&view.shown, byte, usize::from(clicks), mouse.modifiers.contains(KeyModifiers::SHIFT));
        self.field_drag = match edit { FieldEdit::Select { anchor, .. } if clicks == 1 => Some(anchor), _ => None };
        self.command(Command::Edit(edit));
        true
    }

    /// The pointer in the text field taking the keys: a click places its caret (Shift+click extends the selection),
    /// two select a word, three all of it; a drag from a click selects to the pointer, past either end included.
    fn field_mouse(&mut self, mouse: crossterm::event::MouseEvent) -> bool {
        let area = self.field_at;
        let inside = !area.is_empty() && mouse.row == area.y && (area.x..area.right()).contains(&mouse.column);
        let at = |app: &Self| {
            let view = app.sql.text_field(app.editor.session())?;
            let column = mouse.column.clamp(area.x, area.right()) - area.x;
            Some((field_byte(&view.shown, view.cursor, area.width, column), view.cursor, view.shown.into_owned()))
        };
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) if inside => {
                let Some((byte, cursor, shown)) = at(self) else { return false };
                let clicks = count_click(&mut self.field_clicks, mouse.column);
                let command = cursor.click(&shown, byte, usize::from(clicks), mouse.modifiers.contains(KeyModifiers::SHIFT));
                self.field_drag = match command { FieldEdit::Select { anchor, .. } if clicks == 1 => Some(anchor), _ => None };
                self.command(Command::Edit(command));
                true
            }
            MouseEventKind::Drag(MouseButton::Left) if self.field_drag.is_some() => {
                if let (Some(anchor), Some((caret, cursor, shown))) = (self.field_drag, at(self)) && cursor.caret(&shown) != caret {
                    self.command(Command::Edit(FieldEdit::Select { anchor, caret }));
                }
                true
            }
            MouseEventKind::Up(MouseButton::Left) if self.field_drag.is_some() => { self.field_drag = None; true }
            _ => false,
        }
    }

    fn cell_at(&self, mouse: crossterm::event::MouseEvent) -> Option<Cell> {
        self.cells_at.iter().find(|(r, _)| mouse.row >= r.y && mouse.row < r.bottom() && mouse.column >= r.x && mouse.column < r.right()).map(|(_, c)| *c)
    }

    fn dialog_key(&mut self, dialog: &Dialog, key: KeyEvent) {
        let field_keys = self.sql.text_field(self.editor.session()).is_some_and(|f| f.keys);
        let list = |code| match code {
            KeyCode::Up => Some(Command::MenuMove(Move::Up)),
            KeyCode::Down => Some(Command::MenuMove(Move::Down)),
            KeyCode::Home | KeyCode::PageUp => Some(Command::MenuMove(Move::First)),
            KeyCode::End | KeyCode::PageDown => Some(Command::MenuMove(Move::Last)),
            KeyCode::Enter => Some(Command::MenuRun),
            KeyCode::Esc | KeyCode::F(7) => Some(Command::Dismiss),
            _ => None,
        };
        let command = match dialog {
            Dialog::RowMenu { .. } | Dialog::GridMenu { .. } | Dialog::Connections { .. } | Dialog::Delete { .. } | Dialog::RunTargets { .. } => list(key.code),
            // The filter takes typing, Left, Right, Home and End; Up, Down, Page Up and Page Down move in the list.
            Dialog::Commands { .. } => match key.code {
                KeyCode::Home | KeyCode::End => lenz_terminal_ui::command(key).map(Command::Edit),
                code if list(code).is_some() => list(code),
                _ => lenz_terminal_ui::command(key).map(Command::Edit),
            },
            // The arrows move between tables, Enter opens the selected one as a table view.
            Dialog::Diagram(_) => match key.code {
                KeyCode::Left => Some(Command::MenuMove(Move::Up)),
                KeyCode::Right => Some(Command::MenuMove(Move::Down)),
                code => list(code),
            },
            // Tab and the arrows turn the pages, the digits pick one; the text scrolls as a value's does.
            Dialog::Pages { pages, page, .. } => {
                let n = pages.len().max(1);
                let to = match key.code {
                    KeyCode::Tab | KeyCode::Right if !key.modifiers.contains(KeyModifiers::SHIFT) => Some((page + 1) % n),
                    KeyCode::BackTab | KeyCode::Tab | KeyCode::Left => Some((page + n - 1) % n),
                    KeyCode::Char(c @ '1'..='9') => Some(usize::from(c as u8 - b'1')).filter(|i| *i < n),
                    _ => None,
                };
                if let Some(to) = to {
                    self.dialog_top = 0;
                    return self.command(Command::ShowPage(to));
                }
                return self.scroll_dialog(key.code);
            }
            // Space toggles the selected schema too, as in a list of checkboxes.
            Dialog::Schemas { .. } | Dialog::AgentConnections { .. } | Dialog::MatchBy { .. } if key.code == KeyCode::Char(' ') => Some(Command::MenuRun),
            Dialog::Schemas { .. } | Dialog::AgentConnections { .. } | Dialog::MatchBy { .. } => list(key.code),
            // Export's path and Compare's folder take typing from any row, and the arrows, Home and End on their own.
            Dialog::Chart { .. } | Dialog::Export(_) | Dialog::Compare(_) => match (key.code, dialog) {
                (KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End, _) if field_keys => lenz_terminal_ui::command(key).map(Command::Edit),
                (KeyCode::Left, _) => Some(Command::MenuCycle(false)),
                (KeyCode::Right, _) => Some(Command::MenuCycle(true)),
                (KeyCode::Char(' '), Dialog::Chart { .. }) => Some(Command::MenuRun),
                (code, _) if list(code).is_some() => list(code),
                (_, Dialog::Export(_) | Dialog::Compare(_)) => lenz_terminal_ui::command(key).map(Command::Edit),
                _ => None,
            },
            Dialog::Form(form) => {
                let field = match form.focus { Stop::Field(field) => Some(field), _ => None };
                let kind = |by: usize| {
                    let all = Kind::ALL;
                    let at = all.iter().position(|k| *k == form.kind).unwrap_or(0);
                    Command::FormKind(all[(at + by) % all.len()])
                };
                let alt = key.modifiers.contains(KeyModifiers::ALT);
                match (form.picking, key.code) {
                    // The Database dropdown, while open, takes the arrows, Enter and Escape.
                    (Some(_), KeyCode::Up) => Some(Command::DatabaseMove(Move::Up)),
                    (Some(_), KeyCode::Down) => Some(Command::DatabaseMove(Move::Down)),
                    (Some(_), KeyCode::Home | KeyCode::PageUp) => Some(Command::DatabaseMove(Move::First)),
                    (Some(_), KeyCode::End | KeyCode::PageDown) => Some(Command::DatabaseMove(Move::Last)),
                    (Some(at), KeyCode::Enter | KeyCode::Tab) => Some(Command::PickDatabase(at)),
                    (Some(_), KeyCode::Esc) => Some(Command::Dismiss),
                    (_, KeyCode::F(4)) if field == Some(Field::Database) => Some(Command::ListDatabases),
                    (_, KeyCode::Down) if alt && field == Some(Field::Database) => Some(Command::ListDatabases),
                    _ => None,
                }.or_else(|| match key.code {
                    KeyCode::BackTab => Some(Command::FormPrevious),
                    KeyCode::Tab if key.modifiers.contains(KeyModifiers::SHIFT) => Some(Command::FormPrevious),
                    KeyCode::Tab | KeyCode::Down => Some(Command::FormNext),
                    KeyCode::Up => Some(Command::FormPrevious),
                    KeyCode::Enter => Some(Command::FormSubmit),
                    KeyCode::Esc => Some(Command::Dismiss),
                    KeyCode::Left if form.focus == Stop::Kind => Some(kind(Kind::ALL.len() - 1)),
                    KeyCode::Right | KeyCode::Char(' ') if form.focus == Stop::Kind => Some(kind(1)),
                    // A field with choices steps through them; it takes no typing.
                    KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') if field.and_then(|f| form.choices(f)).is_some() =>
                        field.and_then(|f| form.cycled(f, key.code != KeyCode::Left)).map(Command::FormText),
                    _ if field.and_then(|f| form.choices(f)).is_some() => None,
                    _ => field.and_then(|_| lenz_terminal_ui::command(key)).map(Command::Edit),
                })
            }
            Dialog::AllowWrites { .. } => match key.code {
                KeyCode::Enter => Some(Command::ConfirmWrites),
                KeyCode::Esc => Some(Command::Dismiss),
                _ => lenz_terminal_ui::command(key).map(Command::Edit),
            },
            // The filter takes Left, Right, Home and End; Up, Down, Page Up and Page Down move in the list.
            Dialog::History { .. } => match key.code {
                KeyCode::Home | KeyCode::End => lenz_terminal_ui::command(key).map(Command::Edit),
                code if list(code).is_some() => list(code),
                _ => lenz_terminal_ui::command(key).map(Command::Edit),
            },
            // The filter takes typing, Left, Right, Home and End; Up, Down, Page Up and Page Down move in the list.
            Dialog::Pick(p) => match key.code {
                KeyCode::Delete if p.kind == PickKind::Snippets && p.filter.is_empty() => Some(Command::DeleteSnippet),
                KeyCode::Delete if p.kind == PickKind::Sessions && p.filter.is_empty() => Some(Command::TerminateSession),
                KeyCode::Home | KeyCode::End if p.kind != PickKind::CopyAs => lenz_terminal_ui::command(key).map(Command::Edit),
                code if list(code).is_some() => list(code),
                _ if p.kind == PickKind::CopyAs => None,
                _ => lenz_terminal_ui::command(key).map(Command::Edit),
            },
            Dialog::Prompt(p) => {
                let choice = p.fields.get(p.focus).is_some_and(|f| !f.choices.is_empty());
                match key.code {
                    KeyCode::Up | KeyCode::BackTab => Some(Command::MenuMove(Move::Up)),
                    KeyCode::Tab if key.modifiers.contains(KeyModifiers::SHIFT) => Some(Command::MenuMove(Move::Up)),
                    KeyCode::Down | KeyCode::Tab => Some(Command::MenuMove(Move::Down)),
                    KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') if choice => Some(Command::MenuCycle(key.code != KeyCode::Left)),
                    KeyCode::Enter => Some(Command::MenuRun),
                    KeyCode::Esc => Some(Command::Dismiss),
                    _ if choice || p.focus >= p.fields.len() => None,
                    _ => lenz_terminal_ui::command(key).map(Command::Edit),
                }
            }
            Dialog::Value { cell: Some(_), .. } if matches!(key.code, KeyCode::Tab | KeyCode::Char('e' | 'c')) => Some(match key.code {
                KeyCode::Tab => Command::ValueMode,
                KeyCode::Char('e') => Command::EditValue,
                _ => Command::CopyValue,
            }),
            Dialog::About | Dialog::Value { .. } => return self.scroll_dialog(key.code),
        };
        if let Some(command) = command { self.command(command); }
    }

    /// A key in a dialog of text: the arrows, Page Up/Down, Home and End scroll it; Escape or Enter closes it.
    fn scroll_dialog(&mut self, code: KeyCode) {
        let top = match code {
            KeyCode::Up => self.dialog_top.saturating_sub(1),
            KeyCode::Down => self.dialog_top + 1,
            KeyCode::PageUp => self.dialog_top.saturating_sub(self.dialog_page),
            KeyCode::PageDown => self.dialog_top + self.dialog_page,
            KeyCode::Home => 0,
            KeyCode::End => self.dialog_max,
            KeyCode::Esc | KeyCode::Enter => {
                self.dialog_top = 0;
                return self.command(Command::Dismiss);
            }
            _ => return,
        };
        self.dialog_top = top.min(self.dialog_max);
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let full = frame.area();
        let palette = **self.editor.session().state().palette();
        let p = &palette;
        self.bars_at.clear();
        // The top bar and the status bar across the window; a window of one or two rows is the file's.
        let (top, status) = if full.height >= 3 { (row(full, 0), row(full, full.height - 1)) } else { (Rect::default(), Rect::default()) };
        let screen = full;
        let full = Rect { y: full.y + top.height, height: full.height - top.height - status.height, ..full };
        self.rows_at = if top.is_empty() { Vec::new() } else { vec![top.y, status.y] };
        self.draw_top(frame.buffer_mut(), top, p);
        self.draw_status(frame.buffer_mut(), status, p);
        // The Database panel on the right, half the screen at most, after a line; Lenz Code's view and the pane take
        // the rest.
        let panel_w = if self.sql.panel().shown { self.sql.panel().width.min(full.width / 2) } else { 0 };
        self.panel_at = Rect { x: full.right() - panel_w, width: panel_w, ..full };
        let area = if panel_w > 0 {
            self.draw_panel(frame.buffer_mut(), p);
            let line = Rect { x: self.panel_at.x - 1, width: 1, ..full };
            for y in line.y..line.bottom() { put(frame.buffer_mut(), Rect { y, height: 1, ..line }, "│", style(p.border, p.bg)); }
            Rect { width: full.width - panel_w - 1, ..full }
        } else { full };
        // An agent's panel at a side stands beside all of it.
        let view = area;
        let area = self.editor.0.beside_agents(view);
        // An open write transaction keeps a bar with Commit and Rollback at the bottom, whatever file is active.
        let area = match self.sql.transaction(self.editor.session()) {
            Some(_) if area.height >= 4 => {
                let bar = Rect { y: area.bottom() - 1, height: 1, ..area };
                self.tx_at = (bar, Vec::new());
                Rect { height: area.height - 1, ..area }
            }
            _ => { self.tx_at = (Rect::default(), Vec::new()); area }
        };
        // A dashboard is a page in place of its file's text, or in the pane's place under it.
        let (dashed, covers) = (self.sql.board(self.editor.session()).is_some(), self.sql.page_covers(self.editor.session()));
        let shown = !covers && (dashed || self.sql.results(self.editor.session()).is_some_and(|r| !r.statements.is_empty()));
        let empty = self.sql.connections().is_empty() && !self.starting();
        // The pane takes a share of the screen while the active file has results; Lenz Code keeps at least 3 rows.
        self.pane_room = area.height;
        let rows = if shown {
            self.sql.layout().pane_lines(f32::from(area.height), 3.0).round() as u16
        } else if empty { 2.min(area.height / 2) } else { 0 };
        let code = Rect { height: area.height - rows, ..area };
        let pane = Rect { y: code.bottom(), height: rows, ..area };
        self.pane_at = pane;
        // The panel's filter, drawn before, while it takes the keys.
        self.field_at = if self.sql.text_field(self.editor.session()).is_some_and(|v| v.field == TextField::PanelFilter) { self.panel_field_at } else { Rect::default() };
        self.form_at.clear();
        self.dialog_at.clear();
        self.tabs_at.clear();
        self.controls_at.clear();
        self.bar_edge = Rect::default();
        let focused = self.sql.dialog().is_none() && self.sql.area() == Area::Editor;
        self.page.at = Rect::default();
        let under = Rect { y: code.y + code.height.min(1), height: code.height.saturating_sub(1), ..code };
        let mut files = Some(self.editor.0.files()).filter(|f| !f.is_empty() && f.intersection(code) == *f).unwrap_or(under);
        let (mut tools, mut commands) = (Vec::new(), Vec::new());
        // A page is as large as the view's files: drawn again when that is another size than the last time.
        for again in [covers, false] {
            let mut parts;
            (parts, commands) = self.parts(code, p);
            parts.under = view.bottom() - code.bottom();
            if covers { parts.page = Some(self.page_over(files, view, p)); }
            tools = self.editor.0.draw(frame, view, focused, parts);
            let now = self.editor.0.files();
            if !again || now == files || now.is_empty() { break; }
            files = now;
        }
        if !self.tx_at.0.is_empty() && let Some((name, tx)) = self.sql.transaction(self.editor.session()).map(|(name, tx)| (name.to_owned(), tx)) {
            self.draw_tx(frame.buffer_mut(), self.tx_at.0, &name, tx, p);
        }
        self.bars_at.extend(tools.into_iter().zip(commands).map(|(r, c)| (r, bars::Press::Sql(c))));
        self.place_start(code, p);
        if dashed && shown { self.draw_page(frame.buffer_mut(), pane, p); }
        else if shown { self.draw_results(frame.buffer_mut(), pane, p); }
        else if !pane.is_empty() {
            fill(frame.buffer_mut(), pane, style(p.fg, p.header_bg));
            let title = " No connections yet ";
            put(frame.buffer_mut(), row(pane, 0), title, style(p.fg, p.header_bg).add_modifier(Modifier::BOLD));
            // Its first step as a button beside it.
            let button = format!(" {} ", Command::AddConnection.label());
            let x = pane.x + title.width() as u16 + 1;
            if x + button.width() as u16 <= pane.right() {
                let at = Rect { x, width: button.width() as u16, ..row(pane, 0) };
                put(frame.buffer_mut(), at, &button, look(Button::Main, p.header_bg, p));
                self.controls_at.push((at, Command::AddConnection));
            }
            put(frame.buffer_mut(), row(pane, 1), &format!(" {}", self.sql.connections_hint()), style(p.dim, p.header_bg));
        }
        self.dim_around(frame.buffer_mut(), view, Rect { height: view.bottom() - code.bottom(), y: code.bottom(), ..code }, p);
        self.draw_dialog(frame, screen, p);
        self.draw_field(frame, p);
    }

    /// The text field taking the keys, where the last draw put it: its text scrolled to its caret, its selection, and
    /// the terminal's cursor at the caret.
    fn draw_field(&mut self, frame: &mut Frame, p: &Palette) {
        let area = self.field_at.intersection(frame.area());
        let Some(view) = self.sql.text_field(self.editor.session()) else { return };
        if area.is_empty() { return; }
        let field = lenz_terminal_ui::Field { text: &view.shown, cursor: view.cursor, area, active: true };
        // The selection in the theme's text-selection colour, as the editor's.
        lenz_terminal_ui::paint(frame, field, style(p.fg, p.bg), style(p.fg, p.sel_bg));
        // An empty filter says what to type, after the caret.
        let hint = match view.field {
            TextField::PanelFilter => sql_core::panel::FILTER_PLACEHOLDER,
            TextField::MenuFilter => "Type a command's name",
            TextField::HistoryFilter | TextField::PickFilter => "Type to narrow the list",
            _ => "",
        };
        if view.shown.is_empty() && area.width > 1 { put(frame.buffer_mut(), Rect { x: area.x + 1, width: area.width - 1, ..area }, hint, style(p.dim, p.bg)); }
    }

    /// The write transaction's bar: Commit (dimmed when aborted) and Rollback at its right end, Rollback alone when
    /// both do not fit, then its connection and state in the room left.
    fn draw_tx(&mut self, buf: &mut Buffer, bar: Rect, name: &str, tx: Tx, p: &Palette) {
        let warn = style(p.error, p.header_bg);
        fill(buf, bar, warn);
        let label = |c: &Command| format!(" {} ", c.label());
        let both = label(&Command::Commit).width() + label(&Command::Rollback).width() + 1;
        let shown: &[Command] = if both <= usize::from(bar.width) { &[Command::Commit, Command::Rollback] } else { &[Command::Rollback] };
        let mut x = bar.right();
        let mut buttons = Vec::new();
        for command in shown.iter().rev() {
            let text = label(command);
            let w = (text.width() as u16).min(x - bar.x);
            x -= w;
            let ready = self.sql.ready(command, self.editor.session()).is_ok();
            let kind = match command { _ if !ready => Button::Off, Command::Commit => Button::Main, _ => Button::Plain };
            put(buf, Rect { x, width: w, ..bar }, &text, look(kind, p.header_bg, p));
            buttons.push((x..x + w, command.clone()));
            x = x.saturating_sub(1).max(bar.x);
        }
        let text = match tx { Tx::Aborted => format!(" Transaction on {name} aborted: Rollback "), _ => format!(" Transaction open on {name} ") };
        put(buf, Rect { width: x - bar.x, ..bar }, &text, warn.add_modifier(Modifier::BOLD));
        self.tx_at = (bar, buttons);
    }

    /// The panel's title with + (Add Connection) and × (hide), then its rows, scrolled to show the selection when it
    /// moved.
    fn draw_panel(&mut self, buf: &mut Buffer, p: &Palette) {
        let at = self.panel_at;
        fill(buf, at, style(p.fg, p.sidebar_bg));
        if at.height == 0 { return; }
        let title = row(at, 0);
        fill(buf, title, style(p.dim, p.header_bg));
        heading(buf, title, "Database", "", self.sql.area() == Area::Panel && self.sql.dialog().is_none(), p);
        // Each button dimmed while it cannot run.
        let tools = panel_tools(at.width);
        let first = at.right().saturating_sub(2 * tools.len() as u16);
        for (i, (glyph, command)) in tools.iter().enumerate() {
            let ready = self.sql.ready(command, self.editor.session()).is_ok();
            put(buf, Rect { x: first + 2 * i as u16, width: 2, ..title }, &format!("{glyph} "), style(if ready { p.fg } else { p.dim }, p.header_bg));
        }
        // The filter's row while it is open: its text (the placeholder while empty) and × at its end.
        self.panel_field_at = Rect::default();
        let head = if let Some(text) = self.sql.panel().filter() && at.height > 1 {
            let line = row(at, 1);
            fill(buf, line, style(p.fg, p.bg));
            let field = Rect { x: line.x + 1, width: line.width.saturating_sub(4), ..line };
            if text.is_empty() { put(buf, field, sql_core::panel::FILTER_PLACEHOLDER, style(p.dim, p.bg)); } else { put(buf, field, text, style(p.fg, p.bg)); }
            if line.width >= 4 { put(buf, Rect { x: line.right() - 2, width: 1, ..line }, "×", style(p.dim, p.bg)); }
            self.panel_field_at = field;
            2
        } else { 1 };
        let rows_at = Rect { y: at.y + head, height: at.height.saturating_sub(head), ..at };
        let page = usize::from(rows_at.height).max(1);
        let panel = self.sql.panel();
        let (len, selected, reveal) = (panel.rows().len(), panel.selected(), panel.reveal());
        self.panel_top = lenz_content::tree::scroll(self.panel_top, selected.unwrap_or(0), len, page, reveal != self.panel_seen && selected.is_some());
        (self.panel_seen, self.panel_page) = (reveal, page);
        let shown: Vec<_> = panel.rows().iter().enumerate().skip(self.panel_top).take(page).collect();
        // Glyphs only where Lenz Code's view draws them (its File Icons setting, `LENZ_ICONS`): plain marks otherwise.
        let nerd = self.editor.0.nerd_icons();
        let highlights: Vec<_> = shown.iter().map(|(_, r)| panel.highlight(&r.label)).collect();
        // A Production connection's row in the error colour.
        let tone = |r: &sql_core::panel::Row| match (&r.item, self.sql.color(&r.connection)) {
            (Item::Connection(_), _) if self.sql.production(&r.connection) => p.error,
            (Item::Connection(_), Some(c)) => c.rgb(),
            (Item::Problem, _) => p.error,
            _ => p.fg,
        };
        // A connection's Edit mark shows while the pointer is over its row or it is selected.
        let edit = |i: usize, r: &sql_core::panel::Row| r.is_connection() && (self.panel_hover == Some(i) || Some(i) == selected);
        let rows: Vec<_> = shown.iter().zip(&highlights).map(|((i, r), highlight)| Row {
            id: &r.id, depth: r.depth, label: &r.label, icon: r.icon(p), expanded: r.expanded, tone: tone(r), highlight, selected: Some(*i) == selected,
            marked: false, ends: [r.problem.as_ref().map(|_| ("!", p.error)), edit(*i, r).then_some((if nerd { EDIT_GLYPH } else { "✎" }, p.accent)), None, None],
            disabled: (r.item == Item::Note).then_some(""),
        }).collect();
        // Each column's type after its name, dimmed at the row's end, shortened to the room the name leaves.
        let details: Vec<_> = rows.iter().zip(&shown).map(|(row, (_, r))| (r.detail.as_str(), tree::label_x(row, nerd) + row.label.width() as u16)).collect();
        tree::paint(buf, rows_at, rows, p, self.sql.area() == Area::Panel, nerd);
        // A theme-coloured glyph in its own colour (the tree adapts brand colours, which only connections have).
        for (n, (i, r)) in shown.iter().enumerate().filter(|(_, (_, r))| nerd && !r.is_connection()) {
            let lit = Some(*i) == selected && self.sql.area() == Area::Panel;
            let x = rows_at.x + 3 + 2 * r.depth.min(20) as u16;
            if x < rows_at.right() && let Some(cell) = buf.cell_mut((x, rows_at.y + n as u16)) {
                cell.set_fg(Color::from_u32(r.icon_color(p, if lit { p.selected_bg } else { p.sidebar_bg })));
            }
        }
        for (n, (detail, label_end)) in details.into_iter().enumerate().take(usize::from(rows_at.height)) {
            if detail.is_empty() { continue; }
            // Two cells after the name, one before the panel's edge.
            let room = usize::from(rows_at.width.saturating_sub(label_end + 3));
            if room < 4 { continue; }
            let text = clip(detail, room);
            let x = rows_at.right() - 1 - text.width() as u16;
            buf.set_stringn(x, rows_at.y + n as u16, &text, room, Style::default().fg(Color::from_u32(p.dim)));
        }
    }

    /// The buttons of the staged edits: Apply (Allow Writes… while the connection is read-only), Discard and Preview.
    fn edit_buttons(&self, s: &Statement, p: &Palette) -> Vec<(String, Command, Style)> {
        if s.edits.is_empty() { return Vec::new(); }
        [Command::PreviewChanges, Command::DiscardEdits, self.sql.apply_control(self.editor.session())].into_iter().map(|command| {
            let label = match &command {
                Command::ApplyEdits => format!(" Apply {} ", s.edits.count()),
                Command::AllowWrites => format!(" {} ", Command::AllowWrites.label()),
                other => format!(" {} ", other.toolbar_label()),
            };
            let kind = if matches!(command, Command::ApplyEdits | Command::AllowWrites) { Button::Main } else { Button::Plain };
            (label, command, look(kind, p.header_bg, p))
        }).collect()
    }

    /// The heading with the active file's result tabs, its rows and time and its buttons, then the shown result: its error, or its grid,
    /// and its summary.
    fn draw_results(&mut self, buf: &mut Buffer, area: Rect, p: &Palette) {
        let Some(results) = self.sql.results(self.editor.session()) else { return };
        let Some(s) = results.shown() else { return };
        let base = style(p.fg, p.bg);
        fill(buf, area, base);
        let head = row(area, 0);
        // Lit under the pointer and while dragged: the heading resizes the pane.
        let lit = self.head_hover || self.dragging;
        let focused = self.sql.area() == Area::Results && self.sql.dialog().is_none();
        // The connection it ran on, when the file has another now.
        let elsewhere = self.sql.place(self.editor.session()).is_some_and(|c| c.name != results.connection);
        let mut x = heading(buf, head, "Results", if elsewhere { &results.connection } else { "" }, focused, p) + 1;
        let mut tabs_at = Vec::new();
        let mut controls_at = Vec::new();
        // The view's and the staged edits' buttons keep the right end, unless the shown tab needs it.
        let many = results.statements.len() > 3;
        let labels: Vec<_> = results.statements.iter().enumerate().map(|(n, r)| {
            let mark = match &r.state { State::Done => "✓", State::Failed(_) => "✗", State::Running => "…", State::Stopped => "■", State::Queued | State::Skipped => "–" };
            // A kept one is marked; the shown one's mark is a control after its label.
            format!(" {mark}{} {} ", if r.kept && n != results.shown { "◆" } else { "" }, clip(&r.title(), if many && n != results.shown { 10 } else { 18 }))
        }).collect();
        let keeps = s.kept || !s.rows.columns().is_empty();
        let tab_w = |n: usize| labels.get(n).map_or(0, |l| l.width() as u16) + if n == results.shown { 3 + if keeps { 2 } else { 0 } } else { 1 };
        let edits = self.edit_buttons(s, p);
        let edits_w = edits.iter().map(|(label, ..)| label.width() as u16 + 1).sum::<u16>();
        let views_w = if s.rows.columns().is_empty() { 0 } else { chart::CONTROLS + 1 };
        let free = head.right().saturating_sub(x + tab_w(results.shown));
        let mut end = head.right();
        if views_w > 0 && views_w + edits_w <= free {
            end -= views_w;
            chart::controls(&self.sql, self.editor.session(), s, buf, Rect { x: end, width: chart::CONTROLS, ..head }, p, &mut controls_at);
        }
        if edits_w > 0 && edits_w <= end.saturating_sub(head.right() - free) {
            end -= edits_w;
            let mut x = end;
            for (label, command, ink) in edits {
                let w = label.width() as u16;
                put(buf, Rect { x, width: w, ..head }, &label, ink);
                controls_at.push((Rect { x, width: w, ..head }, command));
                x += w + 1;
            }
        }
        // Each tab: its state, then its table's name or its statement cut short; the shown one, always in view, has a
        // × that closes it.
        let mut first = 0;
        while first < results.shown && x + (first..=results.shown).map(tab_w).sum::<u16>() > end { first += 1; }
        for (n, r) in results.statements.iter().enumerate().skip(first) {
            let shown = n == results.shown;
            let Some(label) = labels.get(n) else { break };
            let w = label.width() as u16;
            if x.saturating_add(tab_w(n) - 1) > end { break; }
            let st = if shown { style(p.fg, p.bg).add_modifier(Modifier::BOLD) } else { style(p.dim, p.header_bg) };
            let tone = match &r.state { State::Failed(_) => p.error, _ => if shown { p.fg } else { p.dim } };
            put(buf, Rect { x, width: w, ..head }, label, st.fg(Color::from_u32(tone)));
            tabs_at.push((x..x + w, n));
            x += w;
            if shown {
                // ◆ kept when its file runs again, ◇ not.
                if keeps {
                    put(buf, Rect { x, width: 2, ..head }, if s.kept { "◆ " } else { "◇ " }, style(if s.kept { p.accent } else { p.dim }, p.bg));
                    controls_at.push((Rect { x, width: 1, ..head }, Command::KeepResult));
                    x += 2;
                }
                put(buf, Rect { x, width: 2, ..head }, "× ", style(p.dim, p.bg));
                controls_at.push((Rect { x, width: 1, ..head }, Command::CloseResult(n)));
                x += 2;
            }
            x += 1;
        }
        // Its rows and time beside them where they fit; else, and for a chart, whose line follows the pointer, and for a
        // filter, on a line of their own at the bottom.
        let typing = self.sql.filtering(self.editor.session()).is_some();
        let summary = s.plot.as_ref().and_then(|plot| chart::readout(plot, self.hover).or_else(|| plot.mark_line(&s.mark.as_ref()?.0))).unwrap_or_else(|| s.line());
        let room = end.saturating_sub(x + 2);
        let foot = area.height >= 2 && (s.plot.is_some() || typing || !s.view.filter.is_empty() || summary.width() > usize::from(room));
        const DRAG: &str = "↕ drag · double-click: reset";
        let aside = if lit && usize::from(room) < DRAG.width() { "↕ drag" } else if lit { DRAG } else if foot { "" } else { &summary };
        put(buf, Rect { x: x + 1, width: room, ..head }, &clip(aside, usize::from(room)), style(if lit { p.fg } else { p.dim }, p.header_bg));
        if lit {
            let bg = Color::from_u32(mix(p.header_bg, p.accent, 0.3));
            for x in head.left()..head.right() { if let Some(cell) = buf.cell_mut((x, head.y)) && cell.bg == Color::from_u32(p.header_bg) { cell.set_bg(bg); } }
        }
        // An agent's answer says what it takes for granted, and opens in full; a pane too low for it keeps its rows.
        let chips = draw_chips(buf, area, s.chips(), p, &mut controls_at);
        let lines = if area.height >= 5 { s.lines(usize::from((area.height.saturating_sub(3 + chips)) / 2).max(1)) } else { Vec::new() };
        for (n, sql_core::plan::tab::Line { text: line, opens, warn }) in lines.iter().enumerate() {
            let at = row(area, 1 + chips + n as u16);
            let more = opens.as_ref().map_or(String::new(), |c| format!(" {} ", c.label()));
            let more_w = if usize::from(at.width) >= more.width() + 24 { more.width() as u16 } else { 0 };
            let mark = if *warn { "▲ " } else { "" };
            put(buf, at, &format!(" {}", clip(&format!("{mark}{line}"), usize::from((at.width - more_w).saturating_sub(2)))), base.fg(Color::from_u32(if *warn { p.fg } else { p.dim })));
            if *warn { buf.set_style(Rect { x: at.x + 1, width: 1.min(at.width.saturating_sub(1)), ..at }, base.fg(Color::from_u32(p.accent))); }
            put(buf, Rect { x: at.right() - more_w, width: more_w, ..at }, &more, parts::on(p));
            if let Some(command) = opens { controls_at.push((at, command.clone())); }
        }
        let above = 1 + lines.len() as u16 + chips;
        let content = Rect { y: area.y + above, height: area.height.saturating_sub(above + u16::from(foot)), ..area };
        let mut grid = None;
        self.cells_at.clear();
        let mut plot_at = None;
        match &s.state {
            State::Failed(e) => {
                for (n, line) in e.lines().take(usize::from(content.height)).enumerate() { put(buf, row(content, n as u16), &format!(" {line}"), base.fg(Color::from_u32(p.error))); }
            }
            _ if s.rows.columns().is_empty() => {}
            // The grid's scroll stays as it was, for the table's return.
            _ if s.plot.is_some() => if let Some(plot) = &s.plot {
                plot_at = chart::draw(&self.sql, self.editor.session(), s, plot, self.hover, &mut self.chart_first, buf, content, p, &mut controls_at, &mut self.bar_edge);
            },
            _ => grid = Some(draw_grid(buf, content, s, self.sql.area() == Area::Results, p, self.grid, &mut self.cells_at)),
        }
        // The cell typed in holds the text field.
        if let Some((row, column)) = self.sql.typing(self.editor.session())
            && let Some((at, _)) = self.cells_at.iter().find(|(_, c)| *c == Cell::Value(row, column)) {
            self.field_at = *at;
        }
        // The filter being typed is a text field after the summary.
        let filter = if typing { " · filter: ".to_owned() } else if !s.view.filter.is_empty() { format!(" · filter: {}", s.view.filter) } else { String::new() };
        if foot {
            let line = format!(" {summary}{filter}");
            put(buf, row(area, area.height - 1), &line, base.fg(Color::from_u32(p.dim)));
            // What can be done with the chart or its mark, at the line's end.
            if s.plot.is_some() && !typing {
                let last = row(area, area.height - 1);
                let labels = if s.mark.is_some() { vec![(format!(" {} ", Command::ShowTheseRows.label()), Command::ShowTheseRows), (" × ".to_owned(), Command::MarkChart(None))] }
                    else { vec![(format!(" {} ", Command::SaveChart.label()), Command::SaveChart)] };
                let mut x = last.right().saturating_sub(labels.iter().map(|l| l.0.width() as u16).sum()).max(last.x);
                for (label, command) in labels {
                    let at = Rect { x, width: (label.width() as u16).min(last.right() - x), ..last };
                    put(buf, at, &label, parts::on(p));
                    controls_at.push((at, command));
                    x = at.right();
                }
            }
            if typing { self.field_at = field_row(row(area, area.height - 1), Some(0), u16::try_from(line.width()).unwrap_or(u16::MAX)); }
        }
        self.tabs_at = tabs_at;
        self.controls_at = controls_at;
        // The pointer's value goes with the chart it was over.
        if plot_at.is_none() || plot_at != self.plot_at { self.hover = None; }
        self.plot_at = plot_at;
        if let Some((at, page)) = grid { (self.grid, self.grid_page) = (at, page); }
    }
}

/// Lenz SQL's command for `key`, by the keys [`Command::key`] names (the GUI's too, where the terminal reports them).
fn host_command(key: KeyEvent) -> Option<Command> {
    let mut label = String::new();
    if key.modifiers.contains(KeyModifiers::CONTROL) { label += "Ctrl+"; }
    if key.modifiers.contains(KeyModifiers::ALT) { label += "Alt+"; }
    if key.modifiers.contains(KeyModifiers::SHIFT) { label += "Shift+"; }
    label += &match key.code {
        KeyCode::F(n) => format!("F{n}"),
        KeyCode::Enter => "Enter".into(),
        KeyCode::Char(c @ '0'..='9') => c.to_string(),
        // A terminal says Shift with the letter's case, some with the modifier too.
        KeyCode::Char(c) if c.is_ascii_uppercase() && !key.modifiers.contains(KeyModifiers::SHIFT) => format!("Shift+{c}"),
        KeyCode::Char(c) if c.is_ascii_alphabetic() => c.to_ascii_uppercase().to_string(),
        _ => return None,
    };
    [Command::ShowCommands, Command::Run, Command::RunFile, Command::Stop, Command::SwitchArea, Command::FocusPanel, Command::AskAgent].into_iter()
        .find(|c| c.key(true) == Some(&label) || c.key(false) == Some(&label))
}

/// A place in the drawn grid: a value (row in the view's order, column), a row number, a column header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cell {
    Value(usize, usize),
    Row(usize),
    Head(usize),
}

/// The line above a comparison (how many rows changed, are new, gone or the same, each showing those rows alone, then what
/// rows are matched by and what is left out) or a plan. Two lines in a narrow pane that has the height; a pane too low keeps its
/// rows. Returns the lines drawn.
fn draw_chips(buf: &mut Buffer, area: Rect, chips: Vec<sql_core::diff::Chip>, p: &Palette, controls: &mut Vec<(Rect, Command)>) -> u16 {
    if chips.is_empty() { return 0; }
    let most: u16 = match area.height { 0..5 => return 0, 5..9 => 1, _ => 2 };
    let (mut x, mut line) = (area.x, 1);
    for chip in chips {
        let tone = match chip.mark {
            sql_core::table::Mark::Edited => p.status[2],
            sql_core::table::Mark::Added => p.status[0],
            sql_core::table::Mark::Deleted => p.error,
            sql_core::table::Mark::None if chip.command.is_some() => p.fg,
            sql_core::table::Mark::None => p.dim,
        };
        let label = format!(" {} ", chip.label);
        let w = label.width() as u16;
        if x > area.x && x.saturating_add(w) > area.right() { if line == most { break; } (x, line) = (area.x, line + 1); }
        let at = Rect { x, y: area.y + line, width: w.min(area.right().saturating_sub(x)), height: 1 };
        put(buf, at, &clip(&label, usize::from(at.width)), if chip.on { parts::on(p) } else { style(tone, p.bg) });
        if let Some(command) = chip.command { controls.push((at, command)); }
        x = at.right() + 1;
    }
    line
}

/// The result as a table: a header row of names with dimmed types, a row-number column, `│` between columns,
/// numbers right-aligned, NULL dimmed, the selected rectangle highlighted. The rows follow the cursor when it moved
/// since `scroll` (statement, first row, first column, cursor) was drawn; returns them as now drawn, with the rows
/// shown, and records where values, row numbers and headers went in `cells`.
fn draw_grid(buf: &mut Buffer, area: Rect, s: &Statement, active: bool, p: &Palette, scroll: (u64, usize, usize, (usize, usize)), cells: &mut Vec<(Rect, Cell)>) -> ((u64, usize, usize, (usize, usize)), usize) {
    if area.height < 2 || area.width == 0 { return (scroll, 1); }
    let base = style(p.fg, p.bg);
    let (dim, line) = (base.fg(Color::from_u32(p.dim)), base.fg(Color::from_u32(p.border)));
    let head_style = style(p.fg, p.header_bg);
    let picked = Color::from_u32(if active { p.sel_bg } else { p.selected_bg });
    let shown = usize::from(area.height - 1);
    let (row_at, column_at) = s.cursor;
    let same = scroll.0 == s.id;
    let (mut top, mut left) = if same { (scroll.1, scroll.2) } else { (0, 0) };
    if !same || scroll.3 != s.cursor {
        if row_at < top { top = row_at; }
        if row_at >= top + shown { top = row_at + 1 - shown; }
        left = left.min(column_at);
    }
    top = top.min(s.order.len().saturating_sub(shown));
    let columns = s.rows.columns();
    // A column's marks after its type: its place in the primary key, a reference, a column filter.
    let marks = |c: usize| -> String {
        let role = match s.column_role(c) {
            Some(sql_core::table::Role::Key(_)) => " PK",
            Some(sql_core::table::Role::Reference(_)) => " FK",
            _ => "",
        };
        format!("{role}{}", if s.view.columns.contains_key(&c) { " ▿" } else { "" })
    };
    let width_of = |c: usize| -> usize {
        let head = columns[c].name.width() + 1 + s.rows.type_label(c).width() + 1 + marks(c).width();
        s.order.iter().skip(top).take(shown).filter_map(|&r| Some(s.written(s.shown_value(r, c)?).width() + s.was(r, c).map_or(0, |v| v.display().width() + 3))).chain([head]).max().unwrap_or(4).clamp(s.width(c).map_or(4, |w| w.0), s.width(c).map_or(30, |w| w.1))
    };
    let rows_drawn = shown.min(s.order.len().saturating_sub(top));
    let number_w = (top + rows_drawn).max(1).to_string().len() as u16;
    // The row numbers, then a line; the header row has the full width.
    fill(buf, Rect { height: 1, ..area }, head_style);
    for n in 0..rows_drawn {
        let y = area.y + 1 + n as u16;
        let label = format!("{:>w$}", top + n + 1, w = usize::from(number_w));
        buf.set_stringn(area.x, y, label, usize::from(number_w), dim);
        buf.set_stringn(area.x + number_w, y, "│", 1, line);
        cells.push((Rect { x: area.x, y, width: number_w, height: 1 }, Cell::Row(top + n)));
    }
    // The cursor's column stays in view when it moved.
    let room = usize::from(area.width.saturating_sub(number_w + 1));
    if !same || scroll.3 != s.cursor {
        loop {
            let used: usize = (left..=column_at.min(columns.len().saturating_sub(1))).map(|c| width_of(c) + 3).sum();
            if used <= room || left >= column_at { break; }
            left += 1;
        }
    }
    let mut x = area.x + number_w + 2;
    for (c, column) in columns.iter().enumerate().skip(left) {
        if x >= area.right() { break; }
        let w = width_of(c) as u16;
        let room = area.right() - x;
        let sort = match s.view.sort { Some((sc, true)) if sc == c => "↑", Some((sc, false)) if sc == c => "↓", _ => "" };
        let name = format!("{}{sort}", column.name);
        // A computed column's name in italics: it does not edit.
        let name_style = match s.column_role(c) { Some(sql_core::table::Role::Computed) => head_style.add_modifier(Modifier::ITALIC), _ => head_style.add_modifier(Modifier::BOLD) };
        buf.set_stringn(x, area.y, &name, usize::from(w.min(room)), name_style);
        let after = x.saturating_add(name.width() as u16 + 1);
        let end = x + w.min(room);
        if after < end { buf.set_stringn(after, area.y, s.rows.type_label(c), usize::from(end - after), head_style.fg(Color::from_u32(p.dim))); }
        let marked = after.saturating_add(s.rows.type_label(c).width() as u16);
        if marked < end { buf.set_stringn(marked, area.y, marks(c), usize::from(end - marked), head_style.fg(Color::from_u32(p.accent))); }
        cells.push((Rect { x, y: area.y, width: w.min(room), height: 1 }, Cell::Head(c)));
        let numeric = s.rows.numeric(c);
        for (n, &r) in s.order.iter().skip(top).take(shown).enumerate() {
            let Some(value) = s.shown_value(r, c) else { continue };
            // A comparison's changed value after the one it was.
            let text = s.was(r, c).map_or_else(|| s.written(value), |was| format!("{} → {}", was.display(), value.display()).into());
            let text = clip(&text, usize::from(w));
            let pad = usize::from(w).saturating_sub(text.width());
            let cell = if numeric { format!("{}{text}", " ".repeat(pad)) } else { format!("{text}{}", " ".repeat(pad)) };
            let mut st = if matches!(value, sql_core::result::Value::Null) { dim.add_modifier(Modifier::ITALIC) } else { base };
            // A staged value in the strings' colour and underlined, a row to delete struck through in the error colour.
            match s.mark(r, c) {
                // A comparison's changed value in the changed files' colour.
                sql_core::table::Mark::Edited if s.diff.is_some() => st = st.fg(Color::from_u32(p.status[2])),
                sql_core::table::Mark::Edited => st = st.fg(Color::from_u32(p.syntax.string)).add_modifier(Modifier::UNDERLINED),
                sql_core::table::Mark::Deleted => st = st.fg(Color::from_u32(p.error)).add_modifier(Modifier::CROSSED_OUT),
                // A row to insert in the added files' colour.
                sql_core::table::Mark::Added => st = st.fg(Color::from_u32(p.status[0])),
                sql_core::table::Mark::None => {}
            }
            if s.selected(top + n, c) { st = st.bg(picked); }
            let y = area.y + 1 + n as u16;
            buf.set_stringn(x, y, cell, usize::from(w.min(room)), st);
            if let Some(part) = s.bar(r, c) && !s.selected(top + n, c) {
                let bar = (part * f32::from(w)).round() as u16;
                buf.set_style(Rect { x, y, width: bar.min(room), height: 1 }, Style::new().bg(Color::from_u32(mix(p.bg, p.accent, 0.3))));
            }
            cells.push((Rect { x, y, width: w.min(room), height: 1 }, Cell::Value(top + n, c)));
            if x + w + 1 < area.right() { buf.set_stringn(x + w + 1, y, "│", 1, line); }
        }
        x = x.saturating_add(w + 3);
    }
    ((s.id, top, left, s.cursor), shown)
}

impl App {
    fn draw_dialog(&mut self, frame: &mut Frame, area: Rect, p: &Palette) {
        self.close_at = Rect::default();
        let Some(open) = self.sql.dialog().cloned() else { return };
        let close_cell = std::cell::Cell::new(Rect::default());
        self.draw_open(frame, area, p, &open, &close_cell);
        self.close_at = close_cell.get();
    }

    fn draw_open(&mut self, frame: &mut Frame, area: Rect, p: &Palette, open: &Dialog, close_cell: &std::cell::Cell<Rect>) {
        let base = style(p.fg, p.status_bg);
        let selected = parts::on(p);
        let width = text_width(area);
        let nerd = self.editor.0.nerd_icons();
        let close = close_cell;
        // A list's rows; the `field` row (its index and label's width) has its label alone on its first line, for the
        // text field drawn there, and its reason under it. Returns where the field goes, if in view.
        let list = |rows: Vec<(String, bool)>, at: usize, title: &str, field: Option<(usize, u16)>, keys: &[(&str, &str)], frame: &mut Frame| {
            let (mut lines, mut chosen, mut field_line) = (Vec::new(), 0..0, None);
            for (i, (text, enabled)) in rows.into_iter().enumerate() {
                let style = if i == at { selected } else { base };
                let style = if enabled { style } else { style.fg(Color::from_u32(p.dim)) };
                let start = lines.len();
                if field.is_some_and(|(row, _)| row == i) {
                    let (label, why) = text.split_once('\n').unwrap_or((&text, ""));
                    lines.push(Line::styled(label.to_owned(), style));
                    if !why.is_empty() { lines.extend(wrap_words(why, width).into_iter().map(|line| Line::styled(line, style))); }
                    field_line = Some(start);
                } else {
                    lines.extend(wrap_words(&text, width).into_iter().map(|line| Line::styled(line, style)));
                }
                if i == at { chosen = start..lines.len(); }
            }
            let inner = dialog(frame, area, title, lines.len().max(1), keys, p, close);
            // The selected row stays in view however short the box: all of it, else its first line.
            let first = chosen.end.saturating_sub(usize::from(inner.height)).min(chosen.start);
            frame.render_widget(Paragraph::new(lines.split_off(first.min(lines.len()))).style(base), inner);
            current(frame.buffer_mut(), inner, chosen.start - first..chosen.end - first, p);
            match (field, field_line) {
                (Some((_, x)), Some(line)) => field_row(inner, line.checked_sub(first), x),
                _ => Rect::default(),
            }
        };
        let text_field = self.sql.text_field(self.editor.session()).map(|v| v.field);
        let session = self.editor.session();
        match &open {
            Dialog::RowMenu { selected: at } => {
                // A box at the right-click, or under the selected row from a key, kept inside the screen; a row it
                // cannot run now is dimmed, its reason the notice once picked.
                let Some((name, rows)) = self.sql.row_menu(session) else { return };
                let anchor = self.menu_at.unwrap_or_else(|| {
                    let row = self.sql.panel().selected().unwrap_or(0).saturating_sub(self.panel_top);
                    (self.panel_at.x + 2, self.panel_at.y + 2 + row as u16)
                });
                let rows = rows.into_iter().map(|(c, ready)| (c.label().to_owned(), None, ready.is_ok())).collect();
                self.menu_box = popup(frame, area, &name, rows, *at, anchor, p);
            }
            Dialog::GridMenu { selected: at } => {
                // At the right-click, or under the cursor's cell from a key; each row with its key in the grid.
                let Some(s) = self.sql.results(session).and_then(|r| r.shown()) else { return };
                let name = s.rows.columns().get(s.cursor.1).map_or(String::new(), |c| c.name.clone());
                let anchor = self.menu_at.unwrap_or_else(|| {
                    self.cells_at.iter().find(|(_, c)| *c == Cell::Value(s.cursor.0, s.cursor.1)).map_or((self.pane_at.x + 4, self.pane_at.y + 2), |(r, _)| (r.x, r.y + 1))
                });
                let rows = self.sql.grid_menu().iter().map(|c| (c.label().to_owned(), c.grid_key(), self.sql.ready(c, session).is_ok())).collect();
                self.menu_box = popup(frame, area, &name, rows, *at, anchor, p);
            }
            Dialog::Commands { selected: at, .. } => {
                // The filter, then the commands under their groups' headings, each with its key at the right; one
                // that cannot run now dimmed with its reason. The box keeps the whole menu's height as it narrows.
                let menu = self.sql.menu(session);
                let mut lines: Vec<Line> = Vec::new();
                let (mut group, mut chosen, mut picks) = ("", 0..1, Vec::new());
                for (i, (c, ready)) in menu.iter().enumerate() {
                    let name = sql_core::menu_group(c);
                    if name != group {
                        group = name;
                        lines.push(rule(name, width, p));
                    }
                    let st = if i == *at { selected } else { base };
                    let st = if ready.is_ok() { st } else { st.fg(Color::from_u32(p.dim)) };
                    let label = match ready { Ok(()) => format!("  {}", c.label()), Err(why) => format!("  {} — {why}", c.label()) };
                    let key = c.shortcut(true).filter(|k| k.width() <= 12).unwrap_or_default();
                    let start = lines.len();
                    if label.width() + key.width() < width {
                        let pad = width - label.width() - key.width();
                        lines.push(Line::from(vec![ratatui::text::Span::styled(format!("{label}{}", " ".repeat(pad)), st),
                            ratatui::text::Span::styled(key, st.fg(Color::from_u32(p.dim)))]));
                    } else {
                        lines.extend(wrap_words(label.trim_start(), width.saturating_sub(2).max(1)).into_iter().map(|l| Line::styled(format!("  {l}"), st)));
                    }
                    picks.push((start, i));
                    if i == *at { chosen = start..lines.len(); }
                }
                if menu.is_empty() { lines.push(Line::styled("No command has these words", base.fg(Color::from_u32(p.dim)))); }
                let groups = MENU.iter().map(sql_core::menu_group).collect::<std::collections::BTreeSet<_>>().len();
                let (field, body, first) = filter_list(frame, area, "SQL Commands", lines, chosen, MENU.len() + groups, Some(nerd),
                    &[("Enter", "runs"), ("↑↓", "choose"), ("Esc", "closes")], p, close);
                self.field_at = field;
                self.dialog_at = picks.into_iter().filter_map(|(line, i)| {
                    let at = line.checked_sub(first).filter(|l| *l < usize::from(body.height))?;
                    Some((Rect { y: body.y + at as u16, height: 1, ..body }, Command::MenuPick(i)))
                }).collect();
            }
            Dialog::Pages { title, pages, page } => {
                // The pages' tabs, a rule, the page's text highlighted and scrolled, then the keys. The box keeps the
                // longest page's height as the pages turn.
                let dim = base.fg(Color::from_u32(p.dim));
                let Some(shown_page) = pages.get(*page) else { return };
                let wrapped = |text: &str| text.lines().map(|l| wrap(l, width).len()).sum::<usize>();
                let tallest = pages.iter().map(|pg| wrapped(&pg.text)).max().unwrap_or(0);
                let spans = self.spans_of(&shown_page.text, shown_page.lang);
                let body = styled_lines(&shown_page.text, &spans, width, base, p);
                let inner = dialog(frame, area, title, tallest + 2, &[("Tab", "next page"), ("1–9", "a page"), ("↑↓ PgUp PgDn", "scroll"), ("Esc", "closes")], p, close);
                let mut tabs = Vec::new();
                let mut x = inner.x;
                self.dialog_at.clear();
                for (i, pg) in pages.iter().enumerate() {
                    let label = format!(" {} ", pg.label);
                    let w = (label.width() as u16).min(inner.right().saturating_sub(x));
                    if w == 0 { break; }
                    tabs.push(ratatui::text::Span::styled(label, if i == *page { selected.add_modifier(Modifier::BOLD) } else { dim }));
                    tabs.push(ratatui::text::Span::styled(" ", base));
                    self.dialog_at.push((Rect { x, y: inner.y, width: w, height: 1 }, Command::ShowPage(i)));
                    x = x.saturating_add(w + 1);
                }
                let room = usize::from(inner.height).saturating_sub(2);
                self.dialog_page = room.max(1);
                self.dialog_max = body.len().saturating_sub(room);
                self.dialog_top = self.dialog_top.min(self.dialog_max);
                let mut lines = vec![Line::from(tabs), rule("", width, p)];
                lines.extend(body.into_iter().skip(self.dialog_top).take(room));
                frame.render_widget(Paragraph::new(lines).style(base), inner);
            }
            Dialog::Diagram(d) => {
                // Each table as a heading and its columns: ⚷ a key's, → a reference's with what it references; the
                // selected table highlighted and kept in view.
                let (dim, accent) = (base.fg(Color::from_u32(p.dim)), base.fg(Color::from_u32(p.accent)));
                let mut lines: Vec<Line> = Vec::new();
                let (mut chosen, mut heads) = (0..1, Vec::new());
                for (i, t) in d.tables.iter().enumerate() {
                    let start = lines.len();
                    let head = format!(" {} {}{}", if t.view { "◇" } else { "▣" }, t.name, if t.view { " (view)" } else { "" });
                    let st = if i == d.selected { selected.add_modifier(Modifier::BOLD) } else { accent.add_modifier(Modifier::BOLD) };
                    lines.push(Line::styled(clip(&head, width).into_owned(), st));
                    heads.push((start, i));
                    let name_w = t.columns.iter().map(|c| c.0.width()).max().unwrap_or(0).min(24);
                    for (name, ty, key, fk) in &t.columns {
                        let target = d.links.iter().find(|((from, column), _)| *from == i && column == name)
                            .and_then(|(_, (to, column))| d.tables.get(*to).map(|t| format!(" → {}.{column}", t.name)));
                        let mark = if *key { "⚷" } else if *fk { "→" } else { " " };
                        let text = format!("   {mark} {:name_w$}  {ty}", clip(name, name_w));
                        let mut spans = vec![ratatui::text::Span::styled(clip(&text, width).into_owned(), if *key { base.add_modifier(Modifier::BOLD) } else { base })];
                        if let Some(target) = target.filter(|t| text.width() + t.width() <= width) { spans.push(ratatui::text::Span::styled(target, dim)); }
                        lines.push(Line::from(spans));
                    }
                    if i == d.selected { chosen = start..lines.len(); }
                    lines.push(Line::raw(""));
                }
                let title = format!("{} · {} tables · {} references", d.title, d.tables.len(), d.links.len());
                lines.pop();
                let inner = dialog(frame, area, &title, lines.len(), &[("Enter", "opens the table"), ("↑↓", "choose"), ("Esc", "closes")], p, close);
                let room = usize::from(inner.height);
                let first = chosen.end.saturating_sub(room).min(chosen.start);
                let shown: Vec<Line> = lines.into_iter().skip(first).take(room).collect();
                frame.render_widget(Paragraph::new(shown).style(base), inner);
                current(frame.buffer_mut(), inner, chosen.start - first..chosen.start - first + 1, p);
                self.dialog_at = heads.into_iter().filter_map(|(line, i)| {
                    let at = line.checked_sub(first).filter(|l| *l < room)?;
                    Some((Rect { y: inner.y + at as u16, height: 1, ..inner }, Command::MenuSelect(i)))
                }).collect();
            }
            Dialog::Connections { selected: at, to } => {
                let rows = self.sql.connection_choices().into_iter().map(|(label, ready)| match ready {
                    Ok(()) => (label, true),
                    Err(why) => (format!("{label} — {why}"), false),
                }).collect();
                list(rows, *at, &to.title(), None, CHOOSE, frame);
            }
            Dialog::Schemas { selected: at, .. } | Dialog::AgentConnections { selected: at } | Dialog::MatchBy { selected: at, .. } => {
                let (title, rows) = self.sql.checklist(session).unwrap_or_default();
                let rows = rows.into_iter().map(|(label, checked)| (match checked {
                    Some(true) => format!("[x] {label}"),
                    Some(false) => format!("[ ] {label}"),
                    None => label,
                }, true)).collect();
                list(rows, *at, &title, None, &[("Space", "switches"), ("↑↓", "choose"), ("Esc", "closes")], frame);
            }
            Dialog::RunTargets { .. } => {
                let width = usize::from(area.width.saturating_sub(16)).clamp(20, 90);
                let (labels, at) = self.sql.run_targets(session, width).unwrap_or_default();
                list(labels.into_iter().map(|label| (label, true)).collect(), at, "Run", None, &[("Enter", "runs"), ("↑↓", "choose"), ("Esc", "closes")], frame);
            }
            Dialog::Delete { selected: at, name, .. } => {
                let rows = self.sql.delete_choices(session).iter().map(|(label, ready)| match ready {
                    Ok(()) => (label.to_string(), true),
                    Err(why) => (format!("{label} — {why}"), false),
                }).collect();
                list(rows, *at, &format!("Delete {name}"), None, CHOOSE, frame);
            }
            Dialog::Chart { .. } | Dialog::Export(_) | Dialog::Compare(_) => {
                let Some((title, rows, at)) = self.sql.choices(session) else { return };
                // Export's path and Compare's folder: their label, then the field.
                let row = match text_field { Some(TextField::ExportPath) => Some(0), Some(TextField::CompareFolder) => Some(2), _ => None };
                let mut label_w = 0;
                let rows = rows.into_iter().enumerate().map(|(i, (label, ready))| {
                    let label = if Some(i) == row {
                        let label = format!("{}: ", label.split_once(": ").map_or(label.as_str(), |(head, _)| head));
                        label_w = label.width() as u16;
                        match ready { Ok(()) => return (label, true), Err(why) => return (format!("{label}\n— {why}"), false) }
                    } else { label };
                    match ready {
                        Ok(()) => (label, true),
                        Err(why) => (format!("{label} — {why}"), false),
                    }
                }).collect();
                self.field_at = list(rows, at, &title, row.map(|r| (r, label_w)), &[("Enter", "selects"), ("←→", "changes"), ("↑↓", "move"), ("Esc", "closes")], frame);
            }
            Dialog::Form(form) => {
                let (dim, error) = (base.fg(Color::from_u32(p.dim)), base.fg(Color::from_u32(p.error)));
                let mut lines: Vec<Line> = wrap_words(form.note(), width).into_iter().map(|l| Line::styled(l, dim)).collect();
                lines.push(Line::raw(""));
                let (mut chosen, mut rows) = (0..0, Vec::new());
                // The labels' column, narrowed in a narrow box and left out where fewer than 4 cells would be left
                // of it: the values keep at least 8.
                let label_w = match 15.min(width.saturating_sub(8)) { w if w < 4 => 0, w => w };
                let room = width.saturating_sub(label_w).max(1);
                // A row: its label and value, wrapped beside the label; the focused row is kept in view.
                let mut field = |lines: &mut Vec<Line>, label: &str, value: &str, stop: Stop, ready: bool, below: Option<(String, Style)>, extra: Vec<Line<'static>>| {
                    let style = if form.focus == stop { selected } else if ready { base } else { dim };
                    let start = lines.len();
                    let label = clip(label, label_w.saturating_sub(1));
                    for (n, part) in wrap(value, room).into_iter().enumerate() {
                        let head = if n == 0 { label.as_ref() } else { "" };
                        lines.push(Line::styled(format!("{head:<label_w$}{part}"), style));
                    }
                    // The Database dropdown, open, under its field.
                    lines.extend(extra);
                    if let Some((text, st)) = below { lines.extend(wrap_words(&text, room).into_iter().map(|l| Line::styled(format!("{:label_w$}{l}", ""), st))); }
                    if form.focus == stop { chosen = start..lines.len(); }
                    rows.push((start, stop, style));
                };
                field(&mut lines, "Kind", &format!("‹ {} › {}", form.kind.label(), form.kind.description()), Stop::Kind, true, None, Vec::new());
                let mut section = "";
                for f in form.fields() {
                    // Each part of the form under its heading.
                    if f.section() != section {
                        section = f.section();
                        lines.push(rule(section, width, p));
                    }
                    let ready = form.field_ready(*f);
                    let below = match (form.error(*f), ready) {
                        (Some(e), _) => Some((e.to_owned(), error)),
                        (None, Err(why)) => Some((why.to_owned(), dim)),
                        (None, Ok(())) => form.hint(*f).map(|h| (h.to_owned(), dim)),
                    };
                    // A text field is drawn over its row's first line, beside its label.
                    let value = match form.choices(*f) {
                        Some(_) => format!("‹ {} ›", form.value(*f)),
                        None => String::new(),
                    };
                    let extra = match form.picking.filter(|_| *f == Field::Database) {
                        Some(at) => form.databases.iter().enumerate().map(|(i, name)| {
                            let (mark, st) = if i == at { ("▸ ", selected) } else { ("  ", base.fg(Color::from_u32(p.accent))) };
                            Line::styled(format!("{:label_w$}{mark}{}", "", clip(name, room.saturating_sub(2))), st)
                        }).collect(),
                        None => Vec::new(),
                    };
                    field(&mut lines, f.label(), &value, Stop::Field(*f), ready.is_ok(), below, extra);
                }
                lines.push(Line::raw(""));
                match &form.test {
                    Probe::Idle => {}
                    Probe::Testing(_) => lines.push(Line::styled("Testing…", dim)),
                    Probe::Passed(text) => lines.extend(wrap(text, width).into_iter().map(|l| Line::styled(l, base))),
                    Probe::Failed(e) => lines.extend(wrap_words(&format!("Test failed: {e}"), width).into_iter().map(|l| Line::styled(l, error))),
                }
                if let Some(e) = &form.refused { lines.extend(wrap_words(e, width).into_iter().map(|l| Line::styled(l, error))); }
                let buttons_at = lines.len();
                if matches!(form.focus, Stop::Test | Stop::Save | Stop::Cancel) { chosen = buttons_at..buttons_at + 1; }
                lines.push(Line::raw(""));
                let choice = match form.focus { Stop::Kind => true, Stop::Field(f) => form.choices(f).is_some(), _ => false };
                let enter = match form.focus { Stop::Test => "tests", Stop::Cancel => "closes", _ => "saves" };
                let keys: &[(&str, &str)] = if form.picking.is_some() { CHOOSE }
                    else if form.focus == Stop::Field(Field::Database) { &[("Enter", enter), ("Tab", "next"), ("F4", "lists databases"), ("Esc", "closes")] }
                    else if choice { &[("Enter", enter), ("Tab", "next"), ("←→", "changes"), ("Esc", "closes")] }
                    else { &[("Enter", enter), ("Tab", "next"), ("Esc", "closes")] };
                let inner = dialog(frame, area, form.title(), lines.len(), keys, p, close);
                let first = chosen.end.saturating_sub(usize::from(inner.height)).min(chosen.start);
                frame.render_widget(Paragraph::new(lines.split_off(first.min(lines.len()))).style(base), inner);
                if form.picking.is_none() && chosen.start < buttons_at { current(frame.buffer_mut(), inner, chosen.start - first..chosen.start - first + 1, p); }
                // Each row in view takes clicks; a text field's cells come after its row, so a click finds them
                // first from the end. The others' text is drawn from its start, as the window draws it.
                for (line, stop, style) in rows {
                    let row = field_row(inner, line.checked_sub(first), 0);
                    if row.is_empty() { continue; }
                    self.form_at.push((row, stop, None));
                    let Stop::Field(f) = stop else { continue };
                    if form.choices(f).is_some() { continue; }
                    let cells = Rect { x: row.x + label_w as u16, width: row.width.saturating_sub(label_w as u16), ..row };
                    if text_field == Some(TextField::Form(f)) { self.field_at = cells; continue; }
                    let start = lenz_content::field_edit::Cursor { caret: Some(0), anchor: None };
                    // A value wider than its cells, a long path most often, ends in an ellipsis until the field is focused.
                    let shown = form.shown(f);
                    let shown = lenz_content::display::field_clip(&shown, usize::from(cells.width));
                    // A field to type in is a field to see.
                    let ink = if form.field_ready(f).is_ok() { self::style(p.fg, p.bg) } else { style };
                    lenz_terminal_ui::paint(frame, lenz_terminal_ui::Field { text: &shown, cursor: start, area: cells.intersection(frame.area()), active: false }, ink, ink);
                    self.form_at.push((cells, stop, Some(start)));
                }
                let row = field_row(inner, buttons_at.checked_sub(first), 0);
                let look = |b: Stop, kind| (b.label(), form.focus == b, if form.stop_ready(b).is_ok() { kind } else { Button::Off });
                let cells = buttons(frame, row, &[look(Stop::Test, Button::Plain), look(Stop::Cancel, Button::Plain), look(Stop::Save, Button::Main)], p);
                self.form_at.extend(cells.into_iter().zip([Stop::Test, Stop::Cancel, Stop::Save]).map(|(cell, stop)| (cell, stop, None)));
            }
            Dialog::AllowWrites { name, .. } => {
                let mut lines: Vec<Line> = wrap_words(&format!("{name} is tagged Production. Type its name to allow writes; its statements then run in a \
                    transaction until Commit or Rollback."), width).into_iter().map(|l| Line::styled(l, base.fg(Color::from_u32(p.readable_on(p.error, p.status_bg))))).collect();
                lines.push(Line::raw(""));
                let name_at = lines.len();
                lines.push(Line::styled("Name: ", base));
                let inner = dialog(frame, area, &format!("Allow Writes on {name}"), lines.len(), &[("Enter", "allows writes"), ("Esc", "keeps it read-only")], p, close);
                // The name stays in view however short the box.
                let first = if lines.len() > usize::from(inner.height) { name_at } else { 0 };
                frame.render_widget(Paragraph::new(lines.split_off(first)).style(base), inner);
                self.field_at = field_row(inner, name_at.checked_sub(first), "Name: ".width() as u16);
            }
            Dialog::Pick(pk) => {
                let Some((title, rows, at)) = self.sql.pick(session) else { return };
                // One line a row, cut to the box: a click finds its row by its line.
                let dim = |st: Style| st.fg(Color::from_u32(p.dim));
                // The names stand under each other, whatever number of colours is before them.
                let most = rows.iter().map(|r| r.inks.list(p).len()).max().unwrap_or(0);
                let lines: Vec<Line> = rows.iter().enumerate().map(|(i, r)| {
                    let st = if i == at { selected } else { base };
                    let inks = r.inks.list(p);
                    let mut spans: Vec<_> = inks.iter().map(|c| ratatui::text::Span::styled("■", st.fg(Color::from_u32(*c)))).collect();
                    if most > 0 { spans.push(ratatui::text::Span::styled(" ".repeat(most + 1 - inks.len()), st)); }
                    let width = width.saturating_sub(if most > 0 { most + 1 } else { 0 });
                    let (st, about) = match r.ready { Ok(()) => (st, r.detail.as_str()), Err(why) => (dim(st), why) };
                    let label = clip(&r.label, width).into_owned();
                    let room = width.saturating_sub(label.width() + 2);
                    let about = if about.is_empty() || room < 4 { String::new() } else { format!("  {}", clip(about, room)) };
                    spans.extend([ratatui::text::Span::styled(label, st), ratatui::text::Span::styled(about, dim(st))]);
                    Line::from(spans)
                }).collect();
                let keys: &[(&str, &str)] = match pk.kind {
                    PickKind::Snippets => &[("Enter", "inserts"), ("Del", "removes"), ("↑↓", "choose"), ("Esc", "closes")],
                    PickKind::Sessions => &[("Enter", "cancels its query"), ("Del", "ends the session"), ("↑↓", "choose"), ("Esc", "closes")],
                    _ => CHOOSE,
                };
                let filtered = pk.kind != PickKind::CopyAs;
                let (n, wants) = (rows.len(), rows.len().max(1));
                let (field, body, first) = filter_list(frame, area, &title, lines, at..at + 1, wants, filtered.then_some(nerd), keys, p, close);
                if filtered { self.field_at = field; }
                self.dialog_at = (0..n).filter_map(|i| {
                    let line = i.checked_sub(first).filter(|l| *l < usize::from(body.height))?;
                    Some((Rect { y: body.y + line as u16, height: 1, ..body }, Command::MenuPick(i)))
                }).collect();
            }
            Dialog::Prompt(pr) => {
                let dim = base.fg(Color::from_u32(p.dim));
                let mut lines: Vec<Line> = wrap_words(&pr.note, width).into_iter().filter(|l| !l.is_empty()).map(|l| Line::styled(l, dim)).collect();
                if !lines.is_empty() { lines.push(Line::raw("")); }
                let label_w = pr.fields.iter().map(|f| f.label.width()).max().unwrap_or(0).min(width / 2) + 2;
                let mut rows = Vec::new();
                for (i, f) in pr.fields.iter().enumerate() {
                    let st = if pr.focus == i { selected } else { base };
                    let value = if f.choices.is_empty() { String::new() } else { format!("‹ {} ›", f.value) };
                    rows.push((lines.len(), i));
                    lines.push(Line::styled(format!("{:label_w$}{value}", clip(&f.label, label_w - 1)), st));
                }
                lines.push(Line::raw(""));
                let n = pr.fields.len();
                let buttons_at = lines.len();
                lines.push(Line::raw(""));
                let choice = pr.fields.get(pr.focus).is_some_and(|f| !f.choices.is_empty());
                let enter = if pr.focus == n + 1 { "Cancel" } else { pr.submit };
                let keys: &[(&str, &str)] = if choice { &[("Enter", enter), ("Tab", "next"), ("←→", "changes"), ("Esc", "closes")] } else { &[("Enter", enter), ("Tab", "next"), ("Esc", "closes")] };
                let inner = dialog(frame, area, &pr.title, lines.len(), keys, p, close);
                // The focused row stays in view however short the box.
                let focused = rows.iter().find(|(_, i)| *i == pr.focus).map_or(buttons_at, |(l, _)| *l);
                let first = (focused + 1).saturating_sub(usize::from(inner.height));
                frame.render_widget(Paragraph::new(lines.split_off(first.min(lines.len()))).style(base), inner);
                // A window too small for a dialog has no row for it.
                if let Some(at) = focused.checked_sub(first).filter(|_| focused != buttons_at) { current(frame.buffer_mut(), inner, at..at + 1, p); }
                self.dialog_at.clear();
                for (line, i) in rows {
                    let row = field_row(inner, line.checked_sub(first), 0);
                    if row.is_empty() { continue; }
                    let f = &pr.fields[i];
                    let command = if pr.focus == i && !f.choices.is_empty() { Command::MenuCycle(true) } else { Command::PromptFocus(i) };
                    self.dialog_at.push((row, command));
                    let cells = Rect { x: row.x + label_w as u16, width: row.width.saturating_sub(label_w as u16), ..row };
                    if !f.choices.is_empty() { continue; }
                    if text_field == Some(TextField::Prompt(i)) { self.field_at = cells; continue; }
                    let start = lenz_content::field_edit::Cursor { caret: Some(0), anchor: None };
                    lenz_terminal_ui::paint(frame, lenz_terminal_ui::Field { text: &f.value, cursor: start, area: cells.intersection(frame.area()), active: false }, style(p.fg, p.bg), style(p.fg, p.bg));
                }
                let row = field_row(inner, buttons_at.checked_sub(first), 0);
                let cells = buttons(frame, row, &[("Cancel", pr.focus == n + 1, Button::Plain), (pr.submit, pr.focus == n, Button::Main)], p);
                self.dialog_at.extend(cells.into_iter().zip([n + 1, n]).map(|(cell, stop)| (cell, Command::PromptFocus(stop))));
            }
            Dialog::History { selected: at, .. } => {
                let dim = base.fg(Color::from_u32(p.dim));
                let (mut lines, mut chosen): (Vec<Line>, _) = (Vec::new(), 0..0);
                for (i, row) in self.sql.history_rows(session).into_iter().enumerate() {
                    let start = lines.len();
                    let st = if i == *at { selected } else { base };
                    lines.extend(wrap_words(&format!("{} · {}", row.sql, row.detail), width).into_iter().map(|l| Line::styled(l, st)));
                    if i == *at { chosen = start..lines.len(); }
                }
                if lines.is_empty() { lines.push(Line::styled("No statements yet", dim)); }
                let wants = lines.len();
                self.field_at = filter_list(frame, area, "Query History", lines, chosen, wants, Some(nerd), CHOOSE, p, close).0;
            }
            Dialog::About | Dialog::Value { .. } => {
                let (title, text): (String, Vec<String>) = match &open {
                    Dialog::Value { title, text, .. } => (title.clone(), text.lines().map(str::to_owned).collect()),
                    _ => (Command::About.label().to_owned(), std::iter::once(lenz_content::about::version_line("lenz-sql-tui"))
                        .chain(lenz_content::about::ROWS.iter().map(|(label, value)| format!("{label}: {value}"))).collect()),
                };
                // A value shown as JSON is highlighted as JSON.
                let lines: Vec<Line> = match open {
                    Dialog::Value { text, cell: Some(v), .. } if v.mode == sql_core::result::ViewMode::Json => {
                        let spans = self.spans_of(text, sql_core::highlight::Lang::Json);
                        styled_lines(text, &spans, width, base, p)
                    }
                    _ => text.iter().flat_map(|line| wrap(line, width)).map(Line::raw).collect(),
                };
                let keys: &[(&str, &str)] = if matches!(open, Dialog::Value { cell: Some(_), .. }) { &[("Tab", "text / JSON / hex"), ("c", "copies"), ("e", "edits"), ("Esc", "closes")] }
                    else { &[("↑↓", "scroll"), ("Esc", "closes")] };
                let inner = dialog(frame, area, &title, lines.len(), keys, p, close);
                let shown = usize::from(inner.height);
                self.dialog_page = shown.max(1);
                self.dialog_max = lines.len().saturating_sub(shown);
                self.dialog_top = self.dialog_top.min(self.dialog_max);
                let visible: Vec<Line> = lines.into_iter().skip(self.dialog_top).collect();
                frame.render_widget(Paragraph::new(visible).style(base), inner);
            }
        }
    }
}

impl App {
    /// The highlighted spans of a dialog's `text`, computed once while it stays the same.
    fn spans_of(&self, text: &str, lang: sql_core::highlight::Lang) -> Vec<(std::ops::Range<usize>, sql_core::highlight::Class)> {
        let mut cache = self.spans.borrow_mut();
        if cache.0 != text || cache.1.is_empty() {
            *cache = (text.to_owned(), self.sql.highlight(text, lang, self.editor.session()));
        }
        cache.1.clone()
    }
}

/// The keys of a list to choose from.
const CHOOSE: &[(&str, &str)] = &[("Enter", "selects"), ("↑↓", "choose"), ("Esc", "closes")];

/// A box of `rows` (label, key, whether it can run) at `anchor` (its top left, kept inside `area`), titled `title`,
/// row `at` selected and kept in view; returns the box.
fn popup(frame: &mut Frame, area: Rect, title: &str, rows: Vec<(String, Option<&str>, bool)>, at: usize, anchor: (u16, u16), p: &Palette) -> Rect {
    let label_w = rows.iter().map(|(l, ..)| l.width()).max().unwrap_or(0);
    let key_w = rows.iter().filter_map(|(_, k, _)| k.map(|k| k.width() + 3)).max().unwrap_or(0);
    let inner_w = (label_w + key_w + 2).max(title.width() + 4);
    let (w, h) = ((inner_w as u16 + 2).min(area.width), (rows.len() as u16 + 2).min(area.height));
    let (x, y) = anchor;
    let bounds = Rect { x: x.min(area.right().saturating_sub(w)).max(area.x), y: y.min(area.bottom().saturating_sub(h)).max(area.y), width: w, height: h };
    let buf = frame.buffer_mut();
    let base = parts::popup(buf, bounds, title, p);
    let first = (at + 1).saturating_sub(usize::from(h.saturating_sub(2)));
    for (i, (label, key, ready)) in rows.iter().enumerate().skip(first).take(usize::from(h.saturating_sub(2))) {
        let line = Rect { x: bounds.x + 1, y: bounds.y + 1 + (i - first) as u16, width: w.saturating_sub(2), height: 1 };
        let st = if i == at { parts::on(p) } else { base };
        fill(buf, line, st);
        if i == at { parts::mark(buf, line.x, line.y, p); }
        let dim = st.fg(Color::from_u32(p.dim));
        parts::text(buf, line.x + 1, line.y, line.right(), label, if *ready { st } else { dim });
        let key = key.unwrap_or_default();
        let from = line.right().saturating_sub(key.width() as u16 + 1);
        if from > line.x + 1 + label.width() as u16 { parts::text(buf, from, line.y, line.right(), key, dim); }
    }
    bounds
}

/// A form's buttons at the right end of `row` (label, focused, kind); the focused one between marks. The cells of each.
fn buttons(frame: &mut Frame, row: Rect, list: &[(&str, bool, Button)], p: &Palette) -> Vec<Rect> {
    if row.is_empty() { return Vec::new(); }
    let cells = parts::buttons(frame.buffer_mut(), row, &list.iter().map(|(label, _, kind)| (*label, "", *kind)).collect::<Vec<_>>(), p);
    for ((.., on, _), cell) in list.iter().zip(&cells) {
        if *on && cell.width > 2 {
            frame.buffer_mut()[(cell.x, cell.y)].set_symbol("›");
            frame.buffer_mut()[(cell.right() - 1, cell.y)].set_symbol("‹");
        }
    }
    cells
}

/// A dialog of `lines`, those of the chosen row at `chosen`, under a filter's field (`filter`: whether it has its glyph)
/// that stays while they scroll to keep it in view; as tall as `wants` lines. Returns the field, the lines' box and the
/// first line in it.
#[allow(clippy::too_many_arguments)]
fn filter_list(frame: &mut Frame, area: Rect, title: &str, lines: Vec<Line>, chosen: std::ops::Range<usize>, wants: usize, filter: Option<bool>,
    keys: &[(&str, &str)], p: &Palette, close: &std::cell::Cell<Rect>) -> (Rect, Rect, usize) {
    let head = u16::from(filter.is_some());
    let inner = dialog(frame, area, title, wants.max(lines.len()) + usize::from(head), keys, p, close);
    let mut field = Rect::default();
    if let Some(nerd) = filter && !inner.is_empty() {
        let line = row(inner, 0);
        fill(frame.buffer_mut(), line, style(p.fg, p.bg));
        let icon = lenz_content::icons::Icon::Search.label(nerd, "");
        put(frame.buffer_mut(), Rect { x: line.x + 1, width: line.width.saturating_sub(1), ..line }, &icon, style(p.dim, p.bg));
        field = field_row(inner, Some(0), icon.width() as u16 + 1);
    }
    let body = Rect { y: inner.y + head.min(inner.height), height: inner.height.saturating_sub(head), ..inner };
    let first = chosen.end.saturating_sub(usize::from(body.height)).min(chosen.start);
    frame.render_widget(Paragraph::new(lines.into_iter().skip(first).collect::<Vec<_>>()).style(style(p.fg, p.status_bg)), body);
    current(frame.buffer_mut(), body, chosen.start - first..chosen.end - first, p);
    (field, body, first)
}

/// The colour of a highlighted span's class.
fn class_style(base: Style, class: sql_core::highlight::Class, p: &Palette) -> Style {
    use sql_core::highlight::Class;
    match class {
        Class::Keyword => base.fg(Color::from_u32(p.syntax.keyword)).add_modifier(Modifier::BOLD),
        Class::String => base.fg(Color::from_u32(p.syntax.string)),
        Class::Number => base.fg(Color::from_u32(p.syntax.number)),
        Class::Comment => base.fg(Color::from_u32(p.syntax.comment)).add_modifier(Modifier::ITALIC),
        Class::Name => base.fg(Color::from_u32(p.syntax.attribute)),
        Class::Constant => base.fg(Color::from_u32(p.syntax.constant)),
    }
}

/// `text`'s lines broken at `width` columns, each character in the colour of the span it is in.
fn styled_lines(text: &str, spans: &[(std::ops::Range<usize>, sql_core::highlight::Class)], width: usize, base: Style, p: &Palette) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut next = 0;
    let mut start = 0;
    for raw in text.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\n', '\r']);
        let (mut parts, mut run, mut run_style, mut used) = (Vec::new(), String::new(), base, 0);
        for (i, c) in line.char_indices() {
            let at = start + i;
            while spans.get(next).is_some_and(|(r, _)| r.end <= at) { next += 1; }
            let st = match spans.get(next) { Some((r, class)) if r.contains(&at) => class_style(base, *class, p), _ => base };
            let w = c.width().unwrap_or(0);
            if used + w > width && used > 0 {
                parts.push(ratatui::text::Span::styled(std::mem::take(&mut run), run_style));
                lines.push(Line::from(std::mem::take(&mut parts)));
                used = 0;
            }
            if st != run_style && !run.is_empty() { parts.push(ratatui::text::Span::styled(std::mem::take(&mut run), run_style)); }
            run_style = st;
            run.push(c);
            used += w;
        }
        if !run.is_empty() { parts.push(ratatui::text::Span::styled(run, run_style)); }
        lines.push(Line::from(parts));
        start += raw.len();
    }
    lines
}

fn style(fg: u32, bg: u32) -> Style {
    Style::default().fg(Color::from_u32(fg)).bg(Color::from_u32(bg))
}

fn row(area: Rect, n: u16) -> Rect {
    Rect { y: area.y + n, height: u16::from(n < area.height), ..area }
}

/// The byte of a text field's shown `text` before the cell `column` of the field, `width` cells wide, as
/// [`lenz_terminal_ui::paint`] scrolls it with `cursor`; past its end, the end.
fn field_byte(text: &str, cursor: lenz_content::field_edit::Cursor, width: u16, column: u16) -> usize {
    let shown = cursor.visible(text, usize::from(width));
    let start = cursor.caret(text).saturating_sub(shown.prefix.len());
    let mut used = 0;
    for (i, c) in shown.text.char_indices() {
        used += lenz_content::display::field_width(shown.text.get(i..i + c.len_utf8()).unwrap_or_default());
        if usize::from(column) < used { return start + i; }
    }
    start + shown.text.len()
}

/// Clicks on one cell within 400 ms count 1, 2, 3, then 1 again: a terminal reports no click count.
fn count_click(last: &mut Option<(Instant, u16, u8)>, at: u16) -> u8 {
    let now = Instant::now();
    let count = last.filter(|(t, a, _)| *a == at && now.duration_since(*t) < Duration::from_millis(400)).map_or(1, |(_, _, n)| n % 3 + 1);
    *last = Some((now, at, count));
    count
}

/// The one-row rect of a text field on line `line` of `inner` (`None`: scrolled out of view), from column `x` on.
fn field_row(inner: Rect, line: Option<usize>, x: u16) -> Rect {
    match line.and_then(|l| u16::try_from(l).ok()).filter(|l| *l < inner.height) {
        Some(line) => Rect { x: inner.x + x.min(inner.width), y: inner.y + line, width: inner.width.saturating_sub(x), height: 1 },
        None => Rect::default(),
    }
}

fn fill(buf: &mut Buffer, area: Rect, s: Style) {
    buf.set_style(area.intersection(buf.area), s);
    for y in area.top()..area.bottom().min(buf.area.bottom()) {
        for x in area.left()..area.right().min(buf.area.right()) { buf[(x, y)].set_symbol(" "); }
    }
}

/// `text` on the first row of `area`, cut at its right edge.
fn put(buf: &mut Buffer, area: Rect, text: &str, s: Style) {
    let area = area.intersection(buf.area);
    if area.is_empty() { return; }
    buf.set_stringn(area.x, area.y, text, usize::from(area.width), s);
}

/// `text` cut to `width` columns with an ellipsis.
fn clip(text: &str, width: usize) -> std::borrow::Cow<'_, str> {
    if text.width() <= width { return std::borrow::Cow::Borrowed(text); }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > width { break; }
        out.push(c);
        used += w;
    }
    out.push('…');
    std::borrow::Cow::Owned(out)
}

fn dialog_width(area: Rect) -> u16 {
    area.width.min(72)
}

/// The columns of a dialog's text: a cell apart from its border, except in a tiny window.
fn text_width(area: Rect) -> usize {
    let width = dialog_width(area);
    usize::from(width.saturating_sub(if width >= 24 { 4 } else { 2 })).max(1)
}

/// A box over the darkened page for `rows` lines of text, centred in `area` and never larger than it, with its title,
/// its `keys` under the text where there is room, and, where they fit, a × that closes it at the top right (recorded in
/// `close`); returns the text's place.
fn dialog(frame: &mut Frame, area: Rect, title: &str, rows: usize, keys: &[(&str, &str)], p: &Palette, close: &std::cell::Cell<Rect>) -> Rect {
    let width = dialog_width(area);
    let foot = if keys.is_empty() || area.height < 9 { 0 } else { 2 };
    let height = area.height.min(u16::try_from(rows + 2).unwrap_or(u16::MAX).saturating_add(foot));
    let bounds = Rect { x: area.x + (area.width - width) / 2, y: area.y + (area.height - height) / 2, width, height };
    let buf = frame.buffer_mut();
    parts::dialog(buf, bounds, &fit(title, width.saturating_sub(10)), p);
    if height >= 3 && width >= 12 {
        let at = Rect { x: bounds.right() - 4, y: bounds.y, width: 3, height: 1 };
        put(buf, at, " × ", style(p.fg, p.status_bg));
        close.set(at);
    }
    let text = text_width(area) as u16;
    let inner = Rect { x: bounds.x + (width - text.min(width)) / 2, y: bounds.y + 1, width: text.min(width), height: height.saturating_sub(2 + foot) };
    if foot > 0 {
        parts::section(buf, Rect { y: inner.bottom(), height: 1, ..inner }, "", p);
        parts::hints(buf, Rect { y: inner.bottom() + 1, height: 1, ..inner }, keys, p);
    }
    inner
}

/// `text` broken into lines of at most `width` terminal columns.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > width && used > 0 {
            lines.push(String::new());
            used = 0;
        }
        if let Some(line) = lines.last_mut() { line.push(c); }
        used += w;
    }
    lines
}

/// [`wrap`] at the spaces between words, where a line has one; a longer word breaks.
fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > width && used > 0 {
            let last = lines.last_mut().map_or("", |l| l.as_str());
            let word = last.rfind(' ').map(|i| i + 1).filter(|i| c != ' ' && last.get(..*i).is_some_and(|before| !before.trim().is_empty()));
            let next = word.and_then(|i| lines.last_mut().map(|l| l.split_off(i))).unwrap_or_default();
            used = next.width();
            lines.push(next);
            if c == ' ' { continue; }
        }
        if let Some(line) = lines.last_mut() { line.push(c); }
        used += w;
    }
    lines
}
