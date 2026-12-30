//! Run Configurations and the debugger in the session.
//!
//! Run starts a configuration ([`crate::run_config`]) in the Run terminal tab. Debug starts it there under its
//! language's debugger ([`run_config::Debugger`]) listening on a private socket, and connects to that socket off the
//! UI thread; or it starts the debugger's adapter, which asks for the program's tab ([`Way`]). From then on every
//! message the adapter sends re-enters as [`Completion::Debug`] and feeds the session's [`Debugger`], whose requests go
//! back out at once. Debug Test at Caret runs the test runner's own command the same way, so its results still arrive.
//!
//! Nothing here runs or allocates before the first Run or Debug: the session holds empty state until then.
//!
//! What a frontend shows: the debugger's state ([`State::debug`]), its view in the results panel
//! ([`ResultsKind::Debug`]: frames, variables, watches and the console as rows), and per-line marks in the gutter
//! ([`State::debug_marks`]). A stop opens its frame's file at its line.

use super::*;
use crate::run_config::{self, Way};
use launches::{Again, Launched};
use debug_core::{Connection, Debugger, Incoming, Step};
use std::sync::atomic::AtomicBool;

/// Console rows shown in the debug view, newest last.
const CONSOLE_ROWS: usize = 400;
/// Lines above the execution point that show the values they name.
pub const INLINE_LINES: usize = 40;
/// The characters of one value shown inline.
const INLINE_VALUE_CHARS: usize = 40;
/// Values shown after one line; the caret's line shows more.
const INLINE_VALUES: usize = 4;
const INLINE_VALUES_AT_CARET: usize = 8;

/// A value the debugger read for the documentation popup: the name, its type when known, and the value or why not.
fn debug_value_markdown(name: &str, kind: Option<&str>, value: Result<&str, &str>, language: &str) -> String {
    let heading = match kind.filter(|k| !k.is_empty()) {
        Some(k) => format!("**`{name}`** · {k}"),
        None => format!("**`{name}`**"),
    };
    match value {
        Ok(v) => {
            let fence = if v.contains("```") { "````" } else { "```" };
            format!("{heading}\n\n{fence}{language}\n{v}\n{fence}\n")
        }
        Err(why) => format!("{heading}\n\n*{}*\n", why.replace('*', "\\*")),
    }
}

/// A hover or Quick Documentation waiting for a value the debugger reads.
pub(super) struct DebugHover {
    tab: TabId,
    at: std::ops::Range<usize>,
    name: String,
    trigger: DocTrigger,
}

/// A debugger command from a menu, a key or the debug view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DebugCommand {
    /// The debug view on its Breakpoints tab (the toolbar's View Breakpoints).
    ViewBreakpoints,
    /// The Evaluate window with this expression, evaluated (a variable's Evaluate Variable…).
    EvaluateIn(String),
    Resume,
    Pause,
    Step(Step),
    /// Evaluate in the selected frame; the answer goes to the console.
    Evaluate(String),
    AddWatch(String),
    RemoveWatch(usize),
    /// Show frame `n`'s variables and open its line.
    SelectFrame(usize),
    /// Open or close a variable (its key from [`debug_core::VariableRow::key`]).
    Toggle(Vec<String>),
    MoreFrames,
    /// Continue to the active file's caret line (a breakpoint there until the next stop).
    RunToCursor,
    /// Show thread `id`'s frames and variables; steps then act on it.
    SelectThread(i64),
    /// Show the debug view in the results panel.
    Show,
    /// Show this debug session ([`SessionRow::id`]) and where it is paused.
    ShowSession(u64),
    /// Show this tab of the debug view.
    Tab(DebugTab),
    /// The evaluate line's text, as typed.
    SetEvaluate(String),
    /// Evaluate the evaluate line's text in the selected frame, its answer the variables tab's first row.
    EvaluateLine,
    /// Watch the evaluate line's text.
    WatchLine,
    /// Select row `n` of the second column.
    PaneSelect(usize),
    /// Act on row `n` of the second column: open or close a variable, open a breakpoint's line.
    PaneActivate(usize),
    /// Show or hide the other threads below the one shown.
    ToggleThreads,
    /// Open the Evaluate window with the selection, or the name at the caret, or what it held last.
    OpenEvaluate,
    /// The Evaluate window's code, as typed (one line or many).
    SetWindowText(String),
    /// Evaluate the window's code in the selected frame; its answer is the window's tree.
    EvaluateWindow,
    CloseEvaluate,
    /// Select row `n` of the window's answer.
    WindowSelect(usize),
    /// Open or close row `n` of the window's answer.
    WindowActivate(usize),
}

/// The Evaluate window: a code fragment (an expression, or lines that define a method and call it) and its answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EvaluateWindow {
    pub text: String,
    /// The answer's selected row.
    pub at: Option<usize>,
}

/// A debug session as the frontends read it: the debugged program's name and the debugger's state. It stays after the
/// program ends, until the next Debug, so its console can still be read.
pub struct DebugSession {
    /// Its configuration's name, or what it runs or is attached to.
    pub label: String,
    pub(super) id: u64,
    pub debugger: Debugger,
    /// Which debugger it is.
    pub(crate) with: &'static run_config::Debugger,
    /// The second column's tab.
    pub tab: DebugTab,
    /// The evaluate line's text, as typed.
    pub evaluate: String,
    /// The second column's selected row.
    pub pane_at: Option<usize>,
    /// The program's Run tab and its generation (none for a program Lenz attached to): its output is the Debug
    /// window's Output tab.
    pub(crate) program: Option<(crate::terminal::Id, u64)>,
    pub(super) connection: Option<Arc<Connection>>,
    /// Ends the wait for the debugger's socket.
    pub(super) cancel: Arc<AtomicBool>,
    /// The stop Lenz last went to or told of, so later messages of the same stop do not do it again.
    shown_stop: Option<(Option<PathBuf>, u32)>,
    /// The debug view lists the threads below the one shown.
    threads_open: bool,
    /// Run to Cursor's place (file, 0-based line): sent with the file's breakpoints until the next stop.
    run_to: Option<(PathBuf, usize)>,
    /// Evaluations whose answers the status bar says, oldest first.
    evaluating: std::collections::VecDeque<String>,
    /// Its debugger was told to end the program.
    pub(super) stopping: bool,
    /// What the program's tab, of this key, starts with once the adapter asks for it or the language's server is ready.
    awaited: Option<Box<(crate::test_run::Plan, String)>>,
    /// Its adapter failed with the program waiting for it: that was said, and the program is told to end.
    pub(super) failed: bool,
}

/// How Lenz comes to a program's debugger.
pub(super) enum Reach {
    /// On this socket, once it appears; that may take so long.
    Socket(PathBuf, std::time::Duration),
    /// Lenz starts its adapter, tells it of the program, and opens the tab of this plan and key when it asks.
    Adapter { command: Box<std::process::Command>, launch: serde_json::Value, tab: Box<(crate::test_run::Plan, String)> },
    /// The language's server connects to this socket of Lenz's, then says where the program of this plan and key comes.
    LanguageServer { listener: debug_core::connection::Listener, tab: Box<(crate::test_run::Plan, String)> },
    /// The tab opens at once. When the program waits there, by the files of this folder, Lenz starts the adapter and tells it.
    Held { folder: PathBuf, command: Box<std::process::Command>, launch: serde_json::Value },
}

impl Reach {
    /// Whether the program's tab opens before its debugger is there.
    pub(super) fn tab_first(&self) -> bool { matches!(self, Self::Socket(..) | Self::Held { .. }) }
}

/// Gives the debugger's messages on, and what waits for the connection that brings them.
type Deliver = Box<dyn Fn(Incoming) + Send>;
type Connect = Box<dyn FnOnce(&AtomicBool, Deliver) -> Result<Connection, debug_core::connection::ConnectError> + Send>;

/// Where a program to debug belongs.
pub(super) struct Site<'a> {
    /// The opened folder.
    pub(super) root: &'a Path,
    /// Its variables without those of Lenz's reporter.
    pub(super) own: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    /// Its tab's key.
    pub(super) key: &'a str,
    /// A file or folder of its project.
    pub(super) at: &'a Path,
}

/// The folder of its own that a debugger's adapter gets, by the session's socket. Sockets in it need a short path.
fn adapters(socket: &Path) -> PathBuf { socket.with_extension("d") }

/// How long a language's server may take to begin with a debugger.
const SERVER_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

impl DebugSession {
    fn new(id: u64, label: String, with: &'static run_config::Debugger, debugger: Debugger) -> Self {
        Self {
            label, id, debugger, with, tab: DebugTab::default(), evaluate: String::new(), pane_at: None, program: None, connection: None, cancel: Arc::default(),
            shown_stop: None, threads_open: false, run_to: None, evaluating: Default::default(), stopping: false, awaited: None, failed: false,
        }
    }

    /// Whether the language's server debugs it, which lets go of a program and cannot end it.
    pub(super) fn by_server(&self) -> bool { matches!(self.with.way, Way::LanguageServer { .. }) }

    /// Whether its program waits in the tab until the debugger has it, and that has not happened.
    pub(super) fn held(&self) -> bool { matches!(self.with.way, Way::Held { .. }) && !self.debugger.begun() }

    /// Whether the program that it waits for is still being built.
    fn building(&self) -> bool { self.held() && self.connection.is_none() }

    pub(super) fn ended(&self) -> bool {
        *self.debugger.status() == debug_core::Status::Ended
    }

    fn paused(&self) -> bool {
        *self.debugger.status() == debug_core::Status::Stopped
    }

    /// Whether the language's server has yet to say where the program comes: its debugger is told nothing before.
    fn unready(&self) -> bool {
        self.awaited.is_some() && self.by_server()
    }
}

impl Drop for DebugSession {
    fn drop(&mut self) {
        self.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// A debugged program, for choosing the one the Debug window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRow {
    pub id: u64,
    pub label: String,
    /// What it is doing, and where it is paused (see [`State::debug_headline`]).
    pub title: String,
    pub place: String,
    /// None once it ended.
    pub running: Option<Running>,
    pub shown: bool,
}

impl SessionRow {
    /// What its row says after its name.
    pub fn detail(&self) -> String {
        [if self.shown { "shown" } else { "" }, self.title.as_str(), self.place.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
    }
}

/// The windows the left stripe switches at the bottom, as RubyMine's tool window buttons: each adapter draws its own
/// icon for each, by an exhaustive match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolWindow {
    Terminal,
    Run,
    Debug,
    Agents,
}

impl ToolWindow {
    /// The command its button runs: its name, keys and whether it shows come from it.
    pub fn command(self) -> CommandId {
        match self {
            Self::Terminal => CommandId::ShowTerminal,
            Self::Run => CommandId::ShowRunWindow,
            Self::Debug => CommandId::ShowDebugWindow,
            Self::Agents => CommandId::ShowAgentPanel,
        }
    }
}

/// The debug toolbar's controls, as RubyMine's, in their order: every one shown, those that cannot run now dimmed.
/// Each adapter draws its own icon for each, by an exhaustive match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugTool {
    Rerun,
    Stop,
    Resume,
    Pause,
    StepOver,
    StepInto,
    StepOut,
    Evaluate,
    Watch,
    Breakpoints,
    Mute,
}

impl DebugTool {
    pub const ALL: [Self; 11] = [Self::Rerun, Self::Stop, Self::Resume, Self::Pause, Self::StepOver, Self::StepInto, Self::StepOut, Self::Evaluate, Self::Watch, Self::Breakpoints, Self::Mute];

    /// The command it runs: its name, keys, availability and why not come from it.
    pub fn command(self) -> CommandId {
        match self {
            Self::Rerun => CommandId::Relaunch,
            Self::Stop => CommandId::StopLaunch,
            Self::Resume => CommandId::Resume,
            Self::Pause => CommandId::Pause,
            Self::StepOver => CommandId::StepOver,
            Self::StepInto => CommandId::StepInto,
            Self::StepOut => CommandId::StepOut,
            Self::Evaluate => CommandId::EvaluateExpression,
            Self::Watch => CommandId::AddWatch,
            Self::Breakpoints => CommandId::ViewBreakpoints,
            Self::Mute => CommandId::MuteBreakpoints,
        }
    }

    /// The tool that runs `id`, if one does.
    pub fn of(id: CommandId) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.command() == id)
    }

    /// A short name, where words are drawn (the controls' list in a terminal too narrow for its icons' tooltips).
    pub fn label(self) -> &'static str {
        match self {
            Self::Rerun => "Rerun",
            Self::Stop => "Stop",
            Self::Resume => "Resume",
            Self::Pause => "Pause",
            Self::StepOver => "Step Over",
            Self::StepInto => "Step Into",
            Self::StepOut => "Step Out",
            Self::Evaluate => "Evaluate…",
            Self::Watch => "Watch…",
            Self::Breakpoints => "Breakpoints",
            Self::Mute => "Mute Breakpoints",
        }
    }
}

/// A breakpoint or the execution point in the gutter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugMark {
    Breakpoint {
        /// `None` until a debugger answered; `Some(false)` while its file is not loaded (or it could not be set).
        verified: Option<bool>,
        /// It has a condition or is a logpoint.
        conditional: bool,
        enabled: bool,
        /// The debugger skips it: Mute Breakpoints is on, or no debugger reads its file.
        muted: bool,
    },
    /// Where the program stopped (the selected frame's line), on a breakpoint or not.
    Execution { on_breakpoint: bool },
}

impl DebugMark {
    /// One character for the mark, the same in both adapters.
    pub fn glyph(self) -> char {
        match self {
            Self::Breakpoint { enabled: false, .. } => '○',
            Self::Breakpoint { conditional: true, .. } => '◆',
            Self::Breakpoint { .. } => '●',
            Self::Execution { .. } => '➤',
        }
    }

    /// Its colour in palette `p`: the error red for a breakpoint (dimmed while not verified or disabled), the accent
    /// for the execution point.
    pub fn color(self, p: &lenz_content::theme::Palette) -> u32 {
        match self {
            Self::Breakpoint { enabled: false, .. } | Self::Breakpoint { verified: Some(false), .. } | Self::Breakpoint { muted: true, .. } => lenz_content::theme::mix(p.error, p.gutter_bg, 0.5),
            Self::Breakpoint { .. } => p.error,
            Self::Execution { .. } => p.accent,
        }
    }
}

/// The debug gem gives `nil`, `true` and every number a class to open; they are read whole, so they do not open.
fn shown_fold(fold: debug_core::Fold, value: &str) -> debug_core::Fold {
    if fold == debug_core::Fold::Closed && (super::debug_text::is_number(value) || matches!(value, "nil" | "true" | "false")) { debug_core::Fold::Leaf } else { fold }
}

/// What the debug view's row `i` stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DebugRow {
    Heading,
    Frame(usize),
    MoreFrames,
    /// The thread shown, opening the list of the others.
    ThreadChooser,
    /// Thread `id` of the stopped program.
    Thread(i64),
    /// The breakpoint at this index of [`crate::breakpoints::Breakpoints::all`].
    Breakpoint(usize),
}

/// That `n` threads wait behind the stop shown, or behind a step.
pub(super) fn more_stopped(n: usize) -> String {
    if n == 1 { "1 more thread is stopped".into() } else { format!("{n} more threads are stopped") }
}

/// How many threads a program with more than one has, and in how many it waits behind the stop shown: `1 more stopped · 3 threads`.
fn threads_in(g: &Debugger) -> String {
    match (g.threads().len(), g.waiting().len()) {
        (0 | 1, _) => String::new(),
        (n, 0) => format!("{n} threads"),
        (n, more) => format!("{more} more stopped · {n} threads"),
    }
}

/// A row of the debug view's list for a frontend that draws its parts itself; others draw the row's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DebugListRow {
    /// The thread shown, what there is of others (empty: none), and whether they are listed below it.
    Threads { name: String, detail: String, open: bool },
    /// Another thread, and whether the program stopped in it.
    Thread { name: String, stopped: bool },
    /// A method on the stack and where it is; the selected one; one outside the project.
    Frame { name: String, place: String, current: bool, library: bool },
    MoreFrames(usize),
    Breakpoint,
    Note(String),
}

/// The tabs of the debug view's second column (in a narrow panel, of the whole view, with Frames).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DebugTab {
    Frames,
    #[default]
    Variables,
    Console,
    Breakpoints,
    /// The results of the test run that is debugged, and where the window is too narrow for both the details of one.
    Tests,
    TestDetails,
    /// The program's own output (its Run tab), as RubyMine's server log tab.
    Output,
}

impl DebugTab {
    pub const ALL: [Self; 7] = [Self::Frames, Self::Variables, Self::Console, Self::Breakpoints, Self::Tests, Self::TestDetails, Self::Output];

    pub fn label(self) -> &'static str {
        match self { Self::Frames => "Frames", Self::Variables => "Threads & Variables", Self::Console => "Console", Self::Breakpoints => "Breakpoints", Self::Tests => "Tests", Self::TestDetails => "Details", Self::Output => "Output" }
    }
}

/// Where a row of the variables tab comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VarSource {
    /// The evaluate line's answer.
    Evaluated,
    /// The watch of this expression.
    Watch(String),
    /// The frame's scopes.
    Scope,
}

/// A row of the debug view's second column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaneRow {
    /// `expression` is what the debugger says reads it; `tidy`, how [`debug_text`](super::debug_text) shows its value.
    Variable { depth: u16, name: String, value: String, kind: Option<String>, fold: debug_core::Fold, key: Vec<String>, source: VarSource, expression: Option<String>, tidy: bool },
    Console { kind: debug_core::ConsoleKind, text: String },
    /// A breakpoint: where, its line's code, and what it does besides stopping (its condition, log, hit count).
    /// Not `used` where no debugger reads its file.
    Breakpoint { index: usize, place: String, code: String, text: String, enabled: bool, used: bool },
    /// Why the tab is empty.
    Note(String),
}

impl State {
    /// The Run tab whose program is debugged, while it is the Run panel's tab in front: the Debug window shows it (its
    /// Output tab) and the Run panel does not show it at the bottom.
    pub fn run_hosted(&self) -> bool {
        self.debug_shown.is_some() && self.session_in_front() == self.debug_shown
    }

    /// The debug session of `tab`'s program.
    fn session_of(&self, tab: &crate::terminal::Tab) -> Option<u64> {
        self.debug.iter().find(|d| d.program == Some((tab.id(), tab.generation()))).map(|d| d.id)
    }

    /// The debug session of the program in the Run panel's tab in front.
    pub(super) fn session_in_front(&self) -> Option<u64> {
        self.session_of(self.terminal.view(crate::terminal::Panel::Run).active()?)
    }

    /// The Debug window's tabs: Frames only where the window is too narrow for frames beside the variables, Output
    /// only for a program Lenz started (not one it attached to).
    pub fn debug_tabs(&self, two_columns: bool) -> Vec<DebugTab> {
        let output = self.debug().is_some_and(|d| d.program.is_some());
        let tests = self.debugs_tests();
        DebugTab::ALL.into_iter().filter(|t| match t {
            DebugTab::Frames => !two_columns,
            DebugTab::Tests => tests,
            DebugTab::TestDetails => tests && !two_columns,
            DebugTab::Output => output,
            DebugTab::Variables | DebugTab::Console | DebugTab::Breakpoints => true,
        }).collect()
    }

    /// The right-click menu of a variable's row (the debug view's, the Evaluate window's), as RubyMine's.
    pub fn debug_value_menu(&self) -> Vec<crate::session::MenuEntry> {
        use crate::session::MenuEntry::{Command as C, Separator};
        vec![C(CommandId::CopyDebugValue), C(CommandId::CopyDebugName), Separator, C(CommandId::EvaluateDebugValue), C(CommandId::WatchDebugValue), C(CommandId::RemoveWatch)]
    }

    /// Whether the Debug window shows at the bottom.
    pub fn debug_window_shown(&self) -> bool {
        self.results.as_ref().is_some_and(|r| r.is_debug() && !r.hidden)
    }

    /// The stripe's buttons, top to bottom, each with whether its window shows: the Terminal always, Run once
    /// it has a program outside the debugger, Debug once something was debugged (or has breakpoints), the agents' panel
    /// with AI Features on.
    pub fn tool_windows(&self) -> Vec<(ToolWindow, bool)> {
        let run = self.terminal.view(crate::terminal::Panel::Run).tabs().any(|t| self.session_of(t).is_none());
        let debug = !self.debug.is_empty() || self.results.as_ref().is_some_and(|r| r.is_debug());
        let mut tools = vec![(ToolWindow::Terminal, self.terminal.view(crate::terminal::Panel::Shells).shown())];
        if run { tools.push((ToolWindow::Run, self.bottom_panels(true)[crate::terminal::Panel::Run as usize])) }
        if debug { tools.push((ToolWindow::Debug, self.debug_window_shown())) }
        if self.ai_on() { tools.push((ToolWindow::Agents, self.terminal.view(crate::terminal::Panel::Agents).shown())) }
        tools
    }

    /// Whether Mute Breakpoints is on: the debugger skips every breakpoint.
    pub fn breakpoints_muted(&self) -> bool {
        self.breakpoints_muted
    }

    /// The debug session the Debug window shows: the last one started or paused, or the one chosen since.
    pub fn debug(&self) -> Option<&DebugSession> {
        self.debug.iter().find(|d| Some(d.id) == self.debug_shown)
    }

    pub(super) fn debug_mut(&mut self) -> Option<&mut DebugSession> {
        self.debug.iter_mut().find(|d| Some(d.id) == self.debug_shown)
    }

    pub(super) fn session_mut(&mut self, id: u64) -> Option<&mut DebugSession> {
        self.debug.iter_mut().find(|d| d.id == id)
    }

    /// The debugged programs, in the order they started.
    pub fn debug_sessions(&self) -> Vec<SessionRow> {
        self.debug.iter().map(|d| {
            let (title, place) = self.headline(d);
            let running = if d.paused() { Some(Running::Paused) } else { (!d.ended()).then_some(Running::Debugged) };
            SessionRow { id: d.id, label: d.label.clone(), title, place, running, shown: Some(d.id) == self.debug_shown }
        }).collect()
    }

    /// The Debug window's picker while several programs are debugged: the one shown, and how many others are paused.
    pub(super) fn debug_picker(&self) -> Option<String> {
        let shown = self.debug().filter(|_| self.debug.len() > 1)?;
        let paused = self.debug.iter().filter(|d| d.id != shown.id && d.paused()).count();
        Some(if paused > 0 { format!("{} ▾ · {paused} more paused", shown.label) } else { format!("{} ▾", shown.label) })
    }

    /// What the running debuggers say of the breakpoint on `line` (0-based) of `source`.
    fn reported<'a>(&'a self, source: &'a Path, line: usize) -> impl Iterator<Item = (&'a DebugSession, &'a debug_core::Breakpoint)> {
        self.debug.iter().filter(|d| !d.ended()).filter_map(move |d| Some((d, d.debugger.breakpoints(source).iter().find(|r| r.spec.line as usize == line + 1)?)))
    }

    pub fn breakpoints(&self) -> &crate::breakpoints::Breakpoints {
        &self.breakpoints
    }

    pub(crate) fn execution_point(&self) -> Option<(&Path, usize)> {
        let d = self.debug()?;
        if *d.debugger.status() != debug_core::Status::Stopped { return None }
        let f = d.debugger.selected_frame()?;
        Some((f.path.as_deref()?, (f.line as usize).checked_sub(1)?))
    }

    /// What the top bar's run widget shows: the chosen configuration's name (none in a project without any).
    pub fn run_selected(&self) -> Option<&str> { self.run_selected.as_deref() }

    /// Whether `tab` takes breakpoints in its gutter: files of a language with a debugger, and any file with a
    /// breakpoint or the execution point. Lenz SQL's host takes none.
    pub fn has_debug_column(&self, tab: TabId) -> bool {
        if self.host.is_some() { return false }
        let Some(t) = self.tabs.iter().find(|t| t.id == tab) else { return false };
        if t.untitled() { return false }
        run_config::debugged(Self::tab_language(t)) || self.breakpoints.has(&t.source) || self.execution_point().is_some_and(|(p, _)| p == t.source)
    }

    /// The marks on lines `rows` of `tab`, by line: its breakpoints, and the execution point over the breakpoint
    /// on its line.
    pub fn debug_marks(&self, tab: TabId, rows: std::ops::Range<usize>) -> Vec<(usize, DebugMark)> {
        let Some(t) = self.tabs.iter().find(|t| t.id == tab) else { return Vec::new() };
        let muted = self.breakpoints_muted || self.breakpoints.has(&t.source) && run_config::unused(&t.source).is_some();
        let mut marks: Vec<(usize, DebugMark)> = self.breakpoints.in_rows(&t.source, rows.clone()).map(|b| {
            // Set when any program set it.
            let verified = self.reported(&t.source, b.line()).filter_map(|(_, r)| r.verified).max();
            (b.line(), DebugMark::Breakpoint { verified: if b.enabled { verified } else { None }, conditional: b.condition.is_some() || b.log_message.is_some() || b.hit_condition.is_some(), enabled: b.enabled, muted })
        }).collect();
        if let Some((path, line)) = self.execution_point().filter(|(p, l)| *p == t.source && rows.contains(l)) {
            let _ = path;
            let on_breakpoint = marks.iter().any(|(l, _)| *l == line);
            marks.retain(|(l, _)| *l != line);
            marks.push((line, DebugMark::Execution { on_breakpoint }));
            marks.sort_by_key(|(l, _)| *l);
        }
        marks
    }

    /// The debug view's second column, for its tab: the evaluate line's answer, the watches and the frame's scopes;
    /// the console; or the breakpoints.
    pub fn debug_pane(&self) -> Vec<PaneRow> {
        let tab = self.debug().map_or(DebugTab::Breakpoints, |d| d.tab);
        let root = self.project.as_ref().map(|p| p.root().to_path_buf());
        let shown = |p: &Path| root.as_deref().and_then(|r| p.strip_prefix(r).ok()).unwrap_or(p).to_string_lossy().into_owned();
        match (tab, self.debug()) {
            // The program's output is its terminal tab, drawn by each adapter's terminal; its tests are [`State::test_rows`].
            (DebugTab::Output | DebugTab::Tests | DebugTab::TestDetails, Some(_)) => Vec::new(),
            (DebugTab::Breakpoints, _) | (_, None) => {
                let rows: Vec<PaneRow> = self.breakpoints.all().iter().enumerate().map(|(index, b)| {
                    let mut text = match (&b.log_message, &b.condition) {
                        (Some(m), _) => format!("logs “{m}”"),
                        (None, Some(c)) => format!("when {c}"),
                        (None, None) => String::new(),
                    };
                    if let Some(h) = &b.hit_condition { text = format!("{text} hits {h}").trim_start().to_owned() }
                    PaneRow::Breakpoint { index, place: format!("{}:{}", shown(&b.mark.source), b.line() + 1), code: b.mark.anchor.trim().to_owned(), text, enabled: b.enabled, used: run_config::unused(&b.mark.source).is_none() }
                }).collect();
                if rows.is_empty() { vec![PaneRow::Note("No breakpoints: Ctrl+F8 or a click in the gutter adds one".into())] } else { rows }
            }
            (DebugTab::Console, Some(d)) => {
                let g = &d.debugger;
                let skip = g.console().len().saturating_sub(CONSOLE_ROWS);
                let rows: Vec<PaneRow> = g.console().skip(skip).flat_map(|l| l.text.lines().map(|t| PaneRow::Console { kind: l.kind, text: t.to_owned() }).collect::<Vec<_>>()).collect();
                if rows.is_empty() { vec![PaneRow::Note("The debugger's messages and the answers to Evaluate show here".into())] } else { rows }
            }
            (DebugTab::Variables | DebugTab::Frames, Some(d)) => {
                let g = &d.debugger;
                // The gem's `%self` and `%return` read as `self` and `return value`.
                let shown_name = |n: String| match n.as_str() { "%self" => "self".to_owned(), "%return" => "return value".to_owned(), "%raised" => "raised exception".to_owned(), _ => n };
                let var = |r: debug_core::VariableRow, source: VarSource| PaneRow::Variable { depth: r.depth, name: shown_name(r.name), value: r.value.replace('\n', " "), kind: r.kind, fold: shown_fold(r.fold, &r.value), key: r.key, source, expression: r.expression, tidy: d.with.tidy };
                let mut rows: Vec<PaneRow> = g.inspect_rows(debug_core::Slot::Line).into_iter().map(|r| var(r, VarSource::Evaluated)).collect();
                for r in g.watch_rows() {
                    let expression = r.key.get(1).cloned().unwrap_or_default();
                    rows.push(var(r, VarSource::Watch(expression)));
                }
                rows.extend(g.variable_rows().into_iter().map(|r| var(r, VarSource::Scope)));
                if rows.is_empty() {
                    rows.push(PaneRow::Note(match g.status() {
                        debug_core::Status::Stopped => "Reading the variables…",
                        debug_core::Status::Ended => "The program ended",
                        _ => "Variables show when the program stops at a breakpoint",
                    }.into()));
                }
                rows
            }
        }
    }

    /// The Evaluate window, while open.
    pub fn evaluate_window(&self) -> Option<&EvaluateWindow> {
        self.evaluate_window.as_ref()
    }

    /// The Evaluate window's answer: the code's value, a tree to open.
    pub fn evaluate_rows(&self) -> Vec<PaneRow> {
        let Some(d) = self.debug() else { return vec![PaneRow::Note("Nothing was debugged yet".into())] };
        let rows: Vec<PaneRow> = d.debugger.inspect_rows(debug_core::Slot::Window).into_iter().map(|r| PaneRow::Variable {
            depth: r.depth, name: r.name.lines().next().unwrap_or_default().to_owned() + if r.name.contains('\n') { " …" } else { "" },
            fold: shown_fold(r.fold, &r.value), value: r.value.replace('\n', " "), kind: r.kind, key: r.key, source: VarSource::Evaluated, expression: r.expression, tidy: d.with.tidy,
        }).collect();
        if !rows.is_empty() { return rows }
        vec![PaneRow::Note(match d.debugger.status() {
            debug_core::Status::Stopped => "Nothing evaluated yet: Enter evaluates the code in the selected frame",
            debug_core::Status::Ended => "The program ended",
            _ => "The program runs: the code is evaluated outside any frame",
        }.into())]
    }

    /// What the debug view's heading says: what the program is doing, in plain words, and where.
    pub fn debug_headline(&self) -> Option<(String, String)> {
        self.debug().map(|d| self.headline(d))
    }

    fn headline(&self, d: &DebugSession) -> (String, String) {
        let g = &d.debugger;
        let root = self.project.as_ref().map(|p| p.root());
        let (title, place) = match g.status() {
            debug_core::Status::Starting if d.building() => ("Waiting for the build".to_owned(), None),
            debug_core::Status::Starting => ("Starting…".to_owned(), None),
            debug_core::Status::Running => ("Running".to_owned(), Some(g.waiting().len()).filter(|&n| n > 0).map(|n| format!("{}: Pause shows {}", more_stopped(n), if n == 1 { "it" } else { "them" }))),
            debug_core::Status::Ended => (match g.exit_code() { Some(c) => format!("Ended (exit code {c})"), None => "Ended".to_owned() }, None),
            debug_core::Status::Stopped => {
                let why = match g.stop().map(|s| s.reason.as_str()) {
                    Some("breakpoint") => "Paused at a breakpoint".to_owned(),
                    Some("step") => "Paused after a step".to_owned(),
                    Some("pause") => "Paused".to_owned(),
                    Some("exception") => match g.stop().and_then(|s| s.description.clone()) { Some(e) => format!("Paused on an exception: {e}"), None => "Paused on an exception".to_owned() },
                    Some("entry") => "Paused on start".to_owned(),
                    Some(other) => format!("Paused ({other})"),
                    None => "Paused".to_owned(),
                };
                let place = g.selected_frame().map(|f| format!("{} · {}", f.name, frame_place(f.path.as_deref(), f.line, root, d.with.library)));
                (why, place)
            }
        };
        (title, place.unwrap_or_default())
    }

    /// Where row `hit` of the debug view's list turns to its dimmed detail (a frame's place), as a byte of its text.
    pub fn debug_hit_detail(&self, hit: usize) -> Option<usize> {
        let r = self.results.as_ref().filter(|r| r.kind == ResultsKind::Debug)?;
        r.debug_details.get(hit).copied().flatten()
    }

    /// Result `hit` of the debug view as its parts.
    pub fn debug_list_row(&self, hit: usize) -> Option<DebugListRow> {
        let r = self.results.as_ref().filter(|r| r.kind == ResultsKind::Debug)?;
        let g = self.debug().map(|d| &d.debugger);
        let thread = |id: i64| g.and_then(|g| g.threads().iter().find(|t| t.id == id)).map_or_else(|| id.to_string(), |t| super::debug_text::thread_label(&t.name));
        let text = || r.hits.get(hit).map_or_else(String::new, |h| h.text.trim().to_owned());
        Some(match r.debug_rows.get(hit)? {
            DebugRow::Heading => DebugListRow::Note(text()),
            DebugRow::Breakpoint(_) => DebugListRow::Breakpoint,
            DebugRow::MoreFrames => DebugListRow::MoreFrames(g?.more_frames()),
            DebugRow::ThreadChooser => DebugListRow::Threads { name: thread(g?.selected_thread()?), detail: threads_in(g?), open: r.debug_rows.iter().any(|r| matches!(r, DebugRow::Thread(_))) },
            DebugRow::Thread(id) => DebugListRow::Thread { name: thread(*id), stopped: g?.stopped_in(*id) },
            DebugRow::Frame(n) => {
                let f = g?.frames().get(*n)?;
                DebugListRow::Frame { name: f.name.clone(), place: frame_place(f.path.as_deref(), f.line, self.project.as_ref().map(|p| p.root()), self.debug()?.with.library), current: *n == g?.selected_index(), library: self.debug_hit_dim(hit) }
            }
        })
    }

    /// Whether one click on results row `hit` acts, and the keys stay in the list: the debug view's list of threads, each
    /// of them, and the frames not read yet.
    pub fn debug_hit_acts(&self, hit: usize) -> bool {
        self.results.as_ref().filter(|r| r.kind == ResultsKind::Debug).and_then(|r| r.debug_rows.get(hit)).is_some_and(|r| matches!(r, DebugRow::ThreadChooser | DebugRow::Thread(_) | DebugRow::MoreFrames))
    }

    /// Whether results row `hit` of the debug view is a frame outside the project (Rails', a gem's), drawn dimmed.
    pub fn debug_hit_dim(&self, hit: usize) -> bool {
        let Some(r) = self.results.as_ref().filter(|r| r.kind == ResultsKind::Debug) else { return false };
        let Some(DebugRow::Frame(n)) = r.debug_rows.get(hit) else { return false };
        let (Some(d), Some(root)) = (self.debug(), self.project.as_ref().map(|p| p.root())) else { return false };
        d.debugger.frames().get(*n).is_some_and(|f| !f.path.as_deref().is_some_and(|p| of_project(p, root)))
    }

    /// Whether `tab` shows the stopped frame's file, so its lines may carry [`Self::inline_debug_values`].
    pub fn has_inline_debug(&self, tab: TabId) -> bool {
        self.tabs.iter().find(|t| t.id == tab).is_some_and(|t| self.execution_point().is_some_and(|(p, _)| p == t.source))
    }

    /// While stopped, after line `line` of `tab`: the selected frame's values of the names that line reads, as
    /// RubyMine's inline debugger shows them (`count = 1  @user = #<User id: 3>`), on the lines from the execution
    /// point up to [`INLINE_LINES`] above it, and on the caret's line anywhere in the frame's file (the values are
    /// the frame's now, not when that line ran). Instance, class and global variables show once read quietly.
    /// Off with Show Values Inline.
    pub fn inline_debug_values(&self, tab: TabId, line: usize) -> Option<String> {
        // Nothing is stopped (the usual case): one check, no lookup.
        let (path, at) = self.execution_point()?;
        if !self.settings.inline_values { return None }
        let t = self.tabs.iter().find(|t| t.id == tab)?;
        if path != t.source { return None }
        let snapshot = self.view(tab)?.snapshot();
        let watched = t.selection().is_some_and(|s| snapshot.line_of(s.head) == line);
        if !watched && (line > at || at - line > INLINE_LINES) { return None }
        let text = snapshot.range(snapshot.line_range(line)?)?;
        let d = self.debug()?;
        let mut seen: Vec<&str> = Vec::new();
        let mut shown: Vec<String> = Vec::new();
        let limit = if watched { INLINE_VALUES_AT_CARET } else { INLINE_VALUES };
        for (_, name) in (d.with.names)(&text) {
            if shown.len() == limit { break }
            if seen.contains(&name) || name == "self" { continue }
            seen.push(name);
            let value = if (d.with.asked)(name) {
                match d.debugger.peek(name) { debug_core::Peek::Value(v) => v, _ => continue }
            } else {
                match d.debugger.local(name) { Some((v, _)) => v, None => continue }
            };
            shown.push(format!("{name} = {}", super::debug_text::brief_value(value, INLINE_VALUE_CHARS, d.with.tidy)));
        }
        (!shown.is_empty()).then(|| shown.join("  "))
    }

    /// The start of `t`'s text, which says what kind of file it is.
    pub(super) fn head(&self, t: &Tab) -> std::borrow::Cow<'_, str> {
        const HEAD: usize = 64 << 10;
        self.view(t.id).and_then(|v| { let text = v.snapshot(); text.range(0..text.floor_char_boundary(HEAD)) }).unwrap_or_default()
    }

    /// The name at `offset` of `tab` whose value the stopped frame shows without running the program's code: a
    /// local, `@ivar`, `@@cvar`, `$global` or `self`, with its range. Only in the selected frame's file; a method
    /// call is left to the language server's documentation.
    pub(crate) fn debug_name_at(&self, tab: TabId, offset: usize) -> Option<(std::ops::Range<usize>, String)> {
        let (path, _) = self.execution_point()?;
        let t = self.tabs.iter().find(|t| t.id == tab)?;
        if path != t.source { return None }
        let snapshot = self.view(tab)?.snapshot();
        let line = snapshot.line_of(offset);
        let range = snapshot.line_range(line)?;
        let text = snapshot.range(range.clone())?;
        let column = offset.checked_sub(range.start)?;
        let d = self.debug()?;
        (d.with.names)(&text).into_iter()
            .find(|(r, _)| r.start <= column && column <= r.end)
            .filter(|(_, name)| (d.with.asked)(name) || d.debugger.local(name).is_some())
            .map(|(r, name)| (range.start + r.start..range.start + r.end, name.to_owned()))
    }

    /// What the mark on `line` of `tab` is, for a tooltip or the status line.
    pub fn debug_mark_tooltip(&self, tab: TabId, line: usize) -> Option<String> {
        let (_, mark) = self.debug_marks(tab, line..line + 1).into_iter().next()?;
        let t = self.tabs.iter().find(|t| t.id == tab)?;
        Some(match mark {
            DebugMark::Execution { .. } => {
                let d = self.debug()?;
                let stop = d.debugger.stop().map(|s| s.reason.as_str()).unwrap_or("paused");
                format!("Stopped here ({stop}); F9 or Debug › Resume continues")
            }
            DebugMark::Breakpoint { enabled: false, .. } => "Breakpoint (disabled)".into(),
            DebugMark::Breakpoint { .. } if let Some(why) = run_config::unused(&t.source) => format!("Breakpoint (not used: {why}); click to remove"),
            DebugMark::Breakpoint { muted: true, .. } => "Breakpoint (muted: Debug › Mute Breakpoints turns them back on)".into(),
            DebugMark::Breakpoint { verified, .. } => {
                let b = self.breakpoints.at(&t.source, line)?;
                let mut what = match (&b.condition, &b.log_message) {
                    (_, Some(m)) => format!("Logpoint: {m}"),
                    (Some(c), None) => format!("Breakpoint when {c}"),
                    (None, None) => "Breakpoint".into(),
                };
                if let Some(h) = b.hit_condition.as_deref().and_then(|h| crate::breakpoints::hit_count_meaning(h).ok()) {
                    what = format!("{what} ({})", h.to_lowercase());
                }
                // The debugger's own reason, else the usual one: the gem gives an object of its own (`#<BP…>`, `nil`).
                let reason = self.reported(&t.source, line).find_map(|(_, r)| r.message.clone().filter(|m| !m.is_empty() && m != "nil" && !m.starts_with("#<")));
                let state = match (verified, reason) {
                    (Some(false), Some(why)) => format!(" (not set: {why})"),
                    (Some(false), None) => " (not set yet: its file is not loaded, or the line has no code)".to_owned(),
                    _ => String::new(),
                };
                format!("{what}{state}; click to remove")
            }
        })
    }
}

/// Whether programs run and are debugged on this system, and what is said where they are not.
pub(super) const SUPPORTED: bool = cfg!(any(target_os = "linux", target_os = "macos"));
pub(super) const UNSUPPORTED: &str = "Run and Debug are currently supported on Linux and macOS";

impl Session {
    pub(super) fn launch_disabled(&self, id: CommandId) -> Option<&'static str> {
        let project = self.state.project.as_ref().map(|p| p.root());
        let debug = self.state.debug().map(|d| d.debugger.status());
        let connected = self.state.debug().is_some_and(|d| d.connection.is_some());
        let stopped = connected && debug == Some(&debug_core::Status::Stopped);
        if !SUPPORTED && !matches!(id, CommandId::ToggleBreakpoint | CommandId::ClearBreakpoints | CommandId::EditRunConfigurations | CommandId::OpenRunConfigurationFile | CommandId::ImportRunConfigurations) {
            return Some(UNSUPPORTED);
        }
        match id {
            CommandId::RunConfiguration | CommandId::DebugConfiguration => project.is_none().then_some("Open a project folder first"),
            CommandId::EditRunConfigurations | CommandId::OpenRunConfigurationFile | CommandId::ImportRunConfigurations => project.is_none().then_some("Open a project folder first"),
            CommandId::ChooseTools => match () {
                _ if project.is_none() => Some("Open a project folder first"),
                _ if self.state.found.projects().is_empty() => Some("There is no project here of a language that Lenz runs"),
                _ => None,
            },
            CommandId::RunCurrentFile | CommandId::DebugCurrentFile => match self.state.active() {
                _ if project.is_none() => Some("Open a project folder first"),
                None => Some("No file is open"),
                Some(t) if t.untitled() => Some(UNTITLED_NO_FILE),
                Some(t) => run_config::unopened(&t.source, &self.state.head(t)),
            },
            CommandId::DebugTestAtCaret => self.test_disabled(CommandId::RunTestAtCaret).or_else(|| self.state.debug_test_disabled(self.state.active()?.id)),
            CommandId::Relaunch => self.to_rerun(&On::Focus).err(),
            CommandId::ChooseRunConfiguration => project.is_none().then_some("Open a project folder first"),
            CommandId::RunSelectedConfiguration | CommandId::DebugSelectedConfiguration => match () {
                _ if project.is_none() => Some("Open a project folder first"),
                _ if self.state.run_selected.is_none() => Some("No run configuration: Run › Edit Run Configurations adds one"),
                _ if self.state.run_selected.as_deref().is_some_and(|n| self.all_run(n)) => Some("It is already running"),
                // An entry Lenz cannot use says its own reason when it is run.
                _ if id == CommandId::DebugSelectedConfiguration => self.state.runs.configurations.iter().find(|c| Some(&c.name) == self.state.run_selected.as_ref())
                    .map_or_else(|| self.test_runs.listed(self.state.run_selected.as_deref()?)?.undebugged(&self.state.found), |c| run_config::undebuggable(c, &self.state.runs, &self.state.found)),
                _ => None,
            },
            CommandId::StopLaunch => self.to_stop(&On::Focus).err(),
            CommandId::ToggleBreakpoint => self.breakpoint_disabled(None),
            CommandId::ClearBreakpoints => self.state.breakpoints.is_empty().then_some("There are no breakpoints"),
            CommandId::Resume | CommandId::StepOver | CommandId::StepInto | CommandId::StepOut | CommandId::RunToCursor => (!stopped).then_some("The program is not stopped in the debugger"),
            CommandId::Pause => (!(connected && debug == Some(&debug_core::Status::Running))).then_some("Nothing is running in the debugger"),
            CommandId::EvaluateExpression | CommandId::AddWatch => (debug.is_none() || debug == Some(&debug_core::Status::Ended)).then_some("No debug session is running"),
            CommandId::ShowDebugger => (self.state.debug.is_empty() && self.state.breakpoints.is_empty()).then_some("Nothing was debugged yet and there are no breakpoints"),
            CommandId::StopOnExceptions => run_config::always_stops(&self.state.found),
            CommandId::InlineValues | CommandId::FocusOnBreakpoint | CommandId::MuteBreakpoints => None,
            CommandId::ViewBreakpoints | CommandId::ShowDebugWindow => (self.state.debug.is_empty() && self.state.breakpoints.is_empty()).then_some("Nothing was debugged yet and there are no breakpoints"),
            CommandId::ShowRunWindow if self.state.terminal.view(crate::terminal::Panel::Run).active().is_some() => None,
            // Its debugger's adapter has yet to ask for its tab.
            CommandId::ShowRunWindow if self.state.debug.iter().any(|d| self.awaits_tab(d.id)) => Some("The program is starting"),
            CommandId::ShowRunWindow => Some("Nothing was run yet"),
            CommandId::SelectThread => match self.state.debug().map(|d| &d.debugger) {
                Some(g) if g.selected_thread().is_some() && g.threads().len() > 1 => None,
                Some(g) if g.selected_thread().is_some() => Some("The program has one thread"),
                _ => Some("The program is not stopped in the debugger"),
            },
            CommandId::ChooseDebugSession => match self.state.debug.len() {
                0 => Some("Nothing was debugged yet"),
                1 => Some("Only one program is debugged"),
                _ => None,
            },
            CommandId::RemoveWatch => self.selected_watch().is_none().then_some("Select a watch in the debug view"),
            CommandId::CopyDebugValue => self.selected_debug_value().is_none().then_some("Select a variable in the debug view or the Evaluate window"),
            CommandId::CopyDebugName => self.selected_debug_variable().is_none().then_some("Select a variable in the debug view or the Evaluate window"),
            CommandId::WatchDebugValue | CommandId::EvaluateDebugValue => self.selected_debug_variable().and_then(|(_, e)| e).is_none().then_some("Select a variable that has an expression in the debug view or the Evaluate window"),
            CommandId::EditBreakpointCondition | CommandId::SetLogpoint | CommandId::SetHitCount => self.launch_disabled(CommandId::ToggleBreakpoint),
            CommandId::ToggleBreakpointEnabled => match self.caret_breakpoint() {
                None => Some("There is no breakpoint on the caret's line"),
                Some(_) => None,
            },
            _ => None,
        }
    }

    /// Why `line` of the active file (the caret's when `None`) takes no breakpoint. One that has one can always lose it.
    fn breakpoint_disabled(&self, line: Option<usize>) -> Option<&'static str> {
        let t = match self.state.active() {
            None => return Some("No file is open"),
            Some(t) if t.untitled() => return Some(UNTITLED_NO_FILE),
            Some(t) if t.retrieved().is_some() => return Some("A library's source takes no breakpoints yet"),
            Some(t) => t,
        };
        let there = self.state.breakpoints.has(&t.source) && line.or_else(|| self.caret_line(t)).is_some_and(|l| self.state.breakpoints.at(&t.source, l).is_some());
        if there { return None }
        run_config::for_file(&t.source, State::tab_language(t)).err()
    }

    /// What the breakpoint or execution point on the caret's line is (the terminal's status line says it there).
    /// While stopped, documentation asked for a name the frame has a value for (see [`State::debug_name_at`]) shows
    /// that value instead; `None` leaves it to the language server.
    pub(super) fn debug_documentation(&mut self, tab: TabId, offset: usize, trigger: DocTrigger) -> Option<Effect> {
        let (whole, name) = self.state.debug_name_at(tab, offset)?;
        // The adapters know a name as the editor links it (`user` of `@user`): the popup stays while it is pointed at.
        let at = self.current_name_at(tab, offset, trigger == DocTrigger::Caret).filter(|r| whole.start <= r.start && r.end <= whole.end).unwrap_or(whole);
        if self.state.documentation().is_some_and(|d| d.tab == tab && d.at == at) { return Some(Effect::default()) }
        self.cancel_documentation();
        self.state.documentation = None;
        let d = self.state.debug_mut()?;
        if !(d.with.asked)(&name) {
            let (value, kind) = d.debugger.local(&name)?;
            let text = debug_value_markdown(&name, kind, Ok(value), d.with.fence);
            return Some(self.show_debug_value(tab, at, text, trigger));
        }
        d.debugger.ask_quietly(&name);
        self.flush_debugger();
        self.launches.hover = Some(DebugHover { tab, at, name, trigger });
        Some(self.answer_debug_hover())
    }

    /// The waiting hover's value, once read.
    fn answer_debug_hover(&mut self) -> Effect {
        let Some(d) = self.state.debug() else { self.launches.hover = None; return Effect::default() };
        let Some(h) = self.launches.hover.as_ref() else { return Effect::default() };
        let text = match d.debugger.peek(&h.name) {
            debug_core::Peek::Value(v) => debug_value_markdown(&h.name, None, Ok(v), d.with.fence),
            debug_core::Peek::Failed(why) => debug_value_markdown(&h.name, None, Err(why), d.with.fence),
            debug_core::Peek::Asking => return Effect::default(),
            // Forgotten (another frame, a step): the hover is stale.
            debug_core::Peek::Unasked => { self.launches.hover = None; return Effect::default() }
        };
        let Some(h) = self.launches.hover.take() else { return Effect::default() };
        self.show_debug_value(h.tab, h.at, text, h.trigger)
    }

    fn show_debug_value(&mut self, tab: TabId, at: std::ops::Range<usize>, text: String, trigger: DocTrigger) -> Effect {
        let Some(snapshot) = self.state.view(tab).map(|v| v.snapshot().clone()) else { return Effect::default() };
        if !self.state.debug_name_at(tab, at.start).is_some_and(|(r, _)| r.start <= at.start && at.end <= r.end) { return Effect::default() }
        match crate::markdown::render(text.into(), || true) {
            Ok(preview) => {
                let source = SemanticSource::new(&snapshot);
                let version = source.key.version;
                self.state.documentation = Some(Documentation { source, session: None, title: "Value", tab, version, at, trigger, preview: Arc::new(preview), debug: true });
            }
            Err(why) if trigger == DocTrigger::Caret => self.state.messages.push(format!("Value: cannot be shown: {why}")),
            Err(_) => {}
        }
        Effect { repaint: true, ..Effect::default() }
    }

    /// After any input while stopped: read quietly the instance, class and global variables that inline values
    /// would show (near the execution point and on the caret's line), and answer a waiting hover.
    pub(super) fn after_debug_input(&mut self) -> bool {
        let Some(status) = self.state.debug().map(|d| d.debugger.status().clone()) else { return false };
        if status != debug_core::Status::Stopped {
            self.launches.hover = None;
            self.launches.inline_asked = None;
            return false;
        }
        let repaint = self.launches.hover.is_some() && self.answer_debug_hover().repaint;
        if !self.state.settings.inline_values { return repaint }
        let Some((path, at)) = self.state.execution_point().map(|(p, l)| (p.to_path_buf(), l)) else { return repaint };
        let Some(t) = self.state.tabs.iter().find(|t| t.source == path && [self.state.active, self.state.other].contains(&Some(t.id))) else { return repaint };
        let Some(snapshot) = self.state.view(t.id).map(|v| v.snapshot().clone()) else { return repaint };
        let caret = t.selection().map(|s| snapshot.line_of(s.head));
        let revision = self.state.debug().map_or(0, |d| d.debugger.revision());
        let key = (t.id, snapshot.key().version, caret.unwrap_or(usize::MAX), revision);
        if self.launches.inline_asked == Some(key) { return repaint }
        self.launches.inline_asked = Some(key);
        let Some(with) = self.state.debug().map(|d| d.with) else { return repaint };
        let mut names: Vec<String> = Vec::new();
        let mut read = |text: &str| names.extend((with.names)(text).into_iter().filter(|(_, n)| (with.asked)(n) && *n != "self").map(|(_, n)| n.to_owned()));
        for line in at.saturating_sub(INLINE_LINES)..=at {
            if let Some(text) = snapshot.line_range(line).and_then(|r| snapshot.range(r)) {
                read(&text);
            }
        }
        if let Some(text) = caret.and_then(|l| snapshot.line_range(l)).and_then(|r| snapshot.range(r)) {
            read(&text);
        }
        let Some(d) = self.state.debug_mut() else { return repaint };
        let mut asked = false;
        for n in names { asked |= d.debugger.ask_quietly(&n) }
        if asked { self.flush_debugger() }
        repaint
    }

    pub fn caret_debug_tooltip(&self) -> Option<String> {
        let tab = self.state.active()?;
        self.state.debug_mark_tooltip(tab.id, self.caret_line(tab)?)
    }

    pub(super) fn socket_path(&mut self, id: u64) -> Result<PathBuf, String> {
        if self.launches.dir.is_none() {
            self.launches.dir = Some(test_runs::PrivateDir::new().map_err(|e| format!("Debug needs a private folder for its socket: {e}"))?);
        }
        self.forget_socket(id);
        self.socket_of(id).ok_or_else(|| "Debug needs a private folder for its socket".to_owned())
    }

    fn socket_of(&self, id: u64) -> Option<PathBuf> {
        self.launches.dir.as_ref().map(|d| d.0.join(format!("debug-{id}.sock")))
    }

    /// Delete program `id`'s socket and what its debugger keeps beside it.
    pub(super) fn forget_socket(&self, id: u64) {
        let Some(socket) = self.socket_of(id) else { return };
        let _ = std::fs::remove_file(run_config::built(&socket));
        let _ = std::fs::remove_dir_all(adapters(&socket));
        let _ = std::fs::remove_file(socket);
    }

    /// The program in tab `terminal` ended by itself under a debugger that stays and ends otherwise (with 0): the tab says
    /// how the program ended.
    pub(super) fn own_exit(&mut self, terminal: crate::terminal::Id) {
        let Some(tab) = self.state.terminal.tabs.iter_mut().find(|t| t.id == terminal) else { return };
        let of = Some((tab.id(), tab.generation()));
        let Some(d) = self.state.debug.iter().find(|d| d.program == of && d.with.adapter.lingers) else { return };
        let Some(exit) = &mut tab.exit else { return };
        // Stopped by Lenz it has no code of its own. A debugger that failed has: it says why in the tab.
        if exit.success() || d.debugger.exit_code().is_some() { exit.code = d.debugger.exit_code().filter(|_| !d.stopping).map(|c| c as i32) }
    }

    /// The private folder of program `id`'s debugger.
    pub(super) fn folder_of(&self, id: u64) -> Option<PathBuf> { self.socket_of(id).map(|s| adapters(&s)) }

    /// Put `plan` under `with` for debug session `id`: how its debugger is reached. A tool that this lacks is offered.
    pub(super) fn reach(&mut self, with: &'static run_config::Debugger, id: u64, plan: &mut crate::test_run::Plan, site: Site) -> Result<Reach, String> {
        self.reached(with, id, plan, site).inspect_err(|why| self.offer_tool(with, why))
    }

    fn reached(&mut self, with: &'static run_config::Debugger, id: u64, plan: &mut crate::test_run::Plan, site: Site) -> Result<Reach, String> {
        let Site { root, own, key, at } = site;
        match with.way {
            Way::Server { wait, start } => {
                let socket = self.socket_path(id)?;
                *plan = start(plan.clone(), root, &socket, self.state.semantics.settings())?;
                Ok(Reach::Socket(socket, wait))
            }
            Way::Adapter { begin, .. } | Way::Held { begin, .. } => {
                let folder = adapters(&self.socket_path(id)?);
                lenz_content::write::private_dir_builder().create(&folder).map_err(|e| format!("Debug needs a private folder for its socket: {e}"))?;
                let begun = begin(plan, &run_config::Aid { folder: &folder, cache: &self.index_cache_dir, settings: self.state.semantics.settings() }).and_then(|begin| {
                    if let Way::Held { hold, .. } = with.way { hold(plan, &held::script(&folder)?)? }
                    Ok(begin)
                });
                let begin = match begun {
                    Ok(begin) => begin,
                    Err(why) => { self.forget_socket(id); return Err(why) }
                };
                plan.label = format!("Debug {}", plan.label);
                let mut command = std::process::Command::new(begin.program.as_ref().unwrap_or(&plan.program));
                command.args(begin.args).envs(own).current_dir(&plan.cwd);
                for name in begin.without { command.env_remove(name); }
                if matches!(with.way, Way::Held { .. }) { return Ok(Reach::Held { folder, command: Box::new(command), launch: begin.launch }) }
                Ok(Reach::Adapter { command: Box::new(command), launch: begin.launch, tab: Box::new((plan.clone(), key.to_owned())) })
            }
            Way::LanguageServer { .. } => {
                let socket = self.socket_path(id)?;
                let listener = debug_core::connection::listen(&socket).map_err(|e| e.to_string())?;
                if let Err(why) = self.state.semantics.open_debugger(at, &socket, id) {
                    self.forget_socket(id);
                    return Err(why.to_owned());
                }
                // Its label says so before its port is known.
                let tab = Box::new((plan.clone(), key.to_owned()));
                plan.label = format!("Debug {}", plan.label);
                Ok(Reach::LanguageServer { listener, tab })
            }
        }
    }

    /// Start a debug session for the program just started, or about to be: the debugger state, its breakpoints, the
    /// debug view, and the connection off the UI thread.
    pub(super) fn start_debugger(&mut self, with: &'static run_config::Debugger, id: u64, label: String, mut reach: Reach) {
        let launch = match &mut reach { Reach::Adapter { launch, .. } | Reach::Held { launch, .. } => launch.take(), _ => serde_json::Value::Null };
        self.start_debugger_with(with, Debugger::new(&with.adapter, &self.debug_paths(), launch), id, label, reach)
    }

    fn debug_paths(&self) -> debug_core::Paths {
        let opened = self.state.project.as_ref().map(|p| p.root().to_path_buf()).unwrap_or_default();
        debug_core::Paths { real: self.project_real.clone().unwrap_or_else(|| opened.clone()), opened }
    }

    fn start_debugger_with(&mut self, with: &'static run_config::Debugger, mut debugger: Debugger, id: u64, label: String, reach: Reach) {
        debugger.set_exception_filters(exception_filters(with, self.state.settings.debug_exceptions));
        debugger.set_muted(self.state.breakpoints_muted);
        let launched = self.launches.program(id);
        let label = match launched.and_then(|p| p.of.as_ref()) {
            Some((_, name)) => name.clone(),
            None => label.strip_prefix("Debug ").map_or_else(|| label.clone(), str::to_owned),
        };
        let program = launched.and_then(|p| Some((p.terminal?, p.generation)));
        debugger.note(&format!("Waiting for the {} of {label}…", if matches!(reach, Reach::Held { .. }) { "build" } else { "debugger" }));
        let mut session = DebugSession::new(id, label, with, debugger);
        session.program = program;
        let cancel = session.cancel.clone();
        let connect: Connect = match reach {
            Reach::Socket(socket, wait) => Box::new(move |cancel, deliver| Connection::connect(&socket, wait, cancel, deliver)),
            Reach::Adapter { command, tab, .. } => { session.awaited = Some(tab); Box::new(move |_, deliver| Connection::spawn(*command, deliver)) }
            Reach::LanguageServer { listener, tab } => { session.awaited = Some(tab); Box::new(move |cancel, deliver| Connection::accept(listener, SERVER_WAIT, cancel, deliver)) }
            Reach::Held { folder, command, .. } => Box::new(move |cancel, deliver| { held::wait(&folder, cancel)?; Connection::spawn(*command, deliver) }),
        };
        // The first of a build's test processes may be over while those after it still come.
        self.state.debug.retain(|d| !d.ended() || d.by_server() && d.connection.is_some());
        self.state.debug.push(session);
        self.show_session(id);
        self.send_breakpoints(Some(id), &self.state.breakpoints.sources());
        let tx = self.tx.clone();
        let spawned = std::thread::Builder::new().name("debug-connect".into()).spawn(move || {
            let deliver = { let tx = tx.clone(); move |m: Incoming| { let _ = tx.send_blocking(Completion::Debug { id, message: m }); } };
            let result = connect(&cancel, Box::new(deliver)).map(Arc::new).map_err(|e| e.to_string());
            let _ = tx.send_blocking(Completion::DebugConnected { id, result });
        });
        if let Err(e) = spawned {
            self.debug_ended_with(id, &format!("The debugger could not start: {e}"));
        }
        self.show_debug_view();
    }

    /// Take the debuggers in the languages' servers from the program of `tab`, or from all. Without them a program that is
    /// held at a stop ends there, where the end of its tab would let it run on, and one that runs ends with its tab.
    pub(super) fn take_server_debuggers(&mut self, tab: Option<crate::terminal::Id>) -> Vec<Arc<Connection>> {
        self.state.debug.iter_mut().filter(|d| d.by_server() && (tab.is_none() || d.program.map(|(id, _)| id) == tab)).filter_map(|d| d.connection.take()).collect()
    }

    /// The Debug window shows session `id` from now on; what was asked for the one before is dropped.
    pub(super) fn show_session(&mut self, id: u64) {
        if self.state.debug_shown.replace(id) == Some(id) { return }
        self.launches.hover = None;
        self.launches.inline_asked = None;
        if self.state.documentation.as_ref().is_some_and(|d| d.debug) { self.state.documentation = None }
        if let Some(w) = self.state.evaluate_window.as_mut() { w.at = None }
        if let Some(r) = self.state.results.as_mut().filter(|r| r.is_debug()) { r.selected = None }
    }

    /// Give session `only`, or every running one, the breakpoints of `sources`, of those its debugger reads.
    fn send_breakpoints(&mut self, only: Option<u64>, sources: &[PathBuf]) {
        for d in self.state.debug.iter_mut().filter(|d| only.is_none_or(|id| id == d.id) && !d.ended()) {
            for s in sources.iter().filter(|s| d.with.takes(s)) {
                let mut specs = self.state.breakpoints.specs(s);
                if let Some((_, line)) = d.run_to.as_ref().filter(|(source, _)| source == s) && !specs.iter().any(|x| x.line as usize == line + 1) {
                    specs.push(debug_core::Spec { line: *line as u32 + 1, ..Default::default() });
                }
                d.debugger.set_breakpoints(s, specs);
            }
        }
    }

    /// Attach to Debugger: a debug session for the program serving the debug gem on `socket`, which keeps running.
    pub(super) fn attach_debugger(&mut self, socket: PathBuf) -> Effect {
        if let Some(why) = self.launch_disabled(CommandId::AttachToDebugger) { return self.launch_refused(why) }
        let pid = socket.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("rdbg-")).unwrap_or("?").to_owned();
        let label = format!("Ruby {pid}");
        if self.launches.programs.iter().any(|p| !p.over && p.terminal.is_none() && p.label == label) { return self.launch_refused(&format!("Lenz is already attached to {label}")) }
        self.launches.next += 1;
        let id = self.launches.next;
        self.launches.programs.push(Launched::new(id, label.clone()));
        self.state.messages.push(format!("Attaching to {label}"));
        let with = &run_config::ruby::RDBG;
        self.start_debugger_with(with, Debugger::attach(&with.adapter, &self.debug_paths()), id, label, Reach::Socket(socket, run_config::ruby::WAIT));
        Effect { repaint: true, ..Effect::default() }
    }

    /// Debug Test at Caret: the test runner's own command under the debugger.
    pub(super) fn debug_tests(&mut self, scope: RunScope) -> Effect {
        self.test_runs.debug_next = true;
        let effect = self.run_tests(scope);
        self.test_runs.debug_next = false;
        effect
    }

    /// For the test runner: put `plan`, `kind`'s, under its debugger ([`Self::reach`]); its debug session starts once the
    /// run started.
    pub(super) fn reach_tests(&mut self, kind: run_config::Kind, plan: &mut crate::test_run::Plan, site: Site) -> Result<(&'static run_config::Debugger, u64, Reach), String> {
        let with = match plan.under { Some(with) => with, None => run_config::chosen(run_config::for_kind(kind, &self.state.found)?, self.state.semantics.settings()) };
        self.launches.next += 1;
        let id = self.launches.next;
        Ok((with, id, self.reach(with, id, plan, site)?))
    }

    pub(super) fn debug_test_started(&mut self, with: &'static run_config::Debugger, id: u64, tab: Option<(crate::terminal::Id, u64)>, label: String, reach: Reach, last: &test_runs::Last) {
        let root = self.state.project.as_ref().map(|p| p.root().to_path_buf());
        let (of, again) = match last {
            test_runs::Last::Configuration(c) => (root.map(|r| (r, c.name.clone())), Again::Configuration(c.clone(), true)),
            test_runs::Last::Targets(..) => (None, Again::Tests(last.clone())),
        };
        // Rerun debugs it again; tests run without the debugger have their own Rerun.
        self.launches.last = Some(again.clone());
        self.add_program(Launched { of, again: Some(again), tests: true, ..Launched::new(id, label.clone()).in_tab(tab) });
        self.start_debugger(with, id, label, reach);
    }

    /// Send what the debuggers asked for; one that is not connected yet gets it once it is.
    pub(super) fn flush_debugger(&mut self) {
        for d in &mut self.state.debug {
            let Some(c) = d.connection.as_ref().filter(|_| !d.unready()) else { continue };
            for m in d.debugger.take_outbox() {
                if c.send(&m).is_err() { break }
            }
        }
    }

    /// Whether program `id` is one whose tab its debugger's adapter has not asked for yet, or whose server is not ready.
    fn awaits_tab(&self, id: u64) -> bool {
        self.launches.program(id).is_some_and(|p| !p.over && p.terminal.is_none()) && self.state.debug.iter().any(|d| d.id == id && !d.debugger.attached())
    }

    /// Why the adapter of session `id`, which never asked for a tab, is gone: `said`, its last words, as Lenz explains them.
    fn no_adapter(&self, id: u64, said: &str) -> String {
        let Some(d) = self.state.debug.iter().find(|d| d.id == id) else { return String::new() };
        if let Some(why) = d.debugger.failure() { return why.to_owned() }
        let known = match (&d.with.way, d.awaited.as_deref()) { (Way::Adapter { missing, .. }, Some((plan, _))) => missing(plan, said), _ => None };
        known.unwrap_or_else(|| {
            let last = said.lines().rev().map(str::trim).find(|l| !l.is_empty()).map(str::to_owned)
                .or_else(|| d.debugger.console().rev().find(|l| l.kind == debug_core::ConsoleKind::Error).map(|l| l.text.clone()));
            let what = format!("{} did not start", d.with.adapter.name);
            last.map_or(what.clone(), |last| format!("{what}: {last}"))
        })
    }

    /// The adapter of session `id` asks for its program's tab: it opens, in front while the Debug window shows the session.
    fn open_awaited(&mut self, id: u64) -> Effect {
        let front = self.state.debug_shown == Some(id) && self.state.debug_window_shown();
        let Some(d) = self.state.session_mut(id).filter(|d| !d.ended()) else { return Effect::default() };
        let Some(run) = d.debugger.take_run() else { return Effect::default() };
        if matches!(d.with.way, Way::Held { .. }) { self.begin_held(id, &run.args); return Effect::default() }
        let mut args = run.args.into_iter();
        let (Some((mut plan, key)), Some(program)) = (d.awaited.take().map(|a| *a), args.next()) else { return Effect::default() };
        (plan.program, plan.args) = (program, args.collect());
        for (name, value) in run.env {
            plan.env.retain(|(n, _)| *n != name);
            if let Some(value) = value { plan.env.push((name, value)) }
        }
        self.open_tab(id, &plan, &key, front)
    }

    /// The adapter of session `id` says which `command` its program, which waits in the tab, is to be started by.
    fn begin_held(&mut self, id: u64, command: &[std::ffi::OsString]) {
        let folder = self.folder_of(id);
        let Some(d) = self.state.session_mut(id) else { return };
        // The program, and what follows it, are what the script has.
        let launcher = command.iter().position(|a| a == "--launch-target").and_then(|at| command.get(..=at));
        d.debugger.ran(match (folder, launcher) {
            (Some(folder), Some(launcher)) => { held::begin(folder, launcher, d.cancel.clone()); Ok(None) }
            _ => Err("Lenz does not know this way to start the program"),
        });
    }

    /// The adapter of session `id` failed, as `why` says, before it had the program that waits for it in the tab: that ends.
    fn held_in_vain(&mut self, id: u64, why: String) {
        let Some(tab) = self.launches.program(id).filter(|p| !p.over).and_then(|p| p.terminal) else { return };
        // Stopped, it is ending already.
        let Some(d) = self.state.session_mut(id).filter(|d| !d.failed && !d.cancel.load(std::sync::atomic::Ordering::Relaxed)) else { return };
        d.failed = true;
        d.debugger.note(&why);
        d.debugger.closed();
        self.state.messages.push(why);
        self.stop_terminal(tab);
    }

    /// The language's server opened the debugger of session `id`, or says why not: the program's tab opens.
    pub(super) fn debugger_opened(&mut self, id: u64, answer: Result<serde_json::Value, String>) -> Effect {
        let front = self.state.debug_shown == Some(id) && self.state.debug_window_shown();
        let Some(d) = self.state.session_mut(id).filter(|d| !d.ended()) else { return Effect::default() };
        let (Way::LanguageServer { under }, Some((mut plan, key))) = (&d.with.way, d.awaited.take().map(|a| *a)) else { return Effect::default() };
        let opened = match crate::semantics::java_debug::port(answer) { Ok(opened) => opened, Err(why) => return self.program_over(id, true, &why) };
        under(&mut plan, opened.port);
        let mut program = serde_json::json!({"hostName": "127.0.0.1", "port": opened.port});
        if !opened.project.is_empty() { program["projectName"] = opened.project.into() }
        d.debugger.set_launch(program);
        self.flush_debugger();
        self.open_tab(id, &plan, &key, front)
    }

    /// The program of `tab` runs as process `pid`: an adapter that asked for it is told.
    pub(super) fn debugged_runs(&mut self, tab: (crate::terminal::Id, u64), pid: Option<u32>) {
        let Some(d) = self.state.debug.iter_mut().find(|d| d.program == Some(tab)) else { return };
        d.debugger.ran(Ok(pid));
        self.flush_debugger();
    }

    /// Runs `plan`, session `id`'s, in the tab of `key`, which comes to the `front`.
    fn open_tab(&mut self, id: u64, plan: &crate::test_run::Plan, key: &str, front: bool) -> Effect {
        match self.run_plan(plan, key, front) {
            Ok((tab, effect)) => {
                if let Some(d) = self.state.session_mut(id) {
                    d.program = Some(tab);
                }
                if let Some(p) = self.launches.programs.iter_mut().find(|p| p.id == id) {
                    (p.terminal, p.generation) = (Some(tab.0), tab.1);
                    if p.tests { self.test_runs.set_tab(tab) }
                }
                if front { self.show_debug_view(); }
                effect
            }
            Err(why) => self.program_over(id, true, &why),
        }
    }

    fn debug_ended_with(&mut self, id: u64, why: &str) {
        if self.awaits_tab(id) { self.program_over(id, true, why); return }
        if let Some(d) = self.state.session_mut(id) {
            d.debugger.note(why);
            d.debugger.closed();
        }
        self.state.messages.push(why.to_owned());
    }

    pub(super) fn debug_connected(&mut self, id: u64, result: Result<Arc<Connection>, String>) -> Effect {
        let program = self.folder_of(id).and_then(|folder| held::whole(&folder).or_else(|| Some(serde_json::json!({"program": held::program(&folder)?}))));
        let Some(d) = self.state.session_mut(id) else { return Effect::default() };
        match result {
            // Stopped before that: the adapter goes with its connection.
            Ok(_) if !matches!(d.with.way, Way::Server { .. }) && d.ended() => {}
            Ok(c) => {
                d.connection = Some(c);
                d.debugger.note("Connected");
                if let Some(program) = program { d.debugger.set_launch(program) }
                self.flush_debugger();
            }
            Err(e) if d.held() => { let why = self.no_adapter(id, &e); self.held_in_vain(id, why) }
            Err(e) => {
                let ended = self.launches.program(id).is_none_or(|p| p.over);
                let why = if self.awaits_tab(id) { self.no_adapter(id, &e) } else { format!("The debugger did not connect: {e}") };
                if !ended { self.debug_ended_with(id, &why) }
            }
        }
        self.refresh_debug_view();
        Effect { repaint: true, ..Effect::default() }
    }

    pub(super) fn debug_message(&mut self, id: u64, message: Incoming) -> Effect {
        let Some(d) = self.state.session_mut(id) else { return Effect::default() };
        let before = d.debugger.revision();
        let said = d.debugger.console_count();
        let mut words = String::new();
        match message {
            Incoming::Message(m) => d.debugger.handle(&m),
            Incoming::Closed { said, .. } => { d.debugger.closed(); words = said }
        }
        let changed = d.debugger.revision() != before;
        // Run to Cursor's breakpoint lasts until the program stops again (there or elsewhere) or ends.
        if (d.paused() || d.ended()) && let Some((source, _)) = d.run_to.take() && d.paused() {
            d.debugger.set_pass(None);
            self.send_breakpoints(Some(id), &[source]);
        }
        let Some(d) = self.state.session_mut(id) else { return Effect::default() };
        // An evaluation's answer is said in the status bar too: the console may be out of view.
        let new = (d.debugger.console_count() - said).min(d.debugger.console().len() as u64) as usize;
        let answers: Vec<debug_core::ConsoleLine> = d.debugger.console().rev().take(new).rev()
            .filter(|l| matches!(l.kind, debug_core::ConsoleKind::Result | debug_core::ConsoleKind::Error)).cloned().collect();
        let said: Vec<String> = answers.into_iter().map_while(|a| {
            let expression = d.evaluating.pop_front()?;
            let first = a.text.lines().next().unwrap_or_default();
            let shown: String = first.chars().take(200).collect();
            Some(match a.kind {
                debug_core::ConsoleKind::Error => format!("{expression}: {shown}"),
                _ => format!("{expression} = {shown}"),
            })
        }).collect();
        let ended = d.ended();
        for m in said { self.state.messages.push(m) }
        let mut effect = self.open_awaited(id);
        self.flush_debugger();
        if ended { effect = self.debug_over(id, &words) }
        if !changed { return effect }
        self.follow_stop(id);
        self.refresh_debug_view();
        effect.repaint = true;
        effect
    }

    /// Session `id` ended, its adapter's last `words` read: one without a tab to say so is over, and an adapter goes.
    fn debug_over(&mut self, id: u64, words: &str) -> Effect {
        let folder = self.folder_of(id);
        if self.awaits_tab(id) { let why = self.no_adapter(id, words); return self.program_over(id, true, &why) }
        if self.state.session_mut(id).is_some_and(|d| d.held()) { let why = self.no_adapter(id, words); self.held_in_vain(id, why); return Effect::default() }
        let Some(d) = self.state.session_mut(id) else { return Effect::default() };
        // What started the stopped program would go on with its next one, as Cargo with the documentation's tests.
        if d.stopping && matches!(d.with.way, Way::Held { .. }) && let Some((tab, _)) = d.program { self.stop_terminal(tab) }
        let Some(d) = self.state.session_mut(id) else { return Effect::default() };
        // The program was the debugger's: its tab does not know how it ended. A debugger that was killed does not say it either.
        if let Some(folder) = folder.filter(|f| f.join("args").exists()) { held::finish(folder, d.debugger.exit_code().unwrap_or(1), d.cancel.clone()) }
        if d.with.adapter.terminal && d.connection.take().is_some() && let (Some(why), Some((tab, _))) = (d.debugger.failure(), d.program) {
            self.state.messages.push(why.to_owned());
            self.stop_terminal(tab);
        }
        // A program Lenz attached to has no terminal tab: the session's end ends the attachment.
        match self.launches.program(id).filter(|p| !p.over && p.terminal.is_none()).map(|p| format!("Detached from {}", p.label)) {
            Some(detached) => self.program_over(id, true, &detached),
            None => Effect::default(),
        }
    }

    /// After session `id` paused, once its top frame is known: show it, open its file at its line, and bring the debug
    /// view back. While the user looks at another paused one, only say so.
    fn follow_stop(&mut self, id: u64) {
        let other = self.state.debug_shown != Some(id);
        let busy = other && self.state.debug().is_some_and(DebugSession::paused);
        let Some(d) = self.state.session_mut(id) else { return };
        if !d.paused() { d.shown_stop = None; return }
        let Some(f) = d.debugger.selected_frame().cloned() else { return };
        let stop = Some((f.path.clone(), f.line));
        if d.shown_stop == stop { return }
        let new = std::mem::replace(&mut d.shown_stop, stop).is_none();
        // After a step the windows stay as they are.
        let forward = new && (other || d.debugger.stop().is_none_or(|s| s.reason != "step"));
        if busy {
            if new {
                let label = d.label.clone();
                let library = d.with.library;
                let place = f.path.as_deref().map_or_else(String::new, |p| match super::is_virtual(p) {
                    true => format!(" at {}", frame_place(Some(p), f.line, None, library)),
                    false => format!(" at {}:{}", self.project_relative(p), f.line),
                });
                self.state.messages.push(format!("“{label}” is paused{place}"));
            }
            return;
        }
        if other && !new { return }
        if forward {
            self.show_session(id);
            // While another application has the screen (a browser the request came from), Lenz comes forward.
            if self.state.settings.focus_on_breakpoint { self.state.debug_attention += 1; }
            self.show_debug_view();
            // As in other debuggers, a stop brings the keys to the stopped line, out of a focused terminal.
            if self.state.terminal.focused() { self.terminal_command(crate::terminal::Command::Focus(false)); }
        }
        self.open_frame(&f);
    }

    /// Open `f`'s file at its line; whether it has one.
    fn open_frame(&mut self, f: &debug_core::Frame) -> bool {
        let Some(path) = f.path.clone() else { return false };
        let held = self.state.tabs.iter().any(|t| t.source == path && t.loaded && t.pane == self.state.focused);
        if super::is_virtual(&path) && !held { return self.read_library(&path, f.line) }
        if !held && !path.is_file() { return false }
        let _ = self.command(Command::OpenAt { path, at: lenz_content::goto::LineColumn { line: f.line.max(1), column: None } });
        true
    }

    /// Ask the server that debugs the shown program for a library's source, by its address; whether it is asked. It opens
    /// at `line`, in the tab of the one before.
    fn read_library(&mut self, address: &Path, line: u32) -> bool {
        let Some(source) = self.state.debug_shown.zip(address.to_str()).and_then(|(id, uri)| self.state.semantics.debugged_source(id, uri)) else { return false };
        self.state.semantics.cancel();
        self.semantic_seq += 1;
        let request = self.semantic_seq;
        if let Err(why) = self.state.semantics.retrieve(&source, request) {
            self.state.asking = None;
            self.state.messages.push(format!("{}: {why}", Ask::Frame.label()));
            return false;
        }
        let at = serde_json::json!({"line": line.saturating_sub(1), "character": 0});
        let target = crate::semantics::VirtualTarget { source, range: serde_json::json!({"start": at, "end": at}) };
        self.state.asking = Some(Asking { request, ask: Ask::Frame, at: None, source: None, project: self.project_generation.load(Ordering::Relaxed), remaining: 1, since: self.state.semantics.now(), retrieving: Some(target), root: None, local: false });
        true
    }

    /// The active file and caret line, when the active tab is a file.
    fn caret_place(&self) -> Option<(PathBuf, usize)> {
        let tab = self.state.active().filter(|t| !t.untitled())?;
        Some((tab.source.clone(), self.caret_line(tab)?))
    }

    fn caret_breakpoint(&self) -> Option<&crate::breakpoints::Breakpoint> {
        let (source, line) = self.caret_place()?;
        self.state.breakpoints.at(&source, line)
    }

    /// The caret line's breakpoint condition (or logpoint message), for its chooser's current row.
    pub(super) fn caret_breakpoint_texts(&self, field: crate::navigation::BreakpointField) -> Vec<(String, String)> {
        use crate::navigation::BreakpointField as F;
        let b = self.caret_breakpoint();
        let text = b.and_then(|b| match field { F::Log => b.log_message.clone(), F::Condition => b.condition.clone(), F::HitCount => b.hit_condition.clone() });
        text.into_iter().map(|t| (t, String::new())).collect()
    }

    /// Change the caret line's breakpoint (added there first when there is none).
    pub(super) fn edit_caret_breakpoint(&mut self, change: impl FnOnce(&mut crate::breakpoints::Breakpoint)) -> Effect {
        let Some((source, line)) = self.caret_place() else { return self.launch_refused("No file is open") };
        if self.state.breakpoints.at(&source, line).is_none() {
            let Some(doc) = self.state.active().and_then(|t| self.state.source(t.id)).cloned() else { return Effect::default() };
            self.state.breakpoints.toggle(&source, &doc, line);
        }
        self.state.breakpoints.update(&source, line, change);
        self.breakpoints_changed(&[source]);
        self.save_breakpoints();
        Effect { repaint: true, ..Effect::default() }
    }

    /// A stripe button: its window comes to the bottom (the others there give way), or goes when it shows.
    pub(super) fn toggle_tool_window(&mut self, tool: ToolWindow) -> Effect {
        use crate::terminal::{Command as T, Panel};
        match tool {
            ToolWindow::Terminal | ToolWindow::Agents => match self.terminal_action(tool.command()) {
                crate::actions::CatalogAction::Command(c) => self.command(c),
                _ => Effect::default(),
            },
            ToolWindow::Debug if self.state.debug_window_shown() => {
                if let Some(r) = self.state.results.as_mut() { r.hidden = true }
                Effect { repaint: true, ..Effect::default() }
            }
            ToolWindow::Debug => self.show_debug_view(),
            ToolWindow::Run if self.state.bottom_panels(true)[Panel::Run as usize] => self.terminal_command(T::Hide(Panel::Run)),
            ToolWindow::Run => {
                // The tab in front, or else the last one, of a program that is not debugged: those show in the Debug window.
                let run = self.state.terminal.view(Panel::Run);
                let apart = |t: &&crate::terminal::Tab| self.state.session_of(t).is_none();
                let tab = run.active().filter(apart).or_else(|| run.tabs().filter(apart).last()).or(run.active()).map(|t| t.id());
                match tab {
                    Some(id) => self.terminal_command(T::Activate(id)),
                    None => self.launch_refused("Nothing was run yet"),
                }
            }
        }
    }

    /// Mute Breakpoints: every debugger (and the next ones) skips every breakpoint and exception stop, so the program
    /// runs on; the breakpoints stay, shown dimmed, and come back when unmuted.
    pub(super) fn set_breakpoints_muted(&mut self, on: bool) -> Effect {
        self.state.breakpoints_muted = on;
        for d in &mut self.state.debug { d.debugger.set_muted(on) }
        self.flush_debugger();
        self.state.messages.push(if on { "Breakpoints muted: the program runs past them (Debug › Mute Breakpoints turns them back on)" } else { "Breakpoints on again" }.to_owned());
        Effect { repaint: true, ..Effect::default() }
    }

    /// The rows the variable commands act on, and the selected one: the Evaluate window's while it is open, else the
    /// debug view's.
    fn debug_rows_and_selection(&self) -> Option<(Vec<PaneRow>, usize)> {
        match self.state.evaluate_window() {
            Some(w) => Some((self.state.evaluate_rows(), w.at?)),
            None => Some((self.state.debug_pane(), self.state.debug()?.pane_at?)),
        }
    }

    /// The selected variable's name, as its debugger calls it, and, when it has one, the expression that reads it (for Add
    /// to Watches and Evaluate Variable…).
    pub(crate) fn selected_debug_variable(&self) -> Option<(String, Option<String>)> {
        let (rows, at) = self.debug_rows_and_selection()?;
        let PaneRow::Variable { name, value, kind, expression, .. } = rows.get(at)? else { return None };
        if value.is_empty() && kind.is_none() { return None }
        let read = expression.clone().or_else(|| self.state.debug().and_then(|d| (d.with.expression)(&rows, at)));
        Some((expression.clone().unwrap_or_else(|| name.clone()), read))
    }

    /// The value of the variable (or answer) selected in the Evaluate window while it is open, else in the debug view:
    /// all of it, as the rows cut it to their width.
    pub(crate) fn selected_debug_value(&self) -> Option<String> {
        let rows_and_at = match self.state.evaluate_window() {
            Some(w) => (self.state.evaluate_rows(), w.at),
            None => (self.state.debug_pane(), self.state.debug()?.pane_at),
        };
        match rows_and_at.0.get(rows_and_at.1?)? {
            PaneRow::Variable { value, kind, .. } if !(value.is_empty() && kind.is_none()) => Some(value.clone()),
            _ => None,
        }
    }

    /// The watch selected in the debug view.
    pub(crate) fn selected_watch(&self) -> Option<usize> {
        let d = self.state.debug()?;
        if d.tab != DebugTab::Variables { return None }
        match self.state.debug_pane().get(d.pane_at?)? {
            PaneRow::Variable { source: VarSource::Watch(e), depth: 0, .. } => d.debugger.watches().iter().position(|w| w.expression == *e),
            _ => None,
        }
    }

    /// Expressions evaluated or watched, newest first.
    pub(super) fn evaluated(&self) -> &[String] {
        &self.launches.history
    }

    pub(super) fn debug_command(&mut self, c: DebugCommand) -> Effect {
        if c == DebugCommand::Show { return self.show_debug_view() }
        if let DebugCommand::ShowSession(id) = c {
            // It may have gone since it was listed.
            if self.state.session_mut(id).is_none() { return Effect::default() }
            self.show_session(id);
            let shown = self.show_debug_view();
            if let Some(f) = self.state.debug().and_then(|d| d.debugger.selected_frame().cloned()) { self.open_frame(&f); }
            return shown;
        }
        if c == DebugCommand::ViewBreakpoints {
            let shown = self.show_debug_view();
            if let Some(d) = self.state.debug_mut() { d.tab = DebugTab::Breakpoints; d.pane_at = None }
            return shown;
        }
        if let DebugCommand::Evaluate(e) | DebugCommand::AddWatch(e) = &c {
            let e = e.trim().to_owned();
            let h = &mut self.launches.history;
            h.retain(|x| *x != e);
            if !e.is_empty() { h.insert(0, e) }
            h.truncate(crate::navigation::LIMIT);
        }
        let repaint = Effect { repaint: true, ..Effect::default() };
        match &c {
            DebugCommand::Tab(tab) => {
                if let Some(d) = self.state.debug_mut() { d.tab = *tab; d.pane_at = None }
                return repaint;
            }
            DebugCommand::SetEvaluate(text) => {
                if let Some(d) = self.state.debug_mut() { d.evaluate = text.clone() }
                return repaint;
            }
            DebugCommand::ToggleThreads => {
                if let Some(d) = self.state.debug_mut() { d.threads_open = !d.threads_open }
                self.refresh_debug_view();
                return repaint;
            }
            DebugCommand::PaneSelect(i) => {
                let n = self.state.debug_pane().len();
                if let Some(d) = self.state.debug_mut() { d.pane_at = (*i < n).then_some(*i) }
                return repaint;
            }
            DebugCommand::PaneActivate(i) => {
                let row = self.state.debug_pane().get(*i).cloned();
                if let Some(d) = self.state.debug_mut() { d.pane_at = Some(*i) }
                return match row {
                    Some(PaneRow::Variable { key, fold, .. }) if fold != debug_core::Fold::Leaf => self.debug_command(DebugCommand::Toggle(key)),
                    Some(PaneRow::Breakpoint { index, .. }) => match self.state.breakpoints.all().get(index).map(|b| (b.mark.source.to_path_buf(), b.line())) {
                        Some((path, line)) => self.command(Command::OpenAt { path, at: lenz_content::goto::LineColumn { line: line as u32 + 1, column: None } }),
                        None => repaint,
                    },
                    _ => repaint,
                };
            }
            DebugCommand::OpenEvaluate => {
                if self.state.debug.is_empty() { return self.launch_refused("Nothing was debugged yet") }
                let picked = self.state.selected_text().map(|t| t.to_string()).filter(|t| !t.trim().is_empty())
                    .or_else(|| {
                        let tab = self.state.active()?.id;
                        let at = self.state.selection()?.head;
                        let r = self.state.debug_name_at(tab, at).map(|(r, _)| r).or_else(|| self.current_name_at(tab, at, true))?;
                        self.state.view(tab)?.snapshot().range(r).map(|t| t.into_owned())
                    });
                let text = picked.unwrap_or_else(|| self.launches.window_text.clone());
                self.state.evaluate_window = Some(EvaluateWindow { text, at: None });
                return repaint;
            }
            DebugCommand::EvaluateIn(expression) => {
                if self.state.debug.is_empty() { return self.launch_refused("Nothing was debugged yet") }
                self.state.evaluate_window = Some(EvaluateWindow { text: expression.clone(), at: None });
                return self.debug_command(DebugCommand::EvaluateWindow);
            }
            DebugCommand::SetWindowText(text) => {
                if let Some(w) = self.state.evaluate_window.as_mut() { w.text = text.clone() }
                return repaint;
            }
            DebugCommand::CloseEvaluate => {
                if let Some(w) = self.state.evaluate_window.take() { self.launches.window_text = w.text }
                return repaint;
            }
            DebugCommand::WindowSelect(i) => {
                let n = self.state.evaluate_rows().len();
                if let Some(w) = self.state.evaluate_window.as_mut() { w.at = (*i < n).then_some(*i) }
                return repaint;
            }
            DebugCommand::WindowActivate(i) => {
                let row = self.state.evaluate_rows().get(*i).cloned();
                if let Some(w) = self.state.evaluate_window.as_mut() { w.at = Some(*i) }
                return match row {
                    Some(PaneRow::Variable { key, fold, .. }) if fold != debug_core::Fold::Leaf => self.debug_command(DebugCommand::Toggle(key)),
                    _ => repaint,
                };
            }
            DebugCommand::EvaluateWindow => {
                let text = self.state.evaluate_window.as_ref().map(|w| w.text.trim().to_owned()).unwrap_or_default();
                if text.is_empty() { return repaint }
                self.launches.history.retain(|h| *h != text);
                self.launches.history.insert(0, text.clone());
                self.launches.history.truncate(crate::navigation::LIMIT);
                let Some(d) = self.state.debug_mut() else { return self.launch_refused("Nothing was debugged yet") };
                d.debugger.inspect(debug_core::Slot::Window, &text);
                if let Some(w) = self.state.evaluate_window.as_mut() { w.at = None }
                self.flush_debugger();
                return repaint;
            }
            DebugCommand::EvaluateLine | DebugCommand::WatchLine => {
                let text = self.state.debug().map(|d| d.evaluate.trim().to_owned()).unwrap_or_default();
                if text.is_empty() { return repaint }
                self.launches.history.retain(|h| *h != text);
                self.launches.history.insert(0, text.clone());
                self.launches.history.truncate(crate::navigation::LIMIT);
                let Some(d) = self.state.debug_mut() else { return self.launch_refused("Nothing was debugged yet") };
                if c == DebugCommand::WatchLine { d.debugger.add_watch(&text); d.evaluate.clear(); } else { d.debugger.inspect(debug_core::Slot::Line, &text); }
                d.tab = DebugTab::Variables;
                self.flush_debugger();
                self.refresh_debug_view();
                return repaint;
            }
            _ => {}
        }
        let Some(d) = self.state.debug_mut() else { return self.launch_refused("Nothing was debugged yet") };
        let done = match c {
            DebugCommand::Resume => d.debugger.resume(),
            DebugCommand::Pause => d.debugger.pause(),
            DebugCommand::Step(s) => d.debugger.step(s),
            DebugCommand::Evaluate(e) => {
                d.debugger.evaluate(&e);
                if !e.trim().is_empty() { d.evaluating.push_back(e.trim().to_owned()) }
                true
            }
            DebugCommand::AddWatch(e) => { d.debugger.add_watch(&e); true }
            DebugCommand::RemoveWatch(i) => { d.debugger.remove_watch(i); true }
            DebugCommand::SelectFrame(i) => {
                let moved = d.debugger.select_frame(i);
                let opened = d.debugger.frames().get(i).cloned().is_some_and(|f| self.open_frame(&f));
                moved || opened
            }
            DebugCommand::Toggle(key) => { d.debugger.toggle(&key); true }
            DebugCommand::MoreFrames => { d.debugger.load_more_frames(); true }
            DebugCommand::SelectThread(id) => d.debugger.select_thread(id),
            DebugCommand::RunToCursor => {
                let Some((source, line)) = self.caret_place() else { return self.launch_refused("No file is open") };
                let Some(d) = self.state.debug_mut().filter(|d| d.paused()) else { return self.launch_refused("The program is not stopped in the debugger") };
                if !d.with.takes(&source) {
                    let why = format!("{} does not stop in this kind of file", d.with.adapter.name);
                    return self.launch_refused(&why);
                }
                let id = d.id;
                // Muted breakpoints are skipped; Run to Cursor's line still stops.
                d.debugger.set_pass(Some((source.clone(), line as u32 + 1)));
                d.run_to = Some((source.clone(), line));
                self.send_breakpoints(Some(id), &[source]);
                self.state.debug_mut().is_some_and(|d| d.debugger.resume())
            }
            DebugCommand::Show | DebugCommand::ShowSession(_) | DebugCommand::ViewBreakpoints | DebugCommand::EvaluateIn(_) => true,
            DebugCommand::Tab(_) | DebugCommand::SetEvaluate(_) | DebugCommand::EvaluateLine | DebugCommand::WatchLine | DebugCommand::PaneSelect(_) | DebugCommand::PaneActivate(_) | DebugCommand::ToggleThreads
            | DebugCommand::OpenEvaluate | DebugCommand::SetWindowText(_) | DebugCommand::EvaluateWindow | DebugCommand::CloseEvaluate | DebugCommand::WindowSelect(_) | DebugCommand::WindowActivate(_) => true,
        };
        if !done { return self.launch_refused("The program is not stopped in the debugger") }
        // It runs again: its next stop is another one, on the same line too.
        if let Some(d) = self.state.debug_mut().filter(|d| !d.paused()) { d.shown_stop = None }
        self.flush_debugger();
        self.refresh_debug_view();
        Effect { repaint: true, ..Effect::default() }
    }

    /// Toggle the breakpoint on `line` of the active file (the caret's line when `None`).
    /// The project's saved breakpoints were read: they replace another project's, keeping any set meanwhile.
    pub(super) fn breakpoints_read(&mut self, file: PathBuf, result: Result<crate::breakpoints::Breakpoints, String>) -> Effect {
        let root = self.state.project.as_ref().map(|p| p.root().to_path_buf());
        let mut loaded = match result {
            Ok(b) => b,
            Err(why) => {
                // A file Lenz cannot read is left alone: nothing is saved over it this session.
                self.state.messages.push(format!("Breakpoints were not restored: {why}"));
                self.launches.file = None;
                return Effect { repaint: true, ..Effect::default() };
            }
        };
        self.launches.file = Some(file);
        // Breakpoints set in this project before the file was read stay; another project's go.
        let mut mine = self.state.breakpoints.clone();
        match root.as_deref() { Some(r) => mine.retain_under(r), None => { let _ = mine.clear(); } }
        loaded.merge(mine);
        // Open files' breakpoints go to their lines' text now.
        for (source, doc) in self.state.tabs.iter().filter_map(|t| self.state.source(t.id).map(|s| (t.source.clone(), s.clone()))).collect::<Vec<_>>() {
            loaded.relocate(&source, &doc);
        }
        let sources: Vec<PathBuf> = self.state.breakpoints.sources().into_iter().chain(loaded.sources()).collect();
        self.state.breakpoints = loaded;
        self.send_breakpoints(None, &sources);
        self.flush_debugger();
        self.refresh_debug_view();
        Effect { repaint: true, ..Effect::default() }
    }

    /// Write the project's breakpoints in the background (the newest save wins).
    fn save_breakpoints(&mut self) {
        let (Some(file), Some(root)) = (self.launches.file.clone(), self.state.project.as_ref().map(|p| p.root().to_path_buf())) else { return };
        let bytes = self.state.breakpoints.to_json(&root);
        self.launches.save_seq += 1;
        let (seq, saves) = (self.launches.save_seq, self.launches.saves.clone());
        self.jobs.submit(Priority::Background, move || {
            let mut written = saves.lock().unwrap_or_else(|e| e.into_inner());
            if *written < seq {
                if let Some(dir) = file.parent() { let _ = std::fs::create_dir_all(dir); }
                crate::places::write_atomic(&file, &bytes);
                *written = seq;
            }
        });
    }

    pub(super) fn toggle_breakpoint(&mut self, line: Option<usize>) -> Effect {
        if let Some(why) = self.breakpoint_disabled(line) { return self.launch_refused(why) }
        let Some(tab) = self.state.active() else { return Effect::default() };
        let (source, id) = (tab.source.clone(), tab.id);
        let Some(doc) = self.state.source(id).cloned() else { return Effect::default() };
        let line = line.unwrap_or_else(|| self.state.active().and_then(|t| t.selection()).map_or(0, |s| doc.line_of(s.head)));
        self.state.breakpoints.toggle(&source, &doc, line);
        self.breakpoints_changed(&[source]);
        self.save_breakpoints();
        Effect { repaint: true, ..Effect::default() }
    }

    pub(super) fn clear_breakpoints(&mut self) -> Effect {
        let sources = self.state.breakpoints.sources();
        if self.state.breakpoints.clear() { self.breakpoints_changed(&sources); self.save_breakpoints(); }
        Effect { repaint: true, ..Effect::default() }
    }

    /// `sources`' breakpoints changed (toggled, or moved by an edit): the running debuggers get them at once.
    pub(super) fn breakpoints_changed(&mut self, sources: &[PathBuf]) {
        if self.state.debug.iter().all(DebugSession::ended) { return }
        self.send_breakpoints(None, sources);
        self.flush_debugger();
        self.refresh_debug_view();
    }

    pub(super) fn set_stop_on_exceptions(&mut self, on: bool) -> Effect {
        self.state.settings.debug_exceptions = on;
        self.save_settings();
        for d in &mut self.state.debug { d.debugger.set_exception_filters(exception_filters(d.with, on)) }
        self.flush_debugger();
        Effect { repaint: true, ..Effect::default() }
    }

    /// Open the project's run configuration file, creating it with the detected configurations as examples.
    pub(super) fn edit_run_configurations(&mut self) -> Effect {
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()) else { return self.launch_refused("Open a project folder first") };
        let path = root.join(run_config::FILE);
        if !path.exists() {
            let text = run_config::template(&self.state.found);
            let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| {
                std::fs::OpenOptions::new().write(true).create_new(true).open(&path).and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()))
            });
            if let Err(e) = written { return self.launch_refused(&format!("Could not create {}: {e}", run_config::FILE)) }
        }
        self.command(Command::Open(path))
    }

    /// Show the debug view in the results panel (the list it replaces goes to the panel's history).
    pub(super) fn show_debug_view(&mut self) -> Effect {
        if self.state.debug.is_empty() && self.state.breakpoints.is_empty() { return self.launch_refused("Nothing was debugged yet and there are no breakpoints") }
        // The Debug window takes the bottom: the Terminal panel gives way, and the Run tab of the program it debugs
        // comes to the front of its panel and shows inside it (on its Output tab).
        let open = |tab: &crate::terminal::Tab| Some((tab.id(), tab.generation())) == self.state.debug().and_then(|d| d.program);
        if let Some(tab) = self.state.terminal.tabs.iter().find(|t| open(t)).map(|t| t.id()) { self.state.terminal.put_in_front(tab) }
        if self.state.run_hosted() { self.state.terminal.host_run() } else { self.state.terminal.hide(crate::terminal::Panel::Shells); self.state.terminal.hide(crate::terminal::Panel::Run) }
        if self.state.results.as_ref().is_some_and(|r| r.kind == ResultsKind::Debug) {
            if let Some(r) = self.state.results.as_mut() { r.hidden = false }
            self.refresh_debug_view();
            return Effect { repaint: true, ..Effect::default() };
        }
        self.search_seq += 1;
        let root = self.state.project.as_ref().map(|p| (p.root().to_path_buf(), p.generation()));
        let results = self.new_results(self.search_seq, ResultsKind::Debug, String::new(), Scope::Project, root, 0, false);
        self.replace_results(results);
        self.refresh_debug_view();
        Effect { repaint: true, ..Effect::default() }
    }

    /// Rebuild the debug view's first column from the debugger, when the panel shows it: the thread shown (opening
    /// the others), then its whole stack, the frames outside the project dimmed ([`State::debug_hit_dim`]). Without a
    /// debug session, the breakpoints. The second column is [`State::debug_pane`].
    pub(super) fn refresh_debug_view(&mut self) {
        let debug = self.state.debug.iter().find(|d| Some(d.id) == self.state.debug_shown);
        let breakpoints = &self.state.breakpoints;
        let threads_open = debug.is_some_and(|d| d.threads_open);
        let Some(r) = self.state.results.as_mut().filter(|r| r.kind == ResultsKind::Debug) else { return };
        let root = r.root.as_ref().map(|(root, _)| root.clone());
        let shown = |p: &Path| -> Arc<str> { root.as_deref().and_then(|r| p.strip_prefix(r).ok()).unwrap_or(p).to_string_lossy().into_owned().into() };
        let mut hits: Vec<search::Hit> = Vec::new();
        let mut rows: Vec<DebugRow> = Vec::new();
        let count = std::cell::Cell::new(0usize);
        let mut push = |text: String, path: Arc<str>, line: usize, row: DebugRow| {
            hits.push(search::Hit { path, line, range: 0..0, text: text.into(), decl: None, origin: None });
            rows.push(row);
            count.set(count.get() + 1);
        };
        // A row of a name and its dimmed detail (a frame's place), no place prefix of the list's own: its row and
        // where the detail starts.
        let push_detail = |name: String, detail: String, line: usize, row: DebugRow, push: &mut dyn FnMut(String, Arc<str>, usize, DebugRow)| {
            let at = name.len();
            push(format!("{name}{detail}"), Arc::from(""), line, row);
            at
        };
        let mut split: Vec<(usize, usize)> = Vec::new();
        match debug {
            None => {
                r.provider = Some("no debug session: breakpoints".into());
                breakpoint_rows(breakpoints, &shown, &mut push);
            }
            Some(d) => {
                let g = &d.debugger;
                let status = match g.status() {
                    debug_core::Status::Starting => "starting".to_owned(),
                    debug_core::Status::Running => "running".to_owned(),
                    debug_core::Status::Stopped => match g.stop() {
                        Some(s) => match &s.description { Some(text) if !text.is_empty() => format!("paused: {text}"), _ => format!("paused ({})", s.reason) },
                        None => "paused".to_owned(),
                    },
                    debug_core::Status::Ended => match g.exit_code() { Some(c) => format!("ended (exit code {c})"), None => "ended".to_owned() },
                };
                r.provider = Some(format!("{}: {status}", d.label));
                if let Some(id) = g.selected_thread() {
                    let name = g.threads().iter().find(|t| t.id == id).map_or_else(|| id.to_string(), |t| super::debug_text::thread_label(&t.name));
                    let threads = threads_in(g);
                    let detail = match (threads.is_empty(), threads_open) {
                        (true, _) => String::new(),
                        (false, false) => format!("   ▸ {threads}: choose another"),
                        (false, true) => format!("   ▾ {threads}"),
                    };
                    let at = push_detail(format!("Thread {name}"), detail, 0, DebugRow::ThreadChooser, &mut push);
                    split.push((count.get() - 1, at));
                    if threads_open {
                        for t in g.threads().iter().filter(|t| t.id != id) {
                            let detail = if g.stopped_in(t.id) { "   stopped here".to_owned() } else { String::new() };
                            let at = push_detail(format!("    {}", super::debug_text::thread_label(&t.name)), detail, 0, DebugRow::Thread(t.id), &mut push);
                            split.push((count.get() - 1, at));
                        }
                    }
                }
                if g.thread_unreadable() {
                    push("  (this thread's stack cannot be read now: see the console)".into(), Arc::from(""), 0, DebugRow::Heading);
                }
                // Each frame: its method first, then where it is, dimmed (a gem's name before its file).
                for (i, f) in g.frames().iter().enumerate() {
                    let marker = if i == g.selected_index() { "➤" } else { " " };
                    let place = frame_place(f.path.as_deref(), f.line, root.as_deref(), d.with.library);
                    let at = push_detail(format!("{marker} {}", f.name), format!("   {place}"), (f.line as usize).saturating_sub(1), DebugRow::Frame(i), &mut push);
                    split.push((count.get() - 1, at));
                }
                if g.more_frames() > 0 { push(format!("  … {} more frames (Enter loads them)", g.more_frames()), Arc::from(""), 0, DebugRow::MoreFrames) }
                if g.frames().is_empty() && g.selected_thread().is_none() {
                    let why = match g.status() {
                        debug_core::Status::Stopped => "Reading the stack…".to_owned(),
                        debug_core::Status::Ended => "The program ended".to_owned(),
                        _ => match g.waiting().len() { 0 => "Running: frames show at a breakpoint or Pause".to_owned(), n => format!("Running: {}, and Pause shows {}", more_stopped(n), if n == 1 { "it" } else { "them" }) },
                    };
                    push(why, Arc::from(""), 0, DebugRow::Heading);
                }
            }
        }
        let mut details: Vec<Option<usize>> = vec![None; count.get()];
        for (row, at) in split { if let Some(d) = details.get_mut(row) { *d = Some(at) } }
        let selected = r.selected.and_then(|i| r.debug_rows.get(i).cloned());
        r.hits = hits;
        r.debug_rows = rows;
        r.debug_details = details;
        // The same row stays selected when it is still there (a frame, a thread), else none.
        r.selected = selected.and_then(|s| r.debug_rows.iter().position(|x| *x == s && s != DebugRow::Heading));
        r.preview = None;
        r.done = true;
        r.rebuild_rows();
        let n = self.state.debug_pane().len();
        if let Some(d) = self.state.debug_mut() { d.pane_at = d.pane_at.filter(|&i| i < n) }
    }

    /// A row of the debug view was selected (`open`: activated): a frame shows its variables (and opens its line),
    /// a variable opens or closes, the last frames row loads the rest.
    pub(super) fn debug_row(&mut self, i: usize, open: bool) -> Effect {
        let Some(row) = self.state.results.as_ref().filter(|r| r.kind == ResultsKind::Debug).and_then(|r| r.debug_rows.get(i).cloned()) else { return Effect::default() };
        if let Some(r) = self.state.results.as_mut() { r.selected = Some(i) }
        match (row, open) {
            (DebugRow::Frame(n), _) => self.debug_command(DebugCommand::SelectFrame(n)),
            (DebugRow::MoreFrames, true) => self.debug_command(DebugCommand::MoreFrames),
            (DebugRow::Thread(id), true) => { if let Some(d) = self.state.debug_mut() { d.threads_open = false } self.debug_command(DebugCommand::SelectThread(id)) }
            (DebugRow::ThreadChooser, true) => self.debug_command(DebugCommand::ToggleThreads),
            (DebugRow::Breakpoint(n), true) => match self.state.breakpoints.all().get(n).map(|b| (b.mark.source.to_path_buf(), b.line())) {
                Some((path, line)) => self.command(Command::OpenAt { path, at: lenz_content::goto::LineColumn { line: line as u32 + 1, column: None } }),
                None => Effect::default(),
            },
            _ => Effect { repaint: true, ..Effect::default() },
        }
    }
}

impl Session {
    /// Why the project's run configuration file cannot be written now: a tab holds unsaved changes to it.
    pub(super) fn run_file_busy(&self) -> Option<String> {
        let root = self.state.project.as_ref()?.root().to_path_buf();
        let path = root.join(run_config::FILE);
        self.state.tabs.iter().filter(|t| t.source == path).any(|t| self.state.view(t.id).is_some_and(|v| v.dirty()))
            .then(|| format!("{} has unsaved changes: save or revert them first", run_config::FILE))
    }

    /// Add the project's RubyMine run configurations to its file, leaving out names it has; say what came and what
    /// did not.
    pub(super) fn import_run_configurations(&mut self) -> Effect {
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()) else { return self.launch_refused("Open a project folder first") };
        if let Some(why) = self.run_file_busy() { return self.launch_refused(&why) }
        let found = run_config::rubymine::find(&root);
        if found.configurations.is_empty() && found.skipped.is_empty() {
            let temporary = if found.temporary > 0 { format!(" ({} temporary ones are left out)", found.temporary) } else { String::new() };
            return self.launch_refused(&format!("No RubyMine run configurations in .run or .idea{temporary}"));
        }
        let existing = match run_config::read(&root) { Ok(list) => list, Err(e) => return self.launch_refused(&e) };
        let mut skipped = found.skipped;
        let mut added = Vec::new();
        for c in found.configurations {
            if existing.has(&c.name) { skipped.push((c.name, format!("already in {}", run_config::FILE))) } else { added.push(c) }
        }
        if !added.is_empty() && let Err(e) = run_config::add(&root, &added) { return self.launch_refused(&e) }
        self.reread_runs();
        let mut said = match added.len() {
            0 => "Imported no RubyMine run configurations".to_owned(),
            1 => format!("Imported “{}” from RubyMine into {}", added[0].name, run_config::FILE),
            n => format!("Imported {n} RubyMine run configurations into {}", run_config::FILE),
        };
        if !skipped.is_empty() {
            let list: Vec<String> = skipped.iter().map(|(name, why)| format!("“{name}” ({why})")).collect();
            said.push_str(&format!("; left out {}", list.join(", ")));
        }
        self.state.messages.push(said);
        Effect { repaint: true, ..Effect::default() }
    }

}

/// The exceptions `with` stops on, with Stop on Exceptions `on` or not.
fn exception_filters(with: &run_config::Debugger, on: bool) -> Vec<String> {
    let chosen = with.exceptions.ok().filter(|_| on).unwrap_or_default();
    with.always.iter().chain(chosen).map(|&e| e.to_owned()).collect()
}

/// Whether `path` is a file of the project in `root`, and not of a package that is installed in it (Python's `.venv`).
fn of_project(path: &Path, root: &Path) -> bool {
    path.strip_prefix(root).is_ok_and(|rest| !rest.iter().any(|part| part == "site-packages" || part == "node_modules"))
}

/// Where a frame is, short: a project file's name and line (`posts_controller.rb:10`), and before another's what
/// `library` calls it (`actionpack · rendering.rb:199`).
pub(crate) fn frame_place(path: Option<&Path>, line: u32, root: Option<&Path>, library: fn(&str) -> Option<String>) -> String {
    let Some(p) = path else { return String::new() };
    let shown = p.to_string_lossy();
    let file = if super::is_virtual(p) { crate::semantics::virtual_name(&shown) } else { p.file_name().map_or(shown, |name| name.to_string_lossy()).into_owned() };
    match library(&p.to_string_lossy()).filter(|_| !root.is_some_and(|r| of_project(p, r))) {
        Some(lib) => format!("{lib} · {file}:{line}"),
        None => format!("{file}:{line}"),
    }
}

/// The debug view's Breakpoints section: each breakpoint at its place, with its condition or message.
fn breakpoint_rows(breakpoints: &crate::breakpoints::Breakpoints, shown: &dyn Fn(&Path) -> Arc<str>, push: &mut dyn FnMut(String, Arc<str>, usize, DebugRow)) {
    if breakpoints.is_empty() { return }
    push("Breakpoints".into(), Arc::from(""), 0, DebugRow::Heading);
    for (i, b) in breakpoints.all().iter().enumerate() {
        let mut what = match (&b.log_message, &b.condition) {
            (Some(m), _) => format!("logs “{m}”"),
            (None, Some(c)) => format!("when {c}"),
            (None, None) => String::new(),
        };
        if let Some(h) = &b.hit_condition { what = format!("{what} hits {h}").trim_start().to_owned() }
        let off = if b.enabled { "" } else { " (disabled)" };
        let glyph = DebugMark::Breakpoint { verified: None, conditional: b.condition.is_some() || b.log_message.is_some() || b.hit_condition.is_some(), enabled: b.enabled, muted: false }.glyph();
        push(format!("{glyph} {what}{off}").trim_end().to_owned(), shown(&b.mark.source), b.line(), DebugRow::Breakpoint(i));
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Session {
    /// For adapter tests: `program` runs in the Run panel as the debug session's program (after
    /// [`Session::debug_stop_for_tests`]), so the Debug window's Output tab shows its terminal.
    pub fn debug_program_for_tests(&mut self, program: crate::terminal::Program) -> Effect {
        let Ok((id, effect)) = self.run_in_terminal(program, "debug-test-program", crate::terminal::Panel::Run) else { return Effect::default() };
        let generation = self.state.terminal.tabs.iter().find(|t| t.id == id).map_or(0, |t| t.generation());
        if let Some(d) = self.state.debug_mut() { d.program = Some((id, generation)) }
        self.show_debug_view();
        effect
    }

    /// For adapter tests: answer what the debugger asked since [`Session::debug_stop_for_tests`], each by `answer`
    /// (its command and arguments → the response's body), until it asks nothing more.
    pub fn debug_answer_for_tests(&mut self, answer: impl Fn(&str, &serde_json::Value) -> serde_json::Value) -> Effect {
        for _ in 0..16 {
            let asked = self.state.debug_mut().map(|d| d.debugger.take_outbox()).unwrap_or_default();
            if asked.is_empty() { break }
            for (n, r) in asked.iter().enumerate() {
                let body = answer(r["command"].as_str().unwrap_or_default(), &r["arguments"]);
                let message = serde_json::json!({"seq": 5000 + n, "type": "response", "request_seq": r["seq"], "command": r["command"], "success": true, "body": body});
                if let Some(d) = self.state.debug_mut() { d.debugger.handle(&message); }
            }
        }
        if let Some(d) = self.state.debug_mut() { d.debugger.take_outbox(); }
        Effect { repaint: true, ..Effect::default() }
    }

    /// For adapter tests: a debug session stopped at `line` (1-based) of `path`, its frame `<main>` with the local
    /// `a = 1`, as if Ruby's debug gem had answered; nothing runs and nothing is connected. Its file opens at the line
    /// and the debug view shows, as after a real stop.
    pub fn debug_stop_for_tests(&mut self, path: &Path, line: u32) -> Effect {
        self.state.debug.clear();
        self.debug_stopped("Test", path, line)
    }

    /// For adapter tests: programs `web` and `worker`, each stopped as [`Session::debug_stop_for_tests`]'s one; `web`,
    /// which stopped first, is shown.
    pub fn debug_two_for_tests(&mut self, first: (&Path, u32), second: (&Path, u32)) -> Effect {
        self.state.debug.clear();
        self.launches.programs.retain(|p| p.terminal.is_some());
        for (label, (path, line)) in [("web", first), ("worker", second)] {
            self.debug_stopped(label, path, line);
            self.add_program(Launched::new(self.launches.next, label.into()));
        }
        if let Some(id) = self.state.debug.first().map(|d| d.id) { self.debug_command(DebugCommand::ShowSession(id)); }
        Effect { repaint: true, ..Effect::default() }
    }

    /// For adapter tests: thread `id` of the session shown has ended.
    pub fn debug_thread_ends_for_tests(&mut self, id: i64) {
        if let Some(d) = self.state.debug_mut() { d.debugger.handle(&serde_json::json!({"seq": 4, "type": "event", "event": "thread", "body": {"reason": "exited", "threadId": id}})); }
        self.refresh_debug_view();
    }

    fn debug_stopped(&mut self, label: &str, path: &Path, line: u32) -> Effect {
        use serde_json::{Value, json};
        // `path`'s own debugger; one that reads any other file is Ruby's.
        let with = run_config::for_file(path, None).unwrap_or(&run_config::ruby::RDBG);
        let (go, python, java) = (with.adapter.id == "go", with.adapter.id == "debugpy", std::ptr::eq(with, &run_config::java::JAVA_DEBUG));
        let (js, rust) = (with.adapter.id == "js-debug", with.adapter.id == "lldb-dap");
        let mut d = Debugger::new(&with.adapter, &self.debug_paths(), serde_json::Value::Null);
        for source in self.state.breakpoints.sources() { d.set_breakpoints(&source, self.state.breakpoints.specs(&source)) }
        d.set_muted(self.state.breakpoints_muted);
        let mut seq = 1000;
        let mut answer = |d: &mut Debugger, r: &Value| {
            seq += 1;
            let body = match r["command"].as_str().unwrap_or_default() {
                "threads" if go => json!({"threads": [{"id": 1, "name": "* [Go 1] main.main (Thread 7)"}]}),
                "variables" if go => json!({"variables": [
                    {"name": "v", "value": "*main.visitor {name: \"Ada  L\"}", "type": "*main.visitor", "evaluateName": "v", "variablesReference": 8},
                    {"name": "err", "value": "error nil", "type": "error", "evaluateName": "err", "variablesReference": 0},
                    {"name": "level", "value": "2", "type": "main.Level", "evaluateName": "level", "variablesReference": 0}]}),
                "threads" if python => json!({"threads": [{"id": 1, "name": "MainThread"}]}),
                "variables" if python => json!({"variables": [
                    {"name": "items", "value": "['tea  x']", "type": "list", "evaluateName": "items", "variablesReference": 8},
                    {"name": "cart", "value": "<shop.cart.Cart object at 0x7fc397adde80>", "type": "Cart", "evaluateName": "cart", "variablesReference": 9},
                    {"name": "size", "value": "2", "type": "Size", "evaluateName": "size", "variablesReference": 0}]}),
                "threads" if java => json!({"threads": [{"id": 1, "name": "Thread [http-1]"}, {"id": 2, "name": "Thread [http-2]"}, {"id": 3, "name": "Thread [Cleaner]"}]}),
                "variables" if java => json!({"variables": [
                    {"name": "count", "value": "2", "type": "int", "evaluateName": "count", "variablesReference": 0},
                    {"name": "items", "value": "ArrayList@63 size=1", "type": "ArrayList", "evaluateName": "items", "variablesReference": 8},
                    {"name": "size", "value": "2", "type": "long", "evaluateName": "size", "variablesReference": 0}]}),
                "threads" if js => json!({"threads": [{"id": 1, "name": "server.ts [34]"}, {"id": 2, "name": "[worker 1] WorkerThread"}, {"id": 3, "name": "npm-cli.js [12]"}]}),
                "variables" if js => json!({"variables": [
                    {"name": "total", "value": "2", "type": "number", "evaluateName": "total", "variablesReference": 0},
                    {"name": "items", "value": "(2) ['tea', 'milk']", "type": "Array", "evaluateName": "items", "variablesReference": 8},
                    {"name": "user", "value": "{name: 'Ada'}", "type": "User", "evaluateName": "user", "variablesReference": 9}]}),
                "variables" if rust => json!({"variables": [
                    {"name": "cart", "value": "0x00007ffd3cfa5118 {items:size=1}", "type": "shop::Cart *", "variablesReference": 8},
                    {"name": "stock", "value": "size=1", "type": "std::collections::hash::map::HashMap<alloc::string::String, unsigned int, std::hash::random::RandomState, alloc::alloc::Global>", "variablesReference": 9},
                    {"name": "total", "value": "2", "type": "unsigned int", "variablesReference": 0}]}),
                "threads" => json!({"threads": [{"id": 1, "name": "#1 main"}]}),
                "stackTrace" => json!({"stackFrames": [{"id": 1, "name": "<main>", "line": line, "source": {"path": path}}], "totalFrames": 1}),
                "scopes" => json!({"scopes": [{"name": "Local variables", "variablesReference": 7}]}),
                // `a`, then enough others (`zz1`…) to need scrolling.
                "variables" => json!({"variables": std::iter::once(json!({"name": "a", "value": "1", "type": "Integer", "variablesReference": 0}))
                    .chain((1..=30).map(|i| json!({"name": format!("zz{i}"), "value": i.to_string(), "type": "Integer", "variablesReference": 0}))).collect::<Vec<_>>()}),
                "setBreakpoints" => json!({"breakpoints": r["arguments"]["breakpoints"].as_array().map(|a| a.iter().map(|b| json!({"verified": true, "line": b["line"]})).collect::<Vec<_>>())}),
                _ => Value::Null,
            };
            d.handle(&json!({"seq": seq, "type": "response", "request_seq": r["seq"], "command": r["command"], "success": true, "body": body}));
        };
        let mut drain = |d: &mut Debugger| loop {
            let out = d.take_outbox();
            if out.is_empty() { break }
            for r in out { answer(d, &r) }
        };
        drain(&mut d);
        d.handle(&json!({"seq": 1, "type": "event", "event": "initialized"}));
        drain(&mut d);
        d.handle(&json!({"seq": 2, "type": "event", "event": "stopped", "body": {"reason": "breakpoint", "threadId": 1, "allThreadsStopped": !(java || js)}}));
        drain(&mut d);
        if java || js {
            d.handle(&json!({"seq": 3, "type": "event", "event": "stopped", "body": {"reason": "breakpoint", "threadId": 2, "allThreadsStopped": false}}));
            drain(&mut d);
        }
        self.launches.next += 1;
        let id = self.launches.next;
        self.state.debug.push(DebugSession::new(id, label.into(), with, d));
        self.show_session(id);
        self.follow_stop(id);
        self.show_debug_view();
        Effect { repaint: true, ..Effect::default() }
    }
}
