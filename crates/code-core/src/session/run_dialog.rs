//! The Run/Debug Configurations dialog, as RubyMine has it: the project's configurations in a tree by kind on the
//! left, the selected one's fields on the right, and Run, Debug, Cancel, Apply and OK.
//!
//! The dialog edits copies: nothing reaches `.lenz/run.toml` until Apply, OK, Run or Debug, which write every changed,
//! added and removed configuration in one pass (each one's table rewritten in place, the rest of the file kept). A
//! field keeps the text as typed; a value it cannot take is marked on the field and keeps the dialog from applying.
//! Frontends present [`RunDialog`] and send [`DialogCommand`]s; which field has the caret is theirs.

use super::*;
use std::collections::HashMap;
use crate::run_config::{self, environment::Environment, CWD, Configuration, ENV, Field, Input, Kind, NAME, Origin, Part, Place, Value};

mod tools;
pub use tools::{DEBUGGER, ENVIRONMENT, RUNNER, Seen};
use tools::{Pick, Tool};

/// A field of a configuration in the dialog, by its key in the project's file.
pub type FieldId = &'static str;

/// The arguments' key; every framework has them, under a label of its own.
const ARGS: FieldId = "args";

/// How a frontend offers a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldInput {
    Text,
    /// Text, with values to choose from (Alt+Down, or the field's ▾ opens their list).
    Choice(&'static [&'static str]),
    /// A folder of the project, typed or chosen from the project's folders (Alt+Down, or the field's folder button).
    Folder,
    /// The configurations a compound starts, ticked in a list: [`RunDialog::members`].
    Members,
    /// Chosen from its list, never typed.
    Listed,
}

/// A row of a compound's list: a program it can start, or something it lists and does not start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberRow {
    pub label: String,
    /// Its framework; none for what is missing or Lenz cannot use.
    pub kind: Option<Kind>,
    pub ticked: bool,
    /// Found in the project, not in the file: ticking it adds it there.
    pub found: bool,
    /// Why the compound does not start it.
    pub why: Option<String>,
}

/// One value a field's list offers: what it sets, what the list says, and how far in (a folder under its parent).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldOption {
    pub value: String,
    pub label: String,
    pub depth: u16,
    /// Beside it: where a version comes from.
    pub note: String,
    pick: Pick,
}

/// The list open under a field: its values, the one highlighted, and what is typed to narrow it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picker {
    pub field: FieldId,
    options: Vec<FieldOption>,
    pub at: usize,
    pub filter: String,
    /// More of its values are being looked for.
    pub waiting: bool,
    /// The language whose versions it lists.
    versions: Option<&'static Environment>,
    /// What the filter stands for when it is typed as the path of a program.
    typed: Option<FieldOption>,
}

impl Picker {
    fn of(field: FieldId, options: Vec<FieldOption>) -> Self {
        Self { field, options, at: 0, filter: String::new(), waiting: false, versions: None, typed: None }
    }

    /// The values shown: all, or those whose value holds what is typed (shown by their whole path then).
    pub fn shown(&self) -> Vec<FieldOption> {
        if let Some(typed) = &self.typed { return vec![typed.clone()] }
        let filter = self.filter.trim().to_lowercase();
        if filter.is_empty() { return self.options.clone() }
        if self.versions.is_some() { return self.options.iter().filter(|o| [&o.label, &o.note].iter().any(|t| t.to_lowercase().contains(&filter))).cloned().collect() }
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
    pub placeholder: std::borrow::Cow<'static, str>,
    pub error: Option<&'static str>,
    /// The part of the form it is in.
    pub part: Part,
    /// Holds a few characters: a port.
    pub narrow: bool,
    /// What to know about its value.
    pub note: Option<String>,
}

/// A row of the dialog's tree: a kind's heading, or a configuration under it; last what the projects run on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRow {
    pub depth: u16,
    pub label: String,
    /// Its framework; none for what Lenz does not understand.
    pub kind: Option<Kind>,
    /// The configuration's index (see [`RunDialog::selected`]); `None` for a heading.
    pub entry: Option<usize>,
    /// Changed since the dialog opened or last applied.
    pub changed: bool,
    /// Found in the project, not in the file.
    pub found: bool,
    /// An entry of the file Lenz cannot use (or their heading); [`RunDialog::broken`] says why.
    pub broken: bool,
    /// Of the *Tools*: its index (see [`RunDialog::tool`]).
    pub tool: Option<usize>,
    /// Whether the projects inside it show; `None`: it has none.
    pub open: Option<bool>,
    /// What a file of a tool's language may be called, for its icon.
    pub file: Option<&'static str>,
}

/// A row of the + menu: a framework to add a configuration of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// The heading over it: the first of its group.
    pub heading: Option<&'static str>,
    pub kind: Kind,
    /// The folder of the project in the opened folder it was found for.
    pub folder: Option<String>,
}

impl Choice {
    pub fn label(&self) -> String {
        match &self.folder { Some(dir) => format!("{} · {dir}", self.kind.label), None => self.kind.label.to_owned() }
    }
}

/// The first row in view of a list of `total` where `room` rows fit: `top`, where the wheel put it, or else row `at` is
/// among them.
pub fn first_row(at: usize, top: Option<usize>, total: usize, room: usize) -> usize {
    top.unwrap_or((at + 1).saturating_sub(room)).min(total.saturating_sub(room))
}

/// The + menu's rows, each a choice's index or a heading, and the [`first_row`] in view for the choice `at`.
pub fn menu_rows(choices: &[Choice], at: usize, top: Option<usize>, room: usize) -> (Vec<Result<usize, &'static str>>, usize) {
    let rows: Vec<_> = choices.iter().enumerate().flat_map(|(i, c)| c.heading.map(Err).into_iter().chain([Ok(i)])).collect();
    let first = first_row(rows.iter().position(|r| *r == Ok(at)).unwrap_or(0), top, rows.len(), room);
    (rows, first)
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
    /// Add a configuration of this kind, named "Unnamed", working in `folder`.
    Add { kind: Kind, folder: Option<String> },
    /// Remove the selected configuration (from the file on Apply).
    Remove,
    /// Add a copy of the selected one.
    Copy,
    SetField(FieldId, String),
    /// Tick or untick row `n` of the selected compound's [`RunDialog::members`].
    ToggleMember(usize),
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
    /// Open it at the *Tools* row of the open file's project and language, else at the first one.
    OpenTools,
    /// Take *Tools* row `n` in use, instead of a configuration.
    SelectTool(usize),
    /// Show the projects inside *Tools* row `n`, or fold them.
    Fold(usize, bool),
    /// Go to the next row of the tree, or the previous one.
    Step(bool),
}

/// What a compound lists: a configuration of the dialog, whatever its name becomes, or the name of none of them.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Member {
    Entry(u64),
    Name(String),
}

/// The compound's field that lists its configurations.
const MEMBERS: FieldId = "configurations";

#[derive(Clone, Debug)]
struct Entry {
    /// Names it to the compounds that list it.
    key: u64,
    /// Its name in the file or the project when the dialog opened (or it was last applied); `None` when added.
    original: Option<String>,
    in_file: bool,
    found: bool,
    /// Its framework, or why Lenz cannot use the entry: it can be removed then, and nothing else.
    kind: Result<Kind, String>,
    texts: HashMap<FieldId, String>,
    /// What a compound lists; [`MEMBERS`]'s text has their names (see [`RunDialog::name_members`]).
    members: Vec<Member>,
    changed: bool,
}

/// The dialog's state.
#[derive(Clone, Debug)]
pub struct RunDialog {
    entries: Vec<Entry>,
    /// The last entry's key.
    keys: u64,
    /// What the project offered when it opened.
    found: Arc<run_config::Found>,
    /// Names to remove from the file on Apply.
    removed: Vec<String>,
    selected: Option<usize>,
    /// What the projects run on, the one in use in place of a configuration, and what its field shows.
    tools: Vec<Tool>,
    tool: Option<usize>,
    said: Vec<FieldView>,
    /// Why the last Apply wrote nothing.
    pub error: Option<String>,
    /// What the last Apply or Import did.
    pub notice: Option<String>,
    /// The list open under a field.
    pub picker: Option<Picker>,
}

/// The most folders the working directory's list offers.
const PICKER_FOLDERS: usize = 2000;

impl Entry {
    fn of(c: &Configuration) -> Self {
        let text = |f: &Field| match f.key {
            "name" => c.name.clone(),
            ARGS => run_config::join_args(&c.args),
            "env" => run_config::join_env(&c.env),
            "cwd" => c.cwd.clone().unwrap_or_default(),
            key => match c.values.get(key) {
                Some(Value::Text(t)) => t.clone(),
                Some(Value::Number(n)) => n.to_string(),
                Some(Value::List(l)) => run_config::join_args(l),
                None => String::new(),
            },
        };
        let texts = c.kind.fields.iter().map(|f| (f.key, text(f))).filter(|(_, t)| !t.is_empty()).collect();
        let named = c.origin != Origin::CurrentFile;
        let members = c.members().iter().cloned().map(Member::Name).collect();
        Self { key: 0, original: named.then(|| c.name.clone()), in_file: c.origin == Origin::File, found: c.origin == Origin::Detected, kind: Ok(c.kind), texts, members, changed: false }
    }

    fn broken(b: run_config::Broken) -> Self {
        Self { key: 0, original: Some(b.name.clone()), in_file: true, found: false, kind: Err(b.why), texts: HashMap::from([(NAME.key, b.name)]), members: Vec::new(), changed: false }
    }

    fn name(&self) -> &str {
        self.text(NAME.key).trim()
    }

    /// Whether a compound can start it.
    fn starts_alone(&self) -> bool {
        self.kind.as_ref().is_ok_and(|k| run_config::starts_alone(k))
    }

    fn fields(&self) -> &'static [Field] {
        self.kind.as_ref().map_or(&[], |k| k.fields)
    }

    fn text(&self, id: FieldId) -> &str {
        self.texts.get(id).map_or("", String::as_str)
    }

    fn field(&self, id: FieldId) -> Option<&'static Field> {
        self.fields().iter().find(|f| f.key == id)
    }

    /// Put `text` in field `id`, if it has that field.
    fn set(&mut self, id: FieldId, text: String) {
        if self.field(id).is_none() || self.text(id) == text { return }
        if text.is_empty() { self.texts.remove(id); } else { self.texts.insert(id, text); }
        self.changed = true;
    }

    /// What is wrong with field `f` as typed.
    fn error(&self, f: &Field) -> Option<&'static str> {
        let t = self.text(f.key).trim();
        // Of two fields that stand for each other, the first says what is wrong with both.
        if let Some(why) = f.instead_error(|key| !self.text(key).trim().is_empty()) { return Some(why) }
        if t.is_empty() { return f.missing }
        match f.input {
            Input::Port if t.parse::<u16>().is_err() => Some("A port is a number up to 65535"),
            Input::Args => run_config::split_args(t).err(),
            Input::Env => run_config::split_env(t).err(),
            Input::Folder if std::path::Path::new(t).is_absolute() || std::path::Path::new(t).components().any(|c| matches!(c, std::path::Component::ParentDir)) => Some("The working folder must stay inside the project"),
            _ => f.path_error(Some(self.text(CWD.key).trim()), t),
        }
    }

    /// The configuration its fields make, or the first field's error.
    fn config(&self) -> Result<Configuration, &str> {
        let kind = *self.kind.as_ref().map_err(String::as_str)?;
        if let Some(why) = kind.fields.iter().find_map(|f| self.error(f)) { return Err(why) }
        let mut c = Configuration::new(self.text(NAME.key).trim(), kind);
        c.args = run_config::split_args(self.text(ARGS))?;
        c.env = run_config::split_env(self.text(ENV.key))?;
        c.cwd = Some(self.text(CWD.key).trim().to_owned()).filter(|t| !t.is_empty() && t != ".");
        for f in kind.fields.iter().filter(|f| ![NAME.key, ARGS, ENV.key, CWD.key].contains(&f.key)) {
            let t = self.text(f.key).trim();
            if t.is_empty() { continue }
            let value = match f.input {
                Input::Port => t.parse().map(Value::Number).map_err(|_| "A port is a number up to 65535")?,
                Input::Args | Input::Members => Value::List(run_config::split_args(t)?),
                _ => Value::Text(t.to_owned()),
            };
            c.values.insert(f.key, value);
        }
        c.check()?;
        Ok(c)
    }
}

impl RunDialog {
    fn new(list: run_config::Contents, found: Arc<run_config::Found>, tools: Vec<Tool>) -> Self {
        let mut d = Self { entries: Vec::new(), keys: 0, found, removed: Vec::new(), selected: None, tools, tool: None, said: Default::default(), error: None, notice: None, picker: None };
        for e in list.configurations.iter().map(Entry::of).chain(list.broken.into_iter().map(Entry::broken)) { d.insert(d.entries.len(), e) }
        d.selected = (!d.entries.is_empty()).then_some(0);
        d.link_members();
        d
    }

    /// Put `e` in the list at `at`.
    fn insert(&mut self, at: usize, e: Entry) {
        self.keys += 1;
        self.entries.insert(at, Entry { key: self.keys, ..e });
    }

    /// The configuration `m` stands for: a name is the file's (or one added here), not one only found in the project.
    fn member(&self, m: &Member) -> Option<&Entry> {
        self.entries.iter().find(|e| match m { Member::Entry(key) => e.key == *key, Member::Name(name) => !e.found && e.name() == name })
    }

    /// Names the compounds list become the configurations of the file they are of, to follow what those are renamed to.
    fn link_members(&mut self) {
        let keys: HashMap<String, u64> = self.entries.iter().filter(|e| e.in_file).map(|e| (e.name().to_owned(), e.key)).collect();
        for m in self.entries.iter_mut().flat_map(|e| &mut e.members) {
            if let Member::Name(name) = m && let Some(key) = keys.get(name) { *m = Member::Entry(*key) }
        }
    }

    /// Write what the compounds list, by the names of now, in their fields.
    fn name_members(&mut self) {
        let mut texts = Vec::new();
        for (i, c) in self.entries.iter().enumerate().filter(|(_, e)| e.kind == Ok(&run_config::COMPOUND)) {
            let mut names: Vec<String> = Vec::new();
            for m in &c.members {
                let name = match (self.member(m), m) { (Some(e), _) => e.name(), (None, Member::Name(name)) => name, (None, Member::Entry(_)) => "" };
                if !name.is_empty() && !names.iter().any(|n| n == name) { names.push(name.to_owned()) }
            }
            texts.push((i, run_config::join_args(&names)));
        }
        for (i, text) in texts { self.entries[i].set(MEMBERS, text) }
    }

    /// Whether Apply writes `e`: it was changed or added, or it was only found and a compound lists it.
    fn unsaved(&self, e: &Entry) -> bool {
        e.changed || e.original.is_none() && !e.in_file || e.found && self.entries.iter().any(|c| c.members.contains(&Member::Entry(e.key)))
    }

    /// The selected compound's list, each row with what it stands for: the project's programs in the tree's order, then
    /// what else it lists.
    fn member_rows(&self) -> Vec<(MemberRow, Member)> {
        let Some(c) = self.selected().map(|i| &self.entries[i]).filter(|e| e.kind == Ok(&run_config::COMPOUND)) else { return Vec::new() };
        let listed: Vec<(&Member, Option<&Entry>)> = c.members.iter().map(|m| (m, self.member(m))).collect();
        let programs = self.tree().into_iter().filter_map(|row| {
            let e = self.entries.get(row.entry?).filter(|e| e.starts_alone())?;
            let ticked = listed.iter().any(|(_, x)| x.is_some_and(|x| x.key == e.key));
            Some((MemberRow { label: row.label, kind: row.kind, ticked, found: row.found, why: None }, Member::Entry(e.key)))
        });
        let others = listed.iter().filter(|(_, e)| !e.is_some_and(Entry::starts_alone)).map(|&(m, e)| {
            let label = match (e, m) { (Some(e), _) => e.name(), (None, Member::Name(name)) => name, (None, Member::Entry(_)) => "" };
            let (kind, why) = match e.map(|e| &e.kind) {
                Some(Err(why)) => (None, why.clone()),
                Some(Ok(kind)) => (Some(*kind), run_config::not_started(Some(kind))),
                None => (None, run_config::not_started(None)),
            };
            (MemberRow { label: label.to_owned(), kind, ticked: true, found: false, why: Some(why) }, m.clone())
        });
        programs.chain(others).collect()
    }

    /// What the selected compound's list shows; empty for every other configuration.
    pub fn members(&self) -> Vec<MemberRow> {
        self.member_rows().into_iter().map(|(row, _)| row).collect()
    }

    /// Tick or untick row `n` of the selected compound's list.
    fn toggle_member(&mut self, n: usize) {
        let Some((row, member)) = self.member_rows().into_iter().nth(n) else { return };
        let Some(i) = self.selected() else { return };
        // By its name too: a missing one's that this one has.
        self.entries[i].members.retain(|m| *m != member && !matches!(m, Member::Name(name) if *name == row.label));
        if !row.ticked { self.entries[i].members.push(member) }
        self.name_members();
    }

    /// The selected configuration's index.
    pub fn selected(&self) -> Option<usize> {
        self.selected.filter(|&i| i < self.entries.len())
    }

    /// The configurations by kind, in RubyMine's order: each kind with any, as a heading, then its configurations; then
    /// what Lenz does not understand; last what the projects run on.
    pub fn tree(&self) -> Vec<TreeRow> {
        let mut rows = Vec::new();
        for kind in run_config::frameworks().map(Some).chain([None]) {
            let mine: Vec<(usize, &Entry)> = self.entries.iter().enumerate().filter(|(_, e)| e.kind.as_ref().ok().copied() == kind).collect();
            if mine.is_empty() { continue }
            let broken = kind.is_none();
            rows.push(TreeRow { depth: 0, label: kind.map_or("Not understood", |k| k.heading).into(), kind, entry: None, changed: false, found: false, broken, tool: None, open: None, file: None });
            for (i, e) in mine {
                let name = e.text(NAME.key).trim();
                let changed = self.unsaved(e);
                rows.push(TreeRow { depth: 1, label: if name.is_empty() { "Unnamed".into() } else { name.to_owned() }, kind, entry: Some(i), changed, found: e.found && !changed, broken, tool: None, open: None, file: None });
            }
        }
        rows.extend(self.tool_rows());
        rows
    }

    /// The + menu: what was found in this project, then each language's frameworks.
    pub fn choices(&self) -> Vec<Choice> {
        let mut found: Vec<(Kind, Option<String>)> = Vec::new();
        for c in &self.found.configurations {
            if !found.iter().any(|(kind, folder)| *kind == c.kind && *folder == c.cwd) { found.push((c.kind, c.cwd.clone())) }
        }
        let groups = run_config::GROUPS.iter().map(|g| (g.name, g.frameworks.iter().map(|&k| (k, None)).collect()));
        std::iter::once(("In this project", found)).chain(groups)
            .flat_map(|(name, kinds): (_, Vec<_>)| kinds.into_iter().enumerate().map(move |(i, (kind, folder))| Choice { heading: (i == 0).then_some(name), kind, folder })).collect()
    }

    /// Whether Import from RubyMine is offered: the project has Ruby.
    pub fn offers_import(&self) -> bool {
        self.found.has(&run_config::ruby::GROUP)
    }

    /// The selected configuration's kind, as its fields' heading says; none for one Lenz cannot use.
    pub fn kind(&self) -> Option<Kind> {
        self.entries.get(self.selected()?)?.kind.as_ref().ok().copied()
    }

    /// Why the selected entry of the file cannot be used, if so.
    pub fn broken(&self) -> Option<&str> {
        self.entries.get(self.selected()?)?.kind.as_ref().err().map(String::as_str)
    }

    /// The selected configuration's fields, in RubyMine's order for its kind.
    pub fn fields(&self) -> Vec<FieldView> {
        let Some(e) = self.selected().map(|i| &self.entries[i]) else { return self.tool_fields() };
        e.fields().iter().map(|f| FieldView {
            id: f.key,
            label: f.label,
            value: e.text(f.key).to_owned(),
            input: match f.input { Input::Choice { usual, .. } => FieldInput::Choice(usual), Input::Folder => FieldInput::Folder, Input::Members => FieldInput::Members, _ => FieldInput::Text },
            placeholder: f.placeholder.into(),
            error: e.error(f),
            part: f.part,
            narrow: matches!(f.input, Input::Port),
            note: None,
        }).collect()
    }

    /// Field `id` as typed: of the selected configuration, or of the *Tools* row in use.
    pub fn value(&self, id: FieldId) -> &str {
        self.selected().map_or_else(|| self.beginning(id), |i| self.entries[i].text(id))
    }

    /// What the selected configuration runs, as it is typed now.
    pub fn command_line(&self) -> Option<String> {
        let e = &self.entries[self.selected()?];
        e.config().ok().map(|c| c.detail())
    }

    /// Whether anything was changed, added or removed since it opened or was last applied.
    pub fn changed(&self) -> bool {
        self.configurations_changed() || self.tools_changed()
    }

    fn configurations_changed(&self) -> bool {
        !self.removed.is_empty() || self.entries.iter().any(|e| self.unsaved(e))
    }

    /// Why Apply (and OK, Run and Debug) cannot write now.
    pub fn unappliable(&self) -> Option<String> {
        let mut seen: Vec<&str> = Vec::new();
        for e in &self.entries {
            let name = e.text(NAME.key).trim();
            if e.kind.is_ok() && let Err(why) = e.config() { return Some(format!("“{}”: {why}", if name.is_empty() { "Unnamed" } else { name })) }
            if seen.contains(&name) { return Some(format!("Two configurations are named “{name}”")) }
            seen.push(name);
        }
        self.tools.iter().find_map(Tool::wrong)
    }

    /// Why the selected configuration cannot be debugged: a compound by the others as they are here.
    fn undebuggable(&self) -> Option<&'static str> {
        let e = self.entries.get(self.selected()?)?;
        let configurations = if e.kind == Ok(&run_config::COMPOUND) { self.entries.iter().filter(|e| e.in_file || self.unsaved(e)).filter_map(|e| e.config().ok()).collect() } else { Vec::new() };
        match e.config() {
            Ok(c) => run_config::undebuggable(&c, &run_config::Contents { configurations, broken: Vec::new() }, &self.found),
            Err(_) => run_config::for_kind(self.kind()?, &self.found).err(),
        }
    }

    /// Why `button` is unavailable now.
    pub fn disabled(&self, button: DialogButton) -> Option<String> {
        match button {
            DialogButton::Cancel => None,
            DialogButton::Apply if !self.changed() => Some("Nothing changed".into()),
            DialogButton::Run | DialogButton::Debug if self.selected().is_none() => Some("Choose a configuration".into()),
            DialogButton::Run | DialogButton::Debug if self.broken().is_some() => self.broken().map(str::to_owned),
            DialogButton::Debug if let Some(why) = self.undebuggable() => Some(why.into()),
            _ => self.unappliable(),
        }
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
        let tools = matches!(command, DialogCommand::OpenTools);
        if let DialogCommand::Open(_) | DialogCommand::OpenTools = command {
            let (list, error) = run_config::all(&root, &self.state.found);
            let (rows, at) = self.tools_of(&root, tools);
            let mut dialog = RunDialog::new(list, self.state.found.clone(), rows);
            let wanted = if let DialogCommand::Open(Some(name)) = command { Some(name) } else { self.launches_last_name() };
            if let Some(i) = wanted.and_then(|n| dialog.entries.iter().position(|e| e.original.as_deref() == Some(n.as_str()))) { dialog.selected = Some(i) }
            if tools && !dialog.tools.is_empty() { dialog.choose(None, Some(at.unwrap_or(0))) }
            dialog.error = error;
            self.state.run_dialog = Some(dialog);
            self.say_tool(&root);
            return repaint;
        }
        let Some(d) = self.state.run_dialog.as_mut() else { return Effect::default() };
        // Anything else done in the dialog closes a field's open list.
        if !matches!(command, DialogCommand::OpenPicker(_) | DialogCommand::PickerSelect(_) | DialogCommand::PickerFilter(_) | DialogCommand::PickerChoose(_) | DialogCommand::ClosePicker) { d.picker = None }
        d.notice = None;
        // What the row in use shows is read from the disk: not again while its list is only looked through, or at each letter.
        let listing = matches!(command, DialogCommand::SetField(..) | DialogCommand::OpenPicker(_) | DialogCommand::PickerSelect(_) | DialogCommand::PickerFilter(_) | DialogCommand::ClosePicker);
        match command {
            DialogCommand::Open(_) | DialogCommand::OpenTools => {}
            DialogCommand::Select(i) => if i < d.entries.len() { d.choose(Some(i), None) },
            DialogCommand::SelectTool(i) => if i < d.tools.len() { d.choose(None, Some(i)) },
            DialogCommand::Fold(i, open) => d.fold(i, open),
            DialogCommand::Step(forward) => d.step(forward),
            DialogCommand::Add { kind, folder } => {
                let mut name = "Unnamed".to_owned();
                let mut n = 2;
                while d.entries.iter().any(|e| e.text(NAME.key).trim() == name) { name = format!("Unnamed ({n})"); n += 1 }
                let mut e = Entry::of(&Configuration { cwd: folder, ..Configuration::new(name, kind) });
                e.original = None;
                e.in_file = false;
                e.changed = true;
                d.insert(d.entries.len(), e);
                d.choose(Some(d.entries.len() - 1), None);
            }
            DialogCommand::Remove => if let Some(i) = d.selected() {
                let e = d.entries.remove(i);
                let name = e.original.filter(|_| e.in_file);
                // The compounds of the file list its name still.
                for c in &mut d.entries {
                    if let Some(name) = &name { for m in c.members.iter_mut().filter(|m| **m == Member::Entry(e.key)) { *m = Member::Name(name.clone()) } }
                    c.members.retain(|m| *m != Member::Entry(e.key));
                }
                d.removed.extend(name);
                d.name_members();
                d.selected = if d.entries.is_empty() { None } else { Some(i.min(d.entries.len() - 1)) };
            },
            DialogCommand::Copy => if let Some(i) = d.selected().filter(|_| d.broken().is_none()) {
                let mut e = d.entries[i].clone();
                let base = format!("{} (copy)", e.text(NAME.key).trim());
                let mut name = base.clone();
                let mut n = 2;
                while d.entries.iter().any(|x| x.text(NAME.key).trim() == name) { name = format!("{base} {n}"); n += 1 }
                e.texts.insert(NAME.key, name);
                e.original = None;
                e.in_file = false;
                e.found = false;
                e.changed = true;
                d.insert(i + 1, e);
                d.selected = Some(i + 1);
            },
            DialogCommand::SetField(id, text) if d.tool.is_some() => d.set_beginning(id, text),
            DialogCommand::SetField(id, text) => if let Some(i) = d.selected().filter(|_| id != MEMBERS) {
                d.entries[i].set(id, text);
                if id == NAME.key { d.name_members() }
            },
            DialogCommand::ToggleMember(n) => d.toggle_member(n),
            DialogCommand::OpenPicker(ENVIRONMENT) if d.tool.is_some() => self.open_versions(&root),
            DialogCommand::OpenPicker(RUNNER) if d.tool.is_some() => self.open_runners(&root),
            DialogCommand::OpenPicker(DEBUGGER) if d.tool.is_some() => self.open_debuggers(),
            DialogCommand::OpenPicker(id) => if let Some(i) = d.selected() {
                let e = &d.entries[i];
                let current = e.text(id).trim().to_owned();
                let options: Vec<FieldOption> = match e.field(id).map(|f| f.input) {
                    // The usual ones, then the project's own.
                    Some(Input::Choice { usual, more }) => {
                        let place = Place { root: root.clone(), cwd: root.join(e.text(CWD.key).trim()), env: run_config::Env::default(), cache: PathBuf::new() };
                        let mut names: Vec<String> = usual.iter().map(|s| (*s).to_owned()).collect();
                        names.extend(more(&place).into_iter().filter(|n| !usual.contains(&n.as_str())));
                        names.into_iter().map(|n| FieldOption { label: n.clone(), value: n, ..FieldOption::default() }).collect()
                    }
                    // The project folder, then its folders as a tree (those the project's index holds: ignored ones never).
                    Some(Input::Folder) => {
                        // Each folder once, with the folders above it (a tree has no gaps), in the tree's order.
                        let mut dirs: std::collections::BTreeSet<Vec<String>> = std::collections::BTreeSet::new();
                        for dir in self.state.project.as_ref().into_iter().flat_map(|p| p.dirs()) {
                            let parts: Vec<String> = dir.split('/').filter(|s| !s.is_empty()).map(str::to_owned).collect();
                            for n in 1..=parts.len() { dirs.insert(parts[..n].to_vec()); }
                            if dirs.len() >= PICKER_FOLDERS { break }
                        }
                        std::iter::once(FieldOption { label: "the project folder".into(), ..FieldOption::default() })
                            .chain(dirs.into_iter().take(PICKER_FOLDERS).map(|parts| FieldOption {
                                value: parts.join("/"),
                                label: parts.last().cloned().unwrap_or_default(),
                                depth: parts.len() as u16,
                                ..FieldOption::default()
                            })).collect()
                    }
                    _ => Vec::new(),
                };
                if !options.is_empty() {
                    let at = options.iter().position(|o| o.value == current).unwrap_or(0);
                    if let Some(d) = self.state.run_dialog.as_mut() { d.picker = Some(Picker { at, ..Picker::of(id, options) }) }
                }
            },
            DialogCommand::PickerSelect(n) => if let Some(p) = d.picker.as_mut() { p.at = n.min(p.shown().len().saturating_sub(1)) },
            DialogCommand::PickerFilter(text) => if let Some(p) = d.picker.as_mut() {
                p.typed = p.versions.and_then(|environment| tools::typed(environment, &text, self.home.as_deref()));
                (p.filter, p.at) = (text, 0);
            },
            DialogCommand::PickerChoose(n) if let Some(p) = d.picker.as_mut() && let Some(environment) = p.versions => {
                match p.shown().into_iter().nth(n.unwrap_or(p.at)).map(|o| o.pick) {
                    Some(Pick::Version(version)) => { d.picker = None; d.choose_version(version) }
                    Some(Pick::Program) => (p.filter, p.typed, p.at) = ("/".into(), tools::typed(environment, "/", None), 0),
                    // It stays open, for the versions to come or a corrected path.
                    Some(Pick::Refused | Pick::Value | Pick::Runner(_) | Pick::Debugger(_)) | None => {}
                }
            }
            DialogCommand::PickerChoose(n) => if let Some(p) = d.picker.take() {
                match (p.shown().into_iter().nth(n.unwrap_or(p.at)), d.selected()) {
                    (Some(o), Some(i)) => d.entries[i].set(p.field, o.value),
                    (Some(FieldOption { pick: Pick::Runner(id), .. }), None) => d.choose_runner(id),
                    (Some(FieldOption { pick: Pick::Debugger(name), .. }), None) => d.choose_debugger(name),
                    _ => {}
                }
            },
            DialogCommand::ClosePicker => d.picker = None,
            DialogCommand::Cycle(id, forward) => if let Some(i) = d.selected() {
                let e = &mut d.entries[i];
                let Some(Input::Choice { usual, .. }) = e.field(id).map(|f| f.input) else { return repaint };
                let now = e.text(id).trim();
                let next = match (usual.iter().position(|v| *v == now), forward) {
                    (None, true) => usual.first(),
                    (None, false) => usual.last(),
                    (Some(a), true) => usual.iter().cycle().nth(a + 1),
                    (Some(a), false) => usual.iter().rev().cycle().nth(usual.len() - a),
                };
                if let Some(v) = next { e.set(id, (*v).to_owned()) }
            },
            DialogCommand::ImportRubyMine if !d.offers_import() => {}
            DialogCommand::ImportRubyMine => {
                let found = run_config::rubymine::find(&root);
                let mut added = 0;
                let mut left: Vec<String> = found.skipped.iter().map(|(n, why)| format!("“{n}” ({why})")).collect();
                for c in found.configurations {
                    if d.entries.iter().any(|e| e.text(NAME.key).trim() == c.name) { left.push(format!("“{}” (the name is taken)", c.name)); continue }
                    let mut e = Entry::of(&c);
                    e.original = None;
                    e.in_file = false;
                    e.changed = true;
                    d.insert(d.entries.len(), e);
                    added += 1;
                }
                if added > 0 { d.choose(Some(d.entries.len() - 1), None) }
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
        if !listing { self.say_tool(&root) }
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
            // The top bar's list and choice follow what was written, and Automatic what the project runs on now.
            self.reread_runs();
            self.say_tool(root);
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

    /// Write every change: what the projects run on, then the configurations. What was written stays so when the rest cannot be.
    fn apply_run_dialog(&mut self, root: &Path) -> Result<(), String> {
        let Some(d) = self.state.run_dialog.as_ref() else { return Ok(()) };
        if let Some(why) = d.unappliable() { return Err(why) }
        let configurations = d.configurations_changed();
        let tools = self.apply_tools()?;
        let configurations = if configurations { Some(self.apply_configurations(root)?) } else { None };
        if let Some(d) = self.state.run_dialog.as_mut() {
            d.error = None;
            d.notice = Some([tools, configurations].into_iter().flatten().collect::<Vec<_>>().join(". "));
        }
        Ok(())
    }

    /// Write the file: removals, then each changed or added configuration in place of its old table. What was done.
    fn apply_configurations(&mut self, root: &Path) -> Result<String, String> {
        if let Some(why) = self.run_file_busy() { return Err(why) }
        let Some(d) = self.state.run_dialog.as_ref() else { return Err("The dialog is closed".into()) };
        let current = run_config::read(root)?;
        // Each one written: its key, its name in the file, and what it is now.
        let written: Vec<(u64, Option<String>, Configuration)> = d.entries.iter().filter(|e| d.unsaved(e))
            .filter_map(|e| Some((e.key, e.original.clone().filter(|_| e.in_file), e.config().ok()?))).collect();
        let renamed: Vec<(String, String)> = written.iter().filter_map(|(_, from, c)| from.clone().filter(|from| *from != c.name).map(|from| (from, c.name.clone()))).collect();
        // A name that another takes: the table that had it goes first.
        let taken = |from: &str| renamed.iter().any(|(f, _)| f == from) && written.iter().any(|(.., c)| c.name == from);
        let leaving = written.iter().filter_map(|(_, from, _)| from.as_ref()).filter(|from| taken(from));
        let edits: Vec<run_config::Edit> = d.removed.iter().chain(leaving).filter(|name| current.has(name)).map(|name| (Some(name.as_str()), None))
            .chain(written.iter().map(|(_, from, c)| (from.as_deref().filter(|from| !taken(from)), Some(c)))).collect();
        let count = written.len() + d.removed.len();
        run_config::save(root, &edits)?;
        self.configurations_renamed(root, &renamed);
        if let Some(d) = self.state.run_dialog.as_mut() {
            d.removed.clear();
            for (key, _, c) in written {
                if let Some(e) = d.entries.iter_mut().find(|e| e.key == key) {
                    e.original = Some(c.name);
                    e.in_file = true;
                    e.found = false;
                    e.changed = false;
                }
            }
            d.link_members();
        }
        self.state.messages.push(format!("Saved {count} run configuration change{} in {}", if count == 1 { "" } else { "s" }, run_config::FILE));
        self.reload_run_file(root);
        Ok(format!("Saved {count} change{} in {}", if count == 1 { "" } else { "s" }, run_config::FILE))
    }
}
