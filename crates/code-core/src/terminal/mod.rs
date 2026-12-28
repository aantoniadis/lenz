//! Shared terminal sessions, input and immutable visible cell projections.
mod input;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod model;
mod worker;
pub(crate) use input::MAX_PASTE;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) use input::{encode_key, encode_paste, quote_paths};
pub use worker::Process;

use crate::keymap::KeyPress;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Id(pub u64);

/// A terminal's default text and background and its 16 ANSI colours, all from the theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    pub fg: u32,
    pub bg: u32,
    pub ansi: [u32; 16],
}
impl Colors {
    pub fn of(palette: &lenz_content::theme::Palette) -> Self {
        Self { fg: palette.fg, bg: palette.bg, ansi: palette.terminal }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseKind {
    Press(u8),
    Release(u8),
    Move(u8),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Shows a panel, which takes the keys when it has a tab for them; an empty Terminal panel gets a shell.
    Show(Panel),
    Hide(Panel),
    /// Moves the agents' panel, and shows it.
    Dock(Side),
    /// The width of the window in columns, from the adapter whenever it lays itself out anew.
    Room(usize),
    /// Pointer and layout traffic for the tab it is over: the keys stay where they are.
    At { id: Id, command: Box<Command> },
    New,
    Restart,
    Focus(bool),
    Activate(Id),
    Rename { id: Id, label: String },
    Next {
        backwards: bool,
    },
    Close,
    Stop,
    Confirm {
        ticket: u64,
        accept: bool,
    },
    Key(KeyPress),
    /// The theme changed: redraw with its colours.
    Colors(Colors),
    Text(String),
    Paste(String),
    Paths(Vec<PathBuf>),
    Resize {
        columns: usize,
        rows: usize,
    },
    Scroll {
        lines: i32,
        local: bool,
    },
    ScrollTo {
        top: bool,
    },
    Select {
        row: usize,
        column: usize,
        extend: bool,
    },
    Copy,
    Find,
    FindClose,
    Search { query: String, backwards: bool, advance: bool },
    Mouse {
        row: usize,
        column: usize,
        kind: MouseKind,
        ctrl: bool,
        alt: bool,
        shift: bool,
        /// For a press: 2 selects the word under it and 3 its line, when the program does not take the mouse.
        clicks: u8,
    },
}

impl Command {
    /// Whether the adapter tells a size it laid out, which no user asked for: such a command ends nothing the user is doing.
    pub(crate) fn measures(&self) -> bool {
        match self { Self::Room(_) | Self::Resize { .. } => true, Self::At { command, .. } => command.measures(), _ => false }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    pub fg: Option<u32>,
    pub bg: Option<u32>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
    pub dim: bool,
    pub selected: bool,
    pub search_match: bool,
    pub wide_spacer: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub columns: usize,
    pub rows: usize,
    pub cells: Vec<Cell>,
    pub cursor: Option<(usize, usize)>,
    pub scrollback: usize,
    /// Query and result; None means output/resize invalidated its coordinates.
    pub search: Option<(String, Option<bool>)>,
}

/// A program a terminal tab runs directly in its PTY instead of an interactive shell. No shell parses it, so
/// arguments reach the program literally. `env` is added on top of the inherited environment and Lenz's terminal
/// variables (`TERM`, `COLORTERM`, `TERM_PROGRAM`), so it can override them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    pub cwd: PathBuf,
    pub label: String,
    /// A test run whose results are read from what it prints.
    pub tap: Option<crate::test_report::Tap>,
}

/// How a terminal's process ended: its exit status, or the signal that terminated it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exit {
    pub code: Option<i32>,
    pub signal: Option<i32>,
}
impl Exit {
    pub fn success(&self) -> bool {
        self.code == Some(0) && self.signal.is_none()
    }
}
impl std::fmt::Display for Exit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.code, self.signal) {
            (_, Some(signal)) => {
                let name = match signal {
                    1 => " (SIGHUP)",
                    2 => " (SIGINT)",
                    3 => " (SIGQUIT)",
                    6 => " (SIGABRT)",
                    9 => " (SIGKILL)",
                    11 => " (SIGSEGV)",
                    13 => " (SIGPIPE)",
                    15 => " (SIGTERM)",
                    _ => "",
                };
                write!(f, "Terminated by signal {signal}{name}")
            }
            (Some(code), None) => write!(f, "Exited with status {code}"),
            (None, None) => f.write_str("Exited"),
        }
    }
}

/// The panels of terminal tabs: the Terminal panel's shells, the agents, and Run: the programs Lenz starts (Run and Debug
/// configurations, test runs), apart from the user's shells. Shells and Run take turns at the bottom; while a program
/// is debugged, its Run tab shows in the Debug window instead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Panel {
    #[default]
    Shells,
    Agents,
    Run,
}
impl Panel {
    pub const ALL: [Self; 3] = [Self::Shells, Self::Agents, Self::Run];
    /// The panel that shares the bottom with this one, side by side when there is room: the agents' for Shells and Run.
    pub fn other(self) -> Self {
        match self { Self::Shells | Self::Run => Self::Agents, Self::Agents => Self::Shells }
    }
}
/// Where the agents' panel stands: beside everything else with the window's full height, or at the bottom with the Terminal panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Side {
    Left,
    #[default]
    Right,
    Bottom,
}
/// Both panels show from this many columns on, and the agents' has room at a side; with fewer they share the bottom, where only
/// the one used last shows.
pub const BOTH_COLUMNS: usize = 100;
/// The columns the agents' panel gets at a side of a `window` that wide: it keeps 30, and the rest of the window 40.
pub fn side_columns(wanted: usize, window: usize) -> usize {
    wanted.clamp(30, window.saturating_sub(40).max(30))
}

pub struct Tab {
    pub(crate) id: Id,
    pub(crate) panel: Panel,
    pub(crate) generation: u64,
    pub(crate) label: String,
    /// The model the agent in this tab said it uses, as shown.
    pub(crate) model: Option<String>,
    pub(crate) cwd: PathBuf,
    pub(crate) running: bool,
    pub(crate) starting: bool,
    pub(crate) status: String,
    pub(crate) error: Option<String>,
    pub(crate) frame: Option<Arc<Frame>>,
    /// What the tab runs instead of the user's shell; Restart reruns it.
    pub(crate) program: Option<Program>,
    /// The key `Session::run_in_terminal` reuses this tab for.
    pub(crate) reuse: Option<String>,
    pub(crate) exit: Option<Exit>,
}
impl Tab {
    /// A new tab that has not started: a shell unless a program is set.
    pub(crate) fn new(id: Id, label: String, cwd: PathBuf) -> Self {
        Tab { id, panel: Panel::Shells, generation: 0, label, model: None, cwd, running: false, starting: false, status: String::new(), error: None, frame: None, program: None, reuse: None, exit: None }
    }
    pub fn id(&self) -> Id {
        self.id
    }
    pub fn panel(&self) -> Panel {
        self.panel
    }
    /// Each start or restart has a new generation, so a caller can tell its run from a later one.
    pub fn generation(&self) -> u64 {
        self.generation
    }
    /// The program this tab runs instead of a shell.
    pub fn program(&self) -> Option<&Program> {
        self.program.as_ref()
    }
    /// The key this tab is reused for by `Session::run_in_terminal`.
    pub fn reuse(&self) -> Option<&str> {
        self.reuse.as_deref()
    }
    /// How this generation's process ended: None while it starts or runs, and after a failed start. A Stop
    /// records the signal that ended it once cleanup finishes.
    pub fn exit(&self) -> Option<Exit> {
        self.exit
    }
    pub fn label(&self) -> &str {
        &self.label
    }
    /// The label as a heading shows it: with the model of the agent that runs here.
    pub fn title(&self) -> std::borrow::Cow<'_, str> {
        self.model.as_ref().map_or_else(|| (&*self.label).into(), |model| format!("{} · {model}", self.label).into())
    }
    pub fn cwd(&self) -> &Path {
        &self.cwd
    }
    pub fn running(&self) -> bool {
        self.running
    }
    pub fn starting(&self) -> bool {
        self.starting
    }
    pub fn status(&self) -> &str {
        &self.status
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn frame(&self) -> Option<&Arc<Frame>> {
        self.frame.as_ref()
    }
}

/// A confirmation the panel asks for: both adapters show its title, text and accept label.
pub struct Prompt {
    pub ticket: u64,
    pub title: &'static str,
    pub text: String,
    /// The accepting button's label; the other button cancels.
    pub accept: &'static str,
}
/// What a panel shows.
#[derive(Default)]
struct Front {
    active: Option<Id>,
    shown: bool,
}
/// The tabs of both panels, which share one list of processes. Without a panel named, a question is about the one that has the
/// keys, or had them last.
#[derive(Default)]
pub struct State {
    pub(crate) tabs: Vec<Tab>,
    shells: Front,
    agents: Front,
    run: Front,
    panel: Panel,
    focused: bool,
    /// The window's width, as the adapter said ([`Command::Room`]).
    pub(crate) columns: usize,
    pub(crate) prompt: Option<Prompt>,
    pub(crate) find: Option<String>,
    pub(crate) find_cursor: lenz_content::field_edit::Cursor,
}
impl State {
    pub fn find_cursor(&self) -> lenz_content::field_edit::Cursor { self.find_cursor }
    fn front(&self, panel: Panel) -> &Front {
        match panel { Panel::Shells => &self.shells, Panel::Agents => &self.agents, Panel::Run => &self.run }
    }
    fn front_mut(&mut self, panel: Panel) -> &mut Front {
        match panel { Panel::Shells => &mut self.shells, Panel::Agents => &mut self.agents, Panel::Run => &mut self.run }
    }
    /// The panel that has the keys, or had them last.
    pub fn panel(&self) -> Panel {
        self.panel
    }
    pub fn view(&self, panel: Panel) -> View<'_> {
        View { state: self, panel }
    }
    /// Whether `panel` is on the screen: without room for both, only the one used last is.
    pub fn visible(&self, panel: Panel, both: bool) -> bool {
        let partner_shown = match panel { Panel::Agents => self.shells.shown || self.run.shown, _ => self.agents.shown };
        self.front(panel).shown && (both || self.panel == panel || !partner_shown)
    }
    /// The width of the window, as the adapter told it last ([`Command::Room`]).
    pub fn columns(&self) -> usize {
        self.columns
    }
    pub fn any_shown(&self) -> bool {
        self.shells.shown || self.agents.shown || self.run.shown
    }
    /// A terminal has the keys.
    pub fn focused(&self) -> bool {
        let front = self.front(self.panel);
        self.focused && front.shown && front.active.is_some()
    }
    /// Where there is no room beside the files, a panel takes it only while the user is in it, or opened it to start an agent.
    pub fn in_use(&self) -> bool {
        self.focused() || (self.front(self.panel).shown && self.front(self.panel).active.is_none())
    }
    /// The tabs of both panels.
    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }
    /// The tab that commands are for: in front of the panel used last, or of the other while that one is empty.
    pub fn active(&self) -> Option<&Tab> {
        self.view(self.current()).active()
    }
    pub(crate) fn active_id(&self) -> Option<Id> {
        self.front(self.current()).active
    }
    pub(crate) fn current(&self) -> Panel {
        if self.front(self.panel).active.is_some() { return self.panel }
        // Else the panel shown with a tab, then any with one.
        let with_tab = |p: Panel| self.front(p).active.is_some();
        Panel::ALL.into_iter().find(|p| with_tab(*p) && self.front(*p).shown).or_else(|| Panel::ALL.into_iter().find(|p| with_tab(*p))).unwrap_or(self.panel.other())
    }
    /// Whether the tab is in front of a panel that shows.
    pub(crate) fn in_front(&self, id: Id) -> bool {
        Panel::ALL.into_iter().any(|p| self.front(p).shown && self.front(p).active == Some(id))
    }
    pub(crate) fn show(&mut self, panel: Panel) {
        // The Terminal and Run panels take turns at the bottom.
        match panel { Panel::Shells => self.run.shown = false, Panel::Run => self.shells.shown = false, Panel::Agents => {} }
        self.front_mut(panel).shown = true;
        self.panel = panel;
        self.focused = self.front(panel).active.is_some();
    }
    /// Puts the tab in front of its panel, which shows and takes the keys.
    pub(crate) fn go_to(&mut self, id: Id) {
        let Some(panel) = self.tabs.iter().find(|t| t.id == id).map(|t| t.panel) else { return };
        self.front_mut(panel).active = Some(id);
        self.show(panel);
    }
    pub(crate) fn blur(&mut self) {
        self.focused = false;
    }
    pub(crate) fn hide(&mut self, panel: Panel) {
        self.front_mut(panel).shown = false;
        if self.panel == panel {
            self.focused = false;
            let empty = |p| self.front(p).active.is_none();
            let others = Panel::ALL.into_iter().filter(|p| *p != panel);
            let next = others.clone().find(|p| self.front(*p).shown).or_else(|| others.clone().find(|p| empty(panel) && !empty(*p)));
            if let Some(next) = next { self.panel = next; }
        }
    }
    /// Puts the tab in front of its panel, which neither shows for it nor gives it the keys.
    pub(crate) fn put_in_front(&mut self, id: Id) {
        let Some(panel) = self.tabs.iter().find(|t| t.id == id).map(|t| t.panel) else { return };
        if self.front_mut(panel).active.replace(id) != Some(id) && self.panel == panel { self.focused = false; }
    }
    /// The Debug window shows the Run panel's tab (its program is debugged): the Run panel counts as shown, the
    /// Terminal panel gives way, and the keys stay where they are.
    pub(crate) fn host_run(&mut self) {
        self.run.shown = self.run.active.is_some();
        self.shells.shown = false;
        if self.panel == Panel::Shells { self.focused = false; }
    }
    /// Takes the tab away. The one after it comes to the front, or the last; a panel without tabs hides.
    pub(crate) fn remove(&mut self, id: Id) {
        let Some(at) = self.tabs.iter().position(|t| t.id == id) else { return };
        let panel = self.tabs.remove(at).panel;
        if self.front(panel).active != Some(id) { return; }
        let next = self.tabs.iter().skip(at).chain(self.tabs.iter().take(at).rev()).find(|t| t.panel == panel).map(|t| t.id);
        self.front_mut(panel).active = next;
        if next.is_none() { self.hide(panel); }
    }
    /// There is no agents' panel any more: its tabs go on in the Terminal panel. Whether anything changed.
    #[cfg(all(feature = "ai", unix))]
    pub(crate) fn join(&mut self) -> bool {
        if !self.agents.shown && self.agents.active.is_none() { return false; }
        let Front { active, shown } = std::mem::take(&mut self.agents);
        for tab in self.tabs.iter_mut().filter(|t| t.panel == Panel::Agents) { tab.panel = Panel::Shells; }
        // A shell the user looks at stays in front.
        if active.is_some() && (self.panel == Panel::Agents || !self.shells.shown) { self.shells = Front { active, shown: shown || self.shells.shown }; }
        self.panel = Panel::Shells;
        true
    }
    pub fn find(&self) -> Option<&str> { self.find.as_deref() }
    pub fn find_status(&self) -> &'static str {
        match self.find() {
            None | Some("") => "Enter text",
            Some(query) => match self.active().and_then(|t| t.frame()).and_then(|f| f.search.as_ref()).filter(|(q,_)| q == query) {
                Some((_,Some(true))) => "Match",
                Some((_,Some(false))) => "No matches",
                Some((_,None)) => "Output changed · Enter searches",
                None => "Searching…",
            }
        }
    }
    /// A bounded, horizontally revealed find row for either adapter.
    pub fn find_label(&self, columns: usize, marked: &str) -> Option<String> {
        let query = self.find()?;
        let status = self.find_status();
        let help = if columns > 64 { format!("  {status} · Enter/Shift+Enter · Esc") } else { format!("  {status}") };
        let room = columns.saturating_sub(7 + lenz_content::wrap::width(&help));
        let value = format!("{query}{marked}");
        let mut used = 0;
        let tail = value.char_indices().rev().take_while(|(_,c)| {
            used += lenz_content::wrap::width(&c.to_string()); used <= room
        }).last().map_or(value.len(), |(at,_)| at);
        Some(format!("Find: {}▏{help}", value.get(tail..).unwrap_or_default()))
    }
    pub fn prompt(&self) -> Option<&Prompt> {
        self.prompt.as_ref()
    }
}
/// One panel as the adapters draw it.
#[derive(Clone, Copy)]
pub struct View<'a> {
    state: &'a State,
    panel: Panel,
}
impl<'a> View<'a> {
    pub fn shown(self) -> bool {
        self.state.front(self.panel).shown
    }
    /// It has the keys.
    pub fn focused(self) -> bool {
        self.state.panel == self.panel && self.state.focused()
    }
    pub fn tabs(self) -> impl Iterator<Item = &'a Tab> + Clone {
        self.state.tabs.iter().filter(move |t| t.panel == self.panel)
    }
    pub fn active(self) -> Option<&'a Tab> {
        let id = self.state.front(self.panel).active?;
        self.state.tabs.iter().find(|t| t.id == id)
    }
    /// What is looked for in its front tab: one panel at a time has a find row, the one with the keys.
    pub fn find(self) -> Option<&'a str> {
        self.state.find().filter(|_| self.state.panel == self.panel)
    }
}
