//! Lenz Code's whole terminal view inside another app (Lenz SQL): the host draws it into part of its screen, gives it
//! the keys it does not take itself, and reads its session. What the host hides it sets with
//! [`code_core::session::Command::SetHost`]; the view's own state stays private.
use std::{io, path::PathBuf, time::Instant};

use code_core::session::{Command, CommandId, Completion, Config, Session};
use crossterm::event::Event;
use ratatui::{Frame, buffer::Buffer, layout::Rect, style::Style};

use crate::app::{App, Prompt};

/// What a host puts into the view.
#[derive(Default)]
pub struct Parts {
    /// Buttons for the end of the tabs.
    pub tools: Vec<(String, Style)>,
    /// A page over the view's files, of their size, under its dialogs: the host's start screen, or, at its area within
    /// the view, a page in place of a file's text.
    pub page: Option<Buffer>,
    /// The rows at the bottom that the host draws itself, but beside an agents' panel at a side, which goes down to the end.
    pub under: u16,
}

pub struct Editor {
    app: App,
    /// Where the view last drew, for pointer events in its own coordinates.
    area: Rect,
    /// Quitting asks about unsaved files through Lenz Code's close.
    closing: code_core::close::CloseCoordinator,
}

impl Editor {
    /// The view on `root` (Lenz SQL's consoles folder), with its settings under `config`'s folders.
    pub fn new(config: Config, root: Option<PathBuf>) -> Self { Self::from(App::new(config, root)) }

    /// The view of the host's `session` (its host profile already set), opened on `root`.
    pub fn with_session(session: Session, root: Option<PathBuf>) -> Self { Self::from(App::with_session(session, root)) }

    fn from(app: App) -> Self { Self { app, area: Rect::default(), closing: Default::default() } }

    pub fn session(&self) -> &Session { &self.app.session }

    /// Whether the view draws Nerd Font glyphs (Lenz Code's File Icons setting, or `LENZ_ICONS`): the host's glyphs
    /// follow it, so a terminal without a Nerd Font shows plain marks.
    pub fn nerd_icons(&self) -> bool { self.app.nerd_icons() }

    pub fn dispatch(&mut self, command: Command) { self.app.dispatch(command); }

    /// Terminal input for the view: a pointer event in the host's coordinates (one outside the view's area is not
    /// its), a resize as the view's own area. Returns whether it asks for a redraw.
    pub fn handle(&mut self, event: Event) -> bool {
        match event {
            Event::Mouse(mut mouse) => {
                let Rect { x, y, width, height } = self.area;
                if mouse.column < x || mouse.row < y || mouse.column >= x + width || mouse.row >= y + height { return false; }
                mouse.column -= x;
                mouse.row -= y;
                self.app.handle(Event::Mouse(mouse))
            }
            Event::Resize(..) => self.app.handle(Event::Resize(self.area.width, self.area.height)),
            event => self.app.handle(event),
        }
    }

    pub fn apply(&mut self, completion: Completion) -> bool { self.app.apply(completion) }

    pub fn tick(&mut self, now: Instant) -> bool { self.app.tick(now) }

    pub fn next_deadline(&self) -> Option<Instant> { self.app.next_deadline() }

    /// Starts the theme work a drawn view needs (as Lenz Code's runtime does after each draw).
    pub fn start_themes(&mut self) { self.app.session.start_themes(); }

    /// What an agents' panel at a side leaves of `area`: the view's files and, below them, the host's own rows share it.
    pub fn beside_agents(&mut self, area: Rect) -> Rect { if area.is_empty() { area } else { self.app.place_agents(area).1 } }

    /// Draws the view into `area` of `frame`; with `focused`, its cursor too. Returns where the host's buttons
    /// went, none where the tabs need the room.
    pub fn draw(&mut self, frame: &mut Frame, area: Rect, focused: bool, parts: Parts) -> Vec<Rect> {
        self.app.host = parts;
        if self.area.width != area.width || self.area.height != area.height {
            self.area = area;
            self.app.handle(Event::Resize(area.width, area.height));
        }
        self.area = area;
        crate::projects::draw_offscreen(frame, &mut self.app, area, focused);
        self.app.layout.host_tools.iter().map(|r| Rect { x: r.x + area.x, y: r.y + area.y, ..*r }).collect()
    }

    /// Pane `pane`'s room under its tabs at the last draw, in the host's coordinates.
    pub fn files(&self, pane: u8) -> Rect {
        let r = self.app.layout.files.get(usize::from(pane)).copied().unwrap_or_default();
        Rect { x: r.x + self.area.x, y: r.y + self.area.y, ..r }
    }

    /// The command `key` runs in the view's keymap.
    pub fn command_for(&self, key: crossterm::event::KeyEvent) -> Option<CommandId> { self.app.session.keymap().command(&crate::app::key_press(key)?) }

    /// The host took this key itself: it is no tap of Shift.
    pub fn key_elsewhere(&mut self, key: crossterm::event::KeyEvent) { self.app.double_shift.key(key.modifiers.contains(crossterm::event::KeyModifiers::SHIFT)); }

    /// Runs one of the view's commands, as its key does.
    pub fn run(&mut self, id: CommandId) { self.app.run_command(id); }

    /// Opens the view's menu at its top left, under the host's button for it.
    pub fn open_menu(&mut self) { self.app.open_menu(None, 0); }

    pub fn open_help(&mut self) { self.app.prompt(Prompt::Help); }

    /// The caret's place, and the cells it keeps while it changes.
    pub fn position(&self) -> (String, u16) { self.app.position() }

    /// The view's dialog has dimmed the page behind it: the host dims the rest of its window.
    pub fn dims(&self) -> bool {
        self.app.modal.as_ref().is_some_and(|m| !matches!(m.kind, Prompt::Menu(_) | Prompt::Context { .. } | Prompt::Themes))
    }

    /// One of Lenz Code's dialogs holds the keys: the host's own keys wait.
    pub fn modal(&self) -> bool { self.app.modal.is_some() }

    /// Lenz Code's Quit asked to end the app; the host asks about its own work first.
    pub fn take_quit(&mut self) -> bool { std::mem::take(&mut self.app.quit) | std::mem::take(&mut self.app.quit_all) }

    /// Begins quitting: Lenz Code asks about unsaved files first, in its own dialog.
    pub fn begin_quit(&mut self) {
        self.closing.register(self.app.session.id());
        self.closing.begin(&mut [&mut self.app.session]);
    }

    /// How quitting goes: `Some(true)` quit now, `Some(false)` the user kept editing, `None` still asking (or not
    /// quitting). Call after every input while a quit is under way.
    pub fn closing(&mut self) -> Option<bool> {
        use code_core::close::Progress;
        if !self.closing.pending() { return None; }
        self.app.remember_explorer();
        match self.closing.progress(&mut [&mut self.app.session]) {
            Progress::Pending(_) => { self.app.clamp(); None }
            Progress::Committed(_) => Some(true),
            Progress::Cancelled => { self.app.clamp(); Some(false) }
            Progress::Idle => None,
        }
    }

    /// The pointer is over text, for the terminal's I-beam.
    pub fn pointer_text(&self) -> bool { self.app.pointer_text }

    /// The cell of the run control drawn beside 0-based `line` in the last frame, in the host's coordinates, for a
    /// host's tests and replays.
    pub fn run_control_cell(&self, line: usize) -> Option<(u16, u16)> {
        let (x, y) = self.app.layout.panes.iter().find_map(|p| Some((p.run_x?, p.runs.iter().find(|&&(_, l)| l == line)?.0)))?;
        Some((x + self.area.x, y + self.area.y))
    }

    /// Puts the host's text on the clipboard at the next [`Editor::flush_clipboard`]. A copy of the editor's still
    /// waiting is replaced, and its ticket ends: a close waiting on it goes on.
    pub fn copy(&mut self, text: String) {
        if let Some(ticket) = self.app.copy_ticket.take() { self.app.dispatch(code_core::session::Command::ClipboardTextPublished(ticket)); }
        self.app.copy = Some(text);
    }

    /// Writes text the view copied to the terminal's clipboard (OSC 52), once its copy is still current.
    pub fn flush_clipboard(&mut self, out: &mut impl io::Write) -> io::Result<()> {
        crate::runtime::flush_clipboards(std::slice::from_mut(&mut self.app), out)
    }
}

#[cfg(test)]
mod tests {
    use code_core::{actions::CommandGroup, host::Host};
    use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    use ratatui::{Terminal, backend::TestBackend};

    use super::*;
    use crate::app::tests::{config, settle};

    fn sql_host() -> Host {
        Host { hidden_groups: vec![CommandGroup::Git, CommandGroup::Metadata, CommandGroup::Dialect, CommandGroup::Terminal], hidden: vec![CommandId::About], plain: true, panel: false, ..Default::default() }
    }

    #[test]
    fn the_view_draws_in_its_rect_takes_pointer_events_there_and_hides_the_hosts_controls() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("consoles");
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::write(root.join("a/console.sql"), "select 1;\nselect 2;\n").unwrap();
        let mut editor = Editor::with_session(Session::with_text_input(config(dir.path()), true), Some(root.clone()));
        editor.dispatch(Command::SetHost(Some(sql_host())));
        editor.dispatch(Command::SetHostStatus("Numbers · SQLite".into()));
        editor.dispatch(Command::Open(root.join("a/console.sql")));
        settle(&mut editor.app, |a| a.session.state().active().is_some_and(|t| t.loaded()));
        let area = Rect::new(6, 4, 90, 22);
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        let mut tools = Vec::new();
        terminal.draw(|frame| {
            let parts = Parts { tools: vec![(" Stop ".into(), Style::default()), (" Run ".into(), Style::default())], ..Default::default() };
            tools = editor.draw(frame, area, true, parts);
        }).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let text = |y: u16, xs: std::ops::Range<u16>| xs.map(|x| buffer[(x, y)].symbol()).collect::<String>();
        assert!((0..30).all(|y| text(y, 0..6).trim().is_empty() && text(y, 96..100).trim().is_empty()), "nothing left of or right of it");
        assert!((0..4).chain(26..30).all(|y| text(y, 0..100).trim().is_empty()), "nothing above or below it");
        // The bars are the host's: the first row holds the tabs with the host's tools at its end, the last one text.
        assert!(text(4, 6..96).contains("console.sql") && !(4..26).any(|y| text(y, 6..96).contains("Numbers · SQLite")));
        assert_eq!(tools.iter().map(|r| (r.y, text(r.y, r.x..r.right()))).collect::<Vec<_>>(), [(4, " Stop ".to_owned()), (4, " Run ".to_owned())]);
        for hidden in ["LSP", "Logs (", code_core::start::TAGLINE] { assert!(!(4..26).any(|y| text(y, 6..96).contains(hidden)), "{hidden}"); }
        let host = sql_host();
        let controls = &editor.app.layout.controls;
        assert!(controls.iter().all(|&(id, _)| !host.hides(id)), "{controls:?}");
        assert!(!controls.iter().any(|&(id, _)| id == CommandId::SqlDialect));

        // A click in the host's coordinates lands on the view's own row: the second line's start.
        let pane = &editor.app.layout.panes[0];
        let (y, ..) = *pane.rows.iter().find(|&&(_, line, _)| line == 1).unwrap();
        let click = |column, row| Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column, row, modifiers: KeyModifiers::NONE });
        let (x, y) = (area.x + pane.text.x, area.y + y);
        editor.handle(click(x, y));
        editor.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Up(MouseButton::Left), column: x, row: y, modifiers: KeyModifiers::NONE }));
        assert_eq!(editor.session().state().selection().map(|s| s.head), Some(10));
        assert!(!editor.handle(click(2, 2)), "a click outside the view is not its");
        assert_eq!(editor.session().state().selection().map(|s| s.head), Some(10));
    }
}
