//! The Add and Edit Connection form: its kind, fields, focus and validation. Only SQLite connects so far: the other
//! kinds are listed with their fields disabled and the reason. No password is ever written to the list.
use std::path::Path;

use crate::connections::{Connection, Kind, Written, folder_name};

/// A field of the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Name,
    Path,
    Id,
    Host,
    Port,
    Database,
    User,
    Password,
    Tls,
    CaFile,
    Production,
}

impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Field::Name => "Name",
            Field::Path => "Database file",
            Field::Id => "Folder id",
            Field::Host => "Host",
            Field::Port => "Port",
            Field::Database => "Database",
            Field::User => "User",
            Field::Password => "Password",
            Field::Tls => "TLS mode",
            Field::CaFile => "CA file",
            Field::Production => "Production",
        }
    }
}

const FILE_FIELDS: &[Field] = &[Field::Name, Field::Path, Field::Id];
const SERVER_FIELDS: &[Field] = &[Field::Name, Field::Host, Field::Port, Field::Database, Field::User, Field::Password, Field::Tls,
    Field::CaFile, Field::Production, Field::Id];

/// Where the form's keys go: Tab and Shift+Tab move between the stops that are enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Kind,
    Field(Field),
    Test,
    Save,
    Cancel,
}

impl Stop {
    /// A button's label.
    pub fn label(self) -> &'static str {
        match self {
            Stop::Kind => "Kind",
            Stop::Field(field) => field.label(),
            Stop::Test => "Test",
            Stop::Save => "Save",
            Stop::Cancel => "Cancel",
        }
    }
}

/// A Test's progress: its number while the database opens, so a late reply for an older Test is dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Probe {
    Idle,
    Testing(u64),
    Passed(String),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Form {
    /// The id of the connection edited; none while adding one.
    pub editing: Option<String>,
    pub kind: Kind,
    values: Vec<(Field, String)>,
    pub focus: Stop,
    errors: Vec<(Field, String)>,
    pub test: Probe,
    /// Why the list refused the last Save.
    pub refused: Option<String>,
}

impl Form {
    /// An empty form for a new connection.
    pub fn add() -> Self {
        let values = vec![(Field::Port, "5432".to_owned()), (Field::Tls, "prefer".to_owned()), (Field::Production, "no".to_owned())];
        Self { editing: None, kind: Kind::Sqlite, values, focus: Stop::Field(Field::Name), errors: Vec::new(), test: Probe::Idle, refused: None }
    }

    /// The form for `connection`, with its path as the list writes it.
    pub fn edit(connection: &Connection, path: &str) -> Self {
        let mut form = Self::add();
        form.editing = Some(connection.id.clone());
        form.kind = connection.kind;
        form.values.extend([(Field::Name, connection.name.clone()), (Field::Path, path.to_owned()), (Field::Id, connection.id.clone())]);
        form
    }

    pub fn title(&self) -> &'static str { if self.editing.is_some() { "Edit Connection" } else { "Add Connection" } }

    /// The line under the title.
    pub fn note(&self) -> &'static str {
        "Lenz SQL opens databases read-only. A relative path starts in connections.toml's folder; the folder id names \
         the consoles folder (the name when left empty). No password is written to connections.toml."
    }

    /// The kind's fields, in order, enabled or not.
    pub fn fields(&self) -> &'static [Field] { if self.kind.file() { FILE_FIELDS } else { SERVER_FIELDS } }

    pub fn value(&self, field: Field) -> &str {
        self.values.iter().find(|(f, _)| *f == field).map_or("", |(_, v)| v.as_str())
    }

    /// Why `field` is refused when Save or Test last checked it.
    pub fn error(&self, field: Field) -> Option<&str> {
        self.errors.iter().find(|(f, _)| *f == field).map(|(_, e)| e.as_str())
    }

    /// Whether a field can be typed in, else why not.
    pub fn field_ready(&self, field: Field) -> Result<(), &'static str> {
        if let Some(why) = self.kind.missing() { return Err(why); }
        match field {
            Field::Password => Err("Passwords arrive with ticket 04, kept outside connections.toml"),
            Field::Production => Err("The Production tag arrives with ticket 06"),
            Field::Id if self.editing.is_some() => Err("The id names the consoles folder, so it stays"),
            _ => Ok(()),
        }
    }

    /// Whether a stop takes the focus, else why not.
    pub fn stop_ready(&self, stop: Stop) -> Result<(), &'static str> {
        match stop {
            Stop::Kind | Stop::Cancel => Ok(()),
            Stop::Field(field) if !self.fields().contains(&field) => Err("Not a field of this kind"),
            Stop::Field(field) => self.field_ready(field),
            Stop::Save => self.kind.missing().map_or(Ok(()), Err),
            Stop::Test if matches!(self.test, Probe::Testing(_)) => Err("Testing…"),
            Stop::Test => self.kind.missing().map_or(Ok(()), Err),
        }
    }

    /// The stops Tab visits, in order.
    pub fn stops(&self) -> Vec<Stop> {
        std::iter::once(Stop::Kind).chain(self.fields().iter().map(|f| Stop::Field(*f))).chain([Stop::Test, Stop::Save, Stop::Cancel])
            .filter(|s| self.stop_ready(*s).is_ok() || *s == self.focus).collect()
    }

    /// Moves the focus to the next (`forward`) or previous enabled stop, wrapping.
    pub(crate) fn step(&mut self, forward: bool) {
        let stops = self.stops();
        let at = stops.iter().position(|s| *s == self.focus).unwrap_or(0);
        let n = stops.len();
        let mut next = at;
        for _ in 0..n {
            next = if forward { (next + 1) % n } else { (next + n - 1) % n };
            if self.stop_ready(stops[next]).is_ok() { break; }
        }
        self.focus = stops[next];
    }

    pub(crate) fn set_kind(&mut self, kind: Kind) {
        if kind == self.kind { return; }
        self.kind = kind;
        let port = if kind == Kind::Redshift { "5439" } else { "5432" };
        self.put(Field::Port, port.to_owned());
        self.errors.clear();
        self.test = Probe::Idle;
        if self.stop_ready(self.focus).is_err() { self.focus = Stop::Kind; }
    }

    /// The focused field's text is now `text`; its error goes, and a Test of another path no longer counts.
    pub(crate) fn type_text(&mut self, text: String) {
        let Stop::Field(field) = self.focus else { return };
        self.errors.retain(|(f, _)| *f != field);
        if field == Field::Path { self.test = Probe::Idle; }
        self.put(field, text);
    }

    fn put(&mut self, field: Field, text: String) {
        match self.values.iter_mut().find(|(f, _)| *f == field) {
            Some((_, v)) => *v = text,
            None => self.values.push((field, text)),
        }
    }

    /// The database file as the list would read it.
    pub(crate) fn file(&self, list_folder: &Path) -> std::path::PathBuf { list_folder.join(self.value(Field::Path).trim()) }

    /// Checks the path for Test: the field's error, if any.
    pub(crate) fn check_path(&mut self, list_folder: &Path) -> Result<(), String> {
        let path = self.value(Field::Path).trim();
        let error = if path.is_empty() {
            Some("Required".to_owned())
        } else if !self.file(list_folder).is_file() {
            Some(format!("No file at {}", self.file(list_folder).display()))
        } else {
            None
        };
        self.errors.retain(|(f, _)| *f != Field::Path);
        match error {
            Some(e) => { self.errors.push((Field::Path, e.clone())); Err(e) }
            None => Ok(()),
        }
    }

    /// Checks every field for Save as the list's rules would: each field's reason, or what to write.
    pub(crate) fn check(&mut self, others: &[Connection], list_folder: &Path) -> Result<Written, String> {
        let (name, id) = (self.value(Field::Name).trim().to_owned(), self.value(Field::Id).trim().to_owned());
        let editing = self.editing.clone();
        let others: Vec<&Connection> = others.iter().filter(|c| Some(&c.id) != editing.as_ref()).collect();
        let mut errors = Vec::new();
        if name.is_empty() {
            errors.push((Field::Name, "Required".to_owned()));
        } else if others.iter().any(|c| c.name == name) {
            errors.push((Field::Name, "Another connection has this name".to_owned()));
        }
        if editing.is_none() {
            let folder = folder_name(if id.is_empty() { &name } else { &id });
            let field = if id.is_empty() { Field::Name } else { Field::Id };
            if !id.is_empty() && folder != id {
                errors.push((Field::Id, "Use no / \\ : * ? \" < > |, control characters or leading dot".to_owned()));
            } else if folder.is_empty() && !name.is_empty() {
                errors.push((field, "This names no folder: give a folder id".to_owned()));
            } else if others.iter().any(|c| c.id.eq_ignore_ascii_case(&folder)) {
                errors.push((field, format!("Another connection's consoles are in {folder:?}: give a folder id")));
            }
        }
        let path = self.check_path(list_folder).err();
        self.errors = errors;
        if let Some(e) = path { self.errors.push((Field::Path, e)); }
        // The first refusal in the form's order.
        let fields = self.fields();
        self.errors.sort_by_key(|(f, _)| fields.iter().position(|x| x == f));
        if let Some((field, e)) = self.errors.first() {
            let message = format!("{}: {e}", field.label());
            self.focus = Stop::Field(*field);
            return Err(message);
        }
        // The id is written only when the name's folder would differ.
        let id = (!id.is_empty() && editing.is_none() && folder_name(&name) != id).then_some(id);
        Ok(Written { name, kind: self.kind, path: self.value(Field::Path).trim().to_owned(), id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_skips_disabled_fields_and_wraps() {
        let mut form = Form::add();
        let mut seen = vec![form.focus];
        for _ in 0..6 { form.step(true); seen.push(form.focus); }
        assert_eq!(seen, [Stop::Field(Field::Name), Stop::Field(Field::Path), Stop::Field(Field::Id), Stop::Test, Stop::Save, Stop::Cancel, Stop::Kind]);
        form.step(false);
        assert_eq!(form.focus, Stop::Cancel);
        form.focus = Stop::Kind;
        form.set_kind(Kind::Postgresql);
        assert_eq!(form.stops(), [Stop::Kind, Stop::Cancel], "a kind without its driver: its fields are disabled");
        assert_eq!(form.field_ready(Field::Host), Err("PostgreSQL arrives with ticket 04"));
        assert_eq!(form.value(Field::Port), "5432");
        form.set_kind(Kind::Redshift);
        assert_eq!(form.value(Field::Port), "5439");
    }
}
