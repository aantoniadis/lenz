//! Run Configurations and the debugger in the session.
//!
//! Run starts a configuration ([`crate::run_config`]) in the Run terminal tab. Debug starts it under Ruby's debug gem
//! listening on a private socket, and connects to that socket off the UI thread; from then on every message the
//! adapter sends re-enters as [`Completion::Debug`] and feeds the session's [`Debugger`], whose requests go back
//! out at once. Debug Test at Caret runs the test runner's own command the same way, so its results still arrive.
//!
//! Nothing here runs or allocates before the first Run or Debug: the session holds empty state until then.
//!
//! What a frontend shows: the debugger's state ([`State::debug`]), its view in the results panel
//! ([`ResultsKind::Debug`]: frames, variables, watches and the console as rows), and per-line marks in the gutter
//! ([`State::debug_marks`]). A stop opens its frame's file at its line.

use super::*;
use crate::run_config::{self, Configuration};
use debug_core::{Connection, Debugger, Incoming, Step};
use std::sync::atomic::AtomicBool;

/// The terminal tab Run and Debug reuse.
const REUSE: &str = "lenz-run";
/// How long Debug waits for the debug gem's socket: `bundle exec` and the gem load before it opens.
const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);
/// Console rows shown in the debug view, newest last.
const CONSOLE_ROWS: usize = 400;
/// Lines above the execution point that show the values they name.
pub const INLINE_LINES: usize = 40;
/// The characters of one value shown inline.
const INLINE_VALUE_CHARS: usize = 40;
/// Values shown after one line; the caret's line shows more.
const INLINE_VALUES: usize = 4;
const INLINE_VALUES_AT_CARET: usize = 8;

/// The names a line of Ruby reads, in order, with their byte ranges: locals and methods (`count`), and `@ivar`,
/// `@@cvar` and `$global`. Not a method called on something (`.count`), a constant or `Scope::Name`, a symbol
/// (`:count`), a keyword argument's label (`count:`), words inside strings (but inside `#{…}`) or a comment.
pub(crate) fn ruby_names(text: &str) -> Vec<(std::ops::Range<usize>, &str)> {
    let mut names = Vec::new();
    let bytes = text.as_bytes();
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    // The open quote, while in a string; whether in a `#{…}` of a double-quoted one.
    let (mut quote, mut interpolating) = (None::<u8>, false);
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote && !interpolating {
            if b == b'\\' { i += 2; continue }
            if b == q { quote = None } else if q == b'"' && b == b'#' && bytes.get(i + 1) == Some(&b'{') { interpolating = true; i += 1 }
            i += 1;
            continue;
        }
        if interpolating && b == b'}' { interpolating = false; i += 1; continue }
        if !interpolating && (b == b'"' || b == b'\'') { quote = Some(b); i += 1; continue }
        if b == b'#' { break }
        let start = i;
        let mut j = i;
        if b == b'$' { j += 1 } else { while j < bytes.len() && bytes[j] == b'@' && j - i < 2 { j += 1 } }
        let Some(first) = text.get(j..).and_then(|t| t.chars().next()) else { break };
        if !(first.is_alphabetic() || first == '_') {
            i = start + text.get(start..).and_then(|t| t.chars().next()).map_or(1, char::len_utf8);
            continue;
        }
        let end = j + text.get(j..).unwrap_or_default().find(|c: char| !ident(c)).unwrap_or(text.len() - j);
        i = end;
        let before = text.get(..start).and_then(|t| t.chars().next_back());
        let after = text.get(end..).unwrap_or_default();
        let plain = j == start;
        let called = before.is_some_and(|c| c == '.' || c == ':' || ident(c));
        let label = plain && after.starts_with(':') && !after.starts_with("::");
        let constant = plain && first.is_uppercase();
        let predicate = plain && (after.starts_with('?') || after.starts_with('!')) ;
        if !(called || label || constant || predicate) {
            names.push((start..end, text.get(start..end).unwrap_or_default()));
        }
    }
    names
}

/// A value the debugger read for the documentation popup: the name, its type when known, and the value or why not.
fn debug_value_markdown(name: &str, kind: Option<&str>, value: Result<&str, &str>) -> String {
    let heading = match kind.filter(|k| !k.is_empty()) {
        Some(k) => format!("**`{name}`** · {k}"),
        None => format!("**`{name}`**"),
    };
    match value {
        Ok(v) => {
            let fence = if v.contains("```") { "````" } else { "```" };
            format!("{heading}\n\n{fence}ruby\n{v}\n{fence}\n")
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

/// A debug session as the frontends read it: the configuration's name and the debugger's state. It stays after the
/// program ends, until the next Debug, so its console can still be read.
pub struct DebugSession {
    pub label: String,
    id: u64,
    pub debugger: Debugger,
    /// The second column's tab.
    pub tab: DebugTab,
    /// The evaluate line's text, as typed.
    pub evaluate: String,
    /// The second column's selected row.
    pub pane_at: Option<usize>,
    /// The program's Run tab and its generation (none for a program Lenz attached to): its output is the Debug
    /// window's Output tab.
    pub(crate) program: Option<(crate::terminal::Id, u64)>,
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

/// The Ruby expression that reads the variable of row `at`: its parents' expression and how a child is reached from
/// it (`custom_reports[0]["group"]`, `user.instance_variable_get(:@name)`, `name.length` for the gem's `#length`).
/// None where Ruby cannot name it (a method's return value, a raised exception).
pub(crate) fn row_expression(rows: &[PaneRow], at: usize) -> Option<String> {
    let (depth, name, source) = match rows.get(at)? {
        PaneRow::Variable { depth, name, source, .. } => (*depth, name.as_str(), source),
        _ => return None,
    };
    // A scope's variables (under their scope's heading at depth 0) are named by themselves; an evaluation's or a
    // watch's top row by its expression.
    let base = if matches!(source, VarSource::Scope) { 1 } else { 0 };
    if depth == base {
        return match name { "return value" | "raised exception" => None, _ => Some(name.to_owned()) };
    }
    if depth < base { return None }
    let parent = rows[..at].iter().rposition(|r| matches!(r, PaneRow::Variable { depth: d, .. } if *d == depth - 1))?;
    let parent = row_expression(rows, parent)?;
    let quoted = name.len() >= 2 && name.starts_with('"') && name.ends_with('"');
    Some(if name.starts_with('@') {
        format!("{parent}.instance_variable_get(:{name})")
    } else if let Some(method) = name.strip_prefix('#').filter(|m| !m.is_empty() && m.chars().all(|c| c.is_alphanumeric() || c == '_')) {
        format!("{parent}.{method}")
    } else if name.parse::<i64>().is_ok() || quoted || name.starts_with(':') {
        format!("{parent}[{name}]")
    } else {
        return None;
    })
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
        /// Mute Breakpoints is on: the debugger skips it.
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

/// The tabs of the debug view's second column (in a narrow panel, of the whole view, with Frames).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DebugTab {
    Frames,
    #[default]
    Variables,
    Console,
    Breakpoints,
    /// The program's own output (its Run tab), as RubyMine's server log tab.
    Output,
}

impl DebugTab {
    pub const ALL: [Self; 5] = [Self::Frames, Self::Variables, Self::Console, Self::Breakpoints, Self::Output];

    pub fn label(self) -> &'static str {
        match self { Self::Frames => "Frames", Self::Variables => "Threads & Variables", Self::Console => "Console", Self::Breakpoints => "Breakpoints", Self::Output => "Output" }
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
    Variable { depth: u16, name: String, value: String, kind: Option<String>, fold: debug_core::Fold, key: Vec<String>, source: VarSource },
    Console { kind: debug_core::ConsoleKind, text: String },
    /// A breakpoint: where, its line's code, and what it does besides stopping (its condition, log, hit count).
    Breakpoint { index: usize, place: String, code: String, text: String, enabled: bool },
    /// Why the tab is empty.
    Note(String),
}

/// The program Run or Debug started.
struct Active {
    id: u64,
    /// The program's terminal tab; none for a program Lenz attached to.
    terminal: Option<crate::terminal::Id>,
    generation: u64,
    label: String,
    /// A test run's: its own wake handling reports the end.
    tests: bool,
}

/// The connection of the current debug session.
struct Link {
    id: u64,
    connection: Option<Arc<Connection>>,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub(super) struct Launches {
    next: u64,
    /// What Rerun starts again: the configuration and whether it was debugged.
    last: Option<(Configuration, bool)>,
    active: Option<Active>,
    link: Option<Link>,
    dir: Option<test_runs::PrivateDir>,
    /// The stop the editor last went to, so later messages of the same stop do not move it again.
    shown_stop: Option<(PathBuf, u32, u64)>,
    stops: u64,
    /// Expressions evaluated or watched, newest first: Evaluate's and Add Watch's earlier rows.
    history: Vec<String>,
    /// The project's breakpoints file, once read; saves go there.
    pub(super) file: Option<PathBuf>,
    /// The debug view shows frames outside the project too.
    /// The debug view lists the threads below the one shown.
    threads_open: bool,
    /// What the Evaluate window held when it closed.
    window_text: String,
    /// Run to Cursor's place (file, 0-based line): sent with the file's breakpoints until the next stop.
    run_to: Option<(PathBuf, usize)>,
    /// Evaluations whose answers the status bar says, oldest first.
    evaluating: std::collections::VecDeque<String>,
    saves: Arc<std::sync::Mutex<u64>>,
    save_seq: u64,
    /// The hover waiting for its value.
    hover: Option<DebugHover>,
    /// What inline values last asked about (tab, version, caret line, debugger revision), so input that changes
    /// none of them asks nothing.
    inline_asked: Option<(TabId, u64, usize, u64)>,
    /// For adapter tests: what was sent while nothing was connected, for [`Session::debug_answer_for_tests`].
    #[cfg(any(test, feature = "test-support"))]
    unsent: Vec<serde_json::Value>,
}

impl Launches {
    /// The name of the configuration last run or debugged.
    pub(super) fn last_name(&self) -> Option<String> {
        self.last.as_ref().map(|(c, _)| c.name.clone())
    }
}

impl Drop for Launches {
    fn drop(&mut self) {
        if let Some(link) = &self.link { link.cancel.store(true, Ordering::Relaxed) }
    }
}

impl State {
    /// The Run tab whose program is debugged, while it is the Run panel's tab in front: the Debug window shows it (its
    /// Output tab) and the Run panel does not show it at the bottom.
    pub fn run_hosted(&self) -> bool {
        let Some((id, generation)) = self.debug.as_ref().and_then(|d| d.program) else { return false };
        self.terminal.view(crate::terminal::Panel::Run).active().is_some_and(|t| t.id() == id && t.generation() == generation)
    }

    /// The Debug window's tabs: Frames only where the window is too narrow for frames beside the variables, Output
    /// only for a program Lenz started (not one it attached to).
    pub fn debug_tabs(&self, two_columns: bool) -> Vec<DebugTab> {
        let output = self.debug.as_ref().is_some_and(|d| d.program.is_some());
        DebugTab::ALL.into_iter().filter(|t| match t { DebugTab::Frames => !two_columns, DebugTab::Output => output, _ => true }).collect()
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
    /// something ran outside the debugger, Debug once something was debugged (or has breakpoints), the agents' panel
    /// with AI Features on.
    pub fn tool_windows(&self) -> Vec<(ToolWindow, bool)> {
        let run = self.terminal.view(crate::terminal::Panel::Run).tabs().next().is_some() && !self.run_hosted();
        let debug = self.debug.is_some() || self.results.as_ref().is_some_and(|r| r.is_debug());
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

    /// The current (or last) debug session.
    pub fn debug(&self) -> Option<&DebugSession> {
        self.debug.as_deref()
    }

    pub fn breakpoints(&self) -> &crate::breakpoints::Breakpoints {
        &self.breakpoints
    }

    pub(crate) fn execution_point(&self) -> Option<(&Path, usize)> {
        let d = self.debug.as_ref()?;
        if *d.debugger.status() != debug_core::Status::Stopped { return None }
        let f = d.debugger.selected_frame()?;
        Some((f.path.as_deref()?, (f.line as usize).checked_sub(1)?))
    }

    /// Whether `tab`'s gutter has the breakpoint column: Ruby files, and any file with a breakpoint or the execution
    /// point. Lenz SQL's host has none.
    /// What the top bar's run widget shows: the chosen configuration's name (none in a project without any).
    pub fn run_selected(&self) -> Option<&str> { self.run_selected.as_deref() }


    pub fn has_debug_column(&self, tab: TabId) -> bool {
        if self.host.is_some() { return false }
        let Some(t) = self.tabs.iter().find(|t| t.id == tab) else { return false };
        if t.untitled() { return false }
        let ruby = t.source.extension().is_some_and(|e| e == "rb" || e == "rake" || e == "ru") || t.source.file_name().is_some_and(|n| n == "Rakefile" || n == "Gemfile");
        ruby || self.breakpoints.has(&t.source) || self.execution_point().is_some_and(|(p, _)| p == t.source)
    }

    /// The marks on lines `rows` of `tab`, by line: its breakpoints, and the execution point over the breakpoint
    /// on its line.
    pub fn debug_marks(&self, tab: TabId, rows: std::ops::Range<usize>) -> Vec<(usize, DebugMark)> {
        let Some(t) = self.tabs.iter().find(|t| t.id == tab) else { return Vec::new() };
        let reported = self.debug.as_ref().map(|d| d.debugger.breakpoints(&t.source));
        let mut marks: Vec<(usize, DebugMark)> = self.breakpoints.in_rows(&t.source, rows.clone()).map(|b| {
            let verified = reported.and_then(|r| r.iter().find(|r| r.spec.line == b.line() as u32 + 1)).and_then(|r| r.verified);
            (b.line(), DebugMark::Breakpoint { verified: if b.enabled { verified } else { None }, conditional: b.condition.is_some() || b.log_message.is_some() || b.hit_condition.is_some(), enabled: b.enabled, muted: self.breakpoints_muted })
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
        let tab = self.debug.as_ref().map_or(DebugTab::Breakpoints, |d| d.tab);
        let root = self.project.as_ref().map(|p| p.root().to_path_buf());
        let shown = |p: &Path| root.as_deref().and_then(|r| p.strip_prefix(r).ok()).unwrap_or(p).to_string_lossy().into_owned();
        match (tab, self.debug.as_ref()) {
            // The program's output is its terminal tab, drawn by each adapter's terminal.
            (DebugTab::Output, Some(_)) => Vec::new(),
            (DebugTab::Breakpoints, _) | (_, None) => {
                let rows: Vec<PaneRow> = self.breakpoints.all().iter().enumerate().map(|(index, b)| {
                    let mut text = match (&b.log_message, &b.condition) {
                        (Some(m), _) => format!("logs “{m}”"),
                        (None, Some(c)) => format!("when {c}"),
                        (None, None) => String::new(),
                    };
                    if let Some(h) = &b.hit_condition { text = format!("{text} hits {h}").trim_start().to_owned() }
                    PaneRow::Breakpoint { index, place: format!("{}:{}", shown(&b.mark.source), b.line() + 1), code: b.mark.anchor.trim().to_owned(), text, enabled: b.enabled }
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
                let var = |r: debug_core::VariableRow, source: VarSource| PaneRow::Variable { depth: r.depth, name: shown_name(r.name), value: r.value.replace('\n', " "), kind: r.kind, fold: r.fold, key: r.key, source };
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
        let Some(d) = self.debug.as_ref() else { return vec![PaneRow::Note("Nothing was debugged yet".into())] };
        let rows: Vec<PaneRow> = d.debugger.inspect_rows(debug_core::Slot::Window).into_iter().map(|r| PaneRow::Variable {
            depth: r.depth, name: r.name.lines().next().unwrap_or_default().to_owned() + if r.name.contains('\n') { " …" } else { "" },
            value: r.value.replace('\n', " "), kind: r.kind, fold: r.fold, key: r.key, source: VarSource::Evaluated,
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
        let d = self.debug.as_ref()?;
        let g = &d.debugger;
        let root = self.project.as_ref().map(|p| p.root());
        let (title, place) = match g.status() {
            debug_core::Status::Starting => ("Starting…".to_owned(), None),
            debug_core::Status::Running => ("Running".to_owned(), None),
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
                let place = g.selected_frame().map(|f| format!("{} · {}", f.name, frame_place(f.path.as_deref(), f.line, root)));
                (why, place)
            }
        };
        Some((title, place.unwrap_or_default()))
    }

    /// Where row `hit` of the debug view's list turns to its dimmed detail (a frame's place), as a byte of its text.
    pub fn debug_hit_detail(&self, hit: usize) -> Option<usize> {
        let r = self.results.as_ref().filter(|r| r.kind == ResultsKind::Debug)?;
        r.debug_details.get(hit).copied().flatten()
    }

    /// Whether results row `hit` of the debug view is a frame outside the project (Rails', a gem's), drawn dimmed.
    pub fn debug_hit_dim(&self, hit: usize) -> bool {
        let Some(r) = self.results.as_ref().filter(|r| r.kind == ResultsKind::Debug) else { return false };
        let Some(DebugRow::Frame(n)) = r.debug_rows.get(hit) else { return false };
        let (Some(d), Some(root)) = (self.debug.as_ref(), self.project.as_ref().map(|p| p.root())) else { return false };
        d.debugger.frames().get(*n).is_some_and(|f| !f.path.as_deref().is_some_and(|p| p.starts_with(root)))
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
        let d = self.debug.as_ref()?;
        let mut seen: Vec<&str> = Vec::new();
        let mut shown: Vec<String> = Vec::new();
        let limit = if watched { INLINE_VALUES_AT_CARET } else { INLINE_VALUES };
        for (_, name) in ruby_names(&text) {
            if shown.len() == limit { break }
            if seen.contains(&name) { continue }
            seen.push(name);
            let value = if name.starts_with(['@', '$']) {
                match d.debugger.peek(name) { debug_core::Peek::Value(v) => v, _ => continue }
            } else {
                match d.debugger.local(name) { Some((v, _)) => v, None => continue }
            };
            let value: String = value.replace('\n', " ").chars().take(INLINE_VALUE_CHARS).collect();
            shown.push(format!("{name} = {value}"));
        }
        (!shown.is_empty()).then(|| shown.join("  "))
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
        let d = self.debug.as_ref()?;
        ruby_names(&text).into_iter()
            .find(|(r, _)| r.start <= column && column <= r.end)
            .filter(|(_, name)| name.starts_with(['@', '$']) || *name == "self" || d.debugger.local(name).is_some())
            .map(|(r, name)| (range.start + r.start..range.start + r.end, name.to_owned()))
    }

    /// What the mark on `line` of `tab` is, for a tooltip or the status line.
    pub fn debug_mark_tooltip(&self, tab: TabId, line: usize) -> Option<String> {
        let (_, mark) = self.debug_marks(tab, line..line + 1).into_iter().next()?;
        let t = self.tabs.iter().find(|t| t.id == tab)?;
        Some(match mark {
            DebugMark::Execution { .. } => {
                let d = self.debug.as_ref()?;
                let stop = d.debugger.stop().map(|s| s.reason.as_str()).unwrap_or("paused");
                format!("Stopped here ({stop}); F9 or Debug › Resume continues")
            }
            DebugMark::Breakpoint { enabled: false, .. } => "Breakpoint (disabled)".into(),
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
                // The debugger's own reason when it gave one (an older gem without hit counts), else the usual one.
                let reason = self.debug.as_ref().and_then(|d| d.debugger.breakpoints(&t.source).iter().find(|r| r.spec.line as usize == line + 1)?.message.clone())
                    .filter(|m| m.starts_with("This debug gem"));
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

impl Session {
    pub(super) fn launch_disabled(&self, id: CommandId) -> Option<&'static str> {
        let project = self.state.project.as_ref().map(|p| p.root());
        let debug = self.state.debug.as_ref().map(|d| d.debugger.status());
        let connected = self.launches.link.as_ref().is_some_and(|l| l.connection.is_some());
        let stopped = connected && debug == Some(&debug_core::Status::Stopped);
        let ruby_file = self.state.active().filter(|t| !t.untitled()).is_some_and(|t| t.source.extension().is_some_and(|e| e == "rb"));
        if !cfg!(any(target_os = "linux", target_os = "macos")) && !matches!(id, CommandId::ToggleBreakpoint | CommandId::ClearBreakpoints | CommandId::EditRunConfigurations | CommandId::OpenRunConfigurationFile | CommandId::ImportRunConfigurations) {
            return Some("Run and Debug are currently supported on Linux and macOS");
        }
        match id {
            CommandId::RunConfiguration | CommandId::DebugConfiguration => project.is_none().then_some("Open a project folder first"),
            CommandId::EditRunConfigurations | CommandId::OpenRunConfigurationFile | CommandId::ImportRunConfigurations => project.is_none().then_some("Open a project folder first"),
            CommandId::RunCurrentFile | CommandId::DebugCurrentFile => match () {
                _ if project.is_none() => Some("Open a project folder first"),
                _ if !ruby_file => Some("The active file is not a saved Ruby file"),
                _ => None,
            },
            CommandId::DebugTestAtCaret => self.test_disabled(CommandId::RunTestAtCaret),
            CommandId::Relaunch => self.launches.last.is_none().then_some("Nothing was run yet"),
            CommandId::ChooseRunConfiguration => project.is_none().then_some("Open a project folder first"),
            CommandId::RunSelectedConfiguration | CommandId::DebugSelectedConfiguration => match () {
                _ if project.is_none() => Some("Open a project folder first"),
                _ if self.state.run_selected.is_none() => Some("No run configuration: Run › Edit Run Configurations adds one"),
                _ => None,
            },
            CommandId::StopLaunch => self.launches.active.is_none().then_some("Nothing is running"),
            CommandId::ToggleBreakpoint => match self.state.active() {
                None => Some("No file is open"),
                Some(t) if t.untitled() => Some(UNTITLED_NO_FILE),
                Some(_) => None,
            },
            CommandId::ClearBreakpoints => self.state.breakpoints.is_empty().then_some("There are no breakpoints"),
            CommandId::Resume | CommandId::StepOver | CommandId::StepInto | CommandId::StepOut | CommandId::RunToCursor => (!stopped).then_some("The program is not stopped in the debugger"),
            CommandId::Pause => (!(connected && debug == Some(&debug_core::Status::Running))).then_some("Nothing is running in the debugger"),
            CommandId::EvaluateExpression | CommandId::AddWatch => (debug.is_none() || debug == Some(&debug_core::Status::Ended)).then_some("No debug session is running"),
            CommandId::ShowDebugger => (self.state.debug.is_none() && self.state.breakpoints.is_empty()).then_some("Nothing was debugged yet and there are no breakpoints"),
            CommandId::StopOnExceptions | CommandId::InlineValues | CommandId::FocusOnBreakpoint | CommandId::MuteBreakpoints => None,
            CommandId::ViewBreakpoints | CommandId::ShowDebugWindow => (self.state.debug.is_none() && self.state.breakpoints.is_empty()).then_some("Nothing was debugged yet and there are no breakpoints"),
            CommandId::ShowRunWindow => self.state.terminal.view(crate::terminal::Panel::Run).active().is_none().then_some("Nothing was run yet"),
            CommandId::SelectThread => match self.state.debug.as_ref().map(|d| &d.debugger) {
                Some(g) if g.selected_thread().is_some() && g.threads().len() > 1 => None,
                Some(g) if g.selected_thread().is_some() => Some("The program has one thread"),
                _ => Some("The program is not stopped in the debugger"),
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
        let d = self.state.debug.as_mut()?;
        if !name.starts_with(['@', '$']) && name != "self" {
            let (value, kind) = d.debugger.local(&name)?;
            let text = debug_value_markdown(&name, kind, Ok(value));
            return Some(self.show_debug_value(tab, at, text, trigger));
        }
        d.debugger.ask_quietly(&name);
        self.flush_debugger();
        self.launches.hover = Some(DebugHover { tab, at, name, trigger });
        Some(self.answer_debug_hover())
    }

    /// The waiting hover's value, once read.
    fn answer_debug_hover(&mut self) -> Effect {
        let Some(d) = self.state.debug.as_ref() else { self.launches.hover = None; return Effect::default() };
        let Some(h) = self.launches.hover.as_ref() else { return Effect::default() };
        let text = match d.debugger.peek(&h.name) {
            debug_core::Peek::Value(v) => debug_value_markdown(&h.name, None, Ok(v)),
            debug_core::Peek::Failed(why) => debug_value_markdown(&h.name, None, Err(why)),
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
        let Some(status) = self.state.debug.as_ref().map(|d| d.debugger.status().clone()) else { return false };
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
        let revision = self.state.debug.as_ref().map_or(0, |d| d.debugger.revision());
        let key = (t.id, snapshot.key().version, caret.unwrap_or(usize::MAX), revision);
        if self.launches.inline_asked == Some(key) { return repaint }
        self.launches.inline_asked = Some(key);
        let mut names: Vec<String> = Vec::new();
        for line in at.saturating_sub(INLINE_LINES)..=at {
            if let Some(text) = snapshot.line_range(line).and_then(|r| snapshot.range(r)) {
                names.extend(ruby_names(&text).into_iter().filter(|(_, n)| n.starts_with(['@', '$'])).map(|(_, n)| n.to_owned()));
            }
        }
        if let Some(text) = caret.and_then(|l| snapshot.line_range(l)).and_then(|r| snapshot.range(r)) {
            names.extend(ruby_names(&text).into_iter().filter(|(_, n)| n.starts_with(['@', '$'])).map(|(_, n)| n.to_owned()));
        }
        let Some(d) = self.state.debug.as_mut() else { return repaint };
        let mut asked = false;
        for n in names { asked |= d.debugger.ask_quietly(&n) }
        if asked { self.flush_debugger() }
        repaint
    }

    pub fn caret_debug_tooltip(&self) -> Option<String> {
        let tab = self.state.active()?;
        self.state.debug_mark_tooltip(tab.id, self.caret_line(tab)?)
    }

    /// The configurations Run… and Debug… list: the project's, then the active Ruby file as a script.
    pub(crate) fn run_configurations(&self) -> Vec<Configuration> {
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()) else { return Vec::new() };
        let (mut list, _) = run_config::all(&root);
        if let Some(t) = self.state.active().filter(|t| !t.untitled() && t.source.extension().is_some_and(|e| e == "rb") && t.source.starts_with(&root)) {
            list.push(run_config::current_file(&root, &t.source));
        }
        list
    }

    pub(super) fn launch_refused(&mut self, why: &str) -> Effect {
        self.state.messages.push(why.to_owned());
        Effect { repaint: true, ..Effect::default() }
    }

    /// Start the configuration named `name` (see [`Self::run_configurations`]), under the debugger when `debug`.
    pub(super) fn launch_named(&mut self, name: &str, debug: bool) -> Effect {
        let found = self.run_configurations().into_iter().find(|c| c.name == name);
        match found {
            Some(c) => self.launch(c, debug),
            None => {
                let root = self.state.project.as_ref().map(|p| p.root().to_path_buf());
                let error = root.and_then(|r| run_config::all(&r).1);
                self.launch_refused(&error.unwrap_or_else(|| format!("There is no configuration named “{name}”")))
            }
        }
    }

    pub(super) fn launch_file(&mut self, debug: bool) -> Effect {
        if let Some(why) = self.launch_disabled(if debug { CommandId::DebugCurrentFile } else { CommandId::RunCurrentFile }) { return self.launch_refused(why) }
        let (Some(root), Some(t)) = (self.state.project.as_ref().map(|p| p.root().to_path_buf()), self.state.active()) else { return Effect::default() };
        let c = run_config::current_file(&root, &t.source);
        self.launch(c, debug)
    }

    /// The project's own configurations (its file's, then those found in a Rails app), without the current file's.
    pub(crate) fn saved_run_configurations(&self) -> Vec<Configuration> {
        self.state.project.as_ref().map_or_else(Vec::new, |p| run_config::all(p.root()).0)
    }

    /// The configurations' names were read: the chosen one stays while it is still there, else the first is chosen.
    pub(super) fn run_names_read(&mut self, names: Vec<String>) -> Effect {
        if !self.state.run_selected.as_ref().is_some_and(|s| names.contains(s)) { self.state.run_selected = names.first().cloned() }
        self.state.run_names = names;
        Effect { repaint: true, ..Effect::default() }
    }

    /// Read the names again, after the dialog or an import wrote the file.
    pub(super) fn reread_run_names(&mut self) {
        let names = self.saved_run_configurations().into_iter().map(|c| c.name).collect();
        let _ = self.run_names_read(names);
    }

    pub(super) fn select_run_configuration(&mut self, name: String) -> Effect {
        if !self.state.run_names.contains(&name) { self.reread_run_names() }
        if !self.state.run_names.contains(&name) { return self.launch_refused(&format!("There is no configuration named “{name}”")) }
        self.state.run_selected = Some(name);
        Effect { repaint: true, ..Effect::default() }
    }

    pub(super) fn launch_selected(&mut self, debug: bool) -> Effect {
        let id = if debug { CommandId::DebugSelectedConfiguration } else { CommandId::RunSelectedConfiguration };
        if let Some(why) = self.launch_disabled(id) { return self.launch_refused(why) }
        let name = self.state.run_selected.clone().unwrap_or_default();
        self.launch_named(&name, debug)
    }

    pub(super) fn relaunch(&mut self) -> Effect {
        match self.launches.last.clone() {
            Some((c, debug)) => self.launch(c, debug),
            None => self.launch_refused("Nothing was run yet"),
        }
    }

    fn socket_path(&mut self, id: u64) -> Result<PathBuf, String> {
        if self.launches.dir.is_none() {
            self.launches.dir = Some(test_runs::PrivateDir::new().map_err(|e| format!("Debug needs a private folder for its socket: {e}"))?);
        }
        let dir = self.launches.dir.as_ref().map(|d| d.0.clone()).unwrap_or_default();
        let path = dir.join(format!("debug-{id}.sock"));
        let _ = std::fs::remove_file(&path);
        Ok(path)
    }

    pub(super) fn launch(&mut self, c: Configuration, debug: bool) -> Effect {
        // What was started becomes the top bar's choice, as RubyMine's run widget follows the last run.
        if self.state.run_names.contains(&c.name) { self.state.run_selected = Some(c.name.clone()); }
        if let Some(why) = self.launch_disabled(if debug { CommandId::DebugConfiguration } else { CommandId::RunConfiguration }) { return self.launch_refused(why) }
        if let Some(a) = &self.launches.active {
            return self.launch_refused(&format!("{} is still running; stop it first", a.label));
        }
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()) else { return self.launch_refused("Open a project folder first") };
        let ruby = semantics::provider::ruby_provider_env(self.state.semantics.settings());
        let mut plan = match run_config::plan(&c, &root, &ruby) {
            Ok(p) => p,
            Err(why) => return self.launch_refused(&why),
        };
        self.launches.next += 1;
        let id = self.launches.next;
        let socket = if debug {
            let socket = match self.socket_path(id) { Ok(s) => s, Err(why) => return self.launch_refused(&why) };
            plan = match run_config::debug(plan, &root, &socket) { Ok(p) => p, Err(why) => return self.launch_refused(&why) };
            Some(socket)
        } else { None };
        let label = plan.label.clone();
        let program = crate::terminal::Program { program: plan.program, args: plan.args, env: plan.env, cwd: plan.cwd, label: label.clone() };
        // The program shows in the terminal panel; the keys stay where they were, as for test runs.
        let editing = !self.state.terminal.focused();
        let (terminal, mut effect) = match self.run_in_terminal(program, REUSE, crate::terminal::Panel::Run) {
            Ok(started) => started,
            Err(why) => return self.launch_refused(&why),
        };
        if editing { self.terminal_command(crate::terminal::Command::Focus(false)); }
        let generation = self.state.terminal.tabs.iter().find(|t| t.id == terminal).map_or(0, |t| t.generation());
        self.launches.active = Some(Active { id, terminal: Some(terminal), generation, label: label.clone(), tests: false });
        let verb = if debug { "Debugging" } else { "Running" };
        self.state.messages.push(match &plan.ruby {
            Some(ruby) => format!("{verb} {} (Ruby from providers.ruby-lsp: {})", c.name, ruby.display()),
            None => format!("{verb} {}", c.name),
        });
        self.launches.last = Some((c, debug));
        if let Some(socket) = socket { self.start_debugger(id, label, socket) }
        effect.repaint = true;
        effect
    }

    /// Start a debug session for the program just started with `socket`: the debugger state, its breakpoints, the
    /// debug view, and the connection off the UI thread.
    fn start_debugger(&mut self, id: u64, label: String, socket: PathBuf) {
        self.start_debugger_with(Debugger::new(), id, label, socket)
    }

    fn start_debugger_with(&mut self, mut debugger: Debugger, id: u64, label: String, socket: PathBuf) {
        for source in self.state.breakpoints.sources() {
            debugger.set_breakpoints(&source, self.state.breakpoints.specs(&source));
        }
        if self.state.settings.debug_exceptions { debugger.set_exception_filters(vec!["any".into()]) }
        debugger.set_muted(self.state.breakpoints_muted);
        debugger.note(&format!("Waiting for the debugger of {label}…"));
        let program = self.launches.active.as_ref().filter(|a| a.id == id).and_then(|a| Some((a.terminal?, a.generation)));
        self.state.debug = Some(Box::new(DebugSession { label, id, debugger, tab: DebugTab::default(), evaluate: String::new(), pane_at: None, program }));
        self.launches.shown_stop = None;
        let cancel = Arc::new(AtomicBool::new(false));
        self.launches.link = Some(Link { id, connection: None, cancel: cancel.clone() });
        let tx = self.tx.clone();
        let spawned = std::thread::Builder::new().name("debug-connect".into()).spawn(move || {
            let deliver = { let tx = tx.clone(); move |m: Incoming| { let _ = tx.send_blocking(Completion::Debug { id, message: m }); } };
            let result = Connection::connect(&socket, CONNECT_TIMEOUT, &cancel, deliver).map(Arc::new).map_err(|e| e.to_string());
            let _ = tx.send_blocking(Completion::DebugConnected { id, result });
        });
        if let Err(e) = spawned {
            self.debug_ended_with(&format!("The debugger could not start: {e}"));
        }
        self.show_debug_view();
    }

    /// Attach to Debugger: a debug session for the program serving the debug gem on `socket`, which keeps running.
    pub(super) fn attach_debugger(&mut self, socket: PathBuf) -> Effect {
        if let Some(why) = self.launch_disabled(CommandId::AttachToDebugger) { return self.launch_refused(why) }
        if let Some(a) = &self.launches.active {
            return self.launch_refused(&format!("{} is still running; stop it first", a.label));
        }
        let pid = socket.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("rdbg-")).unwrap_or("?").to_owned();
        let label = format!("Ruby {pid}");
        self.launches.next += 1;
        let id = self.launches.next;
        self.launches.active = Some(Active { id, terminal: None, generation: 0, label: label.clone(), tests: false });
        self.state.messages.push(format!("Attaching to {label}"));
        self.start_debugger_with(Debugger::attach(), id, label, socket);
        Effect { repaint: true, ..Effect::default() }
    }

    /// Debug Test at Caret: the test runner's own command under the debug gem.
    pub(super) fn debug_tests(&mut self, scope: RunScope) -> Effect {
        if let Some(a) = &self.launches.active {
            return self.launch_refused(&format!("{} is still running; stop it first", a.label));
        }
        self.test_runs.debug_next = true;
        let effect = self.run_tests(scope);
        self.test_runs.debug_next = false;
        effect
    }

    /// For the test runner: put `plan` under the debug gem and start its debug session once the run started.
    pub(super) fn debug_test_plan(&mut self, plan: crate::test_run::Plan, root: &Path) -> Result<(crate::test_run::Plan, u64, PathBuf), String> {
        self.launches.next += 1;
        let id = self.launches.next;
        let socket = self.socket_path(id)?;
        let plan = run_config::debug(plan, root, &socket)?;
        Ok((plan, id, socket))
    }

    pub(super) fn debug_test_started(&mut self, id: u64, terminal: crate::terminal::Id, generation: u64, label: String, socket: PathBuf) {
        self.launches.active = Some(Active { id, terminal: Some(terminal), generation, label: label.clone(), tests: true });
        self.start_debugger(id, label, socket);
    }

    /// Stop what Run or Debug started: a debugged program is told to end through the debugger (no question
    /// asked); anything else is stopped as its terminal tab's Stop does (which asks).
    pub(super) fn stop_launch(&mut self) -> Effect {
        let Some(a) = &self.launches.active else { return self.launch_refused("Nothing is running") };
        let terminal = a.terminal;
        let connected = self.launches.link.as_ref().and_then(|l| l.connection.clone());
        let running = self.state.debug.as_ref().is_some_and(|d| *d.debugger.status() != debug_core::Status::Ended);
        if let (Some(_), true) = (connected, running) {
            // A program Lenz attached to goes on: Stop detaches from it.
            if let Some(d) = self.state.debug.as_mut() {
                let attached = d.debugger.attached();
                d.debugger.disconnect(!attached);
                d.debugger.note(if attached { "Detaching…" } else { "Stopping the program…" });
            }
            self.flush_debugger();
            return Effect { repaint: true, ..Effect::default() };
        }
        if let Some(link) = &self.launches.link { link.cancel.store(true, Ordering::Relaxed) }
        let Some(terminal) = terminal else {
            self.launches.active = None;
            return Effect { repaint: true, ..Effect::default() };
        };
        self.terminal_command(crate::terminal::Command::Activate(terminal));
        self.terminal_command(crate::terminal::Command::Stop)
    }

    /// Send what the debugger asked for.
    fn flush_debugger(&mut self) {
        let Some(d) = self.state.debug.as_mut() else { return };
        let out = d.debugger.take_outbox();
        let Some(c) = self.launches.link.as_ref().filter(|l| l.id == d.id).and_then(|l| l.connection.clone()) else {
            #[cfg(any(test, feature = "test-support"))]
            self.launches.unsent.extend(out);
            return;
        };
        for m in out {
            if c.send(&m).is_err() { break }
        }
    }

    fn debug_ended_with(&mut self, why: &str) {
        if let Some(d) = self.state.debug.as_mut() {
            d.debugger.note(why);
            d.debugger.closed();
        }
        self.state.messages.push(why.to_owned());
    }

    pub(super) fn debug_connected(&mut self, id: u64, result: Result<Arc<Connection>, String>) -> Effect {
        let current = self.launches.link.as_ref().is_some_and(|l| l.id == id) && self.state.debug.as_ref().is_some_and(|d| d.id == id);
        if !current { return Effect::default() }
        match result {
            Ok(c) => {
                if let Some(l) = self.launches.link.as_mut() { l.connection = Some(c) }
                if let Some(d) = self.state.debug.as_mut() { d.debugger.note("Connected") }
                self.flush_debugger();
            }
            Err(e) => {
                let ended = self.launches.active.as_ref().is_none_or(|a| a.id != id);
                if !ended { self.debug_ended_with(&format!("The debugger did not connect: {e}")) }
            }
        }
        self.refresh_debug_view();
        Effect { repaint: true, ..Effect::default() }
    }

    pub(super) fn debug_message(&mut self, id: u64, message: Incoming) -> Effect {
        let Some(d) = self.state.debug.as_mut().filter(|d| d.id == id) else { return Effect::default() };
        let before = d.debugger.revision();
        let said = d.debugger.console_count();
        match message {
            Incoming::Message(m) => d.debugger.handle(&m),
            Incoming::Closed { .. } => d.debugger.closed(),
        }
        let changed = d.debugger.revision() != before;
        // Run to Cursor's breakpoint lasts until the program stops again (there or elsewhere) or ends.
        if matches!(d.debugger.status(), debug_core::Status::Stopped | debug_core::Status::Ended) && let Some((source, _)) = self.launches.run_to.take()
            && *d.debugger.status() == debug_core::Status::Stopped {
            d.debugger.set_breakpoints(&source, self.state.breakpoints.specs(&source));
            d.debugger.set_pass(None);
        }
        // An evaluation's answer is said in the status bar too: the console may be out of view.
        let new = (d.debugger.console_count() - said).min(d.debugger.console().len() as u64) as usize;
        let answers: Vec<debug_core::ConsoleLine> = d.debugger.console().rev().take(new).rev()
            .filter(|l| matches!(l.kind, debug_core::ConsoleKind::Result | debug_core::ConsoleKind::Error)).cloned().collect();
        for a in answers {
            let Some(expression) = self.launches.evaluating.pop_front() else { break };
            let first = a.text.lines().next().unwrap_or_default();
            let shown: String = first.chars().take(200).collect();
            self.state.messages.push(match a.kind {
                debug_core::ConsoleKind::Error => format!("{expression}: {shown}"),
                _ => format!("{expression} = {shown}"),
            });
        }
        self.flush_debugger();
        // A program Lenz attached to has no terminal tab to say it ended: the session's end ends the attachment.
        if self.state.debug.as_ref().is_some_and(|d| d.id == id && *d.debugger.status() == debug_core::Status::Ended)
            && let Some(a) = self.launches.active.take_if(|a| a.id == id && a.terminal.is_none()) {
            self.state.messages.push(format!("Detached from {}", a.label));
        }
        if !changed { return Effect::default() }
        self.follow_stop();
        self.refresh_debug_view();
        Effect { repaint: true, ..Effect::default() }
    }

    /// After a stop, once its top frame is known: open its file at its line, and bring the debug view back.
    fn follow_stop(&mut self) {
        let Some(d) = self.state.debug.as_ref() else { return };
        if *d.debugger.status() != debug_core::Status::Stopped { self.launches.shown_stop = None; return }
        let Some(f) = d.debugger.selected_frame().cloned() else { return };
        let Some(path) = f.path.clone() else { return };
        let key = (path.clone(), f.line, self.launches.stops);
        if self.launches.shown_stop.as_ref().is_some_and(|(p, l, _)| *p == key.0 && *l == key.1) { return }
        let first = self.launches.shown_stop.is_none();
        self.launches.shown_stop = Some(key);
        if first {
            self.launches.stops += 1;
            // While another application has the screen (a browser the request came from), Lenz comes forward.
            if self.state.settings.focus_on_breakpoint { self.state.debug_attention += 1; }
            self.show_debug_view();
            // As in other debuggers, a stop brings the keys to the stopped line, out of a focused terminal.
            if self.state.terminal.focused() { self.terminal_command(crate::terminal::Command::Focus(false)); }
        }
        if path.is_file() {
            let _ = self.command(Command::OpenAt { path, at: lenz_content::goto::LineColumn { line: f.line.max(1), column: None } });
        }
    }

    /// The program of the active run changed in its terminal tab: when it ended, the run is over.
    pub(super) fn launch_wake(&mut self, terminal: crate::terminal::Id) -> Effect {
        let Some(a) = self.launches.active.as_ref().filter(|a| a.terminal == Some(terminal)) else { return Effect::default() };
        let tab = self.state.terminal.tabs.iter().find(|t| t.id == terminal);
        let over = match tab {
            None => true,
            Some(t) if t.generation() != a.generation => true,
            Some(t) => t.exit().is_some() || (!t.running() && !t.starting() && t.error().is_some()),
        };
        if !over { return Effect::default() }
        let exit = tab.and_then(|t| t.exit());
        let Some(a) = self.launches.active.take() else { return Effect::default() };
        if let Some(link) = self.launches.link.as_ref().filter(|l| l.id == a.id) { link.cancel.store(true, Ordering::Relaxed) }
        if let Some(d) = self.state.debug.as_mut().filter(|d| d.id == a.id) {
            if *d.debugger.status() != debug_core::Status::Ended {
                d.debugger.closed();
            }
            d.debugger.note(&match exit { Some(e) => format!("{} ended: {e}", a.label), None => format!("{} ended", a.label) });
        }
        if !a.tests {
            self.state.messages.push(match exit { Some(e) => format!("{} ended: {e}", a.label), None => format!("{} ended", a.label) });
        }
        self.refresh_debug_view();
        Effect { repaint: true, ..Effect::default() }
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
            ToolWindow::Run => match self.state.terminal.view(Panel::Run).active().map(|t| t.id()) {
                Some(id) => self.terminal_command(T::Activate(id)),
                None => self.launch_refused("Nothing was run yet"),
            },
        }
    }

    /// Mute Breakpoints: the debugger (this one and the next) skips every breakpoint and exception stop, so the program
    /// runs on; the breakpoints stay, shown dimmed, and come back when unmuted.
    pub(super) fn set_breakpoints_muted(&mut self, on: bool) -> Effect {
        self.state.breakpoints_muted = on;
        if let Some(d) = self.state.debug.as_mut() { d.debugger.set_muted(on) }
        self.flush_debugger();
        self.state.messages.push(if on { "Breakpoints muted: the program runs past them (Debug › Mute Breakpoints turns them back on)" } else { "Breakpoints on again" }.to_owned());
        Effect { repaint: true, ..Effect::default() }
    }

    /// The rows the variable commands act on, and the selected one: the Evaluate window's while it is open, else the
    /// debug view's.
    fn debug_rows_and_selection(&self) -> Option<(Vec<PaneRow>, usize)> {
        match self.state.evaluate_window() {
            Some(w) => Some((self.state.evaluate_rows(), w.at?)),
            None => Some((self.state.debug_pane(), self.state.debug.as_ref()?.pane_at?)),
        }
    }

    /// The selected variable's name and, when it has one, the Ruby expression that reads it (for Add to Watches and
    /// Evaluate Variable…).
    pub(crate) fn selected_debug_variable(&self) -> Option<(String, Option<String>)> {
        let (rows, at) = self.debug_rows_and_selection()?;
        let PaneRow::Variable { name, value, kind, .. } = rows.get(at)? else { return None };
        if value.is_empty() && kind.is_none() { return None }
        Some((name.clone(), row_expression(&rows, at)))
    }

    /// The value of the variable (or answer) selected in the Evaluate window while it is open, else in the debug view:
    /// all of it, as the rows cut it to their width.
    pub(crate) fn selected_debug_value(&self) -> Option<String> {
        let rows_and_at = match self.state.evaluate_window() {
            Some(w) => (self.state.evaluate_rows(), w.at),
            None => (self.state.debug_pane(), self.state.debug.as_ref()?.pane_at),
        };
        match rows_and_at.0.get(rows_and_at.1?)? {
            PaneRow::Variable { value, kind, .. } if !(value.is_empty() && kind.is_none()) => Some(value.clone()),
            _ => None,
        }
    }

    /// The watch selected in the debug view.
    pub(crate) fn selected_watch(&self) -> Option<usize> {
        let d = self.state.debug.as_ref()?;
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
        if c == DebugCommand::ViewBreakpoints {
            let shown = self.show_debug_view();
            if let Some(d) = self.state.debug.as_mut() { d.tab = DebugTab::Breakpoints; d.pane_at = None }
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
                if let Some(d) = self.state.debug.as_mut() { d.tab = *tab; d.pane_at = None }
                return repaint;
            }
            DebugCommand::SetEvaluate(text) => {
                if let Some(d) = self.state.debug.as_mut() { d.evaluate = text.clone() }
                return repaint;
            }
            DebugCommand::ToggleThreads => {
                self.launches.threads_open = !self.launches.threads_open;
                self.refresh_debug_view();
                return repaint;
            }
            DebugCommand::PaneSelect(i) => {
                let n = self.state.debug_pane().len();
                if let Some(d) = self.state.debug.as_mut() { d.pane_at = (*i < n).then_some(*i) }
                return repaint;
            }
            DebugCommand::PaneActivate(i) => {
                let row = self.state.debug_pane().get(*i).cloned();
                if let Some(d) = self.state.debug.as_mut() { d.pane_at = Some(*i) }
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
                if self.state.debug.is_none() { return self.launch_refused("Nothing was debugged yet") }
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
                if self.state.debug.is_none() { return self.launch_refused("Nothing was debugged yet") }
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
                let Some(d) = self.state.debug.as_mut() else { return self.launch_refused("Nothing was debugged yet") };
                d.debugger.inspect(debug_core::Slot::Window, &text);
                if let Some(w) = self.state.evaluate_window.as_mut() { w.at = None }
                self.flush_debugger();
                return repaint;
            }
            DebugCommand::EvaluateLine | DebugCommand::WatchLine => {
                let text = self.state.debug.as_ref().map(|d| d.evaluate.trim().to_owned()).unwrap_or_default();
                if text.is_empty() { return repaint }
                self.launches.history.retain(|h| *h != text);
                self.launches.history.insert(0, text.clone());
                self.launches.history.truncate(crate::navigation::LIMIT);
                let Some(d) = self.state.debug.as_mut() else { return self.launch_refused("Nothing was debugged yet") };
                if c == DebugCommand::WatchLine { d.debugger.add_watch(&text); d.evaluate.clear(); } else { d.debugger.inspect(debug_core::Slot::Line, &text); }
                d.tab = DebugTab::Variables;
                self.flush_debugger();
                self.refresh_debug_view();
                return repaint;
            }
            _ => {}
        }
        let Some(d) = self.state.debug.as_mut() else { return self.launch_refused("Nothing was debugged yet") };
        let done = match c {
            DebugCommand::Resume => d.debugger.resume(),
            DebugCommand::Pause => d.debugger.pause(),
            DebugCommand::Step(s) => d.debugger.step(s),
            DebugCommand::Evaluate(e) => {
                d.debugger.evaluate(&e);
                if !e.trim().is_empty() { self.launches.evaluating.push_back(e.trim().to_owned()) }
                true
            }
            DebugCommand::AddWatch(e) => { d.debugger.add_watch(&e); true }
            DebugCommand::RemoveWatch(i) => { d.debugger.remove_watch(i); true }
            DebugCommand::SelectFrame(i) => {
                let moved = d.debugger.select_frame(i);
                if let Some(f) = d.debugger.frames().get(i).cloned() && let Some(path) = f.path.filter(|p| p.is_file()) {
                    self.flush_debugger();
                    let _ = self.command(Command::OpenAt { path, at: lenz_content::goto::LineColumn { line: f.line.max(1), column: None } });
                    self.refresh_debug_view();
                    return Effect { repaint: true, ..Effect::default() };
                }
                moved
            }
            DebugCommand::Toggle(key) => { d.debugger.toggle(&key); true }
            DebugCommand::MoreFrames => { d.debugger.load_more_frames(); true }
            DebugCommand::SelectThread(id) => d.debugger.select_thread(id),
            DebugCommand::RunToCursor => {
                let Some((source, line)) = self.caret_place() else { return self.launch_refused("No file is open") };
                let mut specs = self.state.breakpoints.specs(&source);
                if !specs.iter().any(|s| s.line as usize == line + 1) { specs.push(debug_core::Spec { line: line as u32 + 1, ..Default::default() }) }
                let Some(d) = self.state.debug.as_mut() else { return Effect::default() };
                d.debugger.set_breakpoints(&source, specs);
                // Muted breakpoints are skipped; Run to Cursor's line still stops.
                d.debugger.set_pass(Some((source.clone(), line as u32 + 1)));
                let resumed = d.debugger.resume();
                if resumed { self.launches.run_to = Some((source, line)) }
                resumed
            }
            DebugCommand::Show | DebugCommand::ViewBreakpoints | DebugCommand::EvaluateIn(_) => true,
            DebugCommand::Tab(_) | DebugCommand::SetEvaluate(_) | DebugCommand::EvaluateLine | DebugCommand::WatchLine | DebugCommand::PaneSelect(_) | DebugCommand::PaneActivate(_) | DebugCommand::ToggleThreads
            | DebugCommand::OpenEvaluate | DebugCommand::SetWindowText(_) | DebugCommand::EvaluateWindow | DebugCommand::CloseEvaluate | DebugCommand::WindowSelect(_) | DebugCommand::WindowActivate(_) => true,
        };
        if !done { return self.launch_refused("The program is not stopped in the debugger") }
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
        if let Some(d) = self.state.debug.as_mut().filter(|d| *d.debugger.status() != debug_core::Status::Ended) {
            for s in &sources { d.debugger.set_breakpoints(s, self.state.breakpoints.specs(s)) }
        }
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
        if let Some(why) = self.launch_disabled(CommandId::ToggleBreakpoint) { return self.launch_refused(why) }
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

    /// `sources`' breakpoints changed (toggled, or moved by an edit): a running debugger gets them at once.
    pub(super) fn breakpoints_changed(&mut self, sources: &[PathBuf]) {
        let Some(d) = self.state.debug.as_mut() else { return };
        if *d.debugger.status() == debug_core::Status::Ended { return }
        for s in sources { d.debugger.set_breakpoints(s, self.state.breakpoints.specs(s)) }
        self.flush_debugger();
        self.refresh_debug_view();
    }

    pub(super) fn set_stop_on_exceptions(&mut self, on: bool) -> Effect {
        self.state.settings.debug_exceptions = on;
        self.save_settings();
        if let Some(d) = self.state.debug.as_mut() { d.debugger.set_exception_filters(if on { vec!["any".into()] } else { Vec::new() }) }
        self.flush_debugger();
        Effect { repaint: true, ..Effect::default() }
    }

    /// Open the project's run configuration file, creating it with the detected configurations as examples.
    pub(super) fn edit_run_configurations(&mut self) -> Effect {
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()) else { return self.launch_refused("Open a project folder first") };
        let path = root.join(run_config::FILE);
        if !path.exists() {
            let text = run_config::template(&run_config::detect(&root));
            let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| {
                std::fs::OpenOptions::new().write(true).create_new(true).open(&path).and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()))
            });
            if let Err(e) = written { return self.launch_refused(&format!("Could not create {}: {e}", run_config::FILE)) }
        }
        self.command(Command::Open(path))
    }

    /// Show the debug view in the results panel (the list it replaces goes to the panel's history).
    pub(super) fn show_debug_view(&mut self) -> Effect {
        if self.state.debug.is_none() && self.state.breakpoints.is_empty() { return self.launch_refused("Nothing was debugged yet and there are no breakpoints") }
        // The Debug window takes the bottom: the Terminal panel gives way, and the Run tab of the program it debugs
        // shows inside it (on its Output tab).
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
        let debug = self.state.debug.as_deref();
        let breakpoints = &self.state.breakpoints;
        let threads_open = self.launches.threads_open;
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
                    let name = g.threads().iter().find(|t| t.id == id).map_or_else(|| id.to_string(), |t| t.name.clone());
                    let n = g.threads().len();
                    let detail = match (n > 1, threads_open) {
                        (false, _) => String::new(),
                        (true, false) => format!("   ▸ {n} threads: choose another"),
                        (true, true) => format!("   ▾ {n} threads"),
                    };
                    let at = push_detail(format!("Thread {name}"), detail, 0, DebugRow::ThreadChooser, &mut push);
                    split.push((count.get() - 1, at));
                    if threads_open && n > 1 {
                        let stopped = g.stop().map(|s| s.thread);
                        for t in g.threads().iter().filter(|t| t.id != id) {
                            let detail = if Some(t.id) == stopped { "   stopped here".to_owned() } else { String::new() };
                            let at = push_detail(format!("    {}", t.name), detail, 0, DebugRow::Thread(t.id), &mut push);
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
                    let place = frame_place(f.path.as_deref(), f.line, root.as_deref());
                    let at = push_detail(format!("{marker} {}", f.name), format!("   {place}"), (f.line as usize).saturating_sub(1), DebugRow::Frame(i), &mut push);
                    split.push((count.get() - 1, at));
                }
                if g.more_frames() > 0 { push(format!("  … {} more frames (Enter loads them)", g.more_frames()), Arc::from(""), 0, DebugRow::MoreFrames) }
                if g.frames().is_empty() && g.selected_thread().is_none() {
                    let why = match g.status() { debug_core::Status::Stopped => "Reading the stack…", debug_core::Status::Ended => "The program ended", _ => "Running: frames show at a breakpoint or Pause" };
                    push(why.into(), Arc::from(""), 0, DebugRow::Heading);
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
        if let Some(d) = self.state.debug.as_mut() { d.pane_at = d.pane_at.filter(|&i| i < n) }
    }

    /// A row of the debug view was selected (`open`: activated): a frame shows its variables (and opens its line),
    /// a variable opens or closes, the last frames row loads the rest.
    pub(super) fn debug_row(&mut self, i: usize, open: bool) -> Effect {
        let Some(row) = self.state.results.as_ref().filter(|r| r.kind == ResultsKind::Debug).and_then(|r| r.debug_rows.get(i).cloned()) else { return Effect::default() };
        if let Some(r) = self.state.results.as_mut() { r.selected = Some(i) }
        match (row, open) {
            (DebugRow::Frame(n), _) => self.debug_command(DebugCommand::SelectFrame(n)),
            (DebugRow::MoreFrames, true) => self.debug_command(DebugCommand::MoreFrames),
            (DebugRow::Thread(id), true) => { self.launches.threads_open = false; self.debug_command(DebugCommand::SelectThread(id)) }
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
            if existing.iter().any(|e| e.name == c.name) { skipped.push((c.name, format!("already in {}", run_config::FILE))) } else { added.push(c) }
        }
        if !added.is_empty() && let Err(e) = run_config::add(&root, &added) { return self.launch_refused(&e) }
        self.reread_run_names();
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

/// Where a frame is, short: a project file's name and line (`posts_controller.rb:10`), a gem's name before its file
/// (`actionpack · rendering.rb:199`), Ruby's own `ruby · kernel_require.rb:33`.
pub(crate) fn frame_place(path: Option<&Path>, line: u32, root: Option<&Path>) -> String {
    let Some(p) = path else { return String::new() };
    let file = p.file_name().map_or_else(|| p.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
    let text = p.to_string_lossy();
    let library = if root.is_some_and(|r| p.starts_with(r)) {
        None
    } else if let Some((_, rest)) = text.rsplit_once("/gems/") {
        let dir = rest.split('/').next().unwrap_or_default();
        // `actionpack-8.1.4.1` → `actionpack`.
        Some(match dir.rsplit_once('-') { Some((name, version)) if version.starts_with(|c: char| c.is_ascii_digit()) => name.to_owned(), _ => dir.to_owned() })
    } else if text.contains("/lib/ruby/") || text.starts_with("<internal:") {
        Some("ruby".to_owned())
    } else {
        None
    };
    match library {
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
        if let Some(d) = self.state.debug.as_mut() { d.program = Some((id, generation)) }
        self.show_debug_view();
        effect
    }

    /// For adapter tests: answer what the debugger asked since [`Session::debug_stop_for_tests`], each by `answer`
    /// (its command and arguments → the response's body), until it asks nothing more.
    pub fn debug_answer_for_tests(&mut self, answer: impl Fn(&str, &serde_json::Value) -> serde_json::Value) -> Effect {
        for _ in 0..16 {
            self.flush_debugger();
            let asked = std::mem::take(&mut self.launches.unsent);
            if asked.is_empty() { break }
            for (n, r) in asked.iter().enumerate() {
                let body = answer(r["command"].as_str().unwrap_or_default(), &r["arguments"]);
                let message = serde_json::json!({"seq": 5000 + n, "type": "response", "request_seq": r["seq"], "command": r["command"], "success": true, "body": body});
                if let Some(d) = self.state.debug.as_mut() { d.debugger.handle(&message); }
            }
        }
        self.flush_debugger();
        self.launches.unsent.clear();
        Effect { repaint: true, ..Effect::default() }
    }

    /// For adapter tests: a debug session stopped at `line` (1-based) of `path`, its frame `<main>` with the local
    /// `a = 1`, as if Ruby's debug gem had answered; nothing runs and nothing is connected. Its file opens at the line
    /// and the debug view shows, as after a real stop.
    pub fn debug_stop_for_tests(&mut self, path: &Path, line: u32) -> Effect {
        use serde_json::{Value, json};
        let mut d = Debugger::new();
        for source in self.state.breakpoints.sources() { d.set_breakpoints(&source, self.state.breakpoints.specs(&source)) }
        d.set_muted(self.state.breakpoints_muted);
        let mut seq = 1000;
        let mut answer = |d: &mut Debugger, r: &Value| {
            seq += 1;
            let body = match r["command"].as_str().unwrap_or_default() {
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
        d.handle(&json!({"seq": 2, "type": "event", "event": "stopped", "body": {"reason": "breakpoint", "threadId": 1, "allThreadsStopped": true}}));
        drain(&mut d);
        self.launches.next += 1;
        self.state.debug = Some(Box::new(DebugSession { label: "Debug Test".into(), id: self.launches.next, debugger: d, tab: DebugTab::default(), evaluate: String::new(), pane_at: None, program: None }));
        self.launches.shown_stop = None;
        self.follow_stop();
        self.show_debug_view();
        Effect { repaint: true, ..Effect::default() }
    }
}
