//! Lenz SQL's headless core: the state both adapters present, the commands that change it, and each command's
//! availability with the reason it is unavailable. The GUI (`lenz-sql`) and terminal (`lenz-sql-tui`) adapters
//! translate input into [`Command`]s and draw [`Sql`]'s state; neither changes it another way.
#![forbid(unsafe_code)]

use std::path::PathBuf;

use lenz_content::theme::{Palette, ThemeOverrides, ThemePaths, ThemeService};

pub const APP_NAME: &str = "Lenz SQL";
/// The window's application ID and the desktop entry's `StartupWMClass`.
pub const APP_ID: &str = "lenz-sql";

/// Where Lenz SQL reads its settings: themes and fonts shared with the other Lenz apps, its own files under
/// `lenz-sql` folders.
pub struct Config {
    pub themes: ThemePaths,
    pub overrides: ThemeOverrides,
    /// The desktop's or terminal's appearance, for the System theme.
    pub dark: bool,
    /// The connection list, `$XDG_CONFIG_HOME/lenz-sql/connections.toml`; none without a home folder.
    pub connections: Option<PathBuf>,
}

impl Config {
    pub fn from_env(dark: bool) -> Self {
        Self {
            themes: ThemePaths::shared(),
            overrides: ThemeOverrides::shared_from_env(),
            dark,
            connections: dir("XDG_CONFIG_HOME").map(|d| d.join("connections.toml")),
        }
    }
}

/// Lenz SQL's own folder under an XDG base directory (`XDG_CONFIG_HOME`, `XDG_STATE_HOME` or `XDG_CACHE_HOME`), or
/// under its default in the home folder. Relative values are ignored, as for the other Lenz apps.
pub fn dir(var: &str) -> Option<PathBuf> {
    let default = match var {
        "XDG_CONFIG_HOME" => ".config",
        "XDG_STATE_HOME" => ".local/state",
        "XDG_CACHE_HOME" => ".cache",
        _ => return None,
    };
    let base = lenz_content::dirs::xdg(var).map(PathBuf::from).filter(|p| p.is_absolute())
        .or_else(|| lenz_content::dirs::home().map(PathBuf::from).filter(|p| p.is_absolute()).map(|h| h.join(default)))?;
    Some(base.join(APP_ID))
}

/// A saved connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub name: String,
}

/// The connection list at `path`.
// shortcut: always empty; ticket 03 reads connections.toml here.
fn load_connections(_path: Option<&std::path::Path>) -> Vec<Connection> {
    Vec::new()
}

/// The commands both adapters offer. Each adapter maps its input to these and handles every [`Effect`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Open the command menu.
    ShowCommands,
    Connect,
    /// Read the connection list and the shared theme again.
    Reload,
    About,
    Quit,
    /// Close the open dialog.
    Dismiss,
    /// Move the command menu's selection.
    MenuMove(Move),
    /// Run the command menu's selected row.
    MenuRun,
    /// Select and run the command menu's row at this index (a pointer's choice).
    MenuPick(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    First,
    Last,
}

/// The command menu's rows, in order.
pub const MENU: &[Command] = &[Command::Connect, Command::Reload, Command::About, Command::Quit];

impl Command {
    /// The name both command menus show.
    pub fn label(self) -> &'static str {
        match self {
            Command::ShowCommands => "Show Commands",
            Command::Connect => "Connect",
            Command::Reload => "Reload",
            Command::About => "About Lenz SQL",
            Command::Quit => "Quit",
            Command::Dismiss => "Close Dialog",
            Command::MenuMove(_) => "Move in Menu",
            Command::MenuRun | Command::MenuPick(_) => "Run Menu Command",
        }
    }
}

/// What the adapter must do after a command, beyond drawing the new state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    /// Close the window or leave the terminal.
    Quit,
}

/// The dialog in front of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialog {
    /// The command menu, with the row index of [`MENU`] selected.
    Commands { selected: usize },
    About,
}

pub struct Sql {
    config: Config,
    themes: ThemeService,
    connections: Vec<Connection>,
    dialog: Option<Dialog>,
    notice: Option<String>,
}

impl Sql {
    pub fn new(config: Config) -> Self {
        let connections = load_connections(config.connections.as_deref());
        Self { themes: themes(&config), config, connections, dialog: None, notice: None }
    }

    pub fn connections(&self) -> &[Connection] {
        &self.connections
    }

    /// Where to add a connection, for the empty state.
    pub fn connections_hint(&self) -> String {
        match &self.config.connections {
            Some(path) => format!("Add one to {}", path.display()),
            None => "Add one to connections.toml in Lenz SQL's settings folder".to_owned(),
        }
    }

    pub fn dialog(&self) -> Option<Dialog> {
        self.dialog
    }

    /// The last command's outcome or refusal, for the status line.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn palette(&self) -> std::sync::Arc<Palette> {
        self.themes.snapshot().palette
    }

    /// Whether `command` can run now, else why not.
    pub fn availability(&self, command: Command) -> Result<(), &'static str> {
        let menu = matches!(self.dialog, Some(Dialog::Commands { .. }));
        match command {
            Command::Quit => Ok(()),
            Command::Dismiss if self.dialog.is_none() => Err("No dialog is open"),
            Command::Dismiss => Ok(()),
            Command::MenuMove(_) | Command::MenuRun | Command::MenuPick(_) if !menu => Err("The command menu is not open"),
            Command::MenuMove(_) => Ok(()),
            Command::MenuRun => self.menu_row().map_or(Err("No such command"), |c| self.ready(c)),
            Command::MenuPick(i) => MENU.get(i).map_or(Err("No such command"), |&c| self.ready(c)),
            Command::ShowCommands | Command::Connect | Command::Reload | Command::About if self.dialog.is_some() => {
                Err("Close the dialog first")
            }
            Command::ShowCommands | Command::Connect | Command::Reload | Command::About => self.ready(command),
        }
    }

    /// A command's availability with no dialog open: how the command menu shows its rows.
    pub fn ready(&self, command: Command) -> Result<(), &'static str> {
        match command {
            Command::Connect if self.connections.is_empty() => Err("No connections yet: add one to connections.toml"),
            Command::Connect | Command::ShowCommands | Command::Reload | Command::About | Command::Quit => Ok(()),
            Command::Dismiss => Err("No dialog is open"),
            Command::MenuMove(_) | Command::MenuRun | Command::MenuPick(_) => Err("The command menu is not open"),
        }
    }

    /// The command menu's selected command, validated against the rows.
    fn menu_row(&self) -> Option<Command> {
        match self.dialog {
            Some(Dialog::Commands { selected }) => MENU.get(selected).copied(),
            _ => None,
        }
    }

    /// Run `command`, or say why it cannot run (also left as the notice); an unavailable command changes nothing else.
    pub fn run(&mut self, command: Command) -> Result<Effect, &'static str> {
        if let Err(why) = self.availability(command) {
            self.notice = Some(why.to_owned());
            return Err(why);
        }
        self.notice = None;
        Ok(match command {
            Command::ShowCommands => {
                self.dialog = Some(Dialog::Commands { selected: 0 });
                Effect::None
            }
            // shortcut: nothing to connect to until ticket 03 adds connections.
            Command::Connect => Effect::None,
            Command::Reload => {
                self.connections = load_connections(self.config.connections.as_deref());
                self.themes = themes(&self.config);
                self.notice = Some(match self.connections.len() {
                    0 => "Reloaded: no connections".to_owned(),
                    n => format!("Reloaded: {n} connections"),
                });
                Effect::None
            }
            Command::About => {
                self.dialog = Some(Dialog::About);
                Effect::None
            }
            Command::Quit => Effect::Quit,
            Command::Dismiss => {
                self.dialog = None;
                Effect::None
            }
            Command::MenuMove(to) => {
                if let Some(Dialog::Commands { selected }) = &mut self.dialog {
                    let last = MENU.len() - 1;
                    *selected = match to {
                        Move::Up => selected.saturating_sub(1),
                        Move::Down => (*selected + 1).min(last),
                        Move::First => 0,
                        Move::Last => last,
                    };
                }
                Effect::None
            }
            Command::MenuRun | Command::MenuPick(_) => {
                let picked = match command { Command::MenuPick(i) => MENU.get(i).copied(), _ => self.menu_row() };
                self.dialog = None;
                match picked {
                    Some(picked) => return self.run(picked),
                    None => Effect::None,
                }
            }
        })
    }
}

fn themes(config: &Config) -> ThemeService {
    // Deferred: startup colours only, no theme thread or saved selection; Reload reads the shared settings again.
    ThemeService::new_deferred(config.themes.clone(), config.overrides.clone(), config.dark)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sql() -> (tempfile::TempDir, Sql) {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            themes: lenz_content::theme::ThemePaths::shared_under(&dir.path().join("config"), &dir.path().join("state")),
            overrides: Default::default(),
            dark: true,
            connections: Some(dir.path().join("config/lenz-sql/connections.toml")),
        };
        (dir, Sql::new(config))
    }

    #[test]
    fn the_empty_state_has_no_connections_or_dialog_and_connect_says_why_not() {
        let (_dir, mut sql) = sql();
        assert!(sql.connections().is_empty());
        assert_eq!(sql.dialog(), None);
        assert_eq!(sql.availability(Command::Connect), Err("No connections yet: add one to connections.toml"));
        assert_eq!(sql.run(Command::Connect), Err("No connections yet: add one to connections.toml"));
        assert_eq!(sql.availability(Command::Dismiss), Err("No dialog is open"));
        assert_eq!(sql.run(Command::Dismiss), Err("No dialog is open"));
        assert_eq!(sql.dialog(), None);
    }

    #[test]
    fn the_command_menu_moves_within_its_rows_and_runs_the_chosen_command() {
        let (_dir, mut sql) = sql();
        assert_eq!(sql.run(Command::ShowCommands), Ok(Effect::None));
        assert_eq!(sql.dialog(), Some(Dialog::Commands { selected: 0 }));
        let rows: Vec<_> = MENU.iter().map(|&c| (c.label(), sql.ready(c).is_ok())).collect();
        assert_eq!(rows, [("Connect", false), ("Reload", true), ("About Lenz SQL", true), ("Quit", true)]);
        sql.run(Command::MenuMove(Move::Last)).unwrap();
        sql.run(Command::MenuMove(Move::Down)).unwrap();
        assert_eq!(sql.dialog(), Some(Dialog::Commands { selected: 3 }), "clamped at the last row");
        sql.run(Command::MenuMove(Move::Up)).unwrap();
        assert_eq!(sql.dialog(), Some(Dialog::Commands { selected: 2 }));
        sql.run(Command::MenuMove(Move::First)).unwrap();
        sql.run(Command::MenuMove(Move::Up)).unwrap();
        assert_eq!(sql.dialog(), Some(Dialog::Commands { selected: 0 }), "clamped at the first row");
        // A disabled row stays in the menu and says why.
        assert_eq!(sql.run(Command::MenuRun), Err("No connections yet: add one to connections.toml"));
        assert_eq!(sql.dialog(), Some(Dialog::Commands { selected: 0 }));
        assert_eq!(sql.notice(), Some("No connections yet: add one to connections.toml"));
        // A pointer picks a row by index; one past the rows is refused.
        assert_eq!(sql.run(Command::MenuPick(MENU.len())), Err("No such command"));
        assert_eq!(sql.run(Command::MenuPick(2)), Ok(Effect::None));
        assert_eq!(sql.dialog(), Some(Dialog::About));
        assert_eq!(sql.run(Command::Dismiss), Ok(Effect::None));
        assert_eq!(sql.dialog(), None);
        assert_eq!(sql.availability(Command::MenuRun), Err("The command menu is not open"));
    }

    #[test]
    fn a_dialog_holds_every_command_but_dismiss_and_quit() {
        let (_dir, mut sql) = sql();
        sql.run(Command::About).unwrap();
        for command in [Command::Reload, Command::About, Command::ShowCommands, Command::MenuRun] {
            assert!(sql.run(command).is_err(), "{command:?}");
            assert_eq!(sql.dialog(), Some(Dialog::About), "{command:?}");
        }
        assert_eq!(sql.notice(), Some("The command menu is not open"));
        assert_eq!(sql.run(Command::Reload), Err("Close the dialog first"));
        assert_eq!(sql.run(Command::Quit), Ok(Effect::Quit));
        sql.run(Command::Dismiss).unwrap();
        assert_eq!(sql.run(Command::Quit), Ok(Effect::Quit));
    }

    #[test]
    fn reload_ends_in_the_empty_state_and_rereads_the_shared_theme() {
        let (dir, mut sql) = sql();
        assert_eq!(sql.palette().bg, lenz_content::theme::builtin("darcula").unwrap().bg, "a dark desktop's default");
        std::fs::create_dir_all(dir.path().join("config/lenz")).unwrap();
        std::fs::write(dir.path().join("config/lenz/appearance.json"), r#"{"version":1,"theme":"light"}"#).unwrap();
        assert_eq!(sql.run(Command::Reload), Ok(Effect::None));
        assert_eq!(*sql.palette(), *lenz_content::theme::builtin("light").unwrap());
        assert!(sql.connections().is_empty());
        assert_eq!(sql.dialog(), None);
        assert_eq!(sql.notice(), Some("Reloaded: no connections"));
        assert!(!dir.path().join("config/lenz-sql").exists(), "nothing is written");
    }

    #[test]
    fn app_folders_are_lenz_sqls_own() {
        let config = dir("XDG_CONFIG_HOME");
        assert!(config.as_deref().is_none_or(|d| d.ends_with("lenz-sql")));
        assert_eq!(dir("XDG_NOT_A_BASE_DIRECTORY"), None);
    }
}
