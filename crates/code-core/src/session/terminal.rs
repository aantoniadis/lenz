//! Terminal state transitions use the same command boundary as editor operations.
use super::*;
use crate::{
    actions::{CatalogAction, InterfaceAction},
    terminal::{self, Command as T, Id, Panel, Side},
};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Terminals {
    processes: HashMap<Id, terminal::Process>,
    starting: HashMap<Id, (u64, Arc<std::sync::atomic::AtomicBool>)>,
    stopping: HashMap<(Id, u64), terminal::Process>,
    next: u64,
    generation: u64,
    prompt_seq: u64,
    decision: Option<Decision>,
    close_approved: Option<u64>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Decision {
    Close(Id, u64),
    Stop(Id, u64),
    View(u64),
}
impl Drop for Terminals {
    fn drop(&mut self) {
        for (_, cancel) in self.starting.values() {
            cancel.store(true, Ordering::Release);
        }
    }
}
impl Terminals {
    /// The tab in which process `pid` runs.
    #[cfg(all(feature = "ai", unix))]
    pub(super) fn holding(&self, pid: u32) -> Option<Id> {
        self.processes.iter().find(|(_, process)| process.holds(pid)).map(|(id, _)| *id)
    }
}
impl State {
    pub fn terminal(&self) -> &terminal::State {
        &self.terminal
    }
}
impl Session {
    /// Open terminals redraw with a new theme's colours (a failed send only leaves one on the old ones).
    pub(crate) fn recolor_terminals(&self, colors: terminal::Colors) {
        for process in self.terminals.processes.values() {
            let _ = process.send(terminal::Command::Colors(colors));
        }
    }
    pub(crate) fn terminal_disabled(&self, id: CommandId) -> Option<&'static str> {
        self.terminal_disabled_in(self.state.terminal.current(), id)
    }
    /// Why a button in `panel`'s heading is off: it is about that panel's tab, which need not be the one with the keys.
    pub fn panel_disabled(&self, panel: Panel, id: CommandId) -> Option<&'static str> {
        match id {
            CommandId::CloseTerminal | CommandId::StopTerminal | CommandId::NextTerminal | CommandId::PreviousTerminal => self.terminal_disabled_in(panel, id),
            _ if panel == Panel::Run => self.disabled_on(id, &On::Tab),
            _ => self.disabled(id),
        }
    }
    fn terminal_disabled_in(&self, panel: Panel, id: CommandId) -> Option<&'static str> {
        let view = self.state.terminal.view(panel);
        let tab = view.active();
        match id {
            CommandId::SendSelectionToTerminal | CommandId::PasteTerminalPath if panel == Panel::Run && self.state.test_view_shown() => Some("Open the test run's Output first"),
            CommandId::WidenAgentPanel | CommandId::NarrowAgentPanel => match self.state.agent_dock() {
                Some(_) => None,
                None if !self.state.terminal.view(Panel::Agents).shown() => Some("The agent panel is hidden"),
                None if self.state.settings.layout.agent_side == Side::Bottom => Some("The agent panel is at the bottom"),
                None => Some("The window is too narrow for a panel at its side"),
            },
            CommandId::ShowTerminal | CommandId::NewTerminal | CommandId::FocusTerminal | CommandId::ShowAgentPanel | CommandId::MoveAgentPanel
            | CommandId::AgentPanelLeft | CommandId::AgentPanelRight | CommandId::AgentPanelBottom | CommandId::FocusAgent => {
                (!cfg!(any(target_os = "linux", target_os = "macos")))
                    .then_some("Integrated terminals are currently supported on Linux and macOS")
            }
            CommandId::FocusEditor => None,
            CommandId::SendSelectionToTerminal => {
                if !tab.is_some_and(|t| t.running()) {
                    return Some("Start a terminal first");
                }
                match self
                    .state
                    .active
                    .and_then(|id| self.state.view(id))
                    .and_then(|v| v.selected_range())
                {
                    Some(range) if range.len() > terminal::MAX_PASTE => {
                        Some("Selection exceeds the 1 MiB terminal paste limit")
                    }
                    Some(range) if !range.is_empty() => None,
                    _ => Some("Select source text to paste into the terminal"),
                }
            }
            CommandId::PasteTerminalPath => {
                (!tab.is_some_and(|t| t.running())).then_some("Start a terminal first")
            }
            CommandId::CloseTerminal | CommandId::CopyTerminalSelection | CommandId::RenameTerminal => {
                tab.is_none().then_some("No terminal is open")
            }
            CommandId::FindTerminal => match tab {
                None => Some("No terminal is open"),
                Some(tab) if tab.starting || self.terminals.processes.get(&tab.id).is_some_and(|p| !p.finished()) => None,
                Some(_) => Some("This terminal's history is unavailable after Stop or a worker failure; restart it first"),
            },
            CommandId::StopTerminal => (!tab.is_some_and(|t| t.running() || t.starting()))
                .then_some("The terminal is not running"),
            CommandId::RestartTerminal if tab.is_some_and(|t| self.terminal_awaiting(t.id)) => {
                Some("Waiting for terminal cleanup to finish")
            }
            CommandId::RestartTerminal => match tab {
                None => Some("No terminal is open"),
                Some(t) if t.running() || t.starting() => {
                    Some("Stop the terminal before restarting it")
                }
                Some(_) => None,
            },
            CommandId::NextTerminal | CommandId::PreviousTerminal => {
                (view.tabs().count() < 2).then_some(match panel { Panel::Shells => "Open another terminal tab first", Panel::Agents => "Start another agent first", Panel::Run => "Run another configuration first" })
            }
            _ => None,
        }
    }

    pub(crate) fn terminal_action(&self, id: CommandId) -> CatalogAction {
        // Hidden only where the user was last: in a narrow window the other panel may lie over this one.
        let toggle = |panel| if self.state.terminal.view(panel).shown() && self.state.terminal.panel() == panel { T::Hide(panel) } else { T::Show(panel) };
        let command = match id {
            CommandId::ShowTerminal => toggle(Panel::Shells),
            CommandId::ShowAgentPanel => toggle(Panel::Agents),
            CommandId::AgentPanelLeft => T::Dock(Side::Left),
            CommandId::AgentPanelRight => T::Dock(Side::Right),
            CommandId::AgentPanelBottom => T::Dock(Side::Bottom),
            CommandId::NewTerminal => T::New,
            CommandId::FocusTerminal => T::Show(Panel::Shells),
            CommandId::FocusAgent => self.agent_used_last().map_or(T::Show(Panel::Agents), T::Activate),
            CommandId::FocusEditor => T::Focus(false),
            CommandId::SendSelectionToTerminal => {
                if let Some(why) = self.terminal_disabled(id) {
                    return CatalogAction::Disabled(why);
                }
                let text = self
                    .state
                    .active
                    .and_then(|id| self.state.view(id))
                    .and_then(|v| v.copy_selection());
                let Some(text) = text else {
                    return CatalogAction::Disabled(
                        "Select source text to paste into the terminal",
                    );
                };
                T::Paste(text)
            }
            CommandId::PasteTerminalPath => {
                return CatalogAction::Interface(InterfaceAction::PasteTerminalPath);
            }
            CommandId::RenameTerminal => {
                return match self.state.terminal.active() {
                    Some(tab) => CatalogAction::Interface(InterfaceAction::RenameTerminal(tab.id)),
                    None => CatalogAction::Disabled("No terminal is open"),
                };
            }
            CommandId::CloseTerminal => T::Close,
            CommandId::StopTerminal => T::Stop,
            CommandId::RestartTerminal => T::Restart,
            CommandId::NextTerminal => T::Next { backwards: false },
            CommandId::PreviousTerminal => T::Next { backwards: true },
            CommandId::CopyTerminalSelection => T::Copy,
            CommandId::FindTerminal => T::Find,
            _ => return CatalogAction::Disabled("This is not a terminal command"),
        };
        CatalogAction::Command(Command::Terminal(command))
    }

    pub fn terminal_rename_refusal(&self, id: Id, label: &str) -> Option<String> {
        if !self.state.terminal.tabs.iter().any(|tab| tab.id == id) {
            Some("This terminal tab has been closed".into())
        } else if label.chars().any(char::is_control) {
            Some("Terminal names cannot contain control characters".into())
        } else if label.trim().is_empty() {
            Some("Enter a terminal name".into())
        } else if label.trim().chars().count() > MAX_LABEL {
            Some(format!("Terminal names are limited to {MAX_LABEL} characters"))
        } else {
            None
        }
    }

    pub fn terminal_path_command(&self, path: Option<&str>) -> Result<Command, String> {
        // One of the explorer's selected rows stands for all of them.
        if path.is_some_and(|path| self.state.tree_marks.len() > 1 && self.state.tree_marks.iter().any(|m| **m == *path)) {
            return Ok(Command::Terminal(T::Paths(self.explorer_paths())));
        }
        let path = match path {
            Some(path) => self
                .state
                .project
                .as_ref()
                .map(|p| p.root().join(path))
                .ok_or("No project folder is open")?,
            None => {
                let tab = self.state.active().ok_or("No file is open")?;
                if tab.untitled() {
                    return Err("Save the untitled document before pasting its path".into());
                }
                tab.source().to_owned()
            }
        };
        if !path.is_absolute() {
            return Err("The file does not have an absolute path".into());
        }
        Ok(Command::Terminal(T::Paths(vec![path])))
    }

    /// Runs `program` in a terminal tab instead of a shell, then shows and focuses that tab as New Terminal does.
    ///
    /// A finished tab created for the same `reuse` key is reused: it takes the new program and label, starts a
    /// new generation with an empty screen and scrollback, and becomes active. One still running (or still
    /// stopping) is left untouched and refused. An empty key never reuses a tab. Read the returned tab's
    /// `generation()` now and its `exit()` later to see when this run has finished.
    pub fn run_in_terminal(
        &mut self,
        program: terminal::Program,
        reuse: &str,
        panel: Panel,
    ) -> Result<(Id, Effect), String> {
        self.run_in_tab(program, reuse, panel, true)
    }

    /// [`Self::run_in_terminal`] in a tab that stays where it is: neither shown nor focused.
    pub(super) fn run_behind(&mut self, program: terminal::Program, reuse: &str, panel: Panel) -> Result<(Id, Effect), String> {
        self.run_in_tab(program, reuse, panel, false)
    }

    fn run_in_tab(&mut self, program: terminal::Program, reuse: &str, panel: Panel, front: bool) -> Result<(Id, Effect), String> {
        if !cfg!(any(target_os = "linux", target_os = "macos")) {
            return Err("Integrated terminals are currently supported on Linux and macOS".into());
        }
        if program.program.is_empty() {
            return Err("No program to run".into());
        }
        let existing = self
            .state
            .terminal
            .tabs
            .iter()
            .find(|t| !reuse.is_empty() && t.panel == panel && t.reuse.as_deref() == Some(reuse));
        match existing {
            Some(tab) if tab.running || tab.starting => {
                return Err(format!("{} is still running; stop it first", tab.label));
            }
            Some(tab) if self.terminal_awaiting(tab.id) => {
                return Err(format!("{} is still stopping; run it again once it has stopped", tab.label));
            }
            _ => {}
        }
        let existing = existing.map(|t| t.id);
        Ok(self.run_program(program, existing, reuse, panel, front))
    }

    /// Runs an agent in the agents' panel: in a tab whose `key` agent has ended, or in a new one, named after it and numbered
    /// from the second on.
    #[cfg(all(feature = "ai", unix))]
    pub(super) fn run_agent(&mut self, mut program: terminal::Program, key: &str) -> Effect {
        let tabs = &self.state.terminal.tabs;
        let ended = tabs.iter().find(|t| t.panel == Panel::Agents && t.reuse.as_deref() == Some(key) && !t.running && !t.starting && !self.terminal_awaiting(t.id));
        let name = match ended {
            Some(tab) => tab.label.clone(),
            None => self.free_label(std::iter::once(program.label.clone()).chain((2..).map(|n| format!("{} {n}", program.label)))),
        };
        let ended = ended.map(|t| t.id);
        program.label = name;
        self.run_program(program, ended, key, Panel::Agents, true).1
    }

    /// Runs `program` in the tab `existing`, whose process has ended, or in a new one of `panel`; `front` shows it, with
    /// the keys.
    fn run_program(&mut self, program: terminal::Program, existing: Option<Id>, reuse: &str, panel: Panel, front: bool) -> (Id, Effect) {
        self.cancel_close();
        let label = program_label(&program);
        let id = match existing {
            Some(id) => {
                // Its worker has finished; dropping it releases the old screen and scrollback.
                self.terminals.processes.remove(&id);
                if let Some(tab) = self.state.terminal.tabs.iter_mut().find(|t| t.id == id) {
                    tab.label = label;
                    tab.cwd = program.cwd.clone();
                    tab.program = Some(program);
                }
                id
            }
            None => {
                self.terminals.next += 1;
                let id = Id(self.terminals.next);
                let tab = terminal::Tab::new(id, label, program.cwd.clone());
                self.state.terminal.tabs.push(terminal::Tab { program: Some(program), reuse: (!reuse.is_empty()).then(|| reuse.to_owned()), panel, ..tab });
                id
            }
        };
        let effect = if front { self.terminal_command_now(T::Activate(id)) } else { Effect { repaint: true, ..Effect::default() } };
        self.start_terminal(id);
        // Now that its generation is the new program's: the tab's last one may have been debugged.
        if front { self.terminal_shown() }
        (id, effect)
    }

    /// The first of `names` that no tab has.
    fn free_label(&self, mut names: impl Iterator<Item = String>) -> String {
        names.find(|name| !self.state.terminal.tabs.iter().any(|t| t.label == *name)).unwrap_or_default()
    }

    /// The tab that has the keys.
    fn terminal_keys(&self) -> Option<Id> {
        self.state.terminal.focused().then(|| self.state.terminal.active_id()).flatten()
    }

    pub(super) fn terminal_command(&mut self, command: T) -> Effect {
        // The program behind the list of its tests gets nothing meant for the list.
        let typed = |c: &T| matches!(c, T::Text(_) | T::Key(_) | T::Paste(_) | T::Paths(_) | T::Mouse { .. });
        let front = || self.state.test_view_shown().then(|| self.state.terminal.view(Panel::Run).active().map(|t| t.id)).flatten();
        let behind = match &command {
            T::At { id, command } => typed(command) && front() == Some(*id),
            command => typed(command) && self.state.terminal.current() == Panel::Run && front().is_some(),
        };
        if behind { return Effect::default() }
        let shows = matches!(command, T::Show(_) | T::New | T::Activate(_) | T::Next { .. });
        let effect = self.terminal_command_now(command);
        if shows { self.terminal_shown(); }
        effect
    }

    /// A terminal panel came to the bottom: the Terminal, Run and Debug windows take turns there. A Run tab whose
    /// program is debugged shows in the Debug window instead, on its Output tab.
    fn terminal_shown(&mut self) {
        let panel = self.state.terminal.panel();
        if panel == Panel::Agents || !self.state.terminal.view(panel).shown() { return }
        if panel == Panel::Run && let Some(id) = self.state.session_in_front() {
            self.show_session(id);
            if let Some(d) = self.state.debug_mut() { d.tab = crate::session::DebugTab::Output; d.pane_at = None }
            self.show_debug_view();
        } else if let Some(r) = self.state.results.as_mut().filter(|r| r.is_debug()) {
            r.hidden = true;
        }
    }

    fn terminal_command_now(&mut self, command: T) -> Effect {
        let keys = self.terminal_keys();
        let mut effect = Effect {
            repaint: true,
            ..Effect::default()
        };
        let panel = self.state.terminal.current();
        if matches!(command, T::New | T::Focus(false) | T::Activate(_) | T::Next { .. } | T::Restart | T::Close | T::Stop)
            || matches!(command, T::Hide(of) if of == panel) || matches!(command, T::Show(of) if of != panel) {
            self.terminal_command(T::FindClose);
        }
        // Find owns input at the core boundary too: native commits and paste cannot reach the shell.
        if self.state.terminal.find.is_some() {
            use lenz_content::field_edit::{Command as F, Key};
            let edit=match &command {
                T::Text(text)|T::Paste(text)=>{
                    let current=self.state.terminal.find.as_deref().unwrap_or_default();
                    let retained=current.len().saturating_sub(self.state.terminal.find_cursor.selection(current).map_or(0,|r|r.len()));
                    if retained.saturating_add(text.len())>1024||text.chars().any(char::is_control){return self.command(Command::Notice("Terminal find accepts a single line up to 1024 bytes".into()));}
                    Some(F::Insert(text.clone()))
                },
                T::Copy=>Some(F::Copy),
                T::Paths(_)=>return self.command(Command::Notice("Close terminal Find before pasting file paths".into())),
                T::Key(key)=>{
                    if key.key=="escape" {return self.terminal_command(T::FindClose);}
                    if key.key=="enter" && !key.ctrl && !key.alt {
                        return self.terminal_command(T::Search{query:self.state.terminal.find.clone().unwrap_or_default(),backwards:key.shift,advance:true});
                    }
                    Key{name:&key.key,control:key.ctrl,alt:key.alt,shift:key.shift,..Default::default()}.command()
                },
                _=>None,
            };
            if let Some(edit)=edit {
                let Some(query)=self.state.terminal.find.as_mut() else {return effect};
                let out=self.state.terminal.find_cursor.execute_limited(query,edit,1024);
                effect.copy=out.copy;
                if out.changed {
                    let query=query.clone();
                    self.terminal_command(T::Search{query,backwards:false,advance:false});
                }
                return effect;
            }
            if matches!(command,T::Key(_)){return effect;}
        }
        match command {
            T::Find => {
                if let Some(why) = self.terminal_disabled(CommandId::FindTerminal) {
                    return self.command(Command::Notice(why.into()));
                }
                if self.state.terminal.active().is_some() {
                    if panel == Panel::Run && self.state.tests_in_run_window() { self.command(Command::Tests(TestCommand::Tab(TestTab::Output))); }
                    self.state.terminal.show(panel);
                    if self.state.terminal.find.is_none() { self.state.terminal.find_cursor=Default::default(); }
                    self.state.terminal.find.get_or_insert_default();
                }
            }
            T::FindClose => {
                if self.state.terminal.find.take().is_some()
                    && let Some(process) = self.state.terminal.active_id().and_then(|id| self.terminals.processes.get(&id)) {
                    let _ = process.send(T::Search { query: String::new(), backwards: false, advance: false });
                }
            }
            T::Search { query, backwards, advance } => {
                if self.state.terminal.find.is_none() { return effect; }
                if query.len() > 1024 || query.chars().any(char::is_control) {
                    return self.command(Command::Notice("Terminal find accepts a single line up to 1024 bytes".into()));
                }
                self.state.terminal.find = Some(query.clone());
                if let Some(process) = self.state.terminal.active_id().and_then(|id| self.terminals.processes.get(&id))
                    && let Err(why) = process.send(T::Search { query, backwards, advance }) {
                    return self.command(Command::Notice(why));
                }
            }
            T::Show(Panel::Agents) if !self.state.ai_on() => {}
            T::Show(Panel::Shells) if self.state.terminal.view(Panel::Shells).active().is_none() => return self.terminal_command(T::New),
            T::Show(panel) => self.state.terminal.show(panel),
            T::Hide(panel) => self.state.terminal.hide(panel),
            T::Room(columns) => {
                self.state.terminal.columns = columns;
                effect.repaint = false;
            }
            T::Dock(_) if !self.state.ai_on() => {}
            T::Dock(side) => {
                if self.state.settings.layout.agent_side != side {
                    self.state.settings.layout.agent_side = side;
                    self.save_settings();
                }
                let effect = self.terminal_command(T::Show(Panel::Agents));
                // Nothing would seem to happen there.
                if side != Side::Bottom && self.state.terminal.columns < terminal::BOTH_COLUMNS {
                    self.command(Command::Notice(format!("The agent panel stands there once the window is {} columns wide", terminal::BOTH_COLUMNS)));
                }
                return effect;
            }
            T::At { id, command } => return self.send_terminal(id, *command),
            T::New => {
                if !cfg!(any(target_os = "linux", target_os = "macos")) {
                    return self.command(Command::Notice(
                        "Integrated terminals are currently supported on Linux and macOS".into(),
                    ));
                }
                self.cancel_close();
                self.terminals.next += 1;
                let id = Id(self.terminals.next);
                let cwd = self
                    .state
                    .project
                    .as_ref()
                    .map(|p| p.root().to_owned())
                    .or_else(|| {
                        self.state
                            .active()
                            .filter(|t| !t.untitled())
                            .and_then(|t| t.source().parent().map(Path::to_owned))
                    })
                    .unwrap_or_else(|| {
                        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"))
                    });
                let label = self.free_label((1..).map(|n| format!("Terminal {n}")));
                self.state.terminal.tabs.push(terminal::Tab::new(id, label, cwd));
                self.state.terminal.go_to(id);
                self.start_terminal(id);
            }
            T::Rename { id, label } => {
                if let Some(why) = self.terminal_rename_refusal(id, &label) {
                    return self.command(Command::Notice(why));
                }
                if let Some(tab) = self.state.terminal.tabs.iter_mut().find(|tab| tab.id == id) {
                    tab.label = label.trim().to_owned();
                }
            }
            T::Restart => {
                if self
                    .state
                    .terminal
                    .active_id()
                    .is_some_and(|id| self.terminal_awaiting(id))
                {
                    return effect;
                }
                let Some(tab) = self
                    .state
                    .terminal
                    .active()
                    .filter(|t| !t.running && !t.starting)
                else {
                    return effect;
                };
                let id = tab.id;
                self.cancel_close();
                self.terminals.processes.remove(&id);
                self.start_terminal(id);
                self.state.terminal.show(panel);
            }
            T::Focus(true) => return self.terminal_command(T::Show(panel)),
            T::Focus(false) => self.state.terminal.blur(),
            T::Activate(id) => self.state.terminal.go_to(id),
            T::Next { backwards } => {
                let tabs: Vec<_> = self.state.terminal.view(panel).tabs().map(|t| t.id).collect();
                let at = tabs.iter().position(|id| Some(*id) == self.state.terminal.active_id()).unwrap_or(0);
                let step = if backwards { tabs.len().saturating_sub(1) } else { 1 };
                if let Some(id) = tabs.iter().cycle().nth(at + step) { return self.terminal_command(T::Activate(*id)); }
            }
            T::Close | T::Stop => {
                let Some(tab) = self.state.terminal.active() else {
                    return effect;
                };
                let decision = if command == T::Close {
                    Decision::Close(tab.id, tab.generation)
                } else {
                    Decision::Stop(tab.id, tab.generation)
                };
                if tab.running || tab.starting {
                    let close = command == T::Close;
                    let text = format!(
                        "{} in {}\n\n{} this terminal? Running commands and attached jobs will be terminated.\n\nEnter confirms; Escape cancels and keeps everything running.",
                        tab.label,
                        tab.cwd.display(),
                        if close { "Close" } else { "Stop" }
                    );
                    let (title, accept) = if close { ("Close terminal tab?", "Close tab") } else { ("Stop terminal?", "Stop") };
                    self.terminal_decision(decision, title, text, accept);
                } else {
                    self.finish_terminal_decision(decision);
                }
            }
            T::Confirm { ticket, accept } => {
                if !self
                    .state
                    .terminal
                    .prompt
                    .as_ref()
                    .is_some_and(|p| p.ticket == ticket)
                {
                    return effect;
                }
                self.state.terminal.prompt = None;
                if let Some(decision) = self.terminals.decision.take() {
                    if accept {
                        if let Decision::Stop(id, generation) = decision { self.test_runs.stopped((id, generation)) }
                        self.finish_terminal_decision(decision);
                    } else if matches!(decision, Decision::View(_)) {
                        self.cancel_close();
                    }
                }
            }
            // The session sends it to its processes when the theme changes (`recolor_terminals`); adapters do not.
            T::Colors(_) => {}
            command @ (T::Key(_)
            | T::Text(_)
            | T::Paste(_)
            | T::Paths(_)
            | T::Resize { .. }
            | T::Scroll { .. }
            | T::ScrollTo { .. }
            | T::Select { .. }
            | T::Copy
            | T::Mouse { .. }) => {
                let Some(id) = self.state.terminal.active_id() else {
                    return effect;
                };
                if matches!(&command, T::Paste(_) | T::Paths(_)) { self.state.terminal.show(panel); }
                let sent = self.send_terminal(id, command);
                if !sent.repaint { return sent; }
            }
        }
        let now = self.terminal_keys();
        if keys != now {
            for (id, focused) in [(keys, false), (now, true)] {
                if let Some(process) = id.and_then(|id| self.terminals.processes.get(&id)) { let _ = process.send(T::Focus(focused)); }
            }
        }
        effect.repaint = true;
        effect
    }

    /// Sends input, pointer or layout traffic to the tab `id`.
    fn send_terminal(&mut self, id: Id, command: T) -> Effect {
        let input = matches!(&command, T::Key(_) | T::Text(_) | T::Paste(_) | T::Paths(_));
        // Resizing a just-starting terminal is repeated after its first frame by the adapter.
        let result = match self.terminals.processes.get(&id) {
            Some(process) => process.send(command),
            None => Err("The terminal is still starting or has exited".into()),
        };
        let Some(tab) = self.state.terminal.tabs.iter_mut().find(|t| t.id == id) else { return Effect::default() };
        match result {
            Err(why) => tab.error = Some(why),
            Ok(()) if input => tab.error = None,
            // Pointer, scroll and resize traffic keeps a refusal visible; the worker's frame repaints.
            Ok(()) => return Effect::default(),
        }
        Effect { repaint: true, ..Effect::default() }
    }

    fn start_terminal(&mut self, id: Id) {
        self.terminals.generation += 1;
        let generation = self.terminals.generation;
        let Some(tab) = self.state.terminal.tabs.iter_mut().find(|t| t.id == id) else {
            return;
        };
        tab.generation = generation;
        tab.starting = true;
        tab.running = false;
        tab.status = "Starting…".into();
        tab.error = None;
        tab.frame = None;
        (tab.exit, tab.model) = (None, None);
        let cwd = tab.cwd.clone();
        let program = tab.program.clone();
        #[cfg(all(feature = "ai", unix))]
        let agent = tab.reuse.as_deref().and_then(super::companion_work::agent_of);
        let tx = self.tx.clone();
        let colors = terminal::Colors::of(&self.state.palette);
        #[cfg(all(feature = "ai", unix))]
        let door = self.claude_door().filter(|_| program.is_none() || agent.is_some());
        #[cfg(any(test, feature = "test-support"))]
        let shell = std::ffi::OsString::from("/bin/sh");
        #[cfg(not(any(test, feature = "test-support")))]
        let shell = std::env::var_os("SHELL")
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| "/bin/sh".into());
        let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.terminals
            .starting
            .insert(id, (generation, cancelled.clone()));
        let result = std::thread::Builder::new()
            .name(format!("terminal-start-{}", id.0))
            .spawn(move || {
                let program = program.unwrap_or_else(|| terminal::Program { program: shell, args: vec!["-i".into()], env: Vec::new(), cwd, label: String::new(), tap: None });
                // A shell and an agent find this window; a test run or another program is not told of it.
                #[cfg(all(feature = "ai", unix))]
                let (env, args) = door.map(|door| (door.env(), agent.map(|agent| door.args(agent)).unwrap_or_default())).unwrap_or_default();
                #[cfg(all(feature = "ai", unix))]
                let program = terminal::Program { env: env.into_iter().chain(program.env).collect(), args: args.into_iter().chain(program.args).collect(), ..program };
                let result = if cancelled.load(Ordering::Acquire) {
                    Err("Terminal startup cancelled".into())
                } else {
                    terminal::Process::run(id, generation, &program, tx.clone(), colors)
                };
                // Even cancelled startup returns ownership: normal close awaits its cleanup.
                let _ = tx.send_blocking(Completion::TerminalStarted {
                    id,
                    generation,
                    result,
                });
            });
        if let Err(error) = result {
            self.terminal_started(
                id,
                generation,
                Err(format!("Cannot start terminal worker: {error}")),
            );
        }
    }

    pub(super) fn terminal_started(
        &mut self,
        id: Id,
        generation: u64,
        result: Result<terminal::Process, String>,
    ) -> Effect {
        let Some((wanted, cancelled)) = self.terminals.starting.get(&id) else {
            return Effect::default();
        };
        if *wanted != generation {
            return Effect::default();
        }
        let cancelled = cancelled.load(Ordering::Acquire);
        self.terminals.starting.remove(&id);
        let current = self
            .state
            .terminal
            .tabs
            .iter()
            .any(|t| t.id == id && t.generation == generation && t.starting);
        if cancelled || !current {
            if let Ok(process) = result {
                self.retain_terminal_shutdown(id, generation, process);
            }
            self.terminal_cleanup_status(id, generation);
            return Effect {
                repaint: self.state.terminal.any_shown(),
                ..Effect::default()
            };
        }
        let Some(tab) = self.state.terminal.tabs.iter_mut().find(|t| t.id == id) else {
            return Effect::default();
        };
        tab.starting = false;
        match result {
            Ok(process) => {
                tab.running = true;
                tab.status = "Running".into();
                if self.state.terminal.active_id() == Some(id) && let Some(query) = &self.state.terminal.find {
                    let _ = process.send(T::Search { query: query.clone(), backwards: false, advance: false });
                }
                let pid = process.pid();
                self.terminals.processes.insert(id, process);
                self.debugged_runs((id, generation), pid);
                return self.terminal_wake(id, generation);
            }
            Err(error) => {
                tab.running = false;
                tab.status = "Failed to start".into();
                tab.error = Some(error);
                if self.state.terminal.active_id() == Some(id) { self.state.terminal.find = None; }
            }
        }
        Effect {
            repaint: self.state.terminal.any_shown(),
            ..Effect::default()
        }
    }

    pub(super) fn terminal_wake(&mut self, id: Id, generation: u64) -> Effect {
        if let Some(process) = self.terminals.stopping.get(&(id, generation)) {
            // Acknowledge the old wake before checking; final cleanup must stay observable.
            process.take();
            let finished = process.finished();
            if finished {
                // Read after `finished`: the worker records the exit before it finishes.
                let exit = process.take().exit;
                self.terminals.stopping.remove(&(id, generation));
                self.record_terminal_exit(id, generation, exit);
                self.terminal_cleanup_status(id, generation);
            }
            return Effect {
                repaint: self.state.terminal.in_front(id),
                ..Effect::default()
            };
        }
        if !self
            .state
            .terminal
            .tabs
            .iter()
            .any(|t| t.id == id && t.generation == generation)
        {
            return Effect::default();
        }
        let Some(process) = self.terminals.processes.get(&id) else {
            return Effect::default();
        };
        let update = process.take();
        if process.finished() && self.state.terminal.active_id() == Some(id) { self.state.terminal.find = None; }
        let Some(tab) = self.state.terminal.tabs.iter_mut().find(|t| t.id == id) else {
            return Effect::default();
        };
        tab.running = update.running;
        tab.status = update.status;
        tab.exit = update.exit.or(tab.exit);
        if let Some(frame) = update.frame {
            tab.frame = Some(frame);
        }
        if let Some(error) = update.error {
            tab.error = Some(error);
        }
        Effect {
            repaint: self.state.terminal.in_front(id),
            copy: update.copy,
            ..Effect::default()
        }
    }

    fn terminal_decision(&mut self, decision: Decision, title: &'static str, text: String, accept: &'static str) {
        self.terminals.prompt_seq += 1;
        self.terminals.decision = Some(decision);
        self.state.terminal.prompt = Some(terminal::Prompt {
            ticket: self.terminals.prompt_seq,
            title,
            text,
            accept,
        });
    }

    fn finish_terminal_decision(&mut self, decision: Decision) {
        match decision {
            Decision::Close(id, generation) | Decision::Stop(id, generation) => {
                let Some(index) = self
                    .state
                    .terminal
                    .tabs
                    .iter()
                    .position(|t| t.id == id && t.generation == generation)
                else {
                    return;
                };
                self.stop_terminal_process(id, generation);
                if matches!(decision, Decision::Close(_, _)) {
                    self.state.terminal.remove(id);
                    // The tab now in front may be a debugged program's.
                    self.terminal_shown();
                } else if let Some(tab) = self.state.terminal.tabs.get_mut(index) {
                    tab.running = false;
                    tab.starting = false;
                    tab.status = "Stopping…".into();
                }
                self.terminal_cleanup_status(id, generation);
            }
            Decision::View(ticket) => {
                if self.close_ticket() == ticket {
                    self.terminals.close_approved = Some(ticket);
                    self.advance_close();
                }
            }
        }
    }

    pub(super) fn terminal_prepare_close(&mut self, ticket: u64) {
        if self
            .state
            .terminal
            .tabs
            .iter()
            .any(|t| t.running || t.starting)
        {
            let names = self
                .state
                .terminal
                .tabs
                .iter()
                .filter(|t| t.running || t.starting)
                .map(|t| format!("{} — {}", t.label, t.cwd.display()))
                .collect::<Vec<_>>()
                .join("\n");
            self.terminal_decision(Decision::View(ticket), "Close with running terminals?", format!("Close this view and its running terminals?\n\n{names}\n\nRunning commands and attached jobs will be terminated after any unsaved-draft decisions also approve.\n\nEnter confirms; Escape cancels."), "Close view");
        }
    }
    pub(super) fn terminal_awaiting(&self, id: Id) -> bool {
        self.terminals.starting.contains_key(&id)
            || self
                .terminals
                .stopping
                .keys()
                .any(|(stopped, _)| *stopped == id)
    }
    fn terminal_cleanup_status(&mut self, id: Id, generation: u64) {
        let awaiting = self.terminal_awaiting(id);
        if let Some(tab) = self
            .state
            .terminal
            .tabs
            .iter_mut()
            .find(|t| t.id == id && t.generation == generation && !t.running && !t.starting)
        {
            tab.status = if awaiting { "Stopping…" } else { "Stopped" }.into();
        }
    }
    /// Stop the program of tab `id` without the question [`T::Stop`] asks.
    pub(super) fn stop_terminal(&mut self, id: Id) {
        let Some(generation) = self.state.terminal.tabs.iter().find(|t| t.id == id).map(|t| t.generation) else { return };
        let decision = Decision::Stop(id, generation);
        // A question whether to stop it has its answer.
        if self.terminals.decision == Some(decision) { (self.terminals.decision, self.state.terminal.prompt) = (None, None) }
        self.finish_terminal_decision(decision);
    }

    /// Whether what tab `id` ran as its start `generation` is over, with how it ended when that is known: a tab closed or
    /// started again since does not run it, and a program killed early may leave no exit status.
    pub(super) fn terminal_over(&self, id: Id, generation: u64) -> Option<Option<terminal::Exit>> {
        let Some(tab) = self.state.terminal.tabs.iter().find(|t| t.id == id && t.generation == generation) else { return Some(None) };
        (tab.exit.is_some() || !(tab.running || tab.starting || self.terminal_awaiting(id))).then_some(tab.exit)
    }

    fn stop_terminal_process(&mut self, id: Id, generation: u64) {
        drop(self.take_server_debuggers(Some(id)));
        if let Some((_, cancel)) = self.terminals.starting.get(&id) {
            cancel.store(true, Ordering::Release);
        }
        if let Some(process) = self.terminals.processes.remove(&id) {
            self.retain_terminal_shutdown(id, generation, process);
        }
    }
    fn retain_terminal_shutdown(&mut self, id: Id, generation: u64, process: terminal::Process) {
        process.stop();
        process.take();
        if process.finished() {
            let exit = process.take().exit;
            self.record_terminal_exit(id, generation, exit);
        } else {
            self.terminals.stopping.insert((id, generation), process);
        }
    }
    fn record_terminal_exit(&mut self, id: Id, generation: u64, exit: Option<terminal::Exit>) {
        let Some(exit) = exit else { return };
        if let Some(tab) = self.state.terminal.tabs.iter_mut().find(|t| t.id == id && t.generation == generation) {
            tab.exit = Some(exit);
        }
    }
    pub(super) fn terminal_begin_close_stop(&mut self, ticket: u64) {
        if self
            .state
            .terminal
            .tabs
            .iter()
            .any(|t| t.running || t.starting)
            && self.terminals.close_approved != Some(ticket)
        {
            return;
        }
        let targets = self
            .state
            .terminal
            .tabs
            .iter()
            .map(|t| (t.id, t.generation))
            .collect::<Vec<_>>();
        for (id, generation) in targets {
            self.stop_terminal_process(id, generation);
            if let Some(tab) = self.state.terminal.tabs.iter_mut().find(|t| t.id == id) {
                tab.running = false;
                tab.starting = false;
            }
            self.terminal_cleanup_status(id, generation);
        }
    }
    pub(super) fn terminal_consent_ready(&self, ticket: u64) -> bool {
        !self
            .state
            .terminal
            .tabs
            .iter()
            .any(|t| t.running || t.starting)
            || self.terminals.close_approved == Some(ticket)
    }
    pub(super) fn terminal_close_ready(&self, _ticket: u64) -> bool {
        self.terminals.processes.is_empty()
            && self.terminals.starting.is_empty()
            && self.terminals.stopping.is_empty()
    }
    pub(super) fn terminal_cancel_close(&mut self) {
        self.terminals.close_approved = None;
        if matches!(self.terminals.decision, Some(Decision::View(_))) {
            self.terminals.decision = None;
            self.state.terminal.prompt = None;
        }
    }
    pub(super) fn terminal_release_all(&mut self) {
        // The servers go too: they must have let go first.
        for debugger in self.take_server_debuggers(None) { debugger.end() }
        for (_, cancel) in self.terminals.starting.values() {
            cancel.store(true, Ordering::Release);
        }
        self.terminals.starting.clear();
        self.terminals.processes.clear();
        self.terminals.stopping.clear();
        self.state.terminal.prompt = None;
        self.terminals.decision = None;
    }
}

/// The most characters a terminal tab's name may have.
const MAX_LABEL: usize = 128;

/// A program tab's label, held to the rules Rename applies: one line of at most [`MAX_LABEL`] characters.
fn program_label(program: &terminal::Program) -> String {
    let line = |text: &str| -> String {
        let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        text.trim().chars().take(MAX_LABEL).collect()
    };
    let label = line(&program.label);
    if !label.is_empty() {
        return label;
    }
    let name = Path::new(&program.program)
        .file_name()
        .map(|name| line(&name.to_string_lossy()))
        .unwrap_or_default();
    if name.is_empty() { "Run".into() } else { name }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    #[test]
    fn terminal_rename_is_available_in_the_shared_catalog() {
        assert!(CommandId::ALL.iter().any(|id| id.label() == "Rename Terminal Tab…"));
    }
    #[test]
    fn terminal_rename_preserves_sessions_and_rejects_invalid_or_stale_targets() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        assert!(s.disabled(CommandId::RenameTerminal).is_some());
        s.dispatch(Command::Terminal(T::New));
        let first = s.state.terminal.active().unwrap().id;
        s.dispatch(Command::Terminal(T::New));
        let second = s.state.terminal.active().unwrap().id;
        let cwd = s.state.terminal.tabs[0].cwd.clone();
        let generation = s.state.terminal.tabs[0].generation;
        s.dispatch(Command::Terminal(T::Rename { id: first, label: "  Claude — SQL  ".into() }));
        assert_eq!(s.state.terminal.tabs[0].label(), "Claude — SQL");
        assert_eq!(s.state.terminal.active().unwrap().id, second);
        assert_eq!(s.state.terminal.tabs[0].cwd, cwd);
        assert_eq!(s.state.terminal.tabs[0].generation, generation);
        for label in [" ".into(), "bad\nname".into(), "bad\u{1b}name".into(), "a".repeat(129)] {
            assert!(s.terminal_rename_refusal(first, &label).is_some());
            s.dispatch(Command::Terminal(T::Rename { id: first, label }));
            assert_eq!(s.state.terminal.tabs[0].label(), "Claude — SQL");
        }
        s.dispatch(Command::Terminal(T::Rename { id: Id(u64::MAX), label: "stale".into() }));
        assert_eq!(s.state.terminal.tabs[1].label(), "Terminal 2");
        assert!(s.disabled(CommandId::RenameTerminal).is_none());
    }
    #[test]
    fn terminal_pointer_traffic_keeps_a_refusal_visible_without_repainting() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        s.dispatch(Command::Terminal(T::New));
        settle(&mut s, |s| s.state.terminal.active().is_some_and(|t| t.running && t.frame.is_some()));
        s.dispatch(Command::Terminal(T::Paste("injected\u{1b}[201~".into())));
        let refusal = s.state.terminal.active().unwrap().error.clone();
        assert!(refusal.is_some());
        let mouse = T::Mouse { row: 0, column: 0, kind: terminal::MouseKind::Move(3), ctrl: false, alt: false, shift: false, clicks: 0 };
        assert!(!s.terminal_command(mouse).repaint);
        assert!(!s.terminal_command(T::Scroll { lines: 1, local: true }).repaint);
        assert_eq!(s.state.terminal.active().unwrap().error, refusal);
        s.dispatch(Command::Terminal(T::Text(" ".into())));
        assert_eq!(s.state.terminal.active().unwrap().error, None);
    }

    /// ANSI colours come from the theme, and a theme change recolours what an open terminal shows.
    #[test]
    fn terminal_colors_follow_the_theme_live() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        s.dispatch(Command::Terminal(T::New));
        settle(&mut s, |s| s.state.terminal.active().is_some_and(|t| t.running && t.frame.is_some()));
        s.dispatch(Command::Terminal(T::Text("printf '\\033[31mQ\\033[0m\\n'\n".into())));
        let red = |s: &Session| s.state.terminal.active().and_then(|t| t.frame.as_ref())
            .and_then(|f| f.cells.iter().find_map(|c| (c.text == "Q").then_some(c.fg).flatten()));
        settle(&mut s, |s| red(s).is_some());
        let before = s.state.palette.terminal[1];
        assert_eq!(red(&s), Some(before), "the shell's red is the theme's");
        s.dispatch(Command::PreviewTheme(Some("gruvbox".into())));
        let gruvbox = lenz_content::theme::builtin("gruvbox").unwrap().terminal[1];
        assert_ne!(gruvbox, before, "a distinct colour to wait for");
        settle(&mut s, |s| red(s) == Some(gruvbox));
    }

    #[test]
    fn terminal_rename_survives_stop_and_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        s.dispatch(Command::Terminal(T::New));
        settle(&mut s, |s| s.state.terminal.active().is_some_and(|t| t.running));
        let id = s.state.terminal.active().unwrap().id;
        let generation = s.state.terminal.active().unwrap().generation;
        s.dispatch(Command::Terminal(T::Rename { id, label: "SQL".into() }));
        s.dispatch(Command::Terminal(T::Stop));
        let ticket = s.state.terminal.prompt().unwrap().ticket;
        s.dispatch(Command::Terminal(T::Confirm { ticket, accept: true }));
        settle(&mut s, |s| !s.terminal_awaiting(id));
        s.dispatch(Command::Terminal(T::Restart));
        settle(&mut s, |s| s.state.terminal.active().is_some_and(|t| t.running));
        let tab = s.state.terminal.active().unwrap();
        assert_eq!(tab.id, id);
        assert_ne!(tab.generation, generation);
        assert_eq!(tab.label(), "SQL");
    }
    fn session(dir: &Path) -> Session {
        Session::with_text_input(
            Config {
                themes: lenz_content::theme::ThemePaths::under(
                    &dir.join("config"),
                    &dir.join("state"),
                    "lenz-code",
                ),
                recent: dir.join("recent"),
                settings: dir.join("settings"),
                providers: dir.join("providers"),
                cache: dir.join("cache"),
                idle: std::time::Duration::ZERO,
                clock: Arc::new(std::time::Instant::now),
                overrides: Default::default(),
                dark: true,
            },
            true,
        )
    }
    #[test]
    fn terminal_session_new_tabs_have_independent_identity_and_hidden_focus_is_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        assert!(s.state().terminal().tabs().is_empty());
        assert!(s.disabled(CommandId::SendSelectionToTerminal).is_some());
        s.dispatch(Command::Terminal(T::New));
        let first = s
            .state()
            .terminal()
            .active()
            .expect("New creates a terminal tab")
            .id();
        s.dispatch(Command::Terminal(T::New));
        assert_eq!(s.state().terminal().tabs().len(), 2);
        assert_ne!(s.state().terminal().active().unwrap().id(), first);
        s.dispatch(Command::Terminal(T::Activate(first)));
        assert_eq!(s.state().terminal().active().unwrap().id(), first);
        s.dispatch(Command::Terminal(T::Hide(Panel::Shells)));
        assert!(!s.state().terminal().view(Panel::Shells).shown() && !s.state().terminal().focused());
    }

    #[test]
    fn terminal_find_input_bounds_tab_identity_exit_and_stop_availability() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        assert!(s.disabled(CommandId::FindTerminal).is_some());
        s.dispatch(Command::Terminal(T::New));
        settle(&mut s, |s| s.state.terminal.active().is_some_and(|t|t.running && t.frame.is_some()));
        s.dispatch(Command::Terminal(T::Text("stty -echo; printf 'literal.*界\\r\\n'; exit\n".into())));
        settle(&mut s, |s| !s.state.terminal.active().unwrap().running());
        assert!(s.disabled(CommandId::FindTerminal).is_none(), "normal shell exit retains the searchable model");
        s.dispatch(Command::Terminal(T::Find));
        s.dispatch(Command::Terminal(T::Paste("literal.*界".into())));
        settle(&mut s, |s| s.state.terminal.find_status() == "Match");
        assert_eq!(s.state.terminal.find(), Some("literal.*界"));
        s.dispatch(Command::Terminal(T::Paths(vec![dir.path().join("must-not-paste")])));
        assert!(s.status_message().contains("Close terminal Find"));
        s.dispatch(Command::Terminal(T::Text("\n".into())));
        s.dispatch(Command::Terminal(T::Text("x".repeat(1025))));
        assert_eq!(s.state.terminal.find(), Some("literal.*界"));
        s.dispatch(Command::Terminal(T::Key(crate::keymap::KeyPress::new("a",true,false,false).unwrap())));
        assert_eq!(s.state.terminal.find(), Some("literal.*界"));
        assert_eq!(s.state.terminal.find_cursor().selected(s.state.terminal.find().unwrap()),Some("literal.*界"));
        s.dispatch(Command::Terminal(T::Key(crate::keymap::KeyPress::new("backspace",false,false,false).unwrap())));
        assert_eq!(s.state.terminal.find(), Some(""));
        s.dispatch(Command::Terminal(T::New));
        assert!(s.state.terminal.find().is_none());
        settle(&mut s, |s| s.state.terminal.active().is_some_and(|t|t.running && t.frame.is_some()));
        s.dispatch(Command::Terminal(T::Find));
        s.dispatch(Command::Terminal(T::Stop));
        assert!(s.state.terminal.find().is_none());
        let ticket = s.state.terminal.prompt().unwrap().ticket;
        s.dispatch(Command::Terminal(T::Confirm { ticket, accept:true }));
        assert!(s.disabled(CommandId::FindTerminal).is_some());
        s.dispatch(Command::Terminal(T::Find));
        assert!(s.state.terminal.find().is_none());
    }

    fn settle(s: &mut Session, condition: impl Fn(&Session) -> bool) {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !condition(s) {
            assert!(
                std::time::Instant::now() < end,
                "terminal session did not settle"
            );
            while let Ok(c) = s.completions().try_recv() {
                s.dispatch(c);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    fn text(s: &Session) -> String {
        s.state()
            .terminal()
            .active()
            .and_then(|t| t.frame())
            .map(|f| f.cells.iter().map(|c| c.text.as_str()).collect())
            .unwrap_or_default()
    }

    fn sh(dir: &Path, script: &str, label: &str) -> terminal::Program {
        terminal::Program {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            env: vec![("LENZ_RUN".into(), "env-reached".into())],
            cwd: dir.into(),
            label: label.into(),
            tap: None,
        }
    }
    fn tab(s: &Session, id: Id) -> &terminal::Tab {
        s.state.terminal.tabs.iter().find(|t| t.id == id).unwrap()
    }

    #[test]
    fn terminal_program_tab_reports_exit_and_restart_reruns_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        s.dispatch(Command::Terminal(T::New));
        let shell = s.state.terminal.active().unwrap().id;
        let script = "echo ran >> runs; printf 'out-%s' \"$LENZ_RUN\"; exit 3";
        let (id, effect) = s.run_in_terminal(sh(dir.path(), script, "  Test:\nfoo_test.rb "), "tests", Panel::Shells).unwrap();
        assert!(effect.repaint);
        assert_ne!(id, shell);
        let generation = tab(&s, id).generation();
        assert_eq!(s.state.terminal.active().unwrap().id, id);
        assert!(s.state.terminal.view(Panel::Shells).shown() && s.state.terminal.focused());
        assert_eq!(tab(&s, id).label(), "Test: foo_test.rb");
        assert_eq!(tab(&s, id).reuse(), Some("tests"));
        assert!(tab(&s, id).exit().is_none());
        settle(&mut s, |s| tab(s, id).exit().is_some());
        let finished = tab(&s, id);
        assert_eq!(finished.exit(), Some(terminal::Exit { code: Some(3), signal: None }));
        assert_eq!(finished.status(), "Exited with status 3");
        assert_eq!(finished.generation(), generation);
        assert!(!finished.running());
        assert!(text(&s).contains("out-env-reached"), "{}", text(&s));
        assert!(s.disabled(CommandId::FindTerminal).is_none(), "a finished program keeps its history");

        s.dispatch(Command::Terminal(T::Restart));
        assert!(tab(&s, id).exit().is_none());
        assert_ne!(tab(&s, id).generation(), generation);
        settle(&mut s, |s| tab(s, id).exit().is_some());
        assert_eq!(std::fs::read_to_string(dir.path().join("runs")).unwrap(), "ran\nran\n");
        assert_eq!(tab(&s, id).program().map(|p| p.label.as_str()), Some("  Test:\nfoo_test.rb "));
        assert_eq!(tab(&s, id).exit().and_then(|e| e.code), Some(3));
        assert!(tab(&s, shell).program().is_none());
    }

    #[test]
    fn terminal_program_reuse_refuses_a_running_tab_and_replaces_a_finished_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        let first = sh(dir.path(), "printf 'first-run'; printf '%s' $$ > leader; exec sleep 1000", "Tests");
        let (id, _) = s.run_in_terminal(first, "tests", Panel::Shells).unwrap();
        settle(&mut s, |s| {
            text(s).contains("first-run")
                && std::fs::read_to_string(dir.path().join("leader")).is_ok_and(|pid| !pid.is_empty())
        });
        let leader = std::fs::read_to_string(dir.path().join("leader")).unwrap();
        let generation = tab(&s, id).generation();
        let refused = s.run_in_terminal(sh(dir.path(), "exit 0", "Other"), "tests", Panel::Shells).unwrap_err();
        assert!(refused.contains("still running; stop it first"), "{refused}");
        assert_eq!(s.state.terminal.tabs.len(), 1);
        assert_eq!(tab(&s, id).generation(), generation);
        assert_eq!(tab(&s, id).label(), "Tests");
        assert!(tab(&s, id).running());

        // Another key gets its own tab; an empty key never reuses one.
        let (other, _) = s.run_in_terminal(sh(dir.path(), "exit 0", "Other"), "other", Panel::Shells).unwrap();
        let (unkeyed, _) = s.run_in_terminal(sh(dir.path(), "exit 0", "Unkeyed"), "", Panel::Shells).unwrap();
        let (unkeyed_again, _) = s.run_in_terminal(sh(dir.path(), "exit 0", "Unkeyed"), "", Panel::Shells).unwrap();
        assert_eq!(s.state.terminal.tabs.len(), 4);
        assert!(other != id && unkeyed != unkeyed_again);
        assert!(s.run_in_terminal(sh(dir.path(), "", ""), "x", Panel::Shells).is_ok());
        let mut empty = sh(dir.path(), "", "");
        empty.program = std::ffi::OsString::new();
        assert!(s.run_in_terminal(empty, "y", Panel::Shells).is_err());
        assert_eq!(tab(&s, s.state.terminal.active_id().unwrap()).label(), "sh");

        // Stop asks first, as for a shell, and ends the program.
        s.dispatch(Command::Terminal(T::Activate(id)));
        s.dispatch(Command::Terminal(T::Stop));
        let ticket = s.state.terminal.prompt().unwrap().ticket;
        s.dispatch(Command::Terminal(T::Confirm { ticket, accept: true }));
        settle(&mut s, |s| !s.terminal_awaiting(id) && tab(s, id).exit().is_some());
        assert!(!PathBuf::from(format!("/proc/{}", leader.trim())).exists(), "the stopped program was not reaped");
        assert_eq!(tab(&s, id).exit().and_then(|e| e.signal), Some(1));
        assert_eq!(tab(&s, id).status(), "Stopped");

        s.dispatch(Command::Terminal(T::Activate(other)));
        let (reused, _) = s.run_in_terminal(sh(dir.path(), "printf 'second-run'", "Tests again"), "tests", Panel::Shells).unwrap();
        assert_eq!(reused, id);
        assert_eq!(s.state.terminal.tabs.len(), 5);
        assert_eq!(s.state.terminal.active().unwrap().id, id);
        assert!(s.state.terminal.focused());
        assert_eq!(tab(&s, id).label(), "Tests again");
        assert_ne!(tab(&s, id).generation(), generation);
        assert!(tab(&s, id).frame().is_none() && tab(&s, id).exit().is_none());
        settle(&mut s, |s| tab(s, id).exit().is_some() && text(s).contains("second-run"));
        assert!(text(&s).contains("second-run") && !text(&s).contains("first-run"), "{}", text(&s));
        assert!(tab(&s, id).exit().unwrap().success());
    }

    /// Two shells and two agents that wait, the second agent with the keys.
    #[cfg(feature = "ai")]
    fn two_panels(dir: &Path) -> (Session, [Id; 2], [Id; 2]) {
        let mut s = session(dir);
        s.state.settings.ai_features = true;
        let shells = ["build", "serve"].map(|label| s.run_in_terminal(sh(dir, "exec cat", label), "", Panel::Shells).unwrap().0);
        let agents = [(); 2].map(|()| { s.run_agent(sh(dir, "exec cat", "Claude Code"), "agent: claude"); s.state.terminal.active_id().unwrap() });
        settle(&mut s, |s| s.state.terminal.tabs.iter().all(|t| t.running && t.frame.is_some()));
        (s, shells, agents)
    }
    #[cfg(feature = "ai")]
    fn labels(s: &Session, panel: Panel) -> Vec<&str> { s.state.terminal.view(panel).tabs().map(|t| t.label()).collect() }

    #[cfg(feature = "ai")]
    #[test]
    fn the_agents_have_a_panel_of_their_own_with_its_own_tab_in_front() {
        let dir = tempfile::tempdir().unwrap();
        let (mut s, shells, agents) = two_panels(dir.path());
        let has_keys = |s: &Session| s.state.terminal.focused().then(|| s.state.terminal.active().unwrap().id());
        let front = |s: &Session, panel| s.state.terminal.view(panel).active().map(|t| t.id());
        assert_eq!((labels(&s, Panel::Shells), labels(&s, Panel::Agents)), (vec!["build", "serve"], vec!["Claude Code", "Claude Code 2"]));
        assert_eq!(has_keys(&s), Some(agents[1]));
        for wanted in [agents[0], agents[1]] {
            s.dispatch(Command::Terminal(T::Next { backwards: false }));
            assert_eq!((has_keys(&s), front(&s, Panel::Shells)), (Some(wanted), Some(shells[1])), "the next tab of the same panel");
        }
        s.dispatch(Command::Terminal(T::Show(Panel::Shells)));
        s.dispatch(Command::Terminal(T::Next { backwards: true }));
        assert_eq!((has_keys(&s), front(&s, Panel::Agents)), (Some(shells[0]), Some(agents[1])));
        // A heading's buttons are about their own panel.
        for panel in [Panel::Shells, Panel::Agents] { assert_eq!(s.panel_disabled(panel, CommandId::NextTerminal), None); }

        // Its last tab closed, the agents' panel goes, and the keys are the editor's until the user takes them back.
        for agent in [agents[1], agents[0]] {
            s.dispatch(Command::Terminal(T::Activate(agent)));
            s.dispatch(Command::Terminal(T::Close));
            let ticket = s.state.terminal.prompt().unwrap().ticket;
            s.dispatch(Command::Terminal(T::Confirm { ticket, accept: true }));
        }
        assert!(!s.state.terminal.view(Panel::Agents).shown() && s.state.terminal.view(Panel::Shells).shown());
        assert_eq!((has_keys(&s), s.state.terminal.active().unwrap().id()), (None, shells[0]));
        assert!(s.panel_disabled(Panel::Agents, CommandId::CloseTerminal).is_some() && s.disabled(CommandId::CloseTerminal).is_none());
    }

    #[cfg(feature = "ai")]
    #[test]
    fn the_pointer_and_the_layout_reach_a_tab_that_has_no_keys() {
        let dir = tempfile::tempdir().unwrap();
        let (mut s, shells, agents) = two_panels(dir.path());
        s.dispatch(Command::Terminal(T::Show(Panel::Shells)));
        let columns = |s: &Session, id| tab(s, id).frame().unwrap().columns;
        let before = columns(&s, shells[1]);
        s.dispatch(Command::Terminal(T::At { id: agents[1], command: Box::new(T::Resize { columns: 47, rows: 9 }) }));
        settle(&mut s, |s| columns(s, agents[1]) == 47);
        assert_eq!((columns(&s, shells[1]), s.state.terminal.active_id()), (before, Some(shells[1])));
        // What either panel shows repaints, whoever has the keys; a tab behind another or a hidden panel does not.
        assert_eq!([shells[0], shells[1], agents[0], agents[1]].map(|id| s.state.terminal.in_front(id)), [false, true, false, true]);
        s.dispatch(Command::Terminal(T::Hide(Panel::Agents)));
        assert!(!s.state.terminal.in_front(agents[1]) && s.state.terminal.focused());
        s.dispatch(Command::Terminal(T::At { id: Id(u64::MAX), command: Box::new(T::Scroll { lines: 1, local: true }) }));
    }

    #[cfg(feature = "ai")]
    #[test]
    fn the_agent_panel_stands_at_the_side_the_user_moves_it_to() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        let run = |s: &mut Session, id| match s.terminal_action(id) { CatalogAction::Command(command) => { s.dispatch(command); } _ => panic!("{id:?}") };
        let room = |s: &mut Session, columns| { s.dispatch(Command::Terminal(T::Room(columns))); s.state.agent_dock() };
        s.dispatch(Command::Terminal(T::Dock(Side::Left)));
        assert!(!s.state.terminal.any_shown() && s.state.settings.layout.agent_side == Side::Right, "there is none while AI Features are off");
        s.state.settings.ai_features = true;
        assert_eq!(room(&mut s, 180), None);
        assert_eq!(s.disabled(CommandId::WidenAgentPanel), Some("The agent panel is hidden"));

        // At the right first, a third of the window; the bottom is for the Terminal panel, whose height there is nothing to change of.
        run(&mut s, CommandId::ShowAgentPanel);
        assert_eq!((s.state.agent_dock(), s.state.bottom_panels(true)), (Some((Side::Right, 60)), [false, false, false]));
        assert_eq!((s.disabled(CommandId::TallerTerminal), s.disabled(CommandId::WidenAgentPanel)), (Some("The terminal is hidden"), None));
        s.dispatch(Command::Terminal(T::New));
        assert_eq!((s.state.bottom_panels(true), s.state.bottom_panels(false)), ([true, false, false], [true, false, false]));
        assert_eq!(s.disabled(CommandId::TallerTerminal), None);

        // Moving it shows it, and the menu marks where it is.
        run(&mut s, CommandId::ShowAgentPanel); run(&mut s, CommandId::ShowAgentPanel);
        assert!(!s.state.terminal.view(Panel::Agents).shown());
        for (id, side) in [(CommandId::AgentPanelLeft, Side::Left), (CommandId::AgentPanelRight, Side::Right)] {
            run(&mut s, id);
            assert_eq!(s.state.agent_dock(), Some((side, 60)));
            assert_eq!([CommandId::AgentPanelLeft, CommandId::AgentPanelRight, CommandId::AgentPanelBottom].map(|of| s.state.setting(of) == Some(true)).iter().filter(|on| **on).count(), 1);
            assert_eq!(s.state.setting(id), Some(true));
        }

        // Both sides of the edge keep room to work in; a narrow window has the panels at the bottom, where the one used last shows.
        for (columns, share, wanted) in [(180, 50, 30), (180, 950, 140), (100, 333, 33), (100, 950, 60), (400, 500, 200)] {
            s.state.settings.layout.agent_permille = Some(share);
            assert_eq!(room(&mut s, columns), Some((Side::Right, wanted)), "{columns} at {share}");
        }
        assert_eq!(room(&mut s, 99), None);
        assert_eq!((s.state.bottom_panels(true), s.disabled(CommandId::WidenAgentPanel)), ([false, true, false], Some("The window is too narrow for a panel at its side")));
        for (id, says) in [(CommandId::AgentPanelBottom, false), (CommandId::AgentPanelRight, true)] {
            s.state.messages.clear();
            run(&mut s, id);
            assert_eq!(s.status_message().contains("once the window is 100 columns wide"), says);
        }
        // What is dragged to is what comes back.
        for columns in [100, 137, 180, 333] {
            room(&mut s, columns);
            for wide in [0, 29, 30, 31, columns / 2, columns - 40, columns] {
                s.state.settings.layout.agent_permille = s.state.agent_share(wide);
                assert_eq!(s.state.agent_dock(), Some((Side::Right, wide.clamp(30, columns - 40))), "{wide} of {columns}");
            }
        }
        for (from, wider, to) in [(60, true, 64), (60, false, 56), (31, false, 30), (293, true, 293)] {
            s.state.settings.layout.agent_permille = s.state.agent_share(from);
            s.state.settings.layout.agent_permille = s.state.agent_step(wider);
            assert_eq!(s.state.agent_dock(), Some((Side::Right, to)));
        }
        run(&mut s, CommandId::AgentPanelBottom);
        assert_eq!((s.state.agent_dock(), s.state.bottom_panels(true), s.state.bottom_panels(false)), (None, [true, true, false], [false, true, false]));
        assert_eq!(s.disabled(CommandId::NarrowAgentPanel), Some("The agent panel is at the bottom"));
        assert_eq!(s.agent_side_menu().len(), 3);
        // Sizes remembered before there was a side.
        let old: crate::session::Layout = serde_json::from_str(r#"{"terminal_permille":400}"#).unwrap();
        assert_eq!((old.agent_side, old.agent_permille, old.terminal_permille), (Side::Right, None, Some(400)));
    }

    #[cfg(feature = "ai")]
    #[test]
    fn an_empty_agent_panel_shows_without_taking_the_keys() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        s.dispatch(Command::Terminal(T::Show(Panel::Agents)));
        assert!(!s.state.terminal.any_shown(), "there is none while AI Features are off");
        s.state.settings.ai_features = true;
        s.dispatch(Command::Terminal(T::New));
        let run = |s: &mut Session, id| match s.terminal_action(id) { CatalogAction::Command(command) => { s.dispatch(command); } _ => panic!("{id:?}") };
        let visible = |s: &Session, both| Panel::ALL.map(|p| s.state.terminal.visible(p, both));
        run(&mut s, CommandId::ShowAgentPanel);
        assert!(!s.state.terminal.focused() && s.state.terminal.view(Panel::Agents).active().is_none());
        assert_eq!((visible(&s, true), visible(&s, false)), ([true, true, false], [false, true, false]), "in a narrow window the one used last");
        // The first press brings back the panel that another may cover, the next hides it.
        run(&mut s, CommandId::ShowTerminal);
        assert_eq!((visible(&s, true), visible(&s, false)), ([true, true, false], [true, false, false]));
        run(&mut s, CommandId::ShowTerminal);
        assert_eq!((visible(&s, true), visible(&s, false)), ([false, true, false], [false, true, false]));
        run(&mut s, CommandId::ShowAgentPanel);
        assert_eq!(visible(&s, true), [false, false, false]);
    }

    #[cfg(feature = "ai")]
    #[test]
    fn with_an_empty_agent_panel_open_the_commands_are_about_the_shell() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        s.state.settings.ai_features = true;
        let (shell, _) = s.run_in_terminal(sh(dir.path(), "exec cat", "shell"), "", Panel::Shells).unwrap();
        settle(&mut s, |s| tab(s, shell).running() && tab(s, shell).frame().is_some());
        s.dispatch(Command::Terminal(T::Show(Panel::Agents)));
        for id in [CommandId::PasteTerminalPath, CommandId::StopTerminal, CommandId::FindTerminal] { assert_eq!(s.disabled(id), None, "{id:?}"); }
        assert_eq!(s.panel_disabled(Panel::Agents, CommandId::StopTerminal), Some("The terminal is not running"), "its own heading's button is off");
        s.dispatch(Command::Terminal(T::Paste("pasted".into())));
        assert!(s.state.terminal.view(Panel::Shells).focused(), "what is pasted into takes the keys");
        settle(&mut s, |s| text(s).contains("pasted"));
    }

    #[cfg(feature = "ai")]
    #[test]
    fn find_ends_when_the_keys_go_to_the_other_panel() {
        let dir = tempfile::tempdir().unwrap();
        let (mut s, ..) = two_panels(dir.path());
        s.dispatch(Command::Terminal(T::Find));
        s.dispatch(Command::Terminal(T::Text("abc".into())));
        assert_eq!((s.state.terminal.view(Panel::Agents).find(), s.state.terminal.view(Panel::Shells).find()), (Some("abc"), None));
        s.dispatch(Command::Terminal(T::Hide(Panel::Shells)));
        assert_eq!(s.state.terminal.find(), Some("abc"), "the other panel's coming and going leaves it");
        s.dispatch(Command::Terminal(T::Show(Panel::Shells)));
        assert_eq!(s.state.terminal.find(), None);
    }

    #[test]
    fn terminal_close_confirmation_is_fenced_to_the_original_tab_and_restart_generation() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        s.dispatch(Command::Terminal(T::New));
        let first = s.state().terminal().active().unwrap().id();
        let generation = s.state().terminal().active().unwrap().generation;
        s.dispatch(Command::Terminal(T::Close));
        let ticket = s.state().terminal().prompt().unwrap().ticket;
        s.dispatch(Command::Terminal(T::New));
        let second = s.state().terminal().active().unwrap().id();
        s.dispatch(Command::Terminal(T::Confirm {
            ticket,
            accept: true,
        }));
        assert_eq!(s.state().terminal().tabs().len(), 1);
        assert_eq!(s.state().terminal().active().unwrap().id(), second);
        s.dispatch(Completion::TerminalStarted {
            id: first,
            generation,
            result: Err("stale startup".into()),
        });
        assert!(!s.status_details().contains("stale startup"));
        s.dispatch(Command::Terminal(T::Stop));
        let ticket = s.state().terminal().prompt().unwrap().ticket;
        s.dispatch(Command::Terminal(T::Confirm {
            ticket,
            accept: false,
        }));
        assert!(s.state().terminal().active().unwrap().starting());
        s.dispatch(Command::Terminal(T::Stop));
        let ticket = s.state().terminal().prompt().unwrap().ticket;
        s.dispatch(Command::Terminal(T::Confirm {
            ticket,
            accept: true,
        }));
        settle(&mut s, |s| !s.terminal_awaiting(second));
        s.dispatch(Command::Terminal(T::Restart));
        let before = s.state().terminal().active().unwrap().generation;
        s.dispatch(Completion::TerminalStarted {
            id: second,
            generation: before - 1,
            result: Err("old generation".into()),
        });
        assert!(s.state().terminal().active().unwrap().starting());
        assert!(s.state().terminal().active().unwrap().error().is_none());
    }

    #[test]
    fn terminal_window_close_waits_for_all_terminal_and_draft_consent() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        s.dispatch(Command::NewDocument);
        s.dispatch(Command::InsertText {
            text: "retain draft".into(),
            kind: crate::text::EditKind::Typing,
        });
        s.dispatch(Command::Terminal(T::New));
        let mut coordinator = crate::close::CloseCoordinator::default();
        coordinator.register(s.id());
        coordinator.begin(&mut [&mut s]);
        assert!(matches!(
            coordinator.progress(&mut [&mut s]),
            crate::close::Progress::Pending(_)
        ));
        let ticket = s.state().terminal().prompt().unwrap().ticket;
        s.dispatch(Command::Terminal(T::Confirm {
            ticket,
            accept: true,
        }));
        assert!(matches!(
            coordinator.progress(&mut [&mut s]),
            crate::close::Progress::Pending(_)
        ));
        let prompt = s.close_prompt().unwrap();
        s.dispatch(Command::ChooseClose {
            ticket: prompt.ticket,
            buffer: prompt.buffer,
            choice: crate::close::Choice::Cancel,
        });
        assert_eq!(
            coordinator.progress(&mut [&mut s]),
            crate::close::Progress::Cancelled
        );
        assert!(!s.closed());
        assert_eq!(
            s.state()
                .current_source()
                .unwrap()
                .copy_range(0..12)
                .unwrap(),
            "retain draft"
        );
        coordinator.begin(&mut [&mut s]);
        let ticket = s.state().terminal().prompt().unwrap().ticket;
        s.dispatch(Command::Terminal(T::Confirm {
            ticket,
            accept: false,
        }));
        assert_eq!(
            coordinator.progress(&mut [&mut s]),
            crate::close::Progress::Cancelled
        );
        assert!(!s.closed());
    }

    #[test]
    fn terminal_source_send_uses_unsaved_selection_without_writing_or_changing_undo() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        let source = dir.path().join("query.sql");
        let captured = dir.path().join("capture");
        std::fs::write(&source, "saved\n").unwrap();
        s.dispatch(Command::Open(source.clone()));
        settle(&mut s, |s| s.state().current_source().is_some());
        s.dispatch(Command::SelectAll);
        s.dispatch(Command::InsertText {
            text: "select 1;\nselect 2;".into(),
            kind: crate::text::EditKind::Paste,
        });
        s.dispatch(Command::SelectAll);
        s.dispatch(Command::Terminal(T::New));
        settle(&mut s, |s| {
            s.state()
                .terminal()
                .active()
                .is_some_and(|t| t.running() && t.frame().is_some())
        });
        let expected = b"\x1b[200~select 1;\nselect 2;\x1b[201~";
        let setup = format!(
            "stty -echo -icanon; printf '\\033[?2004hready_%s' paste; dd bs=1 count={} of='{}' 2>/dev/null; printf 'finished_%s' paste\n",
            expected.len(),
            captured.display()
        );
        s.dispatch(Command::Terminal(T::Text(setup)));
        settle(&mut s, |s| text(s).contains("ready_paste"));
        let crate::actions::CatalogAction::Command(command) =
            s.action(CommandId::SendSelectionToTerminal)
        else {
            panic!("selected draft can be sent")
        };
        s.dispatch(command);
        settle(&mut s, |s| text(s).contains("finished_paste"));
        assert_eq!(std::fs::read(captured).unwrap(), expected);
        assert_eq!(std::fs::read(&source).unwrap(), b"saved\n");
        let tab = s.state().active().unwrap().id();
        s.dispatch(Command::Undo { tab });
        assert_eq!(
            s.state()
                .current_source()
                .unwrap()
                .copy_range(0..6)
                .unwrap(),
            "saved\n"
        );
        assert!(
            !s.state()
                .activity_log()
                .iter()
                .any(|line| line.contains("select 2;"))
        );
    }

    #[test]
    fn terminal_final_view_close_waits_for_ignoring_jobs_and_reaps_before_committing() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        let owned = dir.path().join("owned-pids");
        s.dispatch(Command::Terminal(T::New));
        settle(&mut s, |s| {
            s.state()
                .terminal()
                .active()
                .is_some_and(|t| t.running() && t.frame().is_some())
        });
        s.dispatch(Command::Terminal(T::Text(format!("trap '' HUP TERM; sleep 60 & printf '%s %s' \"$$\" \"$!\" > '{}'; printf 'ready_%s' closing\n", owned.display()))));
        settle(&mut s, |s| text(s).contains("ready_closing"));
        let pids = std::fs::read_to_string(&owned)
            .unwrap()
            .split_whitespace()
            .map(|p| p.parse::<u32>().unwrap())
            .collect::<Vec<_>>();
        let mut coordinator = crate::close::CloseCoordinator::default();
        coordinator.register(s.id());
        coordinator.begin(&mut [&mut s]);
        let ticket = s.state().terminal().prompt().unwrap().ticket;
        s.dispatch(Command::Terminal(T::Confirm {
            ticket,
            accept: true,
        }));
        assert!(
            matches!(
                coordinator.progress(&mut [&mut s]),
                crate::close::Progress::Pending(_)
            ),
            "close must await cleanup acknowledgement"
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            while let Ok(c) = s.completions().try_recv() {
                s.dispatch(c);
            }
            if matches!(
                coordinator.progress(&mut [&mut s]),
                crate::close::Progress::Committed(_)
            ) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "close never acknowledged cleanup"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(s.closed());
        assert!(
            !PathBuf::from(format!("/proc/{}", pids[0])).exists(),
            "owned shell was not reaped before application exit"
        );
        if let Ok(stat) = std::fs::read_to_string(format!("/proc/{}/stat", pids[1])) {
            assert_eq!(
                stat.rsplit_once(')').unwrap().1.split_whitespace().next(),
                Some("Z"),
                "attached job survived application close"
            );
        }
    }

    #[test]
    fn terminal_quit_all_cancel_keeps_previously_approved_windows_running() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = session(&dir.path().join("a"));
        let mut b = session(&dir.path().join("b"));
        a.dispatch(Command::Terminal(T::New));
        b.dispatch(Command::Terminal(T::New));
        let mut coordinator = crate::close::CloseCoordinator::default();
        coordinator.register(a.id());
        coordinator.register(b.id());
        coordinator.begin(&mut [&mut a, &mut b]);
        let ticket = a.state().terminal().prompt().unwrap().ticket;
        a.dispatch(Command::Terminal(T::Confirm {
            ticket,
            accept: true,
        }));
        assert!(matches!(
            coordinator.progress(&mut [&mut a, &mut b]),
            crate::close::Progress::Pending(_)
        ));
        assert!(
            a.state()
                .terminal()
                .active()
                .is_some_and(|t| t.running() || t.starting()),
            "another window has not consented; earlier terminal must keep running"
        );
        let ticket = b.state().terminal().prompt().unwrap().ticket;
        b.dispatch(Command::Terminal(T::Confirm {
            ticket,
            accept: false,
        }));
        assert_eq!(
            coordinator.progress(&mut [&mut a, &mut b]),
            crate::close::Progress::Cancelled
        );
        assert!(
            a.state()
                .terminal()
                .active()
                .is_some_and(|t| t.running() || t.starting())
        );
        assert!(a.terminals.stopping.is_empty());
        assert!(!a.closed() && !b.closed());
    }

    #[test]
    fn terminal_running_session_does_not_block_closing_an_editor_tab() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        s.dispatch(Command::NewDocument);
        let file = s.state().active().unwrap().id();
        s.dispatch(Command::Terminal(T::New));
        s.dispatch(Command::CloseTab(file));
        assert!(s.state().tabs().is_empty());
        assert!(
            s.state()
                .terminal()
                .active()
                .is_some_and(|t| t.running() || t.starting())
        );
        assert!(!s.closed());
    }

    #[test]
    fn terminal_close_after_reactor_failure_does_not_wait_for_another_wake() {
        let dir = tempfile::tempdir().unwrap(); let mut s = session(dir.path());
        s.dispatch(Command::Terminal(T::New));
        settle(&mut s, |s| s.state().terminal().active().is_some_and(|t| t.running() && t.frame().is_some()));
        s.dispatch(Command::Terminal(T::Text("stty raw -echo; i=0; while [ \"$i\" -lt 100000 ]; do printf '\\033[6n'; i=$((i+1)); done; sleep 60\n".into())));
        settle(&mut s, |s| s.state().terminal().active().is_some_and(|t| !t.running() && t.error().is_some()));
        let id = s.state().terminal().active().unwrap().id();
        assert!(s.terminals.processes.get(&id).unwrap().finished());
        s.dispatch(Command::Terminal(T::Close));
        assert!(s.terminals.stopping.is_empty(), "an already finished worker cannot send another acknowledgement");
        let mut c = crate::close::CloseCoordinator::default(); c.register(s.id()); c.begin(&mut [&mut s]);
        assert!(matches!(c.progress(&mut [&mut s]), crate::close::Progress::Committed(_)));
    }
}
