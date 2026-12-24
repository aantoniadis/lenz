//! The Run/Debug Configurations dialog, as RubyMine has it: the project's configurations in a tree by kind on the
//! left, the selected one's fields on the right, and Run, Debug, Cancel, Apply and OK.
//!
//! The dialog edits copies: nothing reaches `.lenz/run.toml` until Apply, OK, Run or Debug, which write every changed,
//! added and removed configuration in one pass (each one's table rewritten in place, the rest of the file kept). A
//! field keeps the text as typed; a value it cannot take is marked on the field and keeps the dialog from applying.
//! Frontends present [`RunDialog`] and send [`DialogCommand`]s; which field has the caret is theirs.

use super::*;
use std::collections::HashMap;
use crate::run_config::{self, Configuration, Kind, Origin};

/// A field of a configuration in the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldId {
    Name,
    /// What it runs: the Rake task, Ruby script, program, or spec or test file or folder.
    Target,
    Host,
    Port,
    /// The Rails environment.
    Environment,
    Example,
    Args,
    Env,
    RubyArgs,
    Cwd,
}

/// How a frontend offers a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldInput {
    Text,
    /// Text, with values to choose from (Alt+Down, or the field's ▾ opens their list).
    Choice(&'static [&'static str]),
    /// A folder of the project, typed or chosen from the project's folders (Alt+Down, or the field's folder button).
    Folder,
}

/// One value a field's list offers: what it sets, what the list says, and how far in (a folder under its parent).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldOption {
    pub value: String,
    pub label: String,
    pub depth: u16,
}

/// The list open under a field: its values, the one highlighted, and what is typed to narrow it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picker {
    pub field: FieldId,
    options: Vec<FieldOption>,
    pub at: usize,
    pub filter: String,
}

impl Picker {
    /// The values shown: all, or those whose value holds what is typed (shown by their whole path then).
    pub fn shown(&self) -> Vec<FieldOption> {
        let filter = self.filter.trim().to_lowercase();
        if filter.is_empty() { return self.options.clone() }
        self.options.iter().filter(|o| o.value.to_lowercase().contains(&filter))
            .map(|o| FieldOption { label: if o.value.is_empty() { o.label.clone() } else { o.value.clone() }, depth: 0, ..o.clone() }).collect()
    }
}

/// A field as shown: its label, its text, and what is wrong with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldView {
    pub id: FieldId,
    pub label: &'static str,
    pub value: String,
    pub input: FieldInput,
    /// Shown greyed in an empty field.
    pub placeholder: &'static str,
    pub error: Option<&'static str>,
}

/// A row of the dialog's tree: a kind's heading, or a configuration under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRow {
    pub depth: u16,
    pub label: String,
    pub kind: Kind,
    /// The configuration's index (see [`RunDialog::selected`]); `None` for a heading.
    pub entry: Option<usize>,
    /// Changed since the dialog opened or last applied.
    pub changed: bool,
    /// Found in the project, not in the file.
    pub found: bool,
}

/// What the dialog's buttons do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogButton {
    Run,
    Debug,
    Cancel,
    Apply,
    Ok,
}

impl DialogButton {
    pub const ALL: [Self; 5] = [Self::Run, Self::Debug, Self::Cancel, Self::Apply, Self::Ok];

    pub fn label(self) -> &'static str {
        match self { Self::Run => "Run", Self::Debug => "Debug", Self::Cancel => "Cancel", Self::Apply => "Apply", Self::Ok => "OK" }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogCommand {
    /// Open it, selecting the configuration named so (or the last one run, or the first).
    Open(Option<String>),
    Select(usize),
    /// Add a configuration of this kind, named "Unnamed".
    Add(Kind),
    /// Remove the selected configuration (from the file on Apply).
    Remove,
    /// Add a copy of the selected one.
    Copy,
    SetField(FieldId, String),
    /// Take the next (or previous) of a choice field's values.
    Cycle(FieldId, bool),
    Press(DialogButton),
    /// Add the project's RubyMine configurations to the list, to apply with the rest.
    ImportRubyMine,
    /// Close it and open the file itself.
    OpenFile,
    /// Open the list of field `id`'s values under it (a choice's, or the project's folders).
    OpenPicker(FieldId),
    /// Highlight row `n` of the open list.
    PickerSelect(usize),
    /// Narrow the open list to what is typed.
    PickerFilter(String),
    /// Set the field to row `n` of the open list (the highlighted one when `None`), and close it.
    PickerChoose(Option<usize>),
    ClosePicker,
}

#[derive(Clone, Debug)]
struct Entry {
    /// Its name in the file or the project when the dialog opened (or it was last applied); `None` when added.
    original: Option<String>,
    in_file: bool,
    found: bool,
    kind: Kind,
    texts: HashMap<FieldId, String>,
    changed: bool,
}

/// The dialog's state.
#[derive(Clone, Debug)]
pub struct RunDialog {
    entries: Vec<Entry>,
    /// Names to remove from the file on Apply.
    removed: Vec<String>,
    selected: Option<usize>,
    /// Why the last Apply wrote nothing.
    pub error: Option<String>,
    /// What the last Apply or Import did.
    pub notice: Option<String>,
    /// The list open under a field.
    pub picker: Option<Picker>,
}

const ENVIRONMENTS: &[&str] = &["development", "test", "production"];
/// The most folders the working directory's list offers.
const PICKER_FOLDERS: usize = 2000;

impl Entry {
    fn of(c: &Configuration) -> Self {
        let mut texts = HashMap::new();
        let mut put = |id, v: String| { if !v.is_empty() { texts.insert(id, v); } };
        put(FieldId::Name, c.name.clone());
        put(FieldId::Target, c.target.clone().unwrap_or_default());
        put(FieldId::Host, c.host.clone().unwrap_or_default());
        put(FieldId::Port, c.port.map(|p| p.to_string()).unwrap_or_default());
        put(FieldId::Environment, c.environment.clone().unwrap_or_default());
        put(FieldId::Example, c.example.clone().unwrap_or_default());
        put(FieldId::Args, run_config::join_args(&c.args));
        put(FieldId::Env, run_config::join_env(&c.env));
        put(FieldId::RubyArgs, run_config::join_args(&c.ruby_args));
        put(FieldId::Cwd, c.cwd.clone().unwrap_or_default());
        let named = c.origin != Origin::CurrentFile;
        Self { original: named.then(|| c.name.clone()), in_file: c.origin == Origin::File, found: c.origin == Origin::Detected, kind: c.kind, texts, changed: false }
    }

    fn text(&self, id: FieldId) -> &str {
        self.texts.get(&id).map_or("", String::as_str)
    }

    fn fields(kind: Kind) -> &'static [FieldId] {
        use FieldId::*;
        match kind {
            Kind::RailsServer => &[Name, Host, Port, Args, Environment, Env, RubyArgs, Cwd],
            Kind::RailsConsole => &[Name, Args, Environment, Env, RubyArgs, Cwd],
            Kind::Rake => &[Name, Target, Args, Environment, Env, RubyArgs, Cwd],
            Kind::Ruby => &[Name, Target, Args, Env, RubyArgs, Cwd],
            Kind::Rspec | Kind::Minitest => &[Name, Target, Example, Args, Environment, Env, RubyArgs, Cwd],
            Kind::Command => &[Name, Target, Args, Env, Cwd],
        }
    }

    fn label(kind: Kind, id: FieldId) -> &'static str {
        match id {
            FieldId::Name => "Name",
            FieldId::Target => kind.target_field().map_or("Target", |(_, l)| l),
            FieldId::Host => "IP address",
            FieldId::Port => "Port",
            FieldId::Environment => "Environment",
            FieldId::Example => if kind == Kind::Rspec { "Example name" } else { "Test name" },
            FieldId::Args => match kind {
                Kind::RailsServer => "Server arguments",
                Kind::RailsConsole => "Console arguments",
                Kind::Ruby => "Script arguments",
                Kind::Rspec => "RSpec arguments",
                Kind::Rake => "Task arguments",
                _ => "Arguments",
            },
            FieldId::Env => "Environment variables",
            FieldId::RubyArgs => "Ruby arguments",
            FieldId::Cwd => "Working directory",
        }
    }

    fn placeholder(kind: Kind, id: FieldId) -> &'static str {
        match (id, kind) {
            (FieldId::Target, Kind::Rake) => "db:seed, or task[arg1,arg2]",
            (FieldId::Target, Kind::Ruby) => "bin/script.rb",
            (FieldId::Target, Kind::Command) => "bin/dev, or a command on PATH",
            (FieldId::Target, Kind::Rspec) => "spec (all specs when empty)",
            (FieldId::Target, Kind::Minitest) => "test (all tests when empty)",
            (FieldId::Host, _) => "localhost",
            (FieldId::Port, _) => "3000",
            (FieldId::Environment, _) => "development",
            (FieldId::Example, _) => "every one when empty",
            (FieldId::Args, _) => "as in a shell: -p 4000 --name 'my app'",
            (FieldId::Env, _) => "NAME=value OTHER='with spaces'",
            (FieldId::RubyArgs, _) => "-W0 -rprofile (through RUBYOPT)",
            (FieldId::Cwd, _) => "the project folder",
            _ => "",
        }
    }

    /// What is wrong with field `id` as typed.
    fn error(&self, id: FieldId) -> Option<&'static str> {
        let t = self.text(id).trim();
        match id {
            FieldId::Name if t.is_empty() => Some("It needs a name"),
            FieldId::Target if t.is_empty() && self.kind.target_required() => Some(match self.kind { Kind::Rake => "A Rake task needs its task", Kind::Ruby => "A Ruby script needs its script", _ => "A command needs its program" }),
            FieldId::Port if !t.is_empty() && t.parse::<u16>().is_err() => Some("A port is a number up to 65535"),
            FieldId::Args | FieldId::RubyArgs => run_config::split_args(t).err(),
            FieldId::Env => run_config::split_env(t).err(),
            FieldId::Cwd if std::path::Path::new(t).is_absolute() || std::path::Path::new(t).components().any(|c| matches!(c, std::path::Component::ParentDir)) => Some("The working folder must stay inside the project"),
            _ => None,
        }
    }

    /// The configuration its fields make, or the first field's error.
    fn config(&self) -> Result<Configuration, (FieldId, &'static str)> {
        for &id in Self::fields(self.kind) {
            if let Some(why) = self.error(id) { return Err((id, why)) }
        }
        let text = |id| Some(self.text(id).trim().to_owned()).filter(|t| !t.is_empty());
        let shows = |id| Self::fields(self.kind).contains(&id);
        let c = Configuration {
            name: self.text(FieldId::Name).trim().to_owned(),
            kind: self.kind,
            target: text(FieldId::Target).filter(|_| shows(FieldId::Target)),
            args: run_config::split_args(self.text(FieldId::Args)).unwrap_or_default(),
            env: run_config::split_env(self.text(FieldId::Env)).unwrap_or_default(),
            cwd: text(FieldId::Cwd).filter(|c| c != "."),
            host: text(FieldId::Host).filter(|_| shows(FieldId::Host)),
            port: text(FieldId::Port).filter(|_| shows(FieldId::Port)).and_then(|p| p.parse().ok()),
            environment: text(FieldId::Environment).filter(|_| shows(FieldId::Environment)),
            ruby_args: if shows(FieldId::RubyArgs) { run_config::split_args(self.text(FieldId::RubyArgs)).unwrap_or_default() } else { Vec::new() },
            example: text(FieldId::Example).filter(|_| shows(FieldId::Example)),
            origin: Origin::File,
        };
        c.check().map_err(|why| (FieldId::Name, why))?;
        Ok(c)
    }
}

impl RunDialog {
    fn new(list: &[Configuration]) -> Self {
        let entries: Vec<Entry> = list.iter().filter(|c| c.origin != Origin::CurrentFile).map(Entry::of).collect();
        let selected = (!entries.is_empty()).then_some(0);
        Self { entries, removed: Vec::new(), selected, error: None, notice: None, picker: None }
    }

    /// The selected configuration's index.
    pub fn selected(&self) -> Option<usize> {
        self.selected.filter(|&i| i < self.entries.len())
    }

    /// The configurations by kind, in RubyMine's order: each kind with any, as a heading, then its configurations.
    pub fn tree(&self) -> Vec<TreeRow> {
        let mut rows = Vec::new();
        for kind in Kind::ALL {
            let mine: Vec<(usize, &Entry)> = self.entries.iter().enumerate().filter(|(_, e)| e.kind == kind).collect();
            if mine.is_empty() { continue }
            rows.push(TreeRow { depth: 0, label: kind_heading(kind).into(), kind, entry: None, changed: false, found: false });
            for (i, e) in mine {
                let name = e.text(FieldId::Name).trim();
                rows.push(TreeRow { depth: 1, label: if name.is_empty() { "Unnamed".into() } else { name.to_owned() }, kind, entry: Some(i), changed: e.changed, found: e.found && !e.changed });
            }
        }
        rows
    }

    /// The selected configuration's kind, as its fields' heading says.
    pub fn kind(&self) -> Option<Kind> {
        self.selected().map(|i| self.entries[i].kind)
    }

    /// The selected configuration's fields, in RubyMine's order for its kind.
    pub fn fields(&self) -> Vec<FieldView> {
        let Some(e) = self.selected().map(|i| &self.entries[i]) else { return Vec::new() };
        Entry::fields(e.kind).iter().map(|&id| FieldView {
            id,
            label: Entry::label(e.kind, id),
            value: e.text(id).to_owned(),
            input: match id { FieldId::Environment => FieldInput::Choice(ENVIRONMENTS), FieldId::Cwd => FieldInput::Folder, _ => FieldInput::Text },
            placeholder: Entry::placeholder(e.kind, id),
            error: e.error(id),
        }).collect()
    }

    /// The selected configuration's field `id` as typed.
    pub fn value(&self, id: FieldId) -> &str {
        self.selected().map_or("", |i| self.entries[i].text(id))
    }

    /// What the selected configuration runs, as it is typed now.
    pub fn command_line(&self) -> Option<String> {
        let e = &self.entries[self.selected()?];
        e.config().ok().map(|c| c.detail())
    }

    /// Whether anything was changed, added or removed since it opened or was last applied.
    pub fn changed(&self) -> bool {
        !self.removed.is_empty() || self.entries.iter().any(|e| e.changed || (e.original.is_none() && !e.in_file))
    }

    /// Why Apply (and OK, Run and Debug) cannot write now.
    pub fn unappliable(&self) -> Option<String> {
        let mut seen: Vec<&str> = Vec::new();
        for e in &self.entries {
            let name = e.text(FieldId::Name).trim();
            if let Err((_, why)) = e.config() { return Some(format!("“{}”: {why}", if name.is_empty() { "Unnamed" } else { name })) }
            if seen.contains(&name) { return Some(format!("Two configurations are named “{name}”")) }
            seen.push(name);
        }
        None
    }

    /// Why `button` is unavailable now.
    pub fn disabled(&self, button: DialogButton) -> Option<String> {
        match button {
            DialogButton::Cancel => None,
            DialogButton::Apply if !self.changed() => Some("Nothing changed".into()),
            DialogButton::Run | DialogButton::Debug if self.selected().is_none() => Some("Choose a configuration".into()),
            _ => self.unappliable(),
        }
    }
}

fn kind_heading(kind: Kind) -> &'static str {
    match kind {
        Kind::RailsServer => "Rails",
        Kind::RailsConsole => "IRB / Rails console",
        Kind::Rake => "Rake",
        Kind::Ruby => "Ruby",
        Kind::Rspec => "RSpec",
        Kind::Minitest => "Test::Unit / Minitest",
        Kind::Command => "Command",
    }
}

impl State {
    /// The Run/Debug Configurations dialog, while open.
    pub fn run_dialog(&self) -> Option<&RunDialog> {
        self.run_dialog.as_ref()
    }
}

impl Session {
    pub(super) fn run_dialog_command(&mut self, command: DialogCommand) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()) else { return self.launch_refused("Open a project folder first") };
        if let DialogCommand::Open(name) = command {
            let (list, error) = run_config::all(&root);
            let mut dialog = RunDialog::new(&list);
            let wanted = name.or_else(|| self.launches_last_name());
            if let Some(i) = wanted.and_then(|n| dialog.entries.iter().position(|e| e.original.as_deref() == Some(n.as_str()))) { dialog.selected = Some(i) }
            dialog.error = error;
            self.state.run_dialog = Some(dialog);
            return repaint;
        }
        let Some(d) = self.state.run_dialog.as_mut() else { return Effect::default() };
        // Anything else done in the dialog closes a field's open list.
        if !matches!(command, DialogCommand::OpenPicker(_) | DialogCommand::PickerSelect(_) | DialogCommand::PickerFilter(_) | DialogCommand::PickerChoose(_) | DialogCommand::ClosePicker) { d.picker = None }
        d.notice = None;
        match command {
            DialogCommand::Open(_) => {}
            DialogCommand::Select(i) => if i < d.entries.len() { d.selected = Some(i) },
            DialogCommand::Add(kind) => {
                let mut name = "Unnamed".to_owned();
                let mut n = 2;
                while d.entries.iter().any(|e| e.text(FieldId::Name).trim() == name) { name = format!("Unnamed ({n})"); n += 1 }
                let mut e = Entry::of(&Configuration { name, kind, ..Configuration::default() });
                e.original = None;
                e.in_file = false;
                e.changed = true;
                d.entries.push(e);
                d.selected = Some(d.entries.len() - 1);
            }
            DialogCommand::Remove => if let Some(i) = d.selected() {
                let e = d.entries.remove(i);
                if e.in_file && let Some(name) = e.original { d.removed.push(name) }
                d.selected = if d.entries.is_empty() { None } else { Some(i.min(d.entries.len() - 1)) };
            },
            DialogCommand::Copy => if let Some(i) = d.selected() {
                let mut e = d.entries[i].clone();
                let base = format!("{} (copy)", e.text(FieldId::Name).trim());
                let mut name = base.clone();
                let mut n = 2;
                while d.entries.iter().any(|x| x.text(FieldId::Name).trim() == name) { name = format!("{base} {n}"); n += 1 }
                e.texts.insert(FieldId::Name, name);
                e.original = None;
                e.in_file = false;
                e.found = false;
                e.changed = true;
                d.entries.insert(i + 1, e);
                d.selected = Some(i + 1);
            },
            DialogCommand::SetField(id, text) => if let Some(i) = d.selected() {
                let e = &mut d.entries[i];
                if e.text(id) != text {
                    if text.is_empty() { e.texts.remove(&id); } else { e.texts.insert(id, text); }
                    e.changed = true;
                }
            },
            DialogCommand::OpenPicker(id) => if let Some(i) = d.selected() {
                let current = d.entries[i].text(id).trim().to_owned();
                let options: Vec<FieldOption> = match id {
                    // The usual three, then the app's own (config/environments/staging.rb).
                    FieldId::Environment => {
                        let mut names: Vec<String> = ENVIRONMENTS.iter().map(|s| (*s).to_owned()).collect();
                        let mut more: Vec<String> = std::fs::read_dir(root.join("config/environments")).into_iter().flatten().flatten()
                            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".rb").map(str::to_owned)).filter(|n| !names.contains(n)).collect();
                        more.sort();
                        names.extend(more);
                        names.into_iter().map(|n| FieldOption { label: n.clone(), value: n, depth: 0 }).collect()
                    }
                    // The project folder, then its folders as a tree (those the project's index holds: ignored ones never).
                    FieldId::Cwd => {
                        // Each folder once, with the folders above it (a tree has no gaps), in the tree's order.
                        let mut dirs: std::collections::BTreeSet<Vec<String>> = std::collections::BTreeSet::new();
                        for dir in self.state.project.as_ref().into_iter().flat_map(|p| p.dirs()) {
                            let parts: Vec<String> = dir.split('/').filter(|s| !s.is_empty()).map(str::to_owned).collect();
                            for n in 1..=parts.len() { dirs.insert(parts[..n].to_vec()); }
                            if dirs.len() >= PICKER_FOLDERS { break }
                        }
                        std::iter::once(FieldOption { value: String::new(), label: "the project folder".into(), depth: 0 })
                            .chain(dirs.into_iter().take(PICKER_FOLDERS).map(|parts| FieldOption {
                                value: parts.join("/"),
                                label: parts.last().cloned().unwrap_or_default(),
                                depth: parts.len() as u16,
                            })).collect()
                    }
                    _ => Vec::new(),
                };
                if !options.is_empty() {
                    let at = options.iter().position(|o| o.value == current).unwrap_or(0);
                    if let Some(d) = self.state.run_dialog.as_mut() { d.picker = Some(Picker { field: id, options, at, filter: String::new() }) }
                }
            },
            DialogCommand::PickerSelect(n) => if let Some(p) = d.picker.as_mut() { p.at = n.min(p.shown().len().saturating_sub(1)) },
            DialogCommand::PickerFilter(text) => if let Some(p) = d.picker.as_mut() { p.filter = text; p.at = 0 },
            DialogCommand::PickerChoose(n) => if let Some(p) = d.picker.take() {
                let shown = p.shown();
                if let (Some(o), Some(i)) = (shown.get(n.unwrap_or(p.at)), d.selected()) {
                    let e = &mut d.entries[i];
                    if e.text(p.field) != o.value {
                        if o.value.is_empty() { e.texts.remove(&p.field); } else { e.texts.insert(p.field, o.value.clone()); }
                        e.changed = true;
                    }
                }
            },
            DialogCommand::ClosePicker => d.picker = None,
            DialogCommand::Cycle(id, forward) => if let Some(i) = d.selected() && id == FieldId::Environment {
                let e = &mut d.entries[i];
                let at = ENVIRONMENTS.iter().position(|v| *v == e.text(id).trim());
                let next = match (at, forward) {
                    (None, true) => 0,
                    (None, false) => ENVIRONMENTS.len() - 1,
                    (Some(a), true) => (a + 1) % ENVIRONMENTS.len(),
                    (Some(a), false) => (a + ENVIRONMENTS.len() - 1) % ENVIRONMENTS.len(),
                };
                e.texts.insert(id, ENVIRONMENTS[next].to_owned());
                e.changed = true;
            },
            DialogCommand::ImportRubyMine => {
                let found = run_config::rubymine::find(&root);
                let mut added = 0;
                let mut left: Vec<String> = found.skipped.iter().map(|(n, why)| format!("“{n}” ({why})")).collect();
                for c in found.configurations {
                    if d.entries.iter().any(|e| e.text(FieldId::Name).trim() == c.name) { left.push(format!("“{}” (the name is taken)", c.name)); continue }
                    let mut e = Entry::of(&c);
                    e.original = None;
                    e.in_file = false;
                    e.changed = true;
                    d.entries.push(e);
                    added += 1;
                }
                if added > 0 { d.selected = Some(d.entries.len() - 1) }
                let mut said = match added {
                    0 if left.is_empty() => format!("No RubyMine run configurations in .run or .idea{}", if found.temporary > 0 { format!(" ({} temporary ones are left out)", found.temporary) } else { String::new() }),
                    0 => "Imported no RubyMine run configurations".into(),
                    n => format!("Added {n} from RubyMine: Apply or OK writes them"),
                };
                if !left.is_empty() { said.push_str(&format!("; left out {}", left.join(", "))) }
                d.notice = Some(said);
            }
            DialogCommand::OpenFile => {
                self.state.run_dialog = None;
                return self.edit_run_configurations();
            }
            DialogCommand::Press(button) => return self.press_run_dialog(button, &root),
        }
        repaint
    }

    /// A tab showing the file, without changes of its own, shows what was written.
    fn reload_run_file(&mut self, root: &Path) {
        let path = root.join(run_config::FILE);
        let tabs: Vec<TabId> = self.state.tabs.iter().filter(|t| t.source == path).map(|t| t.id).collect();
        for tab in tabs { let _ = self.prepare_transition(super::transition_work::Transition::Reload(tab)); }
    }

    fn launches_last_name(&self) -> Option<String> {
        self.launches.last_name()
    }

    fn press_run_dialog(&mut self, button: DialogButton, root: &Path) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        if button == DialogButton::Cancel {
            self.state.run_dialog = None;
            return repaint;
        }
        let Some(d) = self.state.run_dialog.as_ref() else { return Effect::default() };
        if let Some(why) = d.disabled(button) && button != DialogButton::Apply {
            if let Some(d) = self.state.run_dialog.as_mut() { d.error = Some(why) }
            return repaint;
        }
        let launch = d.selected().and_then(|i| d.entries[i].config().ok());
        if d.changed() {
            if let Err(e) = self.apply_run_dialog(root) {
                if let Some(d) = self.state.run_dialog.as_mut() { d.error = Some(e) }
                return repaint;
            }
            // The top bar's list and choice follow what was written.
            self.reread_run_names();
        }
        match button {
            DialogButton::Apply => repaint,
            DialogButton::Ok => { self.state.run_dialog = None; repaint }
            DialogButton::Run | DialogButton::Debug => {
                self.state.run_dialog = None;
                match launch {
                    Some(c) => self.launch(c, button == DialogButton::Debug),
                    None => repaint,
                }
            }
            DialogButton::Cancel => repaint,
        }
    }

    /// Write every change: removals, then each changed or added configuration in place of its old table.
    fn apply_run_dialog(&mut self, root: &Path) -> Result<(), String> {
        if let Some(why) = self.run_file_busy() { return Err(why) }
        let Some(d) = self.state.run_dialog.as_ref() else { return Ok(()) };
        if let Some(why) = d.unappliable() { return Err(why) }
        let removed = d.removed.clone();
        let changed: Vec<(usize, Option<String>, bool, Configuration)> = d.entries.iter().enumerate()
            .filter(|(_, e)| e.changed || (e.original.is_none() && !e.in_file))
            .filter_map(|(i, e)| Some((i, e.original.clone(), e.in_file, e.config().ok()?))).collect();
        for name in &removed {
            run_config::save(root, Some(name), None)?;
        }
        // A rename onto a name another changed one leaves: write the renames' old tables away first.
        for (_, original, in_file, c) in &changed {
            if *in_file && let Some(o) = original && *o != c.name && changed.iter().any(|(_, _, _, x)| x.name == *o) {
                run_config::save(root, Some(o), None)?;
            }
        }
        let current = run_config::read(root)?;
        for (_, original, in_file, c) in &changed {
            let replacing = original.as_deref().filter(|o| *in_file && current.iter().any(|x| x.name == *o));
            run_config::save(root, replacing, Some(c))?;
        }
        let count = changed.len() + removed.len();
        if let Some(d) = self.state.run_dialog.as_mut() {
            d.removed.clear();
            for (i, _, _, c) in &changed {
                if let Some(e) = d.entries.get_mut(*i) {
                    e.original = Some(c.name.clone());
                    e.in_file = true;
                    e.found = false;
                    e.changed = false;
                }
            }
            d.error = None;
            d.notice = Some(format!("Saved {count} change{} in {}", if count == 1 { "" } else { "s" }, run_config::FILE));
        }
        self.state.messages.push(format!("Saved {count} run configuration change{} in {}", if count == 1 { "" } else { "s" }, run_config::FILE));
        self.reload_run_file(root);
        Ok(())
    }
}
