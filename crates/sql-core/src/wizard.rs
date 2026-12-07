//! The Add and Edit Connection form: its kind, fields, focus and validation. No password is ever written to the list:
//! it goes to the source the form names, the OS keyring or `secrets.toml`.
use std::path::{Path, PathBuf};

use crate::connections::{Connection, Kind, REDSHIFT_PASSWORD, Secret, Server, Tls, Written, folder_name};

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
    /// Where the password is kept.
    Secret,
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
            Field::Secret => "Password in",
            Field::Password => "Password",
            Field::Tls => "TLS mode",
            Field::CaFile => "CA file",
            Field::Production => "Production",
        }
    }
}

const FILE_FIELDS: &[Field] = &[Field::Name, Field::Path, Field::Production, Field::Id];
const SERVER_FIELDS: &[Field] = &[Field::Name, Field::Host, Field::Port, Field::Database, Field::User, Field::Secret, Field::Password,
    Field::Tls, Field::CaFile, Field::Production, Field::Id];
const TLS: &[&str] = &["disable", "require", "verify-full"];
const SECRETS: &[&str] = &["keyring", "plaintext", "none"];
/// Redshift signs in with a password; IAM credentials come later.
const REDSHIFT_SECRETS: &[&str] = &["keyring", "plaintext"];
const YES_NO: &[&str] = &["no", "yes"];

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
    /// Where the edited connection's password was kept: typing none keeps it there.
    stored: Option<Secret>,
}

impl Form {
    /// An empty form for a new connection.
    pub fn add() -> Self {
        let values = vec![(Field::Port, "5432".to_owned()), (Field::Secret, Secret::Keyring.key().to_owned()), (Field::Tls, Tls::VerifyFull.key().to_owned()),
            (Field::Production, "no".to_owned())];
        Self { editing: None, kind: Kind::Sqlite, values, focus: Stop::Field(Field::Name), errors: Vec::new(), test: Probe::Idle, refused: None, stored: None }
    }

    /// The form for `connection`, with its path as the list writes it. Its password is not shown: leaving the field
    /// empty keeps it.
    pub fn edit(connection: &Connection, path: &str) -> Self {
        let mut form = Self::add();
        form.editing = Some(connection.id.clone());
        form.kind = connection.kind;
        form.values.extend([(Field::Name, connection.name.clone()), (Field::Path, path.to_owned()), (Field::Id, connection.id.clone())]);
        form.put(Field::Production, if connection.production { "yes" } else { "no" }.to_owned());
        if let Some(server) = &connection.server {
            form.stored = Some(server.secret);
            for (field, value) in [(Field::Host, server.host.clone()), (Field::Port, server.port.to_string()), (Field::Database, server.database.clone()),
                (Field::User, server.user.clone()), (Field::Secret, server.secret.key().to_owned()), (Field::Tls, server.tls.key().to_owned()),
                (Field::CaFile, server.ca_file.as_ref().map_or(String::new(), |f| f.display().to_string()))] {
                form.put(field, value);
            }
        }
        form
    }

    pub fn title(&self) -> &'static str { if self.editing.is_some() { "Edit Connection" } else { "Add Connection" } }

    /// The line under the title.
    pub fn note(&self) -> &'static str {
        match (self.kind.file(), self.editing.is_some()) {
            (true, _) => "Lenz SQL opens databases read-only until Allow Writes. A relative path starts in connections.toml's folder; the folder id \
                names the consoles folder (the name when left empty).",
            (false, false) => "Lenz SQL opens databases read-only until Allow Writes. The password goes to the OS keyring or secrets.toml, never to \
                connections.toml; the folder id names the consoles folder (the name when left empty).",
            (false, true) => "Lenz SQL opens databases read-only until Allow Writes. Leave Password empty to keep the one stored; the password goes \
                to the OS keyring or secrets.toml, never to connections.toml.",
        }
    }

    /// A field's values to choose from, when it has a fixed set: Left, Right and Space step through them.
    pub fn choices(&self, field: Field) -> Option<&'static [&'static str]> {
        match field {
            Field::Tls => Some(TLS),
            Field::Secret => Some(if self.kind == Kind::Redshift { REDSHIFT_SECRETS } else { SECRETS }),
            Field::Production => Some(YES_NO),
            _ => None,
        }
    }

    /// The next (`forward`) or previous value of a field with choices, wrapping.
    pub fn cycled(&self, field: Field, forward: bool) -> Option<String> {
        let choices = self.choices(field)?;
        let at = choices.iter().position(|c| *c == self.value(field)).unwrap_or(0);
        let n = choices.len();
        Some(choices[if forward { (at + 1) % n } else { (at + n - 1) % n }].to_owned())
    }

    /// Whether `text` can be a field's value: a field with choices takes only them.
    pub fn accepts(&self, field: Field, text: &str) -> Result<(), &'static str> {
        match self.choices(field) {
            Some(choices) if !choices.contains(&text) => Err("Choose one of the field's values (Left, Right or Space)"),
            _ => Ok(()),
        }
    }

    /// A field's value as both adapters show it: the password as dots.
    pub fn shown(&self, field: Field) -> String {
        match field {
            Field::Password => "•".repeat(self.value(field).chars().count()),
            _ => self.value(field).to_owned(),
        }
    }

    /// A line under the field about the value chosen.
    pub fn hint(&self, field: Field) -> Option<&'static str> {
        match (field, self.value(field)) {
            (Field::Secret, "plaintext") => Some(crate::secrets::PLAINTEXT),
            (Field::Tls, "require") => Some("Encrypts without checking the server's certificate"),
            (Field::Tls, "disable") => Some("Sends everything, the password too, unencrypted"),
            (Field::Production, "yes") => Some("Shown in red; Allow Writes asks for the connection's name"),
            _ => None,
        }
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
        match field {
            Field::Password if self.value(Field::Secret) == "none" => Err("No password: the server signs this user in another way"),
            Field::CaFile if self.value(Field::Tls) != "verify-full" => Err("Used with verify-full only"),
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
            Stop::Test if matches!(self.test, Probe::Testing(_)) => Err("Testing…"),
            Stop::Save | Stop::Test => Ok(()),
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
        self.put(Field::Port, kind.port().to_string());
        if self.value(Field::Secret) == "none" && self.choices(Field::Secret).is_some_and(|c| !c.contains(&"none")) {
            self.put(Field::Secret, Secret::Keyring.key().to_owned());
        }
        self.errors.clear();
        self.test = Probe::Idle;
        if self.stop_ready(self.focus).is_err() { self.focus = Stop::Kind; }
    }

    /// The focused field's text is now `text`; its error goes, and a Test of another database no longer counts.
    pub(crate) fn type_text(&mut self, text: String) {
        let Stop::Field(field) = self.focus else { return };
        self.errors.retain(|(f, _)| *f != field);
        if !matches!(field, Field::Name | Field::Id) { self.test = Probe::Idle; }
        self.put(field, text);
    }

    /// The password typed, if any.
    pub(crate) fn password(&self) -> Option<String> { Some(self.value(Field::Password).to_owned()).filter(|p| !p.is_empty()) }

    /// Where the edited connection's password was before this form.
    pub(crate) fn stored(&self) -> Option<Secret> { self.stored }

    /// Checks the server's fields for Test and Save: the server, its CA file read from `list_folder`, or each field's
    /// reason.
    pub(crate) fn check_server(&mut self, list_folder: &Path) -> Result<Server, Vec<(Field, String)>> {
        let mut errors = Vec::new();
        let required = |field: Field, errors: &mut Vec<(Field, String)>| {
            let value = self.value(field).trim().to_owned();
            if value.is_empty() { errors.push((field, "Required".to_owned())); }
            value
        };
        let (host, database, user) = (required(Field::Host, &mut errors), required(Field::Database, &mut errors), required(Field::User, &mut errors));
        let port = self.value(Field::Port).trim().parse::<u16>().ok().filter(|p| *p > 0);
        if port.is_none() { errors.push((Field::Port, "A port number from 1 to 65535".to_owned())); }
        let tls = Tls::from_key(self.value(Field::Tls)).unwrap_or(Tls::VerifyFull);
        let secret = Secret::from_key(self.value(Field::Secret)).unwrap_or(Secret::Keyring);
        if self.kind == Kind::Redshift && secret == Secret::None { errors.push((Field::Secret, REDSHIFT_PASSWORD.to_owned())); }
        let ca = self.value(Field::CaFile).trim();
        let ca_file = (tls == Tls::VerifyFull && !ca.is_empty()).then(|| list_folder.join(ca));
        if let Some(file) = &ca_file && !file.is_file() { errors.push((Field::CaFile, format!("No file at {}", file.display()))); }
        if !errors.is_empty() { return Err(errors); }
        Ok(Server { host, port: port.unwrap_or(5432), database, user, tls, ca_file, secret, statement_timeout: None })
    }

    /// Records `errors` and moves the focus to the first in the form's order; the notice for it.
    fn refuse(&mut self, mut errors: Vec<(Field, String)>) -> String {
        let fields = self.fields();
        errors.sort_by_key(|(f, _)| fields.iter().position(|x| x == f));
        self.errors = errors;
        let Some((field, e)) = self.errors.first() else { return String::new() };
        self.focus = Stop::Field(*field);
        format!("{}: {e}", field.label())
    }

    /// Checks the fields Test needs; its reason when one is refused.
    pub(crate) fn check_test(&mut self, list_folder: &Path) -> Result<Option<Server>, String> {
        if self.kind.file() {
            return self.check_path(list_folder).map(|()| None).map_err(|e| format!("{}: {e}", Field::Path.label()));
        }
        match self.check_server(list_folder) {
            Ok(server) => { self.errors.clear(); Ok(Some(server)) }
            Err(errors) => Err(self.refuse(errors)),
        }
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
        let server = if self.kind.file() {
            if let Err(e) = self.check_path(list_folder) { errors.push((Field::Path, e)); }
            None
        } else {
            match self.check_server(list_folder) {
                Ok(server) => {
                    // A new password is needed where none is stored yet.
                    let kept = self.stored == Some(server.secret);
                    let why = if self.kind == Kind::Redshift { "Required" } else { "Required, or choose none" };
                    if server.secret != Secret::None && !kept && self.password().is_none() { errors.push((Field::Password, why.to_owned())); }
                    Some(server)
                }
                Err(e) => { errors.extend(e); None }
            }
        };
        if !errors.is_empty() { return Err(self.refuse(errors)); }
        self.errors.clear();
        // The id is written only when the name's folder would differ; the CA file as typed.
        let id = (!id.is_empty() && editing.is_none() && folder_name(&name) != id).then_some(id);
        let server = server.map(|s| Server { ca_file: s.ca_file.as_ref().map(|_| PathBuf::from(self.value(Field::CaFile).trim())), ..s });
        Ok(Written { name, kind: self.kind, path: self.value(Field::Path).trim().to_owned(), id, server, production: self.value(Field::Production) == "yes" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_skips_disabled_fields_and_wraps() {
        let mut form = Form::add();
        let mut seen = vec![form.focus];
        for _ in 0..7 { form.step(true); seen.push(form.focus); }
        assert_eq!(seen, [Stop::Field(Field::Name), Stop::Field(Field::Path), Stop::Field(Field::Production), Stop::Field(Field::Id), Stop::Test, Stop::Save, Stop::Cancel,
            Stop::Kind]);
        form.step(false);
        assert_eq!(form.focus, Stop::Cancel);
        form.focus = Stop::Kind;
        form.set_kind(Kind::Duckdb);
        assert_eq!(form.stops()[..3], [Stop::Kind, Stop::Field(Field::Name), Stop::Field(Field::Path)], "DuckDB takes a file");
        form.set_kind(Kind::Postgresql);
        assert_eq!(form.value(Field::Port), "5432");
        assert_eq!(form.stops().iter().filter_map(|s| match s { Stop::Field(f) => Some(*f), _ => None }).collect::<Vec<_>>(),
            [Field::Name, Field::Host, Field::Port, Field::Database, Field::User, Field::Secret, Field::Password, Field::Tls, Field::CaFile, Field::Production, Field::Id]);
        form.put(Field::Secret, "none".into());
        form.set_kind(Kind::Redshift);
        assert_eq!(form.value(Field::Port), "5439");
        assert_eq!((form.value(Field::Secret), form.choices(Field::Secret)), ("keyring", Some(REDSHIFT_SECRETS)), "Redshift signs in with a password");
        assert_eq!(form.cycled(Field::Secret, false).as_deref(), Some("plaintext"));
        assert!(form.accepts(Field::Secret, "none").is_err());
    }

    #[test]
    fn choices_cycle_the_password_shows_as_dots_and_choices_enable_fields() {
        let mut form = Form::add();
        form.set_kind(Kind::Postgresql);
        assert_eq!(form.cycled(Field::Tls, true).as_deref(), Some("disable"), "verify-full wraps to disable");
        assert_eq!(form.cycled(Field::Secret, false).as_deref(), Some("none"));
        assert_eq!(form.accepts(Field::Tls, "prefer"), Err("Choose one of the field's values (Left, Right or Space)"));
        form.put(Field::Password, "pässword".into());
        assert_eq!(form.shown(Field::Password), "••••••••");
        form.put(Field::Secret, "none".into());
        assert!(form.field_ready(Field::Password).is_err());
        form.put(Field::Tls, "require".into());
        assert!(form.field_ready(Field::CaFile).is_err());
        assert_eq!(form.hint(Field::Tls), Some("Encrypts without checking the server's certificate"));
        form.put(Field::Secret, "plaintext".into());
        assert_eq!(form.hint(Field::Secret), Some(crate::secrets::PLAINTEXT));
    }

    #[test]
    fn a_server_form_requires_its_address_and_a_new_password() {
        let dir = tempfile::tempdir().unwrap();
        let mut form = Form::add();
        form.set_kind(Kind::Postgresql);
        form.put(Field::Name, "W".into());
        form.put(Field::Port, "99999".into());
        assert_eq!(form.check(&[], dir.path()), Err("Host: Required".into()));
        assert_eq!(form.focus, Stop::Field(Field::Host));
        for (field, value) in [(Field::Host, "h"), (Field::Port, "6543"), (Field::Database, "d"), (Field::User, "u")] { form.put(field, value.into()); }
        assert_eq!(form.check(&[], dir.path()), Err("Password: Required, or choose none".into()));
        form.put(Field::CaFile, "ca.pem".into());
        assert!(form.check(&[], dir.path()).unwrap_err().starts_with("CA file: No file at"));
        std::fs::write(dir.path().join("ca.pem"), "").unwrap();
        form.put(Field::Password, "p".into());
        let written = form.check(&[], dir.path()).unwrap();
        assert!(!written.production, "untagged unless chosen");
        form.focus = Stop::Field(Field::Production);
        form.type_text(form.cycled(Field::Production, true).unwrap());
        assert!(form.check(&[], dir.path()).unwrap().production);
        assert_eq!(written.server, Some(Server { host: "h".into(), port: 6543, database: "d".into(), user: "u".into(), tls: Tls::VerifyFull,
            ca_file: Some("ca.pem".into()), secret: Secret::Keyring, statement_timeout: None }), "the CA file as typed");
    }
}
