//! Lenz SQL's terminal adapter: translates keys into `sql-core` commands (and the focused cell's editing keys into
//! the hosted Lenz Code pane) and draws the notebook with Ratatui. The `lenz-sql-tui` binary runs [`main`]. No GUI
//! dependency. No mouse: every action has a key or a command menu row.
#![forbid(unsafe_code)]

use std::{
    collections::HashMap,
    ffi::OsString,
    io::{self, IsTerminal, Write},
    path::PathBuf,
    pin::Pin,
    process::ExitCode,
    sync::Arc,
    task::Poll,
    time::{Duration, Instant},
};

use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use futures_lite::{StreamExt, future::block_on};
use lenz_content::highlight::{Language, Parsed};
use lenz_content::theme::Palette;
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Clear, Paragraph},
};
use sql_core::{Area, CellKind, Command, Config, Dialog, Effect, GridMove, MENU, Move, Sql, State, Statement};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[cfg(test)]
mod tests;
#[cfg(all(test, feature = "gui-test"))]
mod parity_tests;

const HELP: &str = "Usage: lenz-sql-tui [NOTEBOOK.sql]
       lenz-sql-tui --help | --version
lenz sql --tui takes the same arguments.";

/// How often the run timer repaints while something runs; never when idle.
const TICK: Duration = Duration::from_millis(100);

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
        [a] if !a.to_string_lossy().starts_with('-') => Some(PathBuf::from(a)),
        _ => {
            eprintln!("lenz-sql-tui: unexpected arguments\n{HELP}");
            return ExitCode::from(2);
        }
    };
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!("lenz sql --tui needs an interactive terminal on stdin and stdout");
        return ExitCode::from(2);
    }
    match run(App::new(Config::from_env(true), path)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("lenz-sql-tui: {e}");
            ExitCode::from(2)
        }
    }
}

enum Wake {
    Input(io::Result<Event>),
    Sql(sql_core::sqlite::Event),
    Editor(code_core::session::Completion),
    Theme(lenz_content::theme::ThemeUpdate),
    Tick,
    Closed,
}

/// Wait for a key, a database reply, the editor's background work, or the next timer tick while something runs.
async fn wait(input: &mut EventStream, app: &App) -> Wake {
    let (sql, editor, themes) = (app.sql.events(), app.editor.completions(), app.editor.theme_updates());
    let tick = (app.sql.busy() || app.redraw).then(|| Instant::now() + if app.redraw { Duration::ZERO } else { TICK });
    let mut pending: Vec<Pin<Box<dyn Future<Output = Wake> + '_>>> = vec![
        Box::pin(async { input.next().await.map_or(Wake::Closed, Wake::Input) }),
        Box::pin(async move { match sql.recv().await { Ok(e) => Wake::Sql(e), Err(_) => std::future::pending().await } }),
        Box::pin(async move { match editor.recv().await { Ok(c) => Wake::Editor(c), Err(_) => std::future::pending().await } }),
        Box::pin(async move { match themes.recv().await { Ok(t) => Wake::Theme(t), Err(_) => std::future::pending().await } }),
    ];
    if let Some(at) = tick {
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

/// Draw, then wait: an idle notebook neither polls nor repaints; a run repaints its timer ten times a second.
fn run(mut app: App) -> io::Result<()> {
    let mut terminal = ratatui::try_init()?;
    let _restore = Restore;
    restore_on_signal();
    // Ctrl+Enter and other modified keys where the terminal reports them (as Lenz Code asks), and pastes whole.
    #[cfg(not(windows))]
    crossterm::execute!(io::stdout(), crossterm::event::EnableBracketedPaste, crossterm::event::PushKeyboardEnhancementFlags(
        crossterm::event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
            | crossterm::event::KeyboardEnhancementFlags::REPORT_EVENT_TYPES
            | crossterm::event::KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES,
    ))?;
    // Windows' console reports modifiers itself; crossterm refuses the protocol there.
    #[cfg(windows)]
    crossterm::execute!(io::stdout(), crossterm::event::EnableBracketedPaste)?;
    let mut input = EventStream::new();
    let mut draw = true;
    loop {
        if draw { terminal.draw(|frame| app.draw(frame))?; }
        if let Some(text) = app.copy.take() { code_tui::clipboard(&mut io::stdout(), &text)?; }
        draw = true;
        match block_on(wait(&mut input, &app)) {
            Wake::Input(event) => match event? {
                Event::Key(key) => if app.key(key) == Some(Effect::Quit) { return Ok(()) },
                Event::Paste(text) => app.paste(&text),
                _ => {}
            },
            Wake::Sql(event) => app.sql.receive(event, &mut app.editor),
            // Background work for the editor (its idle tick, every 5 s): drawn only when it changed what shows.
            Wake::Editor(c) => draw = app.editor.dispatch(c).repaint,
            Wake::Theme(t) => { app.editor.dispatch(code_core::session::Completion::Theme(Box::new(t))); }
            Wake::Tick => {}
            Wake::Closed => return Ok(()),
        }
        draw |= app.sql.drain(&mut app.editor);
        io::stdout().flush()?;
    }
}

struct Restore;
impl Drop for Restore {
    fn drop(&mut self) {
        leave();
    }
}

/// Gives the terminal back as it was.
fn leave() {
    #[cfg(not(windows))]
    let _ = crossterm::execute!(io::stdout(), crossterm::event::PopKeyboardEnhancementFlags);
    let _ = crossterm::execute!(io::stdout(), crossterm::event::DisableBracketedPaste);
    ratatui::restore();
}

/// SIGTERM or SIGHUP: give the terminal back, as quitting does, instead of leaving it in the alternate screen. One
/// idle thread; a handler can't take the stdout lock.
#[cfg(unix)]
fn restore_on_signal() {
    use signal_hook::consts::{SIGHUP, SIGTERM};
    let Ok(mut signals) = signal_hook::iterator::Signals::new([SIGTERM, SIGHUP]) else { return };
    std::thread::spawn(move || {
        if let Some(signal) = signals.forever().next() {
            // held to exit: no frame is drawn after the terminal is restored
            let _stdout = io::stdout().lock();
            leave();
            std::process::exit(128 + signal);
        }
    });
}

/// Windows ends a console program on Ctrl+Break or closing its window, which takes the console with it: there is
/// no terminal left to give back.
#[cfg(not(unix))]
fn restore_on_signal() {}

/// The terminal app: the core, the hosted editor pane, and what depends on the terminal's size.
pub struct App {
    pub(crate) sql: Sql,
    /// The focused cell's editor, Lenz Code's hosted session.
    pub(crate) editor: code_core::session::Session,
    pane: code_tui::Pane,
    /// Whether this frame drew the editor (its cell may be scrolled out of view).
    pane_drawn: bool,
    /// The grid's first shown row and column, for the statement they were last clamped for.
    grid: (u64, usize, usize),
    /// Rows of the grid at the last draw (Page Up/Down).
    grid_page: usize,
    /// A dialog's first shown line, the largest that still fills its box, and its height at the last draw.
    dialog_top: usize,
    dialog_max: usize,
    dialog_page: usize,
    /// Highlighted cells, by cell id, for the text they were parsed from.
    syntax: HashMap<u64, (Arc<str>, Parsed)>,
    /// Text the editor copied, for the terminal's clipboard.
    copy: Option<String>,
    /// The pane asked for another draw.
    redraw: bool,
}

impl App {
    pub fn new(config: Config, path: Option<PathBuf>) -> Self {
        let (sql, editor) = Sql::new(config, path.as_deref());
        Self {
            sql,
            editor,
            pane: code_tui::Pane::default(),
            pane_drawn: false,
            grid: (0, 0, 0),
            grid_page: 1,
            dialog_top: 0,
            dialog_max: 0,
            dialog_page: 1,
            syntax: HashMap::new(),
            copy: None,
            redraw: false,
        }
    }

    fn command(&mut self, command: Command) -> Option<Effect> {
        // A refused command leaves its reason as the core's notice.
        Some(self.sql.run(command, &mut self.editor).unwrap_or(Effect::None))
    }

    pub fn paste(&mut self, text: &str) {
        if self.sql.dialog().is_none() && self.sql.area() == Area::Editor && self.sql.filtering().is_none() && let Some(effect) = self.pane.paste(&mut self.editor, text) {
            self.copy = effect.copy.or(self.copy.take());
        }
    }

    /// Route a key to the open dialog first, then to the notebook's keys, then to the focused cell's editor or
    /// result. `None`: the key does nothing here.
    pub fn key(&mut self, key: KeyEvent) -> Option<Effect> {
        if key.kind == KeyEventKind::Release { return None; }
        let (ctrl, shift, alt) = (key.modifiers.contains(KeyModifiers::CONTROL), key.modifiers.contains(KeyModifiers::SHIFT), key.modifiers.contains(KeyModifiers::ALT));
        // Through any dialog: quit, and stop a run.
        match key.code {
            KeyCode::Char('q') if ctrl => return self.command(Command::Quit),
            KeyCode::F(2) if ctrl => return self.command(Command::Stop),
            _ => {}
        }
        if let Some(dialog) = self.sql.dialog().cloned() { return self.dialog_key(&dialog, key); }
        if let Some(filter) = self.sql.filtering() {
            let mut text = filter.to_owned();
            match key.code {
                KeyCode::Esc | KeyCode::Enter => return self.command(Command::EndFilter),
                KeyCode::Backspace => { text.pop(); }
                KeyCode::Char(c) if !ctrl && !alt => text.push(c),
                _ => return None,
            }
            return self.command(Command::Filter(text));
        }
        let command = match key.code {
            KeyCode::F(10) => Some(Command::ShowCommands),
            KeyCode::F(5) if shift => Some(Command::RunAll),
            KeyCode::F(5) => Some(Command::Run),
            KeyCode::Enter if ctrl => Some(Command::Run),
            KeyCode::Char('s') if ctrl => Some(Command::Save),
            KeyCode::Up if alt => Some(Command::PreviousCell),
            KeyCode::Down if alt => Some(Command::NextCell),
            KeyCode::F(6) => Some(Command::SwitchArea),
            _ => None,
        };
        if let Some(command) = command { return self.command(command); }
        match self.sql.area() {
            Area::Results => self.result_key(key),
            Area::Editor => self.editor_key(key),
        }
    }

    fn editor_key(&mut self, key: KeyEvent) -> Option<Effect> {
        // Up on the first line and Down on the last move to the neighbouring cell, as the next line would.
        let edge = match key.code {
            KeyCode::Up if key.modifiers.is_empty() => Some(Command::EdgeUp),
            KeyCode::Down if key.modifiers.is_empty() => Some(Command::EdgeDown),
            _ => None,
        };
        if let Some(edge) = edge.filter(|c| self.sql.ready(c, &self.editor).is_ok()) { return self.command(edge); }
        let effect = self.pane.key(&mut self.editor, key)?;
        if let Some(text) = effect.copy { self.copy = Some(text); }
        Some(Effect::None)
    }

    fn result_key(&mut self, key: KeyEvent) -> Option<Effect> {
        let column = self.sql.book().cells().get(self.sql.book().focused()).and_then(|c| c.shown())?.cursor.1;
        let page = self.grid_page;
        let command = match key.code {
            KeyCode::Esc => Command::SwitchArea,
            KeyCode::Up => Command::MoveValue(GridMove::Up),
            KeyCode::Down => Command::MoveValue(GridMove::Down),
            KeyCode::PageUp => Command::MoveValue(GridMove::PageUp(page)),
            KeyCode::PageDown => Command::MoveValue(GridMove::PageDown(page)),
            KeyCode::Home => Command::MoveValue(GridMove::First),
            KeyCode::End => Command::MoveValue(GridMove::Last),
            KeyCode::Left => Command::MoveValue(GridMove::Left),
            KeyCode::Right => Command::MoveValue(GridMove::Right),
            KeyCode::Enter => Command::ViewValue,
            KeyCode::Char('s') => Command::Sort(column),
            KeyCode::Char('f') => Command::FetchMore,
            KeyCode::Char('/') => Command::EditFilter,
            KeyCode::Char('[') => Command::PreviousResult,
            KeyCode::Char(']') => Command::NextResult,
            _ => return None,
        };
        self.command(command)
    }

    fn dialog_key(&mut self, dialog: &Dialog, key: KeyEvent) -> Option<Effect> {
        let list = |code| match code {
            KeyCode::Up => Some(Command::MenuMove(Move::Up)),
            KeyCode::Down => Some(Command::MenuMove(Move::Down)),
            KeyCode::Home | KeyCode::PageUp => Some(Command::MenuMove(Move::First)),
            KeyCode::End | KeyCode::PageDown => Some(Command::MenuMove(Move::Last)),
            KeyCode::Enter => Some(Command::MenuRun),
            KeyCode::Esc | KeyCode::F(10) => Some(Command::Dismiss),
            _ => None,
        };
        let command = match dialog {
            Dialog::Commands { .. } | Dialog::Connections { .. } => list(key.code)?,
            Dialog::History { filter, .. } => match key.code {
                KeyCode::Backspace => { let mut f = filter.clone(); f.pop(); Command::Filter(f) }
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => Command::Filter(format!("{filter}{c}")),
                code => list(code)?,
            },
            Dialog::Unsaved => match key.code {
                KeyCode::Char('s') | KeyCode::Enter => Command::SaveAndQuit,
                KeyCode::Char('d') => Command::DiscardAndQuit,
                KeyCode::Esc | KeyCode::Char('c') => Command::Dismiss,
                _ => return None,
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
                    _ => return None,
                };
                self.dialog_top = top.min(self.dialog_max);
                return Some(Effect::None);
            }
        };
        self.command(command)
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        self.pane_drawn = false;
        let palette = self.sql.palette();
        let p = &*palette;
        let base = style(p.fg, p.bg);
        frame.render_widget(Block::default().style(base), area);
        let [title, body, status] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1), Constraint::Length(1)]).areas(area);
        let book = self.sql.book();
        let name = book.path().and_then(|p| p.file_name()).map_or("Untitled notebook".into(), |n| n.to_string_lossy().into_owned());
        let dirty = if book.dirty(&self.editor) { " •" } else { "" };
        let connection = match self.sql.connection() {
            Some((name, true)) => format!(" — connecting to {name}…"),
            Some((name, false)) => format!(" — {name} (read-only)"),
            None => " — not connected".into(),
        };
        put(frame.buffer_mut(), title, &format!(" {}: {name}{dirty}{connection}", sql_core::APP_NAME), style(p.fg, p.header_bg).add_modifier(Modifier::BOLD));
        self.redraw = false;
        self.draw_notebook(frame, body, p);
        let hint = if self.sql.filtering().is_some() { "Type to filter · Enter done" } else if self.sql.area() == Area::Results {
            "Arrows move · Enter view · s sort · / filter · f more · [ ] results · Esc editor"
        } else { "F5 Run · Shift+F5 Run All · Ctrl+F2 Stop · F6 Results · F10 Commands" };
        let left = self.sql.status().unwrap_or_default();
        let status_style = style(p.fg, p.status_bg);
        fill(frame.buffer_mut(), status, status_style);
        put(frame.buffer_mut(), status, &format!(" {left}"), status_style);
        let room = usize::from(status.width).saturating_sub(left.width() + 4);
        if hint.width() <= room {
            let at = Rect { x: status.right().saturating_sub(hint.width() as u16 + 1), width: hint.width() as u16, ..status };
            put(frame.buffer_mut(), at, hint, style(p.dim, p.status_bg));
        }
        // The editor's popups over cells and results, under any dialog; none once the cell scrolled out of view.
        if self.pane_drawn { self.pane.popups(&self.editor, frame.buffer_mut(), area); }
        self.draw_dialog(frame, area, p);
    }

    /// The cells from the first that lets the focused one show whole (or from the focused one), each with its
    /// results under it.
    fn draw_notebook(&mut self, frame: &mut Frame, body: Rect, p: &Palette) {
        if body.is_empty() { return; }
        let book = self.sql.book();
        let focused = book.focused();
        let lines = self.sql.editor_lines(&self.editor).map_or(1, |(n, _)| n);
        let editor = (lines + 1).min(usize::from(body.height) * 2 / 3).max(3).min(usize::from(body.height)) as u16;
        let heights: Vec<u16> = (0..book.cells().len()).map(|i| self.cell_height(i, i == focused, editor)).collect();
        let mut first = focused;
        let mut used = heights.get(focused).copied().unwrap_or(0);
        while first > 0 && used.saturating_add(heights[first - 1]) <= body.height {
            first -= 1;
            used += heights[first];
        }
        let mut y = body.y;
        for (i, &height) in heights.iter().enumerate().skip(first) {
            if y >= body.bottom() { break; }
            let height = height.min(body.bottom() - y);
            let at = Rect { y, height, ..body };
            self.draw_cell(frame, at, i, i == focused, editor, p);
            y += height;
        }
    }

    /// Rows cell `i` takes: its header, its text (the editor's rows when focused, up to 10 lines else), its results.
    fn cell_height(&self, i: usize, focused: bool, editor: u16) -> u16 {
        1 + self.text_rows(i, focused, editor) + self.result_rows(i, focused)
    }

    fn text_rows(&self, i: usize, focused: bool, editor: u16) -> u16 {
        let Some(cell) = self.sql.book().cells().get(i) else { return 0 };
        if focused { return editor; }
        let lines = cell.stored().split('\n').count();
        lines.min(10) as u16
    }

    /// The result tabs, the shown result (its error's first lines, or its grid) and its summary.
    fn result_rows(&self, i: usize, focused: bool) -> u16 {
        let Some(s) = self.sql.book().cells().get(i).and_then(|c| c.shown()) else { return 0 };
        2 + match &s.state {
            State::Failed(e) => e.lines().count().min(4) as u16,
            _ if s.rows.columns().is_empty() => 0,
            _ => 1 + s.order.len().min(if focused { 10 } else { 5 }) as u16,
        }
    }

    fn draw_cell(&mut self, frame: &mut Frame, at: Rect, i: usize, focused: bool, editor: u16, p: &Palette) {
        let Some(cell) = self.sql.book().cells().get(i) else { return };
        let (id, kind) = (cell.id, cell.kind);
        let base = style(p.fg, p.bg);
        let kind_name = if kind == CellKind::Sql { "SQL" } else { "Markdown" };
        let marker = if focused { "▌" } else { " " };
        let mut header = format!("{marker}[{}] {kind_name}", i + 1);
        if let Some(total) = cell.total { header += &format!(" · {}", cell.ran_summary(total)); }
        put(frame.buffer_mut(), row(at, 0), &header, base.fg(Color::from_u32(if focused { p.accent } else { p.dim })));
        let mut y = at.y + 1;
        let text_rows = self.text_rows(i, focused, editor);
        let text_area = Rect { x: at.x + 1, y, width: at.width.saturating_sub(1), height: text_rows.min(at.bottom().saturating_sub(y)) };
        if focused {
            self.pane_drawn = !text_area.is_empty();
            self.redraw |= self.pane.draw(&mut self.editor, frame.buffer_mut(), text_area);
        } else {
            self.draw_text(frame.buffer_mut(), text_area, i, p);
        }
        y += text_area.height;
        if y < at.bottom() { self.draw_results(frame.buffer_mut(), Rect { y, height: at.bottom() - y, ..at }, id, focused, p); }
    }

    /// A cell that is not the editor: highlighted SQL, or Markdown with its headings set off; the running statement
    /// marked while its text is the text that ran.
    fn draw_text(&mut self, buf: &mut Buffer, area: Rect, i: usize, p: &Palette) {
        let Some(cell) = self.sql.book().cells().get(i) else { return };
        let (id, kind, text) = (cell.id, cell.kind, cell.stored().clone());
        let running = self.sql.running().filter(|(c, _)| *c == id && *cell.ran == *text).map(|(_, r)| r);
        let base = style(p.fg, p.bg);
        if kind == CellKind::Markdown {
            for (n, line) in text.lines().take(usize::from(area.height)).enumerate() {
                let heading = line.starts_with('#');
                let shown = line.trim_start_matches('#').trim_start();
                let s = if heading { base.fg(Color::from_u32(p.accent)).add_modifier(Modifier::BOLD) } else { base };
                put(buf, row(area, n as u16), if heading { shown } else { line }, s);
            }
            return;
        }
        // Parsed once per text: a cell's stored text changes only when it stops being the editor.
        if !self.syntax.get(&id).is_some_and(|(t, _)| Arc::ptr_eq(t, &text)) {
            match lenz_content::highlight::parse_while(Language::Sql, text.clone(), || true) {
                Some(parsed) => { self.syntax.insert(id, (text.clone(), parsed)); }
                None => { self.syntax.remove(&id); }
            }
        }
        let parsed = self.syntax.get(&id).map(|(_, parsed)| parsed);
        let lines: Vec<&str> = text.split('\n').collect();
        let shown = usize::from(area.height).min(lines.len());
        let spans = parsed.map(|p| p.spans(0..shown)).unwrap_or_default();
        let mut start = 0;
        for (n, line) in lines.iter().enumerate() {
            if n >= shown { break; }
            let line = line.strip_suffix('\r').unwrap_or(line);
            let at = row(area, n as u16);
            if n + 1 == usize::from(area.height) && lines.len() > shown {
                put(buf, at, &format!("… {} more lines", lines.len() - n), base.fg(Color::from_u32(p.dim)));
                break;
            }
            let (mut x, mut byte) = (at.x, 0);
            for c in line.chars() {
                let w = if c == '\t' { 4 } else { c.width().unwrap_or(0) as u16 };
                if x + w > at.right() { break; }
                let capture = spans.get(n).and_then(|s| s.iter().find(|(r, _)| r.contains(&byte))).map(|(_, c)| *c);
                let mut s = capture.map_or(base, |c| base.fg(Color::from_u32(p.syntax_color(c))));
                if running.as_ref().is_some_and(|r| r.contains(&(start + byte))) { s = s.bg(Color::from_u32(p.selected_bg)); }
                let symbol = if c == '\t' { "    ".to_owned() } else { c.to_string() };
                buf.set_stringn(x, at.y, &symbol, usize::from(w), s);
                x += w;
                byte += c.len_utf8();
            }
            start += lines[n].len() + 1;
        }
    }

    /// The cell's result tabs, then the shown result: its error, or its grid, and its summary.
    fn draw_results(&mut self, buf: &mut Buffer, area: Rect, cell_id: u64, focused: bool, p: &Palette) {
        let Some(cell) = self.sql.book().cells().iter().find(|c| c.id == cell_id) else { return };
        let Some(s) = cell.shown() else { return };
        let base = style(p.fg, p.bg);
        let mut tabs = String::from(" ");
        for (n, r) in cell.results.iter().enumerate() {
            let mark = match &r.state { State::Done => "✓", State::Failed(_) => "✗", State::Running => "…", State::Stopped => "■", State::Queued | State::Skipped => "–" };
            let open = if n == cell.shown { "[" } else { " " };
            let close = if n == cell.shown { "]" } else { " " };
            tabs += &format!("{open}{} {mark}{close}", n + 1);
        }
        put(buf, row(area, 0), &tabs, base.fg(Color::from_u32(p.dim)));
        let content = Rect { y: area.y + 1, height: area.height.saturating_sub(2), ..area };
        let mut grid = None;
        match &s.state {
            State::Failed(e) => {
                for (n, line) in e.lines().take(usize::from(content.height)).enumerate() { put(buf, row(content, n as u16), &format!(" {line}"), base.fg(Color::from_u32(p.error))); }
            }
            _ if s.rows.columns().is_empty() => {}
            _ => grid = Some(draw_grid(buf, content, s, focused && self.sql.area() == Area::Results, p, self.grid)),
        }
        let filter = match (self.sql.filtering(), focused) { (Some(f), true) => format!(" · filter: {f}▏"), _ if !s.view.filter.is_empty() => format!(" · filter: {}", s.view.filter), _ => String::new() };
        if area.height >= 2 { put(buf, row(area, area.height - 1), &format!(" {}{filter}", s.summary()), base.fg(Color::from_u32(p.dim))); }
        // The focused cell's grid keeps its scroll for the keys.
        if let Some((at, page)) = grid.filter(|_| focused) { (self.grid, self.grid_page) = (at, page); }
    }

}

/// Column names with their types, then the rows in the view's order from the first that keeps the cursor in view;
/// numbers right-aligned, NULL dimmed. `scroll`: the statement, first row and first column last shown; returns them
/// as now shown, with the rows shown.
fn draw_grid(buf: &mut Buffer, area: Rect, s: &Statement, active: bool, p: &Palette, scroll: (u64, usize, usize)) -> ((u64, usize, usize), usize) {
    if area.height < 2 || area.width == 0 { return (scroll, 1); }
    let base = style(p.fg, p.bg);
    let shown = usize::from(area.height - 1);
    let (row_at, column_at) = s.cursor;
    let (mut top, mut left) = if scroll.0 == s.id { (scroll.1, scroll.2) } else { (0, 0) };
    if row_at < top { top = row_at; }
    if row_at >= top + shown { top = row_at + 1 - shown; }
    top = top.min(s.order.len().saturating_sub(shown));
    left = left.min(column_at);
    let columns = s.rows.columns();
    let width_of = |c: usize| -> usize {
        let head = columns[c].name.width() + 1 + s.rows.type_label(c).width();
        s.order.iter().skip(top).take(shown).filter_map(|&r| s.rows.rows().get(r)?.get(c)).map(|v| v.display().width()).chain([head]).max().unwrap_or(4).clamp(4, 30)
    };
    // The cursor's column stays in view.
    loop {
        let used: usize = (left..=column_at.min(columns.len().saturating_sub(1))).map(|c| width_of(c) + 3).sum();
        if used <= usize::from(area.width) || left >= column_at { break; }
        left += 1;
    }
    let mut x = area.x + 1;
    for (c, column) in columns.iter().enumerate().skip(left) {
        if x >= area.right() { break; }
        let w = width_of(c) as u16;
        let room = area.right() - x;
        let head = format!("{} {}", column.name, s.rows.type_label(c));
        let sort = match s.view.sort { Some((sc, true)) if sc == c => "↑", Some((sc, false)) if sc == c => "↓", _ => "" };
        buf.set_stringn(x, area.y, format!("{head}{sort}"), usize::from(w.min(room)), base.add_modifier(Modifier::BOLD | Modifier::UNDERLINED));
        let numeric = s.rows.numeric(c);
        for (n, &r) in s.order.iter().skip(top).take(shown).enumerate() {
            let Some(value) = s.rows.rows().get(r).and_then(|row| row.get(c)) else { continue };
            let text = value.display();
            let text = clip(&text, usize::from(w));
            let pad = usize::from(w).saturating_sub(text.width());
            let cell = if numeric { format!("{}{text}", " ".repeat(pad)) } else { text.into_owned() };
            let mut st = if matches!(value, sql_core::result::Value::Null) { base.fg(Color::from_u32(p.dim)).add_modifier(Modifier::ITALIC) } else { base };
            if active && top + n == row_at && c == column_at { st = st.bg(Color::from_u32(p.selected_bg)); }
            buf.set_stringn(x, area.y + 1 + n as u16, cell, usize::from(w.min(room)), st);
        }
        x = x.saturating_add(w + 3);
    }
    ((s.id, top, left), shown)
}

impl App {
    fn draw_dialog(&mut self, frame: &mut Frame, area: Rect, p: &Palette) {
        let Some(open) = self.sql.dialog().cloned() else { return };
        let base = style(p.fg, p.bg);
        let selected = base.bg(Color::from_u32(p.selected_bg));
        let width = usize::from(dialog_width(area)).saturating_sub(2).max(1);
        let list = |rows: Vec<(String, bool)>, at: usize, title: &str, frame: &mut Frame| {
            let (mut lines, mut chosen) = (Vec::new(), 0..0);
            for (i, (text, enabled)) in rows.into_iter().enumerate() {
                let style = if i == at { selected } else { base };
                let style = if enabled { style } else { style.fg(Color::from_u32(p.dim)) };
                let start = lines.len();
                lines.extend(wrap(&text, width).into_iter().map(|line| Line::styled(line, style)));
                if i == at { chosen = start..lines.len(); }
            }
            let inner = dialog(frame, area, title, lines.len().max(1), base, p.border);
            // The selected row stays in view however short the box: all of it, else its first line.
            let first = chosen.end.saturating_sub(usize::from(inner.height)).min(chosen.start);
            frame.render_widget(Paragraph::new(lines.split_off(first.min(lines.len()))).style(base), inner);
        };
        match &open {
            Dialog::Commands { selected: at } => {
                let rows = MENU.iter().map(|c| match self.sql.ready(c, &self.editor) {
                    Ok(()) => (c.label().to_owned(), true),
                    Err(why) => (format!("{} — {why}", c.label()), false),
                }).collect();
                list(rows, *at, "Commands", frame);
            }
            Dialog::Connections { selected: at } => {
                let rows = self.sql.connections().iter().map(|c| (format!("{} — {}", c.name, c.path.display()), true)).collect();
                list(rows, *at, "Connect", frame);
            }
            Dialog::History { selected: at, filter } => {
                let mut rows: Vec<(String, bool)> = vec![(format!("Filter: {filter}▏"), true)];
                rows.extend(self.sql.history_rows().into_iter().map(|row| (row, true)));
                if rows.len() == 1 { rows.push(("No statements yet".into(), false)); }
                list(rows, at + 1, "Query History", frame);
            }
            Dialog::Unsaved => {
                let rows = vec![
                    ("The notebook has unsaved changes.".to_owned(), true),
                    ("s  Save and quit".to_owned(), true),
                    ("d  Quit without saving".to_owned(), true),
                    ("Esc  Keep editing".to_owned(), true),
                ];
                list(rows, usize::MAX, "Quit", frame);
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
