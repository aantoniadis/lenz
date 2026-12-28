//! The connection list, `connections.toml` in Lenz SQL's settings folder. It never holds a password.
//!
//! ```toml
//! [[connection]]
//! id = "orders"              # names its consoles folder; the name when left out
//! name = "Orders"
//! kind = "sqlite"
//! path = "/data/orders.db"   # relative paths are read from the list's folder
//!
//! [[connection]]
//! name = "Events"
//! kind = "duckdb"            # run through the duckdb CLI (PATH, or the editor's duckdb_executable)
//! path = "events.duckdb"
//!
//! [[connection]]
//! name = "Warehouse"
//! kind = "postgresql"        # or "redshift": port 5439 by default, keyring or plaintext only
//! host = "db.example.com"
//! port = 5432
//! database = "sales"
//! user = "reader"
//! tls = "verify-full"        # disable, require (encrypts, checks no certificate) or verify-full (the default)
//! ca_file = "warehouse-ca.pem"  # trusted with the OS's certificates, for verify-full
//! secret = "keyring"         # where its password is: keyring, plaintext (secrets.toml) or none
//! statement_timeout = "5min" # optional, as PostgreSQL's setting takes it (Redshift: milliseconds)
//! production = true          # tags it Production: coloured, and writes ask first
//! color = "green"            # red, orange, yellow, green, blue or purple: its rows and status in that colour
//! auto_commit = true         # with writes allowed, each run, Apply and import commits at its end
//! agent_rows = false         # whether an agent sees rows; absent: yes, but no for a Production connection
//! agent_folders = ["/data/events"]  # DuckDB: the folders whose files an agent's queries may read; none when absent
//! ssh_host = "bastion.example.com"  # reach the server through an SSH tunnel (keys or agent only)
//! ssh_user = "me"            # optional; ssh's config decides otherwise
//! ssh_port = 22
//! ssh_key = "~/.ssh/id_ed25519"     # optional
//! ```
use std::path::{Path, PathBuf};

/// A kind of database. Redshift goes through the PostgreSQL driver, with what Redshift lacks done another way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Sqlite,
    Duckdb,
    Postgresql,
    Redshift,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Sqlite, Kind::Duckdb, Kind::Postgresql, Kind::Redshift];

    pub fn label(self) -> &'static str {
        match self { Kind::Sqlite => "SQLite", Kind::Duckdb => "DuckDB", Kind::Postgresql => "PostgreSQL", Kind::Redshift => "Redshift" }
    }

    /// Its `kind` value in the list.
    pub fn key(self) -> &'static str {
        match self { Kind::Sqlite => "sqlite", Kind::Duckdb => "duckdb", Kind::Postgresql => "postgresql", Kind::Redshift => "redshift" }
    }

    /// A kind whose database is one file.
    pub fn file(self) -> bool { matches!(self, Kind::Sqlite | Kind::Duckdb) }

    /// What a connection of this kind reaches, for the form's kind cards.
    pub fn description(self) -> &'static str {
        match self {
            Kind::Sqlite => "A database file",
            Kind::Duckdb => "A file, through your duckdb CLI",
            Kind::Postgresql => "A server",
            Kind::Redshift => "An AWS cluster",
        }
    }

    fn from_key(key: &str) -> Option<Kind> { Kind::ALL.into_iter().find(|k| k.key() == key) }

    /// A server kind's usual port.
    pub fn port(self) -> u16 { if self == Kind::Redshift { 5439 } else { 5432 } }
}

/// How a server connection encrypts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tls {
    Disable,
    /// Encrypts without checking the server's certificate.
    Require,
    /// Checks the certificate against the OS's trusted ones and the CA file, and the host name against it.
    VerifyFull,
}

impl Tls {
    pub const ALL: [Tls; 3] = [Tls::Disable, Tls::Require, Tls::VerifyFull];
    pub fn key(self) -> &'static str {
        match self { Tls::Disable => "disable", Tls::Require => "require", Tls::VerifyFull => "verify-full" }
    }
    pub fn from_key(key: &str) -> Option<Tls> { Tls::ALL.into_iter().find(|t| t.key() == key) }
}

/// A connection's colour: its Database panel row, status item and results pane say which database they are on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
}

impl Color {
    pub const ALL: [Color; 6] = [Color::Red, Color::Orange, Color::Yellow, Color::Green, Color::Blue, Color::Purple];
    pub fn key(self) -> &'static str {
        match self { Color::Red => "red", Color::Orange => "orange", Color::Yellow => "yellow", Color::Green => "green", Color::Blue => "blue", Color::Purple => "purple" }
    }
    pub fn from_key(key: &str) -> Option<Color> { Color::ALL.into_iter().find(|c| c.key() == key) }
    /// Its colour as both adapters draw it, readable on light and dark themes.
    pub fn rgb(self) -> u32 {
        match self { Color::Red => 0xd9_4848, Color::Orange => 0xe0_8a2e, Color::Yellow => 0xc9_a227, Color::Green => 0x3f_a55b, Color::Blue => 0x3b_82d6, Color::Purple => 0x9b_5bd4 }
    }
}

/// Where a server connection's password lives: never in the connection list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Secret {
    /// The OS keyring, service `lenz-sql`, the connection's id.
    Keyring,
    /// `secrets.toml` beside the list, readable by the user only.
    Plaintext,
    /// No password: the server trusts the user some other way.
    None,
}

impl Secret {
    pub const ALL: [Secret; 3] = [Secret::Keyring, Secret::Plaintext, Secret::None];
    pub fn key(self) -> &'static str {
        match self { Secret::Keyring => "keyring", Secret::Plaintext => "plaintext", Secret::None => "none" }
    }
    pub fn from_key(key: &str) -> Option<Secret> { Secret::ALL.into_iter().find(|s| s.key() == key) }
}

/// Why a Redshift connection needs a stored password: it signs in with one (IAM credentials come later).
pub const REDSHIFT_PASSWORD: &str = "Redshift signs in with a password: secret keyring or plaintext";

/// A server connection's address and how it signs in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
    pub tls: Tls,
    /// Read from the list's folder when relative; as written in [`Written`].
    pub ca_file: Option<PathBuf>,
    pub secret: Secret,
    /// PostgreSQL's `statement_timeout`, sent when the connection starts.
    pub statement_timeout: Option<String>,
    /// Reached through this SSH tunnel.
    pub ssh: Option<crate::ssh::Ssh>,
}

/// What an agent may do on a connection, as the list says it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Agents {
    /// Whether it sees rows; unsaid, the opposite of the Production tag.
    pub rows: Option<bool>,
    /// DuckDB: the folders whose files its queries may read.
    pub folders: Vec<PathBuf>,
}

/// Why an agent's queries may not read `folder`, for one that holds far more than a database's files.
pub fn folder_refused(folder: &Path) -> Option<&'static str> {
    let real = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
    let home = lenz_content::dirs::home().map(PathBuf::from).map(|h| std::fs::canonicalize(&h).unwrap_or(h));
    if !folder.is_absolute() { return Some("Give the folder's full path"); }
    if real.parent().is_none() { return Some("The whole disk is too much to open to an agent: move the files to a folder of their own"); }
    // A folder that holds the home folder opens it too.
    if home.is_some_and(|h| h.starts_with(&real)) { return Some("The home folder is too much to open to an agent: move the files to a folder of their own"); }
    None
}

/// A saved connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    /// Stable while the connection is renamed: its consoles folder's name.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// The database file of a file-based kind.
    pub path: PathBuf,
    /// A server kind's address and sign-in.
    pub server: Option<Server>,
    /// Tagged Production: shown in the error colour, and Allow Writes asks for its name.
    pub production: bool,
    pub color: Option<Color>,
    /// With writes allowed, each run, Apply and import commits at its end.
    pub autocommit: bool,
    pub agents: Agents,
}

impl Connection {
    /// Whether an agent sees its rows.
    pub fn agent_rows(&self) -> bool { self.agents.rows.unwrap_or(!self.production) }

    /// Whether the user's own session goes on when the connection becomes `other`: only what an agent may do differs.
    pub(crate) fn same_session(&self, other: &Self) -> bool { *self == Self { agents: self.agents.clone(), ..other.clone() } }
}

#[derive(serde::Deserialize)]
struct File {
    /// Each read as an [`Entry`] on its own: a wrong one is skipped, not the list.
    #[serde(default)]
    connection: Vec<toml::Table>,
}

#[derive(serde::Deserialize)]
struct Entry {
    id: Option<String>,
    name: String,
    kind: String,
    path: Option<PathBuf>,
    host: Option<String>,
    port: Option<u16>,
    database: Option<String>,
    user: Option<String>,
    tls: Option<String>,
    ca_file: Option<PathBuf>,
    secret: Option<String>,
    statement_timeout: Option<String>,
    #[serde(default)]
    production: bool,
    color: Option<String>,
    #[serde(default)]
    auto_commit: bool,
    agent_rows: Option<bool>,
    #[serde(default)]
    agent_folders: Vec<PathBuf>,
    ssh_host: Option<String>,
    ssh_port: Option<u16>,
    ssh_user: Option<String>,
    ssh_key: Option<PathBuf>,
}

/// The list at `path`, and why any entry was skipped; or why it cannot be read at all. A missing file is an empty
/// list.
pub fn load(path: Option<&Path>) -> Result<(Vec<Connection>, Vec<String>), String> {
    let Some(path) = path else { return Ok((Vec::new(), Vec::new())) };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), Vec::new())),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let (found, problems) = entries(&text, path.parent().unwrap_or(Path::new(""))).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((found.into_iter().map(|f| f.connection).collect(), problems))
}

/// An entry of the list that loads: its place among the `[[connection]]` tables, and its path as written.
pub(crate) struct Found {
    pub at: usize,
    pub connection: Connection,
    pub path: String,
}

/// The entries of the list `text` that load, with paths read from `folder`, and why the others were skipped; or why
/// the list cannot be read. [`load`] and the wizard's writes share these rules.
pub(crate) fn entries(text: &str, folder: &Path) -> Result<(Vec<Found>, Vec<String>), String> {
    let file: File = toml::from_str(text).map_err(|e| e.message().to_owned())?;
    let (mut found, mut problems) = (Vec::<Found>::new(), Vec::new());
    for (at, table) in file.connection.into_iter().enumerate() {
        let written = table.get("name").and_then(toml::Value::as_str).map(str::to_owned);
        let entry: Entry = match toml::Value::Table(table).try_into() {
            Ok(entry) => entry,
            Err(e) => {
                problems.push(format!("{}: {}", written.unwrap_or_else(|| format!("connection {}", at + 1)), e.message()));
                continue;
            }
        };
        let name = entry.name.trim().to_owned();
        let id = folder_name(entry.id.as_deref().unwrap_or(&name));
        let problem = if name.is_empty() {
            Some("a connection has no name".to_owned())
        } else if found.iter().any(|f| f.connection.name == name) {
            Some(format!("{name}: the name is used twice"))
        } else if id.is_empty() {
            Some(format!("{name}: its id names no folder"))
        } else if found.iter().any(|f| f.connection.id.eq_ignore_ascii_case(&id)) {
            Some(format!("{name}: its folder {id:?} belongs to another connection; give it its own id"))
        } else {
            None
        };
        let kind = Kind::from_key(&entry.kind);
        let problem = problem.or_else(|| kind.is_none().then(|| format!("{name}: kind {:?} is unknown (sqlite, duckdb, postgresql or redshift)", entry.kind)));
        let Some(kind) = kind.filter(|_| problem.is_none()) else { problems.extend(problem); continue };
        let color = match entry.color.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
            None => Ok(None),
            Some(c) => Color::from_key(c).map(Some).ok_or_else(|| format!("{name}: color {c:?} is not red, orange, yellow, green, blue or purple")),
        };
        match server(&name, kind, &entry, folder).and_then(|s| color.map(|c| (s, c))) {
            Err(problem) => problems.push(problem),
            Ok((server, color)) => {
                let path = entry.path.unwrap_or_default();
                // One that would open too much is left out, as if it had never been allowed.
                let folders = entry.agent_folders.iter().map(|f| expand_home(f)).filter(|f| folder_refused(f).is_none()).collect();
                found.push(Found { at, path: path.to_string_lossy().into_owned(), connection: Connection { id, name, kind, path: folder.join(path), server,
                    production: entry.production, color, autocommit: entry.auto_commit, agents: Agents { rows: entry.agent_rows, folders } } });
            }
        }
    }
    Ok((found, problems))
}

/// A server kind's address from `entry`, none for a file kind; or why the entry is skipped.
fn server(name: &str, kind: Kind, entry: &Entry, folder: &Path) -> Result<Option<Server>, String> {
    if kind.file() {
        return if entry.path.is_some() { Ok(None) } else { Err(format!("{name}: a {} connection needs a path", kind.label())) };
    }
    let given = |key: &str, value: &Option<String>| value.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned)
        .ok_or_else(|| format!("{name}: a {} connection needs a {key}", kind.label()));
    let tls = entry.tls.as_deref().map_or(Ok(Tls::VerifyFull), |t| Tls::from_key(t).ok_or_else(|| format!("{name}: tls {t:?} is not disable, require or verify-full")))?;
    let secret = entry.secret.as_deref().map_or(Ok(Secret::None), |s| Secret::from_key(s).ok_or_else(|| format!("{name}: secret {s:?} is not keyring, plaintext or none")))?;
    if kind == Kind::Redshift && secret == Secret::None { return Err(format!("{name}: {REDSHIFT_PASSWORD}")); }
    let statement_timeout = entry.statement_timeout.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    if let Some(t) = &statement_timeout && !timeout_ok(t) { return Err(format!("{name}: statement_timeout {t:?} is not a duration such as \"30s\"")); }
    Ok(Some(Server {
        host: given("host", &entry.host)?,
        port: entry.port.unwrap_or(kind.port()),
        database: given("database", &entry.database)?,
        user: given("user", &entry.user)?,
        tls,
        ca_file: entry.ca_file.as_ref().filter(|f| !f.as_os_str().is_empty()).map(|f| folder.join(f)),
        secret,
        statement_timeout,
        ssh: entry.ssh_host.as_deref().map(str::trim).filter(|h| !h.is_empty()).map(|host| crate::ssh::Ssh {
            host: host.to_owned(),
            port: entry.ssh_port.unwrap_or(22),
            user: entry.ssh_user.clone().unwrap_or_default(),
            key: entry.ssh_key.as_ref().filter(|k| !k.as_os_str().is_empty()).map(|k| expand_home(k)),
        }),
    }))
}

/// `~/…` in the home folder.
fn expand_home(path: &Path) -> PathBuf {
    match (path.strip_prefix("~"), lenz_content::dirs::home()) {
        (Ok(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => path.to_owned(),
    }
}

/// A `statement_timeout` value goes into the connection's startup options, which spaces split: digits and letters
/// only.
fn timeout_ok(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_digit()) && text.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Connection `id`'s path as the list at `list` writes it.
pub(crate) fn written_path(list: &Path, id: &str) -> Option<String> {
    let text = std::fs::read_to_string(list).ok()?;
    let (found, _) = entries(&text, list.parent().unwrap_or(Path::new(""))).ok()?;
    found.into_iter().find(|f| f.connection.id == id).map(|f| f.path)
}

/// What the wizard writes for a connection: the list's own words, its path as typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub name: String,
    pub kind: Kind,
    pub path: String,
    /// Written only when it differs from the name's folder.
    pub id: Option<String>,
    /// A server kind's address, its CA file as typed.
    pub server: Option<Server>,
    /// Written only when true.
    pub production: bool,
    pub color: Option<Color>,
    /// Written only when true.
    pub autocommit: bool,
    /// The rows switch is written only when it says other than the Production tag does; the folders only when there are some.
    pub agents: Agents,
}

/// Sets a server's keys on `table`, each only when it differs from `old` (the entry as loaded from `folder`): other
/// keys and comments stay.
fn put_server(table: &mut toml_edit::Table, server: &Server, old: Option<&Server>, folder: &Path) {
    let text = |table: &mut toml_edit::Table, key: &str, value: &str, same: bool| if !same { set(table, key, value); };
    text(table, "host", &server.host, old.is_some_and(|o| o.host == server.host));
    if old.is_none_or(|o| o.port != server.port) { table.insert("port", toml_edit::value(i64::from(server.port))); }
    text(table, "database", &server.database, old.is_some_and(|o| o.database == server.database));
    text(table, "user", &server.user, old.is_some_and(|o| o.user == server.user));
    text(table, "tls", server.tls.key(), old.is_some_and(|o| o.tls == server.tls));
    match &server.ca_file {
        Some(file) => text(table, "ca_file", &file.to_string_lossy(), old.is_some_and(|o| o.ca_file.as_ref() == Some(&folder.join(file)))),
        None => { table.remove("ca_file"); }
    }
    text(table, "secret", server.secret.key(), old.is_some_and(|o| o.secret == server.secret));
    let old_ssh = old.and_then(|o| o.ssh.as_ref());
    match &server.ssh {
        Some(ssh) => {
            text(table, "ssh_host", &ssh.host, old_ssh.is_some_and(|o| o.host == ssh.host));
            if old_ssh.is_none_or(|o| o.port != ssh.port) {
                if ssh.port == 22 { table.remove("ssh_port"); } else { table.insert("ssh_port", toml_edit::value(i64::from(ssh.port))); }
            }
            match ssh.user.trim() { "" => { table.remove("ssh_user"); } user => text(table, "ssh_user", user, old_ssh.is_some_and(|o| o.user == ssh.user)) }
            match &ssh.key {
                Some(key) => text(table, "ssh_key", &key.to_string_lossy(), old_ssh.is_some_and(|o| o.key.as_ref() == Some(&expand_home(key)))),
                None => { table.remove("ssh_key"); }
            }
        }
        None => for key in ["ssh_host", "ssh_port", "ssh_user", "ssh_key"] { table.remove(key); },
    }
}

/// Sets the keys every kind has: the colour and auto-commit, each removed when unset.
fn put_common(table: &mut toml_edit::Table, entry: &Written) {
    match entry.color {
        Some(c) => if table.get("color").and_then(|v| v.as_str()) != Some(c.key()) { set(table, "color", c.key()); },
        None => { table.remove("color"); }
    }
    if entry.autocommit { if table.get("auto_commit").and_then(toml_edit::Item::as_bool) != Some(true) { table.insert("auto_commit", toml_edit::value(true)); } }
    else { table.remove("auto_commit"); }
    match entry.agents.rows.filter(|rows| *rows == entry.production) {
        Some(rows) => if table.get("agent_rows").and_then(toml_edit::Item::as_bool) != Some(rows) { table.insert("agent_rows", toml_edit::value(rows)); },
        None => { table.remove("agent_rows"); }
    }
    put_folders(table, &entry.agents.folders);
}

/// Writes the folders an agent's queries may read, unless the list has them already.
fn put_folders(table: &mut toml_edit::Table, folders: &[PathBuf]) {
    if folders.is_empty() { table.remove("agent_folders"); return; }
    let now: Vec<PathBuf> = table.get("agent_folders").and_then(toml_edit::Item::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str()).map(|f| expand_home(Path::new(f))).collect()).unwrap_or_default();
    if now != folders { table.insert("agent_folders", toml_edit::value(folders.iter().map(|f| f.to_string_lossy().into_owned()).collect::<toml_edit::Array>())); }
}

/// Changes only what an agent may do on connection `id`.
pub fn set_agents(list: &Path, id: &str, agents: &Agents) -> Result<(), String> {
    change(list, |doc, found| {
        let at = found.iter().find(|f| f.connection.id == id).ok_or(GONE)?;
        let production = at.connection.production;
        let table = tables(doc, false)?.get_mut(at.at).ok_or(GONE)?;
        match agents.rows.filter(|rows| *rows == production) {
            Some(rows) => { table.insert("agent_rows", toml_edit::value(rows)); }
            None => { table.remove("agent_rows"); }
        }
        put_folders(table, &agents.folders);
        Ok(Some(at.at))
    })
}

/// Adds `entry` at the end of the list at `list`, creating the list when there is none.
pub fn add(list: &Path, entry: &Written) -> Result<(), String> {
    change(list, |doc, _| {
        let tables = tables(doc, true)?;
        let mut table = toml_edit::Table::new();
        if let Some(id) = &entry.id { table.insert("id", toml_edit::value(id.as_str())); }
        table.insert("name", toml_edit::value(entry.name.as_str()));
        table.insert("kind", toml_edit::value(entry.kind.key()));
        match &entry.server {
            Some(server) => put_server(&mut table, server, None, Path::new("")),
            None => { table.insert("path", toml_edit::value(entry.path.as_str())); }
        }
        if entry.production { table.insert("production", toml_edit::value(true)); }
        put_common(&mut table, entry);
        tables.push(table);
        Ok(Some(tables.len() - 1))
    })
}

/// Changes connection `id` to `entry`, writing only what changed: its comments, other keys and place stay. A new
/// name keeps the consoles folder by writing the id.
pub fn edit(list: &Path, id: &str, entry: &Written) -> Result<(), String> {
    let folder = list.parent().unwrap_or(Path::new("")).to_owned();
    change(list, |doc, found| {
        let at = found.iter().find(|f| f.connection.id == id).ok_or(GONE)?;
        let (name, path, kind, old, production) = (at.connection.name.clone(), at.path.clone(), at.connection.kind, at.connection.server.clone(), at.connection.production);
        let table = tables(doc, false)?.get_mut(at.at).ok_or(GONE)?;
        if entry.name != name {
            set(table, "name", &entry.name);
            if !table.contains_key("id") && folder_name(&entry.name) != id { set(table, "id", id); }
        }
        if entry.kind != kind { set(table, "kind", entry.kind.key()); }
        match &entry.server {
            Some(server) => {
                table.remove("path");
                put_server(table, server, old.as_ref(), &folder);
            }
            None => {
                for key in ["host", "port", "database", "user", "tls", "ca_file", "secret", "statement_timeout", "ssh_host", "ssh_port", "ssh_user", "ssh_key"] { table.remove(key); }
                if entry.path != path || kind != entry.kind { set(table, "path", &entry.path); }
            }
        }
        match entry.production {
            _ if entry.production == production => {}
            true => { table.insert("production", toml_edit::value(true)); }
            false => { table.remove("production"); }
        }
        put_common(table, entry);
        Ok(Some(at.at))
    })
}

/// Removes connection `id` from the list.
pub fn remove(list: &Path, id: &str) -> Result<(), String> {
    change(list, |doc, found| {
        let at = found.iter().find(|f| f.connection.id == id).ok_or(GONE)?.at;
        let tables = tables(doc, false)?;
        // The comment block right above the header goes with it; text before a blank line above that stays.
        let prefix = tables.get(at).and_then(|t| t.decor().prefix()).and_then(|p| p.as_str()).unwrap_or("").to_owned();
        let kept = prefix.rfind("\n\n").and_then(|end| prefix.get(..end + 2)).unwrap_or("").to_owned();
        tables.remove(at);
        if kept.is_empty() { return Ok(None); }
        match tables.get_mut(at) {
            Some(next) => {
                let rest = next.decor().prefix().and_then(|p| p.as_str()).unwrap_or("").trim_start_matches('\n').to_owned();
                next.decor_mut().set_prefix(kept + &rest);
            }
            None => {
                let rest = doc.trailing().as_str().unwrap_or("").to_owned();
                doc.set_trailing(kept + &rest);
            }
        }
        Ok(None)
    })
}

const GONE: &str = "It is no longer in connections.toml: Reload Connections";

/// Reads the list at `list`, applies `edit` and writes it back, unless nothing changed. `edit` returns the table that
/// must load afterwards: a change the list would skip is refused, and the file keeps its bytes.
fn change(list: &Path, edit: impl FnOnce(&mut toml_edit::DocumentMut, &[Found]) -> Result<Option<usize>, String>) -> Result<(), String> {
    let text = match std::fs::read_to_string(list) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("connections.toml cannot be read: {e}")),
    };
    let folder = list.parent().unwrap_or(Path::new(""));
    let unreadable = |e: String| format!("connections.toml has an error; fix it by hand first: {e}");
    let (found, _) = entries(&text, folder).map_err(unreadable)?;
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| unreadable(e.message().to_owned()))?;
    let expect = edit(&mut doc, &found)?;
    let new = doc.to_string();
    if new == text { return Ok(()); }
    let (after, problems) = entries(&new, folder).map_err(unreadable)?;
    if let Some(at) = expect && !after.iter().any(|f| f.at == at) {
        let problem = problems.into_iter().last().unwrap_or_else(|| "the list would skip it".to_owned());
        return Err(format!("Not saved: {problem}"));
    }
    // A linked list is written where it leads, so the link stays.
    let target = std::fs::canonicalize(list).unwrap_or_else(|_| list.to_owned());
    if let Some(parent) = target.parent() { std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?; }
    lenz_content::write::put(&target, &lenz_content::write::Entry::File { bytes: new.into_bytes(), mode: None }).map_err(|e| e.to_string())
}

/// The list's `[[connection]]` tables; made when `create` and there are none.
fn tables(doc: &mut toml_edit::DocumentMut, create: bool) -> Result<&mut toml_edit::ArrayOfTables, String> {
    if create && !doc.contains_key("connection") {
        doc.insert("connection", toml_edit::Item::ArrayOfTables(toml_edit::ArrayOfTables::new()));
    }
    doc.get_mut("connection").ok_or(GONE)?.as_array_of_tables_mut()
        .ok_or_else(|| "connections.toml lists its connections in a form Lenz SQL does not edit: change it by hand".to_owned())
}

/// Sets `key` to `text`, keeping the comment beside the old value.
fn set(table: &mut toml_edit::Table, key: &str, text: &str) {
    match table.get_mut(key).and_then(toml_edit::Item::as_value_mut) {
        Some(value) => {
            let decor = value.decor().clone();
            *value = text.into();
            *value.decor_mut() = decor;
        }
        None => { table.insert(key, toml_edit::value(text)); }
    }
}

/// `text` as one folder name: no separators, control characters or leading dots, so it never leaves the consoles
/// folder.
pub(crate) fn folder_name(text: &str) -> String {
    let name: String = text.trim().chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '_' } else { c }).collect();
    name.trim_start_matches('.').trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_entries_load_with_paths_from_the_lists_folder_and_bad_entries_say_why() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("connections.toml");
        assert_eq!(load(Some(&list)), Ok((vec![], vec![])), "no list yet");
        std::fs::write(&list, "[[connection]]\nname = \"Orders\"\nkind = \"sqlite\"\npath = \"orders.db\"\n\n[[connection]]\nname = \"Abs\"\nkind = \"sqlite\"\npath = \"/data/a.db\"\n\n[[connection]]\nname = \"Orders\"\nkind = \"sqlite\"\npath = \"x.db\"\n\n[[connection]]\nname = \"Pg\"\nkind = \"postgresql\"\n").unwrap();
        let (found, problems) = load(Some(&list)).unwrap();
        assert_eq!(found, [
            Connection { id: "Orders".into(), name: "Orders".into(), kind: Kind::Sqlite, path: dir.path().join("orders.db"), server: None, production: false, color: None, autocommit: false, agents: Default::default() },
            Connection { id: "Abs".into(), name: "Abs".into(), kind: Kind::Sqlite, path: "/data/a.db".into(), server: None, production: false, color: None, autocommit: false, agents: Default::default() },
        ]);
        assert_eq!(problems, ["Orders: the name is used twice", "Pg: a PostgreSQL connection needs a host"]);
        std::fs::write(&list, "[[connection]]\nid = \"../up\"\nname = \"A\"\nkind = \"sqlite\"\npath = \"a.db\"\n\n[[connection]]\nname = \"up\"\nkind = \"sqlite\"\npath = \"b.db\"\n\n[[connection]]\nid = \"..\"\nname = \"C\"\nkind = \"sqlite\"\npath = \"c.db\"\n").unwrap();
        let (found, problems) = load(Some(&list)).unwrap();
        assert_eq!(found.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["_up", "up"], "an id never leaves the consoles folder");
        assert_eq!(problems, ["C: its id names no folder"]);
        std::fs::write(&list, "[[connection]]\nname = \"Orders\"\nkind = \"sqlite\"\npath = \"a.db\"\n\n[[connection]]\nid = \"orders\"\nname = \"Other\"\nkind = \"sqlite\"\npath = \"b.db\"\n").unwrap();
        let (found, problems) = load(Some(&list)).unwrap();
        assert_eq!(found.len(), 1);
        assert!(problems[0].contains("belongs to another connection"), "{problems:?}");
        std::fs::write(&list, "[[connection]]\nname = \"A\"\nkind = \"sqlite\"\npath = \"a.db\"\n\n[[connection]]\nname = \"B\"\n\n[[connection]]\nkind = \"sqlite\"\n").unwrap();
        let (found, problems) = load(Some(&list)).unwrap();
        assert_eq!(found.len(), 1, "a wrong entry is skipped, not the list");
        assert_eq!(problems, ["B: missing field `kind`", "connection 3: missing field `name`"]);
        std::fs::write(&list, "[[connection]\n").unwrap();
        assert!(load(Some(&list)).is_err());
    }

    #[test]
    fn redshift_entries_take_port_5439_and_need_a_stored_password() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("connections.toml");
        let entry = |name: &str, secret: &str| format!("[[connection]]\nname = \"{name}\"\nkind = \"redshift\"\nhost = \"h\"\ndatabase = \"dev\"\nuser = \"u\"\n{secret}\n");
        std::fs::write(&list, [entry("Rs", "secret = \"keyring\""), entry("Open", "secret = \"none\""), entry("Unsaid", "")].join("\n")).unwrap();
        let (found, problems) = load(Some(&list)).unwrap();
        assert_eq!(found.iter().map(|c| (c.name.as_str(), c.kind, c.server.as_ref().map(|s| (s.port, s.tls)))).collect::<Vec<_>>(),
            [("Rs", Kind::Redshift, Some((5439, Tls::VerifyFull)))]);
        assert_eq!(problems, [format!("Open: {REDSHIFT_PASSWORD}"), format!("Unsaid: {REDSHIFT_PASSWORD}")]);
    }

    const COMMENTED: &str = "# My databases.\n\n# The shop.\n[[connection]]\nname = \"Orders\"  # the live copy\nkind = \"sqlite\"\npath = \"orders.db\"\ncolour = \"red\"  # not Lenz SQL's\n\n[[connection]]\nname = \"Pg\"\nkind = \"postgresql\"\n# The end.\n";

    fn entry(name: &str, path: &str) -> Written { Written { name: name.into(), kind: Kind::Sqlite, path: path.into(), id: None, server: None, production: false, color: None, autocommit: false, agents: Default::default() } }

    #[test]
    fn writes_keep_comments_order_and_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("connections.toml");
        std::fs::write(&list, COMMENTED).unwrap();
        add(&list, &entry("Sales", "sales.db")).unwrap();
        let added = std::fs::read_to_string(&list).unwrap();
        // The file's last comment stays last.
        assert_eq!(added, COMMENTED.replace("# The end.\n", "\n[[connection]]\nname = \"Sales\"\nkind = \"sqlite\"\npath = \"sales.db\"\n# The end.\n"));
        edit(&list, "Orders", &entry("Shop", "orders.db")).unwrap();
        let renamed = std::fs::read_to_string(&list).unwrap();
        assert_eq!(renamed, added.replace("name = \"Orders\"  # the live copy\n", "name = \"Shop\"  # the live copy\n")
            .replace("colour = \"red\"  # not Lenz SQL's\n", "colour = \"red\"  # not Lenz SQL's\nid = \"Orders\"\n"), "a rename keeps the folder by its id");
        assert_eq!(load(Some(&list)).unwrap().0.iter().map(|c| (c.id.as_str(), c.name.as_str())).collect::<Vec<_>>(), [("Orders", "Shop"), ("Sales", "Sales")]);
        edit(&list, "Orders", &entry("Shop", "orders.db")).unwrap();
        assert_eq!(std::fs::read_to_string(&list).unwrap(), renamed, "nothing changed: the same bytes");
        remove(&list, "Sales").unwrap();
        assert_eq!(std::fs::read_to_string(&list).unwrap(), renamed.replace("\n[[connection]]\nname = \"Sales\"\nkind = \"sqlite\"\npath = \"sales.db\"\n", ""));
        // The first entry goes with the comment above its header; the file's own first comment stays.
        remove(&list, "Orders").unwrap();
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "# My databases.\n\n[[connection]]\nname = \"Pg\"\nkind = \"postgresql\"\n# The end.\n");
    }

    #[test]
    fn the_production_tag_is_written_only_when_set_and_loads() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("connections.toml");
        add(&list, &Written { production: true, ..entry("Live", "live.db") }).unwrap();
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "[[connection]]\nname = \"Live\"\nkind = \"sqlite\"\npath = \"live.db\"\nproduction = true\n");
        assert!(load(Some(&list)).unwrap().0[0].production);
        edit(&list, "Live", &entry("Live", "live.db")).unwrap();
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "[[connection]]\nname = \"Live\"\nkind = \"sqlite\"\npath = \"live.db\"\n");
        assert!(!load(Some(&list)).unwrap().0[0].production);
    }

    #[test]
    fn a_write_the_list_would_skip_or_cannot_read_is_refused_and_the_bytes_stay() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("connections.toml");
        add(&list, &entry("A", "a.db")).unwrap();
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "[[connection]]\nname = \"A\"\nkind = \"sqlite\"\npath = \"a.db\"\n", "a new list");
        std::fs::write(&list, "# Top.\n\n# A.\n[[connection]]\nname = \"A\"\nkind = \"sqlite\"\npath = \"a.db\"\n").unwrap();
        remove(&list, "A").unwrap();
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "# Top.\n\n", "the last entry: the file's comment stays");
        add(&list, &entry("A", "a.db")).unwrap();
        let before = std::fs::read(&list).unwrap();
        assert!(add(&list, &entry("A", "b.db")).unwrap_err().contains("used twice"));
        assert!(edit(&list, "gone", &entry("B", "b.db")).unwrap_err().contains("no longer"));
        assert_eq!(std::fs::read(&list).unwrap(), before);
        std::fs::write(&list, "[[connection]\n").unwrap();
        assert!(add(&list, &entry("B", "b.db")).unwrap_err().contains("fix it by hand"));
        std::fs::write(&list, "connection = [{ name = \"A\", kind = \"sqlite\", path = \"a.db\" }]\n").unwrap();
        assert!(add(&list, &entry("B", "b.db")).unwrap_err().contains("by hand"));
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "connection = [{ name = \"A\", kind = \"sqlite\", path = \"a.db\" }]\n");
    }

    #[test]
    fn colour_auto_commit_and_an_ssh_tunnel_load_and_write_back() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("connections.toml");
        std::fs::write(&list, "[[connection]]\nname = \"W\"\nkind = \"postgresql\"\nhost = \"db\"\ndatabase = \"d\"\nuser = \"u\"\ncolor = \"green\"\nauto_commit = true\n\
            ssh_host = \"b\"\nssh_user = \"me\"\nssh_port = 2222\n\n[[connection]]\nname = \"X\"\nkind = \"sqlite\"\npath = \"x.db\"\ncolor = \"pink\"\n").unwrap();
        let (found, problems) = load(Some(&list)).unwrap();
        assert_eq!(problems, ["X: color \"pink\" is not red, orange, yellow, green, blue or purple"]);
        let w = &found[0];
        assert_eq!((w.color, w.autocommit), (Some(Color::Green), true));
        assert_eq!(w.server.as_ref().unwrap().ssh, Some(crate::ssh::Ssh { host: "b".into(), port: 2222, user: "me".into(), key: None }));
        let mut written = Written { name: "W".into(), kind: Kind::Postgresql, path: String::new(), id: None, server: w.server.clone(), production: false, color: None, autocommit: false, agents: Default::default() };
        if let Some(s) = &mut written.server { s.ssh = None; }
        edit(&list, "W", &written).unwrap();
        let text = std::fs::read_to_string(&list).unwrap();
        assert!(!text.contains("ssh_") && !text.contains("auto_commit") && !text.contains("\"green\""), "{text}");
    }
}
