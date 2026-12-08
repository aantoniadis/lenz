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
    widgets::{Block, Borders, Clear, Paragraph},
};
use lenz_content::tree::Row;
use lenz_content::field_edit::Command as FieldEdit;
use lenz_terminal_ui::tree;
use sql_core::{Area, Command, Config, Dialog, Effect, GridMove, MENU, Move, Probe, Sql, State, Statement, Stop, TextField, Tx, connections::Kind, panel::Item};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

mod chart;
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
            terminal.draw(|frame| app.draw(frame))?;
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
    hover: Option<f64>,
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
            hover: None,
            field_at: Rect::default(),
            panel_field_at: Rect::default(),
            field_clicks: None,
            field_drag: None,
            form_at: Vec::new(),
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
        if let Some(command) = host_command(key) { return self.command(command); }
        match self.sql.area() {
            Area::Results => self.result_key(key),
            Area::Panel => self.panel_key(key),
            Area::Editor => { self.editor.0.handle(Event::Key(key)); }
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
                let Some(Dialog::RowMenu { selected }) = self.sql.dialog() else { return };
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
                if at.width < TITLE_BUTTONS {}
                else if mouse.column + 6 == at.right() { self.command(Command::FilterPanel); }
                else if mouse.column + 4 == at.right() { self.command(Command::AddConnection); }
                else if mouse.column + 2 == at.right() { self.command(Command::TogglePanel); }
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
                let command = match &row.item {
                    Item::Connection(_) if mouse.column == mark && mark > at.x + 1 => Command::PanelEdit(i),
                    _ if row.expanded.is_some() && chevron => Command::PanelToggle(i),
                    _ if row.expanded.is_some() => Command::PanelActivate(i),
                    Item::Console(_) | Item::AddConnection => Command::PanelActivate(i),
                    _ => Command::PanelSelect(i),
                };
                self.command(command);
            }
            _ => {}
        }
        true
    }

    fn result_key(&mut self, key: KeyEvent) {
        let Some(column) = self.sql.results(self.editor.session()).and_then(|r| r.shown()).map(|s| s.cursor.1) else { return };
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
        let command = match key.code {
            KeyCode::Char('c' | 'C') if ctrl => if shift { Command::CopyWithHeaders } else { Command::Copy },
            KeyCode::Char('a' | 'A') if ctrl => Command::SelectAllValues,
            _ if ctrl => return,
            KeyCode::Char('y') => Command::Copy,
            KeyCode::Char('Y') => Command::CopyWithHeaders,
            KeyCode::Esc => Command::SwitchArea,
            _ if shift && to.is_some() => Command::ExtendSelection(to.unwrap_or(GridMove::Up)),
            _ if to.is_some() => Command::MoveValue(to.unwrap_or(GridMove::Up)),
            // The chart's settings as a list for the keys; the table's value in full.
            KeyCode::Enter if self.sql.ready(&Command::ShowTable, self.editor.session()).is_ok() => Command::ChartResult,
            KeyCode::Enter => Command::ViewValue,
            KeyCode::Char('s') => Command::Sort(column),
            KeyCode::Char('c') if self.sql.ready(&Command::ShowTable, self.editor.session()).is_ok() => Command::ShowTable,
            KeyCode::Char('c') => Command::ShowChart,
            KeyCode::Char('e') => Command::ExportResult,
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

    /// The pane's heading drags its size, its tabs show a result, its grid takes the keys; elsewhere Lenz Code's
    /// view takes the pointer, and the keys back.
    fn mouse(&mut self, mouse: crossterm::event::MouseEvent) {
        // Lenz Code's question holds the pointer as it holds the keys: nothing of Lenz SQL's acts under it.
        if self.editor.0.modal() {
            if mouse.kind == MouseEventKind::Up(MouseButton::Left) { (self.panel_drag, self.dragging, self.selecting, self.bar_drag) = (false, false, false, false); }
            if self.sql.dialog().is_none() { self.editor.0.handle(Event::Mouse(mouse)); }
            return;
        }
        if self.field_mouse(mouse) || self.form_mouse(mouse) { return; }
        if matches!(self.sql.dialog(), Some(Dialog::RowMenu { .. })) { return self.menu_mouse(mouse); }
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
        // The transaction bar's Commit and Rollback.
        let (bar, buttons) = &self.tx_at;
        if self.sql.dialog().is_none() && !bar.is_empty() && mouse.row == bar.y && mouse.column >= bar.x && mouse.column < bar.right() {
            if mouse.kind == MouseEventKind::Down(MouseButton::Left) && let Some((_, command)) = buttons.iter().find(|(x, _)| x.contains(&mouse.column)) {
                self.command(command.clone());
            }
            return;
        }
        let pane = self.pane_at;
        let inside = !pane.is_empty() && mouse.row >= pane.y && mouse.row < pane.bottom() && mouse.column < pane.right();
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
                let plot = self.sql.results(self.editor.session()).and_then(|r| r.shown()).and_then(|s| s.plot.clone());
                self.hover = plot.and_then(|plot| chart::hovered(&plot, self.plot_at, mouse.column, mouse.row));
                return;
            }
        }
        match mouse.kind {
            MouseEventKind::Up(MouseButton::Left) if self.selecting => { self.selecting = false; return; }
            MouseEventKind::Drag(MouseButton::Left) if self.selecting => {
                if let Some(Cell::Value(row, column)) = self.cell_at(mouse) {
                    let at = self.sql.results(self.editor.session()).and_then(|r| r.shown()).map(|s| s.cursor);
                    if at != Some((row, column)) { self.command(Command::ExtendTo { row, column }); }
                }
                return;
            }
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp if inside && self.sql.dialog().is_none() => {
                let len = self.sql.results(self.editor.session()).and_then(|r| r.shown()).map_or(0, |s| s.order.len());
                let top = if mouse.kind == MouseEventKind::ScrollDown { self.grid.1 + 3 } else { self.grid.1.saturating_sub(3) };
                self.grid.1 = top.min(len.saturating_sub(self.grid_page));
                // Scrolling to the last fetched rows asks for the next page, as moving there does.
                if top + self.grid_page >= len && self.sql.ready(&Command::FetchMore, self.editor.session()).is_ok() { self.command(Command::FetchMore); }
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
            Dialog::Commands { .. } | Dialog::RowMenu { .. } | Dialog::Connections { .. } | Dialog::Delete { .. } => list(key.code),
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
                match key.code {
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
                }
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
            Dialog::About | Dialog::Value { .. } => {
                let top = match key.code {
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
                return;
            }
        };
        if let Some(command) = command { self.command(command); }
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let full = frame.area();
        let palette = **self.editor.session().state().palette();
        let p = &palette;
        // The Database panel on the right, half the screen at most, after a line; Lenz Code's view (its menu and
        // Back/Forward at the top left) and the pane take the rest.
        let panel_w = if self.sql.panel().shown { self.sql.panel().width.min(full.width / 2) } else { 0 };
        self.panel_at = Rect { x: full.right() - panel_w, width: panel_w, ..full };
        let area = if panel_w > 0 {
            self.draw_panel(frame.buffer_mut(), p);
            let line = Rect { x: self.panel_at.x - 1, width: 1, ..full };
            for y in line.y..line.bottom() { put(frame.buffer_mut(), Rect { y, height: 1, ..line }, "│", style(p.border, p.bg)); }
            Rect { width: full.width - panel_w - 1, ..full }
        } else { full };
        // An open write transaction keeps a bar with Commit and Rollback at the bottom, whatever file is active.
        let area = match self.sql.transaction(self.editor.session()).map(|(name, tx)| (name.to_owned(), tx)) {
            Some((name, tx)) if area.height >= 4 => {
                let bar = Rect { y: area.bottom() - 1, height: 1, ..area };
                self.draw_tx(frame.buffer_mut(), bar, &name, tx, p);
                Rect { height: area.height - 1, ..area }
            }
            _ => { self.tx_at = (Rect::default(), Vec::new()); area }
        };
        let shown = self.sql.results(self.editor.session()).is_some_and(|r| !r.statements.is_empty());
        let empty = self.sql.connections().is_empty();
        // The pane takes a share of the screen while the active file has results; Lenz Code keeps at least 3 rows.
        self.pane_room = area.height;
        let rows = if shown {
            self.sql.layout().pane_lines(f32::from(area.height), 3.0) as u16
        } else if empty { 2.min(area.height / 2) } else { 0 };
        let code = Rect { height: area.height - rows, ..area };
        let pane = Rect { y: code.bottom(), height: rows, ..area };
        self.pane_at = pane;
        // The panel's filter, drawn before, while it takes the keys.
        self.field_at = if self.sql.text_field(self.editor.session()).is_some_and(|v| v.field == TextField::PanelFilter) { self.panel_field_at } else { Rect::default() };
        self.form_at.clear();
        self.tabs_at.clear();
        self.controls_at.clear();
        self.bar_edge = Rect::default();
        let focused = self.sql.dialog().is_none() && self.sql.area() == Area::Editor;
        self.editor.0.draw(frame, code, focused);
        if shown { self.draw_results(frame.buffer_mut(), pane, p); }
        else if !pane.is_empty() {
            fill(frame.buffer_mut(), pane, style(p.fg, p.header_bg));
            put(frame.buffer_mut(), row(pane, 0), " No connections yet", style(p.fg, p.header_bg).add_modifier(Modifier::BOLD));
            put(frame.buffer_mut(), row(pane, 1), &format!(" {}", self.sql.connections_hint()), style(p.dim, p.header_bg));
        }
        self.draw_dialog(frame, full, p);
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
        // The empty panel filter keeps its placeholder after the caret.
        if view.field == TextField::PanelFilter && view.shown.is_empty() && area.width > 1 {
            put(frame.buffer_mut(), Rect { x: area.x + 1, width: area.width - 1, ..area }, sql_core::panel::FILTER_PLACEHOLDER, style(p.dim, p.bg));
        }
    }

    /// The write transaction's bar: Commit (dimmed when aborted) and Rollback at its right end, Rollback alone when
    /// both do not fit, then its connection and state in the room left.
    fn draw_tx(&mut self, buf: &mut Buffer, bar: Rect, name: &str, tx: Tx, p: &Palette) {
        let warn = style(p.error, p.header_bg);
        fill(buf, bar, warn);
        let label = |c: &Command| format!("[ {} ]", c.label());
        let both = label(&Command::Commit).width() + label(&Command::Rollback).width() + 1;
        let shown: &[Command] = if both <= usize::from(bar.width) { &[Command::Commit, Command::Rollback] } else { &[Command::Rollback] };
        let mut x = bar.right();
        let mut buttons = Vec::new();
        for command in shown.iter().rev() {
            let text = label(command);
            let w = (text.width() as u16).min(x - bar.x);
            x -= w;
            let ready = self.sql.ready(command, self.editor.session()).is_ok();
            put(buf, Rect { x, width: w, ..bar }, &text, style(if ready { p.fg } else { p.dim }, p.status_bg));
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
        put(buf, title, " Database", style(p.dim, p.header_bg));
        if at.width >= TITLE_BUTTONS { put(buf, Rect { x: at.right() - 6, width: 6, ..title }, "/ + × ", style(p.fg, p.header_bg)); }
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
        let tone = |r: &sql_core::panel::Row| if matches!(r.item, Item::Connection(_)) && self.sql.production(&r.connection) { p.error } else { p.fg };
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

    /// The heading with the active file's result tabs and the keys, then the shown result: its error, or its grid,
    /// and its summary.
    fn draw_results(&mut self, buf: &mut Buffer, area: Rect, p: &Palette) {
        let Some(results) = self.sql.results(self.editor.session()) else { return };
        let Some(s) = results.shown() else { return };
        let base = style(p.fg, p.bg);
        fill(buf, area, base);
        let head = row(area, 0);
        // Lit under the pointer and while dragged: the heading resizes the pane.
        let lit = self.head_hover || self.dragging;
        let head_bg = if lit { mix(p.header_bg, p.accent, 0.3) } else { p.header_bg };
        fill(buf, head, style(p.fg, head_bg));
        let mut x = head.x;
        let title = format!(" {} ", results.connection);
        put(buf, Rect { x, ..head }, &title, style(p.dim, p.header_bg));
        x = x.saturating_add(title.width() as u16);
        let mut tabs_at = Vec::new();
        for (n, r) in results.statements.iter().enumerate() {
            let mark = match &r.state { State::Done => "✓", State::Failed(_) => "✗", State::Running => "…", State::Stopped => "■", State::Queued | State::Skipped => "–" };
            let label = format!(" {} {mark} ", n + 1);
            let w = label.width() as u16;
            if x.saturating_add(w) > head.right() { break; }
            let st = if n == results.shown { style(p.fg, p.bg).add_modifier(Modifier::BOLD) } else { style(p.dim, p.header_bg) };
            put(buf, Rect { x, width: w, ..head }, &label, st);
            tabs_at.push((x..x + w, n));
            x += w;
        }
        let mut controls_at = Vec::new();
        x = chart::controls(&self.sql, self.editor.session(), s, buf, head, x, p, &mut controls_at);
        let hint = if self.sql.area() == Area::Results && s.plot.is_some() { "Enter edit chart · c table · e export · Esc" }
            else if self.sql.area() == Area::Results { "Shift+arrows select · y copy · Y with headers · Enter value · s sort · / filter · f more · c chart · e export · Esc" } else { "F6 results · F9 run · Shift+F9 file · Alt+1 panel · F7 SQL" };
        let hint = if lit { "↕ drag · double-click: reset" } else { hint };
        if hint.width() as u16 + 2 <= head.right().saturating_sub(x) {
            put(buf, Rect { x: head.right() - hint.width() as u16 - 1, ..head }, hint, style(if lit { p.fg } else { p.dim }, head_bg));
        }
        let content = Rect { y: area.y + 1, height: area.height.saturating_sub(2), ..area };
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
                plot_at = chart::draw(&self.sql, self.editor.session(), s, plot, self.hover, buf, content, p, &mut controls_at, &mut self.bar_edge);
            },
            _ => grid = Some(draw_grid(buf, content, s, self.sql.area() == Area::Results, p, self.grid, &mut self.cells_at)),
        }
        // The filter being typed is a text field after the summary.
        let typing = self.sql.filtering(self.editor.session()).is_some();
        let filter = if typing { " · filter: ".to_owned() } else if !s.view.filter.is_empty() { format!(" · filter: {}", s.view.filter) } else { String::new() };
        let summary = s.plot.as_ref().map_or_else(|| s.summary(), |plot| chart::readout(plot, self.hover).unwrap_or_else(|| plot.summary()));
        if area.height >= 2 {
            let line = format!(" {summary}{filter}");
            put(buf, row(area, area.height - 1), &line, base.fg(Color::from_u32(p.dim)));
            if typing { self.field_at = field_row(row(area, area.height - 1), Some(0), u16::try_from(line.width()).unwrap_or(u16::MAX)); }
        }
        self.tabs_at = tabs_at;
        self.controls_at = controls_at;
        // The pointer's value goes with the chart it was over.
        if plot_at.is_none() || plot_at.map(|a| a.1) != self.plot_at.map(|a| a.1) { self.hover = None; }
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
        _ => return None,
    };
    [Command::ShowCommands, Command::Run, Command::RunFile, Command::Stop, Command::SwitchArea, Command::FocusPanel].into_iter()
        .find(|c| c.key(true) == Some(&label) || c.key(false) == Some(&label))
}

/// A place in the drawn grid: a value (row in the view's order, column), a row number, a column header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cell {
    Value(usize, usize),
    Row(usize),
    Head(usize),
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
    let width_of = |c: usize| -> usize {
        let head = columns[c].name.width() + 1 + s.rows.type_label(c).width() + 1;
        s.order.iter().skip(top).take(shown).filter_map(|&r| s.rows.rows().get(r)?.get(c)).map(|v| v.display().width()).chain([head]).max().unwrap_or(4).clamp(4, 30)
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
        buf.set_stringn(x, area.y, &name, usize::from(w.min(room)), head_style.add_modifier(Modifier::BOLD));
        let after = x.saturating_add(name.width() as u16 + 1);
        if after < x + w.min(room) { buf.set_stringn(after, area.y, s.rows.type_label(c), usize::from(x + w.min(room) - after), head_style.fg(Color::from_u32(p.dim))); }
        cells.push((Rect { x, y: area.y, width: w.min(room), height: 1 }, Cell::Head(c)));
        let numeric = s.rows.numeric(c);
        for (n, &r) in s.order.iter().skip(top).take(shown).enumerate() {
            let Some(value) = s.rows.rows().get(r).and_then(|row| row.get(c)) else { continue };
            let text = value.display();
            let text = clip(&text, usize::from(w));
            let pad = usize::from(w).saturating_sub(text.width());
            let cell = if numeric { format!("{}{text}", " ".repeat(pad)) } else { format!("{text}{}", " ".repeat(pad)) };
            let mut st = if matches!(value, sql_core::result::Value::Null) { dim.add_modifier(Modifier::ITALIC) } else { base };
            if s.selected(top + n, c) { st = st.bg(picked); }
            let y = area.y + 1 + n as u16;
            buf.set_stringn(x, y, cell, usize::from(w.min(room)), st);
            cells.push((Rect { x, y, width: w.min(room), height: 1 }, Cell::Value(top + n, c)));
            if x + w + 1 < area.right() { buf.set_stringn(x + w + 1, y, "│", 1, line); }
        }
        x = x.saturating_add(w + 3);
    }
    ((s.id, top, left, s.cursor), shown)
}

impl App {
    fn draw_dialog(&mut self, frame: &mut Frame, area: Rect, p: &Palette) {
        let Some(open) = self.sql.dialog().cloned() else { return };
        let base = style(p.fg, p.bg);
        let selected = base.bg(Color::from_u32(p.selected_bg));
        let width = usize::from(dialog_width(area)).saturating_sub(2).max(1);
        // A list's rows; the `field` row (its index and label's width) has its label alone on its first line, for the
        // text field drawn there, and its reason under it. Returns where the field goes, if in view.
        let list = |rows: Vec<(String, bool)>, at: usize, title: &str, field: Option<(usize, u16)>, frame: &mut Frame| {
            let (mut lines, mut chosen, mut field_line) = (Vec::new(), 0..0, None);
            for (i, (text, enabled)) in rows.into_iter().enumerate() {
                let style = if i == at { selected } else { base };
                let style = if enabled { style } else { style.fg(Color::from_u32(p.dim)) };
                let start = lines.len();
                if field.is_some_and(|(row, _)| row == i) {
                    let (label, why) = text.split_once('\n').unwrap_or((&text, ""));
                    lines.push(Line::styled(label.to_owned(), style));
                    if !why.is_empty() { lines.extend(wrap(why, width).into_iter().map(|line| Line::styled(line, style))); }
                    field_line = Some(start);
                } else {
                    lines.extend(wrap(&text, width).into_iter().map(|line| Line::styled(line, style)));
                }
                if i == at { chosen = start..lines.len(); }
            }
            let inner = dialog(frame, area, title, lines.len().max(1), base, p.border);
            // The selected row stays in view however short the box: all of it, else its first line.
            let first = chosen.end.saturating_sub(usize::from(inner.height)).min(chosen.start);
            frame.render_widget(Paragraph::new(lines.split_off(first.min(lines.len()))).style(base), inner);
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
                let inner_w = rows.iter().map(|(c, _)| c.label().width()).chain([name.width()]).max().unwrap_or(0) + 2;
                let (w, h) = ((inner_w as u16 + 2).min(area.width), (rows.len() as u16 + 2).min(area.height));
                let (x, y) = self.menu_at.unwrap_or_else(|| {
                    let row = self.sql.panel().selected().unwrap_or(0).saturating_sub(self.panel_top);
                    (self.panel_at.x + 2, self.panel_at.y + 2 + row as u16)
                });
                let bounds = Rect { x: x.min(area.right() - w), y: y.min(area.bottom() - h), width: w, height: h };
                let block = Block::default().borders(Borders::ALL).border_style(base.fg(Color::from_u32(p.border))).title(clip(&name, usize::from(w.saturating_sub(2))).into_owned()).style(base);
                let inner = block.inner(bounds);
                frame.render_widget(Clear, bounds);
                frame.render_widget(block, bounds);
                let lines: Vec<Line> = rows.iter().enumerate().map(|(i, (c, ready))| {
                    let st = if i == *at { selected } else { base };
                    Line::styled(format!(" {}", c.label()), if ready.is_ok() { st } else { st.fg(Color::from_u32(p.dim)) })
                }).collect();
                let first = (*at + 1).saturating_sub(usize::from(inner.height));
                frame.render_widget(Paragraph::new(lines.into_iter().skip(first).collect::<Vec<_>>()).style(base), inner);
                self.menu_box = bounds;
            }
            Dialog::Commands { selected: at } => {
                let rows = MENU.iter().map(|c| {
                    let key = c.key(true).map(|k| format!("  {k}")).unwrap_or_default();
                    match self.sql.ready(c, session) {
                        Ok(()) => (format!("{}{key}", c.label()), true),
                        Err(why) => (format!("{}{key} — {why}", c.label()), false),
                    }
                }).collect();
                list(rows, *at, "SQL Commands", None, frame);
            }
            Dialog::Connections { selected: at, to } => {
                let rows = self.sql.connection_choices().into_iter().map(|(label, ready)| match ready {
                    Ok(()) => (label, true),
                    Err(why) => (format!("{label} — {why}"), false),
                }).collect();
                list(rows, *at, &to.title(), None, frame);
            }
            Dialog::Delete { selected: at, name, .. } => {
                let rows = self.sql.delete_choices(session).iter().map(|(label, ready)| match ready {
                    Ok(()) => (label.to_string(), true),
                    Err(why) => (format!("{label} — {why}"), false),
                }).collect();
                list(rows, *at, &format!("Delete {name}"), None, frame);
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
                self.field_at = list(rows, at, &title, row.map(|r| (r, label_w)), frame);
            }
            Dialog::Form(form) => {
                let (dim, error) = (base.fg(Color::from_u32(p.dim)), base.fg(Color::from_u32(p.error)));
                let mut lines: Vec<Line> = wrap(form.note(), width).into_iter().map(|l| Line::styled(l, dim)).collect();
                lines.push(Line::raw(""));
                let (mut chosen, mut rows) = (0..0, Vec::new());
                // The labels' column, narrowed in a narrow box and left out where fewer than 4 cells would be left
                // of it: the values keep at least 8.
                let label_w = match 15.min(width.saturating_sub(8)) { w if w < 4 => 0, w => w };
                let room = width.saturating_sub(label_w).max(1);
                // A row: its label and value, wrapped beside the label; the focused row is kept in view.
                let mut field = |lines: &mut Vec<Line>, label: &str, value: &str, stop: Stop, ready: bool, below: Option<(String, Style)>| {
                    let style = if form.focus == stop { selected } else if ready { base } else { dim };
                    let start = lines.len();
                    let label = clip(label, label_w.saturating_sub(1));
                    for (n, part) in wrap(value, room).into_iter().enumerate() {
                        let head = if n == 0 { label.as_ref() } else { "" };
                        lines.push(Line::styled(format!("{head:<label_w$}{part}"), style));
                    }
                    if let Some((text, st)) = below { lines.extend(wrap(&text, room).into_iter().map(|l| Line::styled(format!("{:label_w$}{l}", ""), st))); }
                    if form.focus == stop { chosen = start..lines.len(); }
                    rows.push((start, stop, style));
                };
                field(&mut lines, "Kind", &format!("‹ {} ›", form.kind.label()), Stop::Kind, true, None);
                for f in form.fields() {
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
                    field(&mut lines, f.label(), &value, Stop::Field(*f), ready.is_ok(), below);
                }
                lines.push(Line::raw(""));
                match &form.test {
                    Probe::Idle => {}
                    Probe::Testing(_) => lines.push(Line::styled("Testing…", dim)),
                    Probe::Passed(text) => lines.extend(wrap(text, width).into_iter().map(|l| Line::styled(l, base))),
                    Probe::Failed(e) => lines.extend(wrap(&format!("Test failed: {e}"), width).into_iter().map(|l| Line::styled(l, error))),
                }
                if let Some(e) = &form.refused { lines.extend(wrap(e, width).into_iter().map(|l| Line::styled(l, error))); }
                let buttons = [Stop::Test, Stop::Save, Stop::Cancel].into_iter().flat_map(|b| {
                    let st = if form.focus == b { selected } else if form.stop_ready(b).is_ok() { base } else { dim };
                    [ratatui::text::Span::styled(format!("[ {} ]", b.label()), st), ratatui::text::Span::styled(" ", base)]
                }).collect::<Vec<_>>();
                if matches!(form.focus, Stop::Test | Stop::Save | Stop::Cancel) { chosen = lines.len()..lines.len() + 1; }
                let buttons_at = lines.len();
                lines.push(Line::from(buttons));
                let inner = dialog(frame, area, form.title(), lines.len(), base, p.border);
                let first = chosen.end.saturating_sub(usize::from(inner.height)).min(chosen.start);
                frame.render_widget(Paragraph::new(lines.split_off(first.min(lines.len()))).style(base), inner);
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
                    lenz_terminal_ui::paint(frame, lenz_terminal_ui::Field { text: &shown, cursor: start, area: cells.intersection(frame.area()), active: false }, style, style);
                    self.form_at.push((cells, stop, Some(start)));
                }
                let row = field_row(inner, buttons_at.checked_sub(first), 0);
                if !row.is_empty() {
                    let (mut x, y) = (row.x, row.y);
                    for b in [Stop::Test, Stop::Save, Stop::Cancel] {
                        let w = (format!("[ {} ]", b.label()).width() as u16).min(inner.right().saturating_sub(x));
                        self.form_at.push((Rect { x, y, width: w, height: 1 }, b, None));
                        x += w + 1;
                    }
                }
            }
            Dialog::AllowWrites { name, .. } => {
                let dim = base.fg(Color::from_u32(p.dim));
                let mut lines: Vec<Line> = wrap(&format!("{name} is tagged Production. Type its name to allow writes; its statements then run in a \
                    transaction until Commit or Rollback."), width).into_iter().map(|l| Line::styled(l, base)).collect();
                lines.push(Line::raw(""));
                let name_at = lines.len();
                lines.push(Line::styled("Name: ", selected));
                lines.push(Line::raw(""));
                lines.extend(wrap("Enter allows writes · Esc keeps it read-only", width).into_iter().map(|l| Line::styled(l, dim)));
                let inner = dialog(frame, area, &format!("Allow Writes on {name}"), lines.len(), base.fg(Color::from_u32(p.error)), p.error);
                // The name stays in view however short the box.
                let first = if lines.len() > usize::from(inner.height) { name_at } else { 0 };
                frame.render_widget(Paragraph::new(lines.split_off(first)).style(base), inner);
                self.field_at = field_row(inner, name_at.checked_sub(first), "Name: ".width() as u16);
            }
            Dialog::History { selected: at, .. } => {
                let mut rows: Vec<(String, bool)> = vec![("Filter: ".to_owned(), true)];
                rows.extend(self.sql.history_rows(session).into_iter().map(|row| (row, true)));
                if rows.len() == 1 { rows.push(("No statements yet".into(), false)); }
                self.field_at = list(rows, at + 1, "Query History", Some((0, "Filter: ".width() as u16)), frame);
            }
            Dialog::About | Dialog::Value { .. } => {
                let (title, text): (String, Vec<String>) = match &open {
                    Dialog::Value { title, text } => (title.clone(), text.lines().map(str::to_owned).collect()),
                    _ => (Command::About.label().to_owned(), std::iter::once(lenz_content::about::version_line("lenz-sql-tui"))
                        .chain(lenz_content::about::ROWS.iter().map(|(label, value)| format!("{label}: {value}"))).collect()),
                };
                let lines: Vec<String> = text.iter().flat_map(|line| wrap(line, width)).collect();
                let inner = dialog(frame, area, &title, lines.len(), base, p.border);
                let shown = usize::from(inner.height);
                self.dialog_page = shown.max(1);
                self.dialog_max = lines.len().saturating_sub(shown);
                self.dialog_top = self.dialog_top.min(self.dialog_max);
                let visible: Vec<Line> = lines.iter().skip(self.dialog_top).map(|l| Line::raw(l.as_str())).collect();
                frame.render_widget(Paragraph::new(visible).style(base), inner);
            }
        }
    }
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

/// Clear a bordered box for `rows` lines of text, centred in `area` and never larger than it; return its inside.
fn dialog(frame: &mut Frame, area: Rect, title: &str, rows: usize, style: Style, border: u32) -> Rect {
    let width = dialog_width(area);
    let height = area.height.min(u16::try_from(rows + 2).unwrap_or(u16::MAX));
    let bounds = Rect { x: area.x + (area.width - width) / 2, y: area.y + (area.height - height) / 2, width, height };
    let block = Block::default().borders(Borders::ALL).border_style(style.fg(Color::from_u32(border))).title(title).style(style);
    let inner = block.inner(bounds);
    frame.render_widget(Clear, bounds);
    frame.render_widget(block, bounds);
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
