//! Sketch's orchestration, the same for both adapters: **Sketch for Case…** on the method at the caret opens the
//! Sketch panel on that method, and a worker fills its strip with Cases from the method's parameters, branches and
//! callers. A picked Case (a chip, or one typed in the picker that `Other…` opens) is asked like a Lineage question (the project's rules choose the Agent, a cached Sketch still matching the
//! code is shown at once, else the Context Pack is gathered, confirmed on first send and the Agent run with Lenz's
//! tools). Lenz proves from branches on the Case's subject which lines cannot run, apart from the model's fades. A
//! last refused attempt is kept with its unresolved lines Claimed. **Compare Cases…** makes the chips pick a second
//! Case, and lines the two Sketches up. Work for an older request, a dismissed picker, Cancel or Close is dropped by its request
//! number; editing the method's file clears the selected line and marks lines whose Origins changed. **Sketch Class
//! for State…** does the same for the class (module, Bash file) at the caret: its states come from its fields and
//! what its code assigns them, and the Sketch retells each method that runs in that state.
use super::*;
use std::collections::HashMap;
use crate::agent::context::{Ask as PackAsk, Wanted};
use crate::agent::lineage::{Origin, Status};
use crate::agent::sketch::{Case, Cases, OriginalLine, Pick, Picker, Run, Scope, SketchView};
use crate::text::SnapshotKey;
use lenz_agent::ask::{self, Place, Runner};
use lenz_agent::cache::{self, Cache, Cached, Model};
use lenz_agent::config::{Agent, Feature};
use lenz_agent::context::Part;
use lenz_agent::live::Given;
use lenz_agent::result::{Anchor, Fresh, Lines};
use lenz_agent::result::sketch::Sketch;
use lenz_agent::run::{Ending, Outcome, Progress};
use lenz_agent::tools::{Cancel, Submitted, Task, Toolbox};
use lenz_content::field_edit;

/// Why Sketch for Case… cannot start: the caret is not inside a function or method.
pub const NO_METHOD: &str = "Put the caret inside a method or function";
/// Why Sketch Class for State… cannot start: the caret is not inside a class or module (outside Bash).
pub const NO_CLASS: &str = "Put the caret inside a class or module";
const NO_SKETCH: &str = "Sketch a method for a Case first";
const NO_PANEL: &str = "No Lineage or Sketch is open";
const NOT_SHOWN: &str = "Compare Cases needs a Sketch shown";
const BUSY: &str = "Wait for the Sketch to finish";
const NOT_COMPARING: &str = "Not comparing Cases";
const NOT_RUNNING: &str = "No Sketch is running";

/// A Sketch command, the same from both adapters' menus, keys and clicks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SketchCommand {
    /// Open the panel on the method at the caret, with its Cases to pick from; or (`compare`) make the shown
    /// Sketch's chips pick the Case to compare with.
    Open { compare: bool },
    /// Open the panel on the class (module, Bash file) at the caret, with its states.
    OpenClass,
    /// A chip of the strip: ask its Case, type another, or start or end a Compare.
    Pick(Pick),
    /// Put the keys on chip `i` of the strip (clamped), or back in the list.
    Chip(Option<usize>),
    Picker(PickerCommand),
    /// Ask a Case: of the picker's method, else the open panel's, else the method at the caret; or (`compare`) as the
    /// second Case.
    Ask { case: Case, compare: bool },
    /// Select a line of a run's Sketch and open its Origins.
    Select { run: usize, line: usize },
    /// Drop the second Case.
    EndCompare,
    Cancel,
    Close,
}

/// The Case picker's controls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerCommand {
    Up,
    Down,
    /// Select a row: a proposal, or the typed Case after them.
    Row(usize),
    /// Ask the selected row's Case.
    Choose,
    /// Edit the typed Case; it selects the typed row.
    Edit(field_edit::Command),
    Dismiss,
}

/// What a Sketch worker reports.
pub enum SketchEvent {
    /// The picker's proposals, or why there are none.
    Proposed(Result<crate::agent::cases::Proposed, String>),
    /// A cached Sketch that still matches the code, and the lines Lenz proved cannot run.
    Cached { hit: Box<cache::Hit>, proven: Vec<Lines> },
    /// The Context Pack, rendered, what it holds in a sentence for the confirmation, and the proven lines.
    Packed { pack: Vec<Part>, summary: String, proven: Vec<Lines> },
    Progress(Progress),
    /// The run ended; `kept` is the last refused attempt, checked again with its unresolved lines Claimed.
    Finished { outcome: Box<Outcome>, model: Model, limit: u64, kept: Option<Sketch> },
    Failed(String),
}

/// How Sketch asks: the Agents in `agents.toml` unless a test gives a script, and where answers are cached.
pub(super) struct SketchEnv {
    runner: Arc<dyn Runner>,
    /// None: nothing is cached (tests that give no folder of their own).
    cache_root: Option<PathBuf>,
    /// Stops the runs' work.
    pub(super) cancel: Cancel,
    /// Stops the picker's work.
    picker_cancel: Cancel,
    next: u64,
    /// Each run's method text when asked, to refuse a result once it changed.
    asked: HashMap<u64, String>,
    /// The method's file as the selection and freshness were last checked.
    seen: Option<SnapshotKey>,
    #[cfg(any(test, feature = "test-support"))]
    packs: Vec<String>,
}

impl SketchEnv {
    pub(super) fn user(runner: Arc<dyn Runner>) -> SketchEnv {
        let cache_root = if cfg!(any(test, feature = "test-support")) { None } else { cache::root() };
        SketchEnv { runner, cache_root, cancel: Cancel::default(), picker_cancel: Cancel::default(), next: 0, asked: HashMap::new(), seen: None,
            #[cfg(any(test, feature = "test-support"))]
            packs: Vec::new() }
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Stops the runs' work and numbers the next run.
    fn restart(&mut self) -> u64 {
        self.cancel.cancel();
        self.cancel = Cancel::default();
        self.asked.clear();
        self.number()
    }

    /// Stops the picker's work and numbers the next picker.
    fn restart_picker(&mut self) -> u64 {
        self.picker_cancel.cancel();
        self.picker_cancel = Cancel::default();
        self.number()
    }
}

fn model_of(agent: &Agent) -> Model {
    Model { agent: agent.id.clone(), model: agent.model.clone().unwrap_or_else(|| "default".into()) }
}

fn command_of(id: CommandId) -> Option<SketchCommand> {
    Some(match id {
        CommandId::SketchCase => SketchCommand::Open { compare: false },
        CommandId::SketchClass => SketchCommand::OpenClass,
        CommandId::SketchCompare => SketchCommand::Open { compare: true },
        CommandId::SketchEndCompare => SketchCommand::EndCompare,
        CommandId::CancelSketch => SketchCommand::Cancel,
        CommandId::CloseSketch => SketchCommand::Close,
        _ => return None,
    })
}

/// Whether the open panel's unit is the one found at the caret, though a read placed it more exactly (a Rust type's
/// struct with its impl, a Bash file without its last empty line).
fn holds(open: &Anchor, found: &Anchor) -> bool {
    open.file == found.file && open.symbol == found.symbol && open.start <= found.end && found.start <= open.end
}

/// The chip the keys start on: the shown Case's (while comparing, the compared one's), else the first.
fn shown_chip(view: &SketchView) -> usize {
    view.strip().chips.iter().position(|c| c.state == crate::agent::sketch::ChipState::Shown).unwrap_or(0)
}

/// The question asked of the Agent: a method for a Case, or a class for a state.
fn question(scope: Scope, unit: &Anchor, label: &str, case: &Case) -> String {
    match scope {
        Scope::Method => ask::sketch_question(unit, label, case),
        Scope::Class => ask::class_sketch_question(unit, label, case),
    }
}

/// The lines `start..=end` (counted from 1) of `snapshot`, joined by `\n`.
fn lines_text(snapshot: &crate::text::TextSnapshot, start: u32, end: u32) -> Option<String> {
    let first = snapshot.line_range(start.saturating_sub(1) as usize)?;
    let last = snapshot.line_range(end.saturating_sub(1) as usize)?;
    snapshot.copy_range(first.start..last.end)
}

impl State {
    /// Lines `from..from + count` of the Sketch's unit as its open document reads now, for the panel's Original
    /// column: each with its fade for the shown Case and whether the selected Sketch line came from it. `None` when
    /// no tab holds the unit's file. Only the asked lines are read.
    pub fn sketch_original(&self, from: usize, count: usize) -> Option<Vec<OriginalLine>> {
        let view = self.sketch.as_ref()?;
        let path = lenz_agent::tools::project_path(self.project.as_ref()?.root(), &view.unit.file).ok()?;
        let source = self.source(self.tabs.iter().find(|t| t.source == path)?.id)?;
        let (faded, origins) = (view.faded_lines(), view.origins());
        let first = view.unit.start.saturating_add(from.min(u32::MAX as usize) as u32);
        let last = view.unit.end.min(first.saturating_add(count.min(u32::MAX as usize) as u32).saturating_sub(1));
        Some((first..=last).filter_map(|number| {
            let text = source.line_range(number.saturating_sub(1) as usize).and_then(|r| source.copy_range(r))?;
            let text = text.trim_end_matches(['\n', '\r']).replace('\t', "    ");
            let fade = faded.binary_search_by_key(&number, |(n, _)| *n).ok().and_then(|i| faded.get(i)).map(|(_, by)| *by);
            Some(OriginalLine { number, text, fade, lit: origins.iter().any(|l| l.start <= number && number <= l.end) })
        }).collect())
    }
}

impl Session {
    /// Ask Sketch through this runner and cache folder instead of the Agents in `agents.toml` and the user's cache.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_sketch_env(&mut self, runner: Arc<dyn Runner>, cache_root: Option<PathBuf>) {
        self.sketch_env.runner = runner;
        self.sketch_env.cache_root = cache_root;
    }

    /// The Context Packs Sketch questions sent, in order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn sketch_packs_for_test(&self) -> &[String] { &self.sketch_env.packs }

    /// Drops the Packs kept for tests, so a long probe measures only what a release build keeps.
    #[cfg(test)]
    pub(crate) fn forget_sketch_packs_for_test(&mut self) { self.sketch_env.packs = Vec::new(); }

    /// The command a Sketch menu item runs.
    pub(crate) fn sketch_command_of(id: CommandId) -> Option<SketchCommand> { command_of(id) }

    /// What a key does in the open Case picker, the same in both adapters; `None` when it ignores the key (it still
    /// keeps it from the windows behind).
    pub fn case_picker_key(&self, key: &field_edit::Key) -> Option<Command> {
        self.state.case_picker.as_ref()?;
        let picker = |c: PickerCommand| Some(Command::Sketch(SketchCommand::Picker(c)));
        match key.name {
            "escape" => picker(PickerCommand::Dismiss),
            "up" => picker(PickerCommand::Up),
            "down" => picker(PickerCommand::Down),
            "enter" => picker(PickerCommand::Choose),
            _ => key.command().and_then(|c| picker(PickerCommand::Edit(c))),
        }
    }

    /// What a key does in the Sketch panel, the same in both adapters; `None` when the panel has no use for it. The
    /// keys are on a chip of the strip or in the list, which shows `page` rows: Down leaves the chips for the list, Up
    /// on its first row goes back.
    pub fn sketch_key(&self, key: &field_edit::Key, page: usize) -> Option<Command> {
        let view = self.state.sketch.as_ref()?;
        let plain = !(key.control || key.command || key.alt);
        let sketch = |c: SketchCommand| Some(Command::Sketch(c));
        match key.name {
            "escape" => return sketch(SketchCommand::Close),
            "c" if plain => return sketch(SketchCommand::Pick(Pick::Compare)),
            "n" if plain => return sketch(SketchCommand::Chip(Some(shown_chip(view)))),
            _ => {}
        }
        let rows = view.list();
        let at = view.selected_row(&rows);
        if let Some(chip) = view.chip {
            return match key.name {
                "left" => sketch(SketchCommand::Chip(Some(chip.saturating_sub(1)))),
                "right" => sketch(SketchCommand::Chip(Some(chip + 1))),
                "home" => sketch(SketchCommand::Chip(Some(0))),
                "end" => sketch(SketchCommand::Chip(Some(usize::MAX))),
                "enter" | "space" => sketch(SketchCommand::Pick(view.strip().chips.get(chip)?.pick)),
                "down" if at.is_some() => sketch(SketchCommand::Chip(None)),
                "down" => view.select_row(&rows, 0, false).and_then(sketch),
                _ => None,
            };
        }
        // Left and Right pick a side of a Compare; the other keys keep the side the selection is on.
        let right = view.selected.is_some_and(|(run, _)| run == 1);
        let last = rows.len().saturating_sub(1);
        let (to, right) = match key.name {
            "up" if at.is_none_or(|at| at == 0) => return sketch(SketchCommand::Chip(Some(shown_chip(view)))),
            "up" => (at.map_or(0, |at| at.saturating_sub(1)), right),
            "down" => (at.map_or(0, |at| at + 1), right),
            "pageup" => (at.map_or(0, |at| at.saturating_sub(page)), right),
            "pagedown" => (at.map_or(0, |at| at.saturating_add(page)), right),
            "home" => (0, right),
            "end" => (last, right),
            "enter" => (at.unwrap_or(0), right),
            "left" => (at.unwrap_or(0), false),
            "right" => (at.unwrap_or(0), true),
            _ => return None,
        };
        view.select_row(&rows, to.min(last), right).and_then(sketch)
    }

    /// The method (or, for [`Scope::Class`], the class) at the caret of the active project file.
    fn sketch_target(&self, scope: Scope) -> Result<(Anchor, String), &'static str> {
        use super::lineage_work::{NO_PROJECT, NO_PROJECT_FILE};
        let project = self.state.project.as_ref().ok_or(NO_PROJECT)?;
        let tab = self.state.active().ok_or(NO_PROJECT_FILE)?;
        let view = self.state.view(tab.id).ok_or(NO_PROJECT_FILE)?;
        let file = crate::agent::lineage::project_file(project.root(), &tab.source).ok_or(NO_PROJECT_FILE)?;
        let missing = if scope == Scope::Class { NO_CLASS } else { NO_METHOD };
        let caret = view.tab().selection().ok_or(missing)?;
        let line = view.snapshot().line_of(caret.head) as u32;
        if scope == Scope::Class { return self.class_target(file, line, view.snapshot()); }
        let found = self.state.index.function_at(&file, line).ok_or(NO_METHOD)?;
        let name = found.decl.name.to_string();
        let unit = Anchor { file, start: found.decl.first_line + 1, end: found.decl.last_line + 1, symbol: Some(name.clone()) };
        Ok((unit, name))
    }

    /// The caret's line (0-based) in a file whose functions often have no name, where the index knows none: a route's
    /// handler may hold it, which [`Session::nameless_target`] finds.
    fn nameless_line(&self) -> Option<(String, u32, lenz_content::highlight::Language)> {
        if !matches!(self.sketch_target(Scope::Method), Err(NO_METHOD)) { return None; }
        let tab = self.state.active()?;
        let view = self.state.view(tab.id)?;
        let snapshot = view.snapshot();
        let language = snapshot.language().filter(|l| lenz_content::highlight::cases::has_nameless_functions(*l) && !snapshot.is_large())?;
        let file = crate::agent::lineage::project_file(self.state.project.as_ref()?.root(), &tab.source)?;
        Some((file, snapshot.line_of(view.tab().selection()?.head) as u32, language))
    }

    /// The function without a name at the caret. It parses the file, so only a command asks, and gives up after a fifth
    /// of a second.
    fn nameless_target(&self) -> Option<(Anchor, String)> {
        let (file, line, language) = self.nameless_line()?;
        let view = self.state.view(self.state.active()?.id)?;
        let text = view.snapshot().copy_range(0..view.snapshot().len_bytes())?;
        let until = std::time::Instant::now() + std::time::Duration::from_millis(200);
        let found = lenz_content::highlight::cases::function_at_while(language, text.into(), line, move || std::time::Instant::now() < until)?;
        Some((Anchor { file, start: found.lines.0 + 1, end: found.lines.1 + 1, symbol: found.name }, found.label))
    }

    /// The class, module or object holding `line` (0-based) of `file` (a Rust struct with its methods), or a whole Bash
    /// file.
    fn class_target(&self, file: String, line: u32, snapshot: &crate::text::TextSnapshot) -> Result<(Anchor, String), &'static str> {
        if let Some((found, (first, last))) = self.state.index.class_at(&file, line) {
            let name = crate::index::relation_name(&found.decl).into_owned();
            return Ok((Anchor { file, start: first + 1, end: last + 1, symbol: Some(name.clone()) }, name));
        }
        let first = snapshot.line_range(0).and_then(|r| snapshot.copy_range(r)).unwrap_or_default();
        let bash = lenz_content::highlight::detect(std::path::Path::new(&file), &first) == Some(lenz_content::highlight::Language::Bash);
        if !bash { return Err(NO_CLASS); }
        let lines = snapshot.line_count().max(1) as u32;
        let name = file.rsplit('/').next().unwrap_or(&file).to_owned();
        Ok((Anchor { file, start: 1, end: lines, symbol: None }, name))
    }

    pub(super) fn sketch_disabled(&self, id: CommandId) -> Option<&'static str> {
        let view = self.state.sketch.as_ref();
        if id == CommandId::FocusAgentPanel { return (view.is_none() && self.state.lineage.is_none() && self.state.chat_closed().is_none()).then_some(NO_PANEL); }
        match command_of(id)? {
            SketchCommand::Open { compare: false } => self.sketch_target(Scope::Method).err().filter(|_| self.nameless_line().is_none()),
            SketchCommand::OpenClass => self.sketch_target(Scope::Class).err(),
            SketchCommand::Open { compare: true } => {
                let view = view.ok_or(NO_SKETCH).ok();
                let Some(view) = view else { return Some(NO_SKETCH) };
                if view.running() { return Some(BUSY); }
                view.runs.first().and_then(|r| r.sketch.as_ref()).is_none().then_some(NOT_SHOWN)
            }
            SketchCommand::EndCompare => (!view.is_some_and(|v| v.comparing || v.runs.len() > 1)).then_some(NOT_COMPARING),
            SketchCommand::Cancel => {
                let busy = view.is_some_and(|v| v.running() || v.cases.loading) || self.state.case_picker.as_ref().is_some_and(|p| p.loading);
                (!busy).then_some(NOT_RUNNING)
            }
            SketchCommand::Close => view.is_none().then_some(NO_SKETCH),
            SketchCommand::Picker(_) | SketchCommand::Ask { .. } | SketchCommand::Select { .. } | SketchCommand::Pick(_) | SketchCommand::Chip(_) => None,
        }
    }

    pub(super) fn sketch(&mut self, command: SketchCommand) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        match command {
            SketchCommand::Open { compare } => {
                if let Some(id) = [CommandId::SketchCase, CommandId::SketchCompare].get(usize::from(compare))
                    && self.sketch_disabled(*id).is_some() { return Effect::default(); }
                self.sketch_open(compare, Scope::Method)
            }
            SketchCommand::OpenClass => {
                if self.sketch_disabled(CommandId::SketchClass).is_some() { return Effect::default(); }
                self.sketch_open(false, Scope::Class)
            }
            SketchCommand::Picker(command) => self.sketch_picker(command),
            SketchCommand::Chip(chip) => {
                let Some(view) = self.state.sketch.as_mut() else { return Effect::default() };
                let last = view.strip().chips.len().saturating_sub(1);
                let chip = chip.map(|i| i.min(last));
                if view.chip == chip { return Effect::default(); }
                view.chip = chip;
                repaint
            }
            SketchCommand::Pick(pick) => self.sketch_pick(pick),
            SketchCommand::Ask { case, compare } => {
                let open = self.state.sketch.as_ref().map(|v| (v.unit.clone(), v.label.clone(), v.scope));
                let target = if compare {
                    if self.sketch_disabled(CommandId::SketchCompare).is_some() { return Effect::default(); }
                    open
                } else {
                    self.state.case_picker.as_ref().map(|p| (p.unit.clone(), p.label.clone(), p.scope)).or(open)
                        .or_else(|| self.sketch_target(Scope::Method).ok().map(|(unit, label)| (unit, label, Scope::Method)))
                };
                let Some((unit, label, scope)) = target else { return Effect::default() };
                self.sketch_ask(unit, label, scope, case, compare)
            }
            SketchCommand::Select { run, line } => {
                let Some(view) = self.state.sketch.as_mut() else { return Effect::default() };
                if !view.select(run, line) { return Effect::default(); }
                view.chip = None;
                let (file, at) = (view.unit.file.clone(), view.origins().first().map(|l| l.start));
                let (Some(at), Some(root)) = (at, self.state.project.as_ref().map(|p| p.root().to_path_buf())) else { return repaint };
                let Ok(path) = lenz_agent::tools::project_path(&root, &file) else { return repaint };
                let effect = self.command(Command::OpenAt { path, at: lenz_content::goto::LineColumn { line: at, column: None } });
                self.sketch_env.seen = self.sketch_file_key();
                Effect { repaint: true, ..effect }
            }
            SketchCommand::EndCompare => {
                let Some(view) = self.state.sketch.as_mut().filter(|v| v.comparing || v.runs.len() > 1) else { return Effect::default() };
                let confirming = view.runs.iter().skip(1).any(|r| r.status == Status::Confirming);
                let dropped: Vec<u64> = view.runs.drain(1.min(view.runs.len())..).map(|r| r.request).collect();
                for request in dropped { self.sketch_env.asked.remove(&request); }
                if confirming { self.drop_consent(); }
                let Some(view) = self.state.sketch.as_mut() else { return repaint };
                view.comparing = false;
                view.comparison = None;
                if view.selected.is_some_and(|(run, _)| run > 0) { view.selected = None; }
                view.chip = view.chip.map(|_| shown_chip(view));
                repaint
            }
            SketchCommand::Cancel => {
                let mut changed = false;
                if let Some(picker) = self.state.case_picker.as_mut().filter(|p| p.loading) {
                    picker.loading = false;
                    picker.note = Some("Cancelled".into());
                    self.sketch_env.restart_picker();
                    changed = true;
                }
                if let Some(view) = self.state.sketch.as_mut().filter(|v| v.cases.loading) {
                    view.cases.loading = false;
                    view.cases.note = Some("Cancelled".into());
                    self.sketch_env.restart_picker();
                    changed = true;
                }
                let confirming = self.state.sketch.as_ref().is_some_and(|v| v.runs.iter().any(|r| r.status == Status::Confirming));
                if let Some(view) = self.state.sketch.as_mut().filter(|v| v.running()) {
                    for run in view.runs.iter_mut().filter(|r| r.status.running()) {
                        run.status = Status::Cancelled;
                        run.note("Cancelled".into());
                    }
                    self.sketch_env.restart();
                    if confirming { self.drop_consent(); }
                    changed = true;
                }
                if changed { repaint } else { Effect::default() }
            }
            SketchCommand::Close => self.close_sketch(),
        }
    }

    /// Closes the Sketch and its picker, stopping their work; nothing they were waiting for is shown.
    pub(super) fn close_sketch(&mut self) -> Effect {
        let picker = self.state.case_picker.take().is_some();
        if picker || self.state.sketch.is_some() { self.sketch_env.restart_picker(); }
        self.chat_keep_card();
        let Some(view) = self.state.sketch.take() else { return Effect { repaint: picker, ..Effect::default() } };
        self.sketch_env.restart();
        self.sketch_env.seen = None;
        if view.runs.iter().any(|r| r.status == Status::Confirming) { self.drop_consent(); }
        Effect { repaint: true, ..Effect::default() }
    }

    /// A Sketch first-send confirmation the user answered Cancel: nothing was sent.
    pub(super) fn sketch_consent_cancelled(&mut self) {
        let Some(view) = self.state.sketch.as_mut() else { return };
        let mut cancelled = false;
        for run in view.runs.iter_mut().filter(|r| r.status == Status::Confirming) {
            run.status = Status::Cancelled;
            run.note("Nothing was sent".into());
            cancelled = true;
        }
        if cancelled { self.sketch_env.restart(); }
    }

    /// Opens the panel on the unit at the caret (a method, or a class for its states) with its Cases to pick from,
    /// and gives its chips the keys; or (`compare`) makes the shown Sketch's chips pick the Case to compare with. The
    /// panel already open on that unit stays as it is.
    fn sketch_open(&mut self, compare: bool, scope: Scope) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        if compare {
            let Some(view) = self.state.sketch.as_mut() else { return Effect::default() };
            view.comparing = true;
            view.chip = Some(shown_chip(view));
            return repaint;
        }
        let found = self.sketch_target(scope).or_else(|why| (scope == Scope::Method).then(|| self.nameless_target()).flatten().ok_or(why));
        let (unit, label) = match found { Ok(found) => found, Err(why) => return self.command(Command::Notice(why.into())) };
        if let Some(view) = self.state.sketch.as_mut().filter(|v| v.scope == scope && holds(&v.unit, &unit)) {
            view.chip = Some(shown_chip(view));
            return repaint;
        }
        // One Agent panel at a time: the panel replaces an open Lineage, and the Sketch before it.
        self.close_lineage();
        self.close_sketch();
        let mut view = SketchView::chooser(unit, label, scope);
        view.id = self.sketch_env.number();
        view.chip = Some(0);
        self.state.sketch = Some(view);
        self.sketch_cases()
    }

    /// Starts reading the open panel's Cases: a method's from its parameters, branches and callers, or a class's
    /// states.
    fn sketch_cases(&mut self) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        let request = self.sketch_env.restart_picker();
        let workspace = self.agent_workspace();
        let Some(view) = self.state.sketch.as_mut() else { return Effect::default() };
        view.cases = Cases { loading: workspace.is_some(), request, ..Cases::default() };
        let Some(workspace) = workspace else { return repaint };
        let (unit, scope) = (view.unit.clone(), view.scope);
        let (tx, cancel) = (self.tx.clone(), self.sketch_env.picker_cancel.clone());
        let started = std::thread::Builder::new().name("sketch-cases".into()).spawn(move || {
            let event = SketchEvent::Proposed(match scope {
                Scope::Method => workspace.propose_cases(&unit, &cancel),
                Scope::Class => workspace.propose_states(&unit, &cancel),
            });
            let _ = tx.send_blocking(Completion::Sketch { request, event });
        });
        if started.is_err() { return self.sketch_done(request, SketchEvent::Proposed(Err("Lenz could not start a worker thread".into()))); }
        repaint
    }

    /// A chip of the open panel's strip; the keys are on it from then on. One that cannot go yet says why.
    fn sketch_pick(&mut self, pick: Pick) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        let Some(view) = self.state.sketch.as_mut() else { return Effect::default() };
        if let Some(at) = view.strip().chips.iter().position(|c| c.pick == pick) { view.chip = Some(at); }
        let compare = match pick {
            Pick::Case(_) => view.comparing,
            Pick::Other => view.comparing && !view.runs.is_empty(),
            Pick::Compare => !view.comparing && view.runs.len() < 2,
        };
        if compare && let Some(why) = self.sketch_disabled(CommandId::SketchCompare) { return self.command(Command::Notice(why.into())); }
        let Some(view) = self.state.sketch.as_ref() else { return Effect::default() };
        match pick {
            Pick::Case(i) => {
                let Some(case) = view.cases.proposals.get(i).map(|p| p.case.clone()) else { return Effect::default() };
                // A Case is not compared with itself.
                if compare && view.runs.first().is_some_and(|r| r.case == case) { return repaint; }
                let (unit, label, scope) = (view.unit.clone(), view.label.clone(), view.scope);
                self.sketch_ask(unit, label, scope, case, compare)
            }
            Pick::Compare if compare => self.sketch_open(true, view.scope),
            Pick::Compare => self.sketch(SketchCommand::EndCompare),
            Pick::Other => {
                // The picker for a typed Case: it lists what the strip does, and a Compare never lists the first Case.
                let mut picker = Picker::new(view.cases.request, view.unit.clone(), view.label.clone(), compare);
                picker.scope = view.scope;
                picker.subjects = view.cases.subjects.clone();
                picker.note = view.cases.note.clone();
                picker.loading = view.cases.loading;
                let first = view.runs.first().map(|r| r.case.clone());
                picker.proposals = view.cases.proposals.iter().filter(|p| !(compare && Some(&p.case) == first.as_ref())).cloned().collect();
                let subject = first.as_ref().map(|c| c.subject.clone()).or_else(|| picker.subjects.first().cloned());
                if let Some(subject) = subject.filter(|_| compare || picker.subjects.len() == 1) { picker.typed = format!("{subject} = "); }
                picker.selected = picker.typed_row();
                self.state.case_picker = Some(picker);
                repaint
            }
        }
    }

    fn sketch_picker(&mut self, command: PickerCommand) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        let Some(picker) = self.state.case_picker.as_mut() else { return Effect::default() };
        let rows = picker.typed_row() + 1;
        match command {
            PickerCommand::Up => { picker.selected = picker.selected.checked_sub(1).unwrap_or(rows - 1); repaint }
            PickerCommand::Down => { picker.selected = (picker.selected + 1) % rows; repaint }
            PickerCommand::Row(row) => { if row >= rows { return Effect::default(); } picker.selected = row; repaint }
            PickerCommand::Edit(edit) => {
                let mut text = picker.typed.clone();
                let outcome = picker.cursor.execute(&mut text, edit.first_line());
                picker.typed = text;
                picker.selected = picker.typed_row();
                Effect { repaint: true, copy: outcome.copy, ..Effect::default() }
            }
            // The proposals are the open panel's: its read goes on behind the picker.
            PickerCommand::Dismiss => {
                self.state.case_picker = None;
                repaint
            }
            PickerCommand::Choose => {
                let Ok(case) = picker.chosen() else { return Effect::default() };
                let Some(picker) = self.state.case_picker.take() else { return Effect::default() };
                if picker.compare && self.sketch_disabled(CommandId::SketchCompare).is_some() { return repaint; }
                self.sketch_ask(picker.unit, picker.label, picker.scope, case, picker.compare)
            }
        }
    }

    /// Asks `case` of `unit` (a method, or a class for [`Scope::Class`]): a new Sketch, or (`compare`) the second Case
    /// of the shown one.
    fn sketch_ask(&mut self, unit: Anchor, label: String, scope: Scope, case: Case, compare: bool) -> Effect {
        // The panel open on this unit stays, with its Cases and its card: only what it shows changes.
        let open = self.state.sketch.as_ref().is_some_and(|v| v.unit == unit && v.scope == scope);
        let request = if compare { self.sketch_env.number() } else {
            if self.state.sketch.as_ref().is_some_and(|v| v.runs.iter().any(|r| r.status == Status::Confirming)) { self.drop_consent(); }
            // One Agent panel at a time: a new Sketch replaces an open Lineage, and the Sketch before it.
            self.close_lineage();
            if !open { self.chat_keep_card(); }
            self.sketch_env.restart()
        };
        let run = Run::new(request, case.clone());
        let mut read_cases = false;
        let mut view = match self.state.sketch.take().filter(|_| compare || open) {
            Some(mut view) if compare => {
                for dropped in view.runs.drain(1.min(view.runs.len())..) { self.sketch_env.asked.remove(&dropped.request); }
                view.comparing = true;
                view
            }
            Some(mut view) => {
                view.runs.clear();
                view.comparing = false;
                view
            }
            None if compare => return Effect::default(),
            None => {
                let mut view = SketchView::chooser(unit.clone(), label, scope);
                view.id = self.sketch_env.number();
                read_cases = true;
                view
            }
        };
        view.runs.push(run);
        view.comparison = None;
        view.selected = None;
        view.chip = view.chip.map(|_| shown_chip(&view));
        self.state.sketch = Some(view);
        if read_cases { self.sketch_cases(); }
        self.chat_card();
        self.sketch_env.seen = self.sketch_file_key();
        let agent = match self.choose_agent(Feature::Sketch) {
            Ok(agent) => agent,
            Err(why) => return self.sketch_done(request, SketchEvent::Failed(why)),
        };
        let Some(workspace) = self.agent_workspace() else { return Effect::default() };
        if let Some(run) = self.state.sketch.as_mut().and_then(|v| v.run_of(request)) { run.note(format!("Gathering the code for {}", agent.id)); }
        if let Some(text) = self.sketch_unit_text(&unit) { self.sketch_env.asked.insert(request, text); }
        let (tx, cancel, cache_root) = (self.tx.clone(), self.sketch_env.cancel.clone(), self.sketch_env.cache_root.clone());
        let (model, budget, explores) = (model_of(&agent), ask::budget(&agent), ask::explores(&agent));
        let label = self.state.sketch.as_ref().map(|v| v.label.clone()).unwrap_or_default();
        let text = question(scope, &unit, &label, &case);
        let send = move |event| { let _ = tx.send_blocking(Completion::Sketch { request, event }); };
        let started = std::thread::Builder::new().name("sketch-pack".into()).spawn(move || {
            let proven = workspace.proven_lines(&unit, scope, &case, &cancel);
            if let Some(root) = cache_root {
                let mut cache = Cache::open(&root, workspace.root());
                let asked = cache::Ask::Sketch { unit: unit.clone(), subject: case.subject.clone(), value: case.value.clone() };
                if let Some(hit) = cache.get(&asked, &model, &workspace).filter(|h| h.fresh.all_current()) {
                    return send(SketchEvent::Cached { hit: Box::new(hit), proven });
                }
            }
            let why = if scope == Scope::Class { "the class to Sketch" } else { "the method to Sketch" };
            let wanted = Wanted { file: unit.file.clone(), lines: Lines { start: unit.start, end: unit.end }, why: why.into(), focus: None };
            let ask = PackAsk { text, target: Some(wanted), related: Vec::new() };
            send(match workspace.pack(&ask, budget, explores, &cancel) {
                Ok(pack) => SketchEvent::Packed { summary: crate::agent::context::sends(&pack, explores), pack: pack.parts, proven },
                Err(why) => SketchEvent::Failed(why),
            });
        });
        if started.is_err() { return self.sketch_done(request, SketchEvent::Failed("Lenz could not start a worker thread".into())); }
        Effect { repaint: true, ..Effect::default() }
    }

    /// A worker's report; one for an older request, a dismissed picker or a closed Sketch is dropped.
    pub(super) fn sketch_done(&mut self, request: u64, event: SketchEvent) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        if let SketchEvent::Proposed(found) = event {
            let Some(view) = self.state.sketch.as_mut().filter(|v| v.cases.request == request && v.cases.loading) else { return Effect::default() };
            view.cases.loading = false;
            match found {
                Ok(found) => {
                    // The read may place the unit more exactly; a Case already asked keeps the unit it was asked of.
                    if let Some(unit) = found.unit.filter(|_| view.runs.is_empty()) { view.unit = unit; }
                    view.cases.subjects = found.subjects;
                    view.cases.proposals = found.proposals;
                    view.cases.note = Some(found.note);
                }
                Err(why) => view.cases.note = Some(why),
            }
            view.chip = view.chip.map(|_| shown_chip(view));
            let (cases, unit, first) = (view.cases.clone(), view.unit.clone(), view.runs.first().map(|r| r.case.clone()));
            // The picker opened over the panel while it read lists the same Cases; a Compare never lists the first.
            if let Some(picker) = self.state.case_picker.as_mut().filter(|p| p.request == request && p.loading) {
                picker.loading = false;
                picker.unit = unit;
                picker.subjects = cases.subjects;
                picker.note = cases.note;
                picker.proposals = cases.proposals.into_iter().filter(|p| !(picker.compare && Some(&p.case) == first.as_ref())).collect();
                picker.selected = picker.typed_row();
            }
            return repaint;
        }
        let Some(run) = self.state.sketch.as_mut().and_then(|v| v.run_of(request)).filter(|r| r.status.running()) else { return Effect::default() };
        match event {
            SketchEvent::Proposed(_) => Effect::default(),
            SketchEvent::Progress(p) => { run.progress(&p); repaint }
            SketchEvent::Failed(why) => {
                run.note(why.clone());
                run.status = Status::Failed(why);
                repaint
            }
            SketchEvent::Cached { hit, proven } => {
                let cache::Hit { result, model, fresh, .. } = *hit;
                let (Cached::Sketch(sketch), cache::Freshness::Sketch(fresh)) = (result, fresh) else { return Effect::default() };
                run.report = Some(format!("From the cache: {} · {}", model.agent, model.model));
                run.proven = proven;
                self.sketch_show(request, sketch, Origin { model, cached: true, partial: false }, Some(fresh));
                repaint
            }
            SketchEvent::Packed { pack, summary, proven } => {
                run.proven = proven;
                run.status = Status::Confirming;
                match self.ask_agent(Feature::Sketch, &summary, move |s, agent| s.sketch_run(request, agent, pack)) {
                    Ok(effect) => Effect { repaint: true, ..effect },
                    Err(why) => self.sketch_done(request, SketchEvent::Failed(why)),
                }
            }
            SketchEvent::Finished { outcome, model, limit, kept } => {
                let report = outcome.report(limit);
                run.report = Some(report.clone());
                let shown = match outcome.ending {
                    Ending::Submitted(Submitted::Sketch(sketch)) => Some((sketch, report.clone())),
                    Ending::Limit | Ending::NoResult(_) if kept.is_some() => kept.map(|sketch| {
                        let claimed = sketch.lines.iter().filter(|l| l.support == lenz_agent::result::Support::Claimed).count();
                        (sketch, format!("{report}. Kept the last attempt; {claimed} of its lines are Claimed"))
                    }),
                    Ending::Cancelled => { run.status = Status::Cancelled; None }
                    Ending::Submitted(Submitted::Lineage(_)) => { run.status = Status::Failed("The Agent answered with a Lineage".into()); None }
                    Ending::Submitted(Submitted::Recording(_)) => { run.status = Status::Failed("The Agent answered with a Recording driver".into()); None }
                    Ending::Submitted(Submitted::Answer(_)) => { run.status = Status::Failed("The Agent answered in words, not with a Sketch".into()); None }
                    Ending::Limit | Ending::NoResult(_) | Ending::Failed(_) => { run.status = Status::Failed(report); None }
                };
                let Some((sketch, report)) = shown else { return repaint };
                if self.sketch_unit_changed(request) {
                    let what = if self.state.sketch.as_ref().is_some_and(|v| v.scope == Scope::Class) { "class" } else { "method" };
                    if let Some(run) = self.state.sketch.as_mut().and_then(|v| v.run_of(request)) {
                        run.status = Status::Failed(format!("The {what} changed while the Agent worked: ask again"));
                    }
                    return repaint;
                }
                if let Some(run) = self.state.sketch.as_mut().and_then(|v| v.run_of(request)) { run.report = Some(report.clone()); }
                self.sketch_show(request, sketch, Origin { model, cached: false, partial: false }, None);
                self.state.messages.push(format!("Sketch: {report}"));
                repaint
            }
        }
    }

    /// Shows a checked Sketch in run `request`, and lines up a Compare once both Cases are shown.
    fn sketch_show(&mut self, request: u64, sketch: Sketch, origin: Origin, fresh: Option<lenz_agent::result::sketch::Freshness>) {
        let Some(view) = self.state.sketch.as_mut() else { return };
        let Some(run) = view.run_of(request) else { return };
        let fresh = fresh.unwrap_or_else(|| lenz_agent::result::sketch::Freshness { unit: Fresh::Current, lines: vec![Fresh::Current; sketch.lines.len()] });
        run.fresh = Some(fresh);
        run.sketch = Some(sketch);
        run.origin = Some(origin);
        run.status = Status::Done;
        view.compare();
    }

    /// The method's text in its open document, lines `start..=end`.
    fn sketch_unit_text(&self, unit: &Anchor) -> Option<String> {
        let root = self.state.project.as_ref()?.root();
        let path = lenz_agent::tools::project_path(root, &unit.file).ok()?;
        let tab = self.state.tabs.iter().find(|t| t.source == path)?;
        lines_text(self.state.source(tab.id)?, unit.start, unit.end)
    }

    /// Whether the method reads differently now than when run `request` was asked.
    fn sketch_unit_changed(&self, request: u64) -> bool {
        let (Some(view), Some(asked)) = (self.state.sketch.as_ref(), self.sketch_env.asked.get(&request)) else { return false };
        self.sketch_unit_text(&view.unit).is_some_and(|now| now != *asked)
    }

    /// The method's open document's identity.
    fn sketch_file_key(&self) -> Option<SnapshotKey> {
        let view = self.state.sketch.as_ref()?;
        let root = self.state.project.as_ref()?.root();
        let path = lenz_agent::tools::project_path(root, &view.unit.file).ok()?;
        let tab = self.state.tabs.iter().find(|t| t.source == path)?;
        Some(self.state.source(tab.id)?.key())
    }

    /// After each input: once the method's file changed, the selected line is cleared and each Sketch's lines are
    /// checked against the new text. Nothing to do without a shown Sketch.
    pub(super) fn sketch_watch(&mut self) -> bool {
        if !self.state.sketch.as_ref().is_some_and(|v| v.runs.iter().any(|r| r.sketch.is_some())) { return false; }
        let key = self.sketch_file_key();
        if key == self.sketch_env.seen { return false; }
        let first = self.sketch_env.seen.is_none();
        self.sketch_env.seen = key;
        if first { return false; }
        self.sketch_check();
        true
    }

    /// Checks each Sketch's lines against the code as it is now, with no line selected.
    fn sketch_check(&mut self) {
        let Some(workspace) = self.agent_workspace() else { return };
        let Some(view) = self.state.sketch.as_mut() else { return };
        view.selected = None;
        for run in &mut view.runs {
            if let Some(sketch) = &run.sketch { run.fresh = Some(sketch.freshness(&workspace)); }
        }
    }

    /// Shows a Sketch that was closed or replaced again, checked against the code as it is now, with the keys on the
    /// chip of the Case it shows.
    pub(super) fn sketch_reopen(&mut self, mut view: SketchView) {
        view.chip = Some(shown_chip(&view));
        self.state.sketch = Some(view);
        self.sketch_check();
        self.sketch_env.seen = self.sketch_file_key();
    }

    /// Runs the Agent once the question may be sent.
    fn sketch_run(&mut self, request: u64, agent: Agent, pack: Vec<Part>) -> Effect {
        let Some(view) = self.state.sketch.as_mut() else { return Effect::default() };
        let (unit, label, scope) = (view.unit.clone(), view.label.clone(), view.scope);
        let Some(run) = view.run_of(request).filter(|r| r.status.running()) else { return Effect::default() };
        run.status = Status::Asking { agent: agent.id.clone() };
        run.wait = Default::default();
        run.note(format!("Asking {}", agent.id));
        let case = run.case.clone();
        #[cfg(any(test, feature = "test-support"))]
        self.sketch_env.packs.push(lenz_agent::context::render(&pack));
        let Some(workspace) = self.agent_workspace() else { return Effect::default() };
        let host = self.agents_host();
        let (tx, cancel, cache_root, runner) = (self.tx.clone(), self.sketch_env.cancel.clone(), self.sketch_env.cache_root.clone(), self.sketch_env.runner.clone());
        let relay = std::env::current_exe().unwrap_or_default();
        let progress_tx = tx.clone();
        let started = std::thread::Builder::new().name("sketch-run".into()).spawn(move || {
            let send = |event| { let _ = tx.send_blocking(Completion::Sketch { request, event }); };
            let key = match host.map(|h| h.read_key(&agent)).transpose() {
                Ok(key) => key.flatten(),
                Err(why) => return send(SketchEvent::Failed(why)),
            };
            let model = model_of(&agent);
            let mut toolbox = Toolbox::new(Task::Sketch { unit: unit.clone(), case: Some(case.clone()), last_attempt: false }, &workspace, &workspace, &workspace);
            let text = question(scope, &unit, &label, &case);
            let asked = lenz_agent::run::Ask { system: ask::SKETCH_SYSTEM, question: &text, limits: ask::limits(&agent) };
            let place = Place { root: workspace.root(), relay: &relay };
            let given = Given { pack, ..Given::default() };
            let mut news = crate::agent::wait::News::default();
            let mut progress = |p: Progress| {
                if !news.is(&p) { return; }
                let _ = progress_tx.send_blocking(Completion::Sketch { request, event: SketchEvent::Progress(p) });
            };
            let outcome = runner.run(&agent, key, &mut toolbox, asked, &given, place, &cancel, &mut progress);
            drop(toolbox);
            let kept = match (&outcome.ending, &outcome.partial) {
                (Ending::Limit | Ending::NoResult(_), Some(json)) => lenz_agent::result::sketch::submit(json, &unit, Some(&case), &workspace, true).ok(),
                _ => None,
            };
            if let (Ending::Submitted(Submitted::Sketch(sketch)), Some(root)) = (&outcome.ending, cache_root) {
                let asked = cache::Ask::Sketch { unit: unit.clone(), subject: case.subject.clone(), value: case.value.clone() };
                let _ = Cache::open(&root, workspace.root()).put(&asked, &model, Cached::Sketch(sketch.clone()), &workspace);
            }
            send(SketchEvent::Finished { outcome: Box::new(outcome), model, limit: agent.max_question_tokens, kept });
        });
        if started.is_err() { return self.sketch_done(request, SketchEvent::Failed("Lenz could not start a worker thread".into())); }
        Effect { repaint: true, ..Effect::default() }
    }
}

/// The scripted Sketch scenarios the core's, the GUI's and the TUI's tests replay: a Ruby `Shipping#cost` whose
/// `speed` callers pass `:express` twice and `:pickup` once, and a Sketch for each of those Cases; a Ruby `Order`
/// class and a Sketch of it for `status = :paid` and for `:new`.
#[cfg(any(test, feature = "test-support"))]
pub mod sketch_demo {
    pub use super::super::lineage_work::lineage_demo::LOCAL;

    pub const SHIPPING: &str = "\
class Shipping
  def cost(order, speed)
    base = order.weight * 2
    if speed == :pickup
      return 0
    end
    if speed == :express
      base = base * 2 + 5
    else
      base = base + 1
    end
    base
  end
end
";
    pub const ORDERS: &str = "\
class Orders
  def quote(order)
    Shipping.new.cost(order, :express)
  end

  def rush(order)
    Shipping.new.cost(order, :express)
  end

  def collect(order)
    Shipping.new.cost(order, :pickup)
  end
end
";

    /// A Ruby `Order` whose `status` its methods test and set: the class Sketch scenario.
    pub const ORDER: &str = "\
class Order
  def initialize
    @status = :new
  end

  def pay
    @status = :paid if @status == :new
  end

  def ship
    if @status == :paid
      @status = :shipped
    else
      raise 'not paid'
    end
  end
end
";

    /// `Order` in Ruby for `status = :paid`: pay changes nothing, ship ships; initialize does not run.
    pub fn order_paid() -> String {
        serde_json::json!({
            "case": {"subject": "status", "value": ":paid"},
            "lines": [
                {"text": "def pay", "origins": [{"start": 6, "end": 6}]},
                {"text": "status stays :paid", "origins": [{"start": 7, "end": 7}], "value": ":paid"},
                {"text": "def ship", "origins": [{"start": 10, "end": 10}]},
                {"text": "@status = :shipped", "origins": [{"start": 11, "end": 12}], "value": ":shipped"}
            ],
            "faded": [{"start": 2, "end": 4}]
        }).to_string()
    }

    /// `Order` in Ruby for `status = :new`: pay pays, ship raises.
    pub fn order_new() -> String {
        serde_json::json!({
            "case": {"subject": "status", "value": ":new"},
            "lines": [
                {"text": "def pay", "origins": [{"start": 6, "end": 6}]},
                {"text": "@status = :paid", "origins": [{"start": 7, "end": 7}], "value": ":paid"},
                {"text": "def ship", "origins": [{"start": 10, "end": 10}]},
                {"text": "raise 'not paid'", "origins": [{"start": 13, "end": 14}]}
            ],
            "faded": []
        }).to_string()
    }

    /// `cost` for `speed = :express`: doubled plus a fee; the model fades the `else`.
    pub fn express() -> String {
        serde_json::json!({
            "case": {"subject": "speed", "value": ":express"},
            "lines": [
                {"text": "base = order.weight * 2", "origins": [{"start": 3, "end": 3}], "value": "8"},
                {"text": "base = base * 2 + 5", "origins": [{"start": 7, "end": 8}], "value": "21"},
                {"text": "return base", "origins": [{"start": 12, "end": 12}], "value": "21"}
            ],
            "faded": [{"start": 9, "end": 11}]
        }).to_string()
    }

    /// `cost` for `speed = :pickup`: free.
    pub fn pickup() -> String {
        serde_json::json!({
            "case": {"subject": "speed", "value": ":pickup"},
            "lines": [
                {"text": "base = order.weight * 2", "origins": [{"start": 3, "end": 3}], "value": "4"},
                {"text": "return 0", "origins": [{"start": 4, "end": 5}], "value": "0"}
            ],
            "faded": [{"start": 7, "end": 12}]
        }).to_string()
    }
}
