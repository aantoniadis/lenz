//! Lenz SQL's terminal adapter: translates keys into `sql-core` commands and draws its state with Ratatui. The
//! `lenz-sql-tui` binary runs [`main`]. No GUI dependency.
#![forbid(unsafe_code)]

use std::{ffi::OsString, io, io::IsTerminal, process::ExitCode};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};
use sql_core::{Command, Config, Dialog, Effect, MENU, Move, Sql};
use unicode_width::UnicodeWidthChar;

#[cfg(test)]
mod tests;
#[cfg(all(test, feature = "gui-test"))]
mod parity_tests;

const HELP: &str = "Usage: lenz-sql-tui
       lenz-sql-tui --help | --version
lenz sql --tui takes the same arguments.";

pub fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if lenz_content::about::wants_version(&args) {
        println!("{}", lenz_content::about::version_line("lenz-sql-tui"));
        return ExitCode::SUCCESS;
    }
    match args.as_slice() {
        [] => {}
        [a] if a == "--help" || a == "-h" => {
            println!("{} terminal\n{HELP}", sql_core::APP_NAME);
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("lenz-sql-tui: unexpected arguments\n{HELP}");
            return ExitCode::from(2);
        }
    }
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!("lenz sql --tui needs an interactive terminal on stdin and stdout");
        return ExitCode::from(2);
    }
    match run(App::new(Config::from_env(true))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("lenz-sql-tui: {e}");
            ExitCode::from(2)
        }
    }
}

/// Draw, then wait for the next key or resize: an idle terminal app neither polls nor repaints.
fn run(mut app: App) -> io::Result<()> {
    let mut terminal = ratatui::try_init()?;
    let _restore = Restore;
    restore_on_signal();
    loop {
        terminal.draw(|frame| app.draw(frame))?;
        // A resize, focus or paste event only redraws.
        if let Event::Key(key) = crossterm::event::read()? {
            match app.key(key) {
                Some(Effect::Quit) => return Ok(()),
                Some(Effect::None) | None => {}
            }
        }
    }
}

struct Restore;
impl Drop for Restore {
    fn drop(&mut self) {
        ratatui::restore();
    }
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
            ratatui::restore();
            std::process::exit(128 + signal);
        }
    });
}

/// Windows ends a console program on Ctrl+Break or closing its window, which takes the console with it: there is
/// no terminal left to give back.
#[cfg(not(unix))]
fn restore_on_signal() {}

/// The terminal app: the core and the About dialog's scroll, which depends on the terminal's size.
pub struct App {
    pub(crate) sql: Sql,
    /// About's first shown line, and the largest that still fills its box at the last draw.
    about_top: usize,
    about_max: usize,
    about_page: usize,
}

impl App {
    pub fn new(config: Config) -> Self {
        Self { sql: Sql::new(config), about_top: 0, about_max: 0, about_page: 1 }
    }

    /// Route a key to the open dialog first, else to the window's commands. `None`: the key does nothing here.
    pub fn key(&mut self, key: KeyEvent) -> Option<Effect> {
        if key.kind != KeyEventKind::Press {
            return None;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let command = match (self.sql.dialog(), key.code) {
            (_, KeyCode::Char('q')) if ctrl => Command::Quit,
            (Some(Dialog::Commands { .. }), code) => match code {
                KeyCode::Up => Command::MenuMove(Move::Up),
                KeyCode::Down => Command::MenuMove(Move::Down),
                KeyCode::Home | KeyCode::PageUp => Command::MenuMove(Move::First),
                KeyCode::End | KeyCode::PageDown => Command::MenuMove(Move::Last),
                KeyCode::Enter => Command::MenuRun,
                KeyCode::Esc | KeyCode::F(10) => Command::Dismiss,
                _ => return None,
            },
            (Some(Dialog::About), code) => {
                let top = match code {
                    KeyCode::Up => self.about_top.saturating_sub(1),
                    KeyCode::Down => self.about_top + 1,
                    KeyCode::PageUp => self.about_top.saturating_sub(self.about_page),
                    KeyCode::PageDown => self.about_top + self.about_page,
                    KeyCode::Home => 0,
                    KeyCode::End => self.about_max,
                    KeyCode::Esc | KeyCode::Enter => {
                        self.about_top = 0;
                        return Some(self.sql.run(Command::Dismiss).unwrap_or(Effect::None));
                    }
                    _ => return None,
                };
                self.about_top = top.min(self.about_max);
                return Some(Effect::None);
            }
            (None, KeyCode::F(10)) => Command::ShowCommands,
            (None, KeyCode::Char('r')) if ctrl => Command::Reload,
            (None, _) => return None,
        };
        // A refused command leaves its reason as the core's notice.
        Some(self.sql.run(command).unwrap_or(Effect::None))
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let palette = self.sql.palette();
        let base = Style::default().fg(rgb(palette.fg)).bg(rgb(palette.bg));
        let dim = base.fg(rgb(palette.dim));
        frame.render_widget(Block::default().style(base), area);
        let [title, body, status] =
            Layout::vertical([Constraint::Length(1), Constraint::Fill(1), Constraint::Length(1)]).areas(area);
        let header = base.bg(rgb(palette.header_bg));
        frame.render_widget(Paragraph::new(sql_core::APP_NAME).style(header.add_modifier(Modifier::BOLD)), title);
        let lines = vec![
            Line::styled("Connections", base.add_modifier(Modifier::BOLD)),
            Line::raw("No connections yet."),
            Line::styled(self.sql.connections_hint(), dim),
            Line::raw(""),
            Line::styled("F10 Commands · Ctrl+R Reload · Ctrl+Q Quit", dim),
        ];
        frame.render_widget(Paragraph::new(lines).style(base).wrap(Wrap { trim: false }), inset(body));
        frame.render_widget(Paragraph::new(self.sql.notice().unwrap_or_default()).style(base.bg(rgb(palette.status_bg))), status);
        let selected = base.bg(rgb(palette.selected_bg));
        match self.sql.dialog() {
            None => {}
            Some(Dialog::Commands { selected: at }) => {
                let width = usize::from(dialog_width(area)).saturating_sub(2).max(1);
                let (mut lines, mut chosen) = (Vec::new(), 0..0);
                for (i, &command) in MENU.iter().enumerate() {
                    let style = if i == at { selected } else { base };
                    let (text, style) = match self.sql.ready(command) {
                        Ok(()) => (command.label().to_owned(), style),
                        Err(why) => (format!("{} — {why}", command.label()), style.fg(rgb(palette.dim))),
                    };
                    let start = lines.len();
                    lines.extend(wrap(&text, width).into_iter().map(|line| Line::styled(line, style)));
                    if i == at { chosen = start..lines.len(); }
                }
                let inner = dialog(frame, area, "Commands", lines.len(), base, palette.border);
                // The selected row stays in view however short the box: all of it, else its first line.
                let first = chosen.end.saturating_sub(usize::from(inner.height)).min(chosen.start);
                frame.render_widget(Paragraph::new(lines.split_off(first.min(lines.len()))).style(base), inner);
            }
            Some(Dialog::About) => {
                let width = usize::from(dialog_width(area)).saturating_sub(2).max(1);
                let text = std::iter::once(lenz_content::about::version_line("lenz-sql-tui"))
                    .chain(lenz_content::about::ROWS.iter().map(|(label, value)| format!("{label}: {value}")));
                let lines: Vec<String> = text.flat_map(|line| wrap(&line, width)).collect();
                let inner = dialog(frame, area, Command::About.label(), lines.len(), base, palette.border);
                let shown = usize::from(inner.height);
                self.about_page = shown.max(1);
                self.about_max = lines.len().saturating_sub(shown);
                self.about_top = self.about_top.min(self.about_max);
                let visible: Vec<Line> = lines[self.about_top..].iter().map(|l| Line::raw(l.as_str())).collect();
                frame.render_widget(Paragraph::new(visible).style(base), inner);
            }
        }
    }
}

fn rgb(color: u32) -> Color {
    Color::Rgb((color >> 16) as u8, (color >> 8) as u8, color as u8)
}

/// One column of margin on each side, where the terminal has room for it.
fn inset(area: Rect) -> Rect {
    if area.width > 4 { Rect { x: area.x + 1, width: area.width - 2, ..area } } else { area }
}

fn dialog_width(area: Rect) -> u16 {
    area.width.min(64)
}

/// Clear a bordered box for `rows` lines of text, centred in `area` and never larger than it; return its inside.
fn dialog(frame: &mut Frame, area: Rect, title: &str, rows: usize, style: Style, border: u32) -> Rect {
    let width = dialog_width(area);
    let height = area.height.min(u16::try_from(rows + 2).unwrap_or(u16::MAX));
    let bounds = Rect { x: area.x + (area.width - width) / 2, y: area.y + (area.height - height) / 2, width, height };
    let block = Block::default().borders(Borders::ALL).border_style(style.fg(rgb(border))).title(title).style(style);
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
