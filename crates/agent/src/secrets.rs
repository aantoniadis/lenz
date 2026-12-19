//! Where endpoint Agents' API keys live, behind one small interface, as for Lenz SQL's passwords: the OS keyring
//! (service [`SERVICE`], the Agent's id as the account), `secrets.toml` beside `agents.toml` written readable by the
//! user alone, or an environment variable Lenz only reads. A key never goes into `agents.toml`, a notice, an error,
//! a log or a cache.
//!
//! ```toml
//! # Lenz's plaintext API keys by Agent.
//! [agent_keys]
//! router = "…"
//! ```
use std::path::{Path, PathBuf};

use crate::config::{Agent, Key};

/// The keyring service every Agent key is filed under.
pub const SERVICE: &str = "lenz-agents";

/// The plaintext file's name, beside `agents.toml`.
pub const FILE: &str = "secrets.toml";

/// The plaintext file's mode: the user alone reads and writes it.
const PRIVATE: u32 = 0o600;

/// The one-line warning choosing plaintext shows.
pub const PLAINTEXT: &str = "Stored unencrypted in secrets.toml, which only your user can read";

const TABLE: &str = "agent_keys";

/// `$XDG_CONFIG_HOME/lenz/secrets.toml`.
pub fn path() -> Option<PathBuf> { crate::config::dir().map(|d| d.join(FILE)) }

/// `agent`'s key, none when none is stored (or it needs none); `file` is `secrets.toml` and `env` reads a variable.
pub fn read(agent: &Agent, file: &Path, env: &dyn Fn(&str) -> Option<String>) -> Result<Option<String>, String> {
    match &agent.key {
        Key::None => Ok(None),
        Key::Env(name) => Ok(env(name).filter(|v| !v.trim().is_empty())),
        Key::Keyring => match entry(&agent.id)?.get_password() {
            Ok(key) => Ok(Some(key)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(keyring_error(&e)),
        },
        Key::Plaintext => {
            let text = match std::fs::read_to_string(file) {
                Ok(text) => text,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(format!("{FILE} cannot be read: {e}")),
            };
            let doc: toml::Table = toml::from_str(&text).map_err(|e| format!("{FILE} has an error: {}", e.message()))?;
            Ok(doc.get(TABLE).and_then(|t| t.get(&agent.id)).and_then(|k| k.as_str()).map(str::to_owned))
        }
    }
}

/// Stores `key` as `agent`'s where its settings say.
pub fn write(agent: &Agent, file: &Path, key: &str) -> Result<(), String> {
    match &agent.key {
        Key::None => Err(format!("{} takes no key", agent.id)),
        Key::Env(name) => Err(format!("{}'s key comes from the environment variable {name}; Lenz does not set it", agent.id)),
        Key::Keyring => entry(&agent.id)?.set_password(key).map_err(|e| keyring_error(&e)),
        Key::Plaintext => change(file, |keys| { keys.insert(&agent.id, toml_edit::value(key)); }),
    }
}

/// Forgets `agent`'s stored key; one that is not there is fine, and an environment variable is left alone.
pub fn remove(agent: &Agent, file: &Path) -> Result<(), String> {
    match &agent.key {
        Key::None | Key::Env(_) => Ok(()),
        Key::Keyring => match entry(&agent.id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(keyring_error(&e)),
        },
        Key::Plaintext if !file.exists() => Ok(()),
        Key::Plaintext => change(file, |keys| { keys.remove(&agent.id); }),
    }
}

fn entry(id: &str) -> Result<keyring::Entry, String> { keyring::Entry::new(SERVICE, id).map_err(|e| keyring_error(&e)) }

/// The keyring's error, which never holds the key.
fn keyring_error(e: &keyring::Error) -> String { format!("The OS keyring: {e}") }

/// Reads `secrets.toml`, changes its `[agent_keys]` table and writes it back with the user-only mode, keeping its
/// comments and other entries.
fn change(file: &Path, edit: impl FnOnce(&mut toml_edit::Table)) -> Result<(), String> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => format!("# Lenz's plaintext API keys by Agent.\n[{TABLE}]\n"),
        Err(e) => return Err(format!("{FILE} cannot be read: {e}")),
    };
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| format!("{FILE} has an error; fix it by hand first: {}", e.message()))?;
    if !doc.contains_key(TABLE) { doc.insert(TABLE, toml_edit::table()); }
    edit(doc.get_mut(TABLE).and_then(toml_edit::Item::as_table_mut).ok_or_else(|| format!("{FILE}'s [{TABLE}] is in a form Lenz does not edit: change it by hand"))?);
    let target = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_owned());
    if let Some(parent) = target.parent() { std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?; }
    lenz_content::write::put(&target, &lenz_content::write::Entry::File { bytes: doc.to_string().into_bytes(), mode: Some(PRIVATE) })
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Kind;

    fn agent(id: &str, key: Key) -> Agent {
        Agent { base_url: Some("https://h/v1".into()), model: Some("m".into()), key, ..Agent::new(id, Kind::OpenAiCompatible) }
    }

    fn no_env(_: &str) -> Option<String> { None }

    #[test]
    fn plaintext_keys_live_in_a_private_file_beside_other_entries() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        let (a, b) = (agent("a", Key::Plaintext), agent("b", Key::Plaintext));
        assert_eq!(read(&a, &file, &no_env), Ok(None));
        write(&a, &file, "sk-a").unwrap();
        write(&b, &file, "sk-b").unwrap();
        assert_eq!(read(&a, &file, &no_env), Ok(Some("sk-a".into())));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
            write(&a, &file, "sk-a2").unwrap();
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600, "the key file is private again");
        }
        remove(&a, &file).unwrap();
        assert_eq!((read(&a, &file, &no_env), read(&b, &file, &no_env)), (Ok(None), Ok(Some("sk-b".into()))));
        assert_eq!(remove(&a, &dir.path().join("none.toml")), Ok(()));
    }

    #[test]
    fn an_environment_key_is_read_never_written_and_errors_never_hold_a_key() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        let env_agent = agent("r", Key::Env("ROUTER_KEY".into()));
        let env = |name: &str| (name == "ROUTER_KEY").then(|| "sk-env".to_owned());
        assert_eq!(read(&env_agent, &file, &env), Ok(Some("sk-env".into())));
        assert_eq!(read(&env_agent, &file, &|_| Some("  ".into())), Ok(None), "a blank variable is no key");
        let refused = write(&env_agent, &file, "sk-secret").unwrap_err();
        assert!(!refused.contains("sk-secret") && refused.contains("ROUTER_KEY"), "{refused}");
        assert!(write(&agent("n", Key::None), &file, "sk-secret").is_err_and(|e| !e.contains("sk-secret")));
        assert!(!file.exists(), "nothing was written");
        std::fs::write(&file, "[agent_keys\nn = \"sk-secret\"\n").unwrap();
        let broken = read(&agent("n", Key::Plaintext), &file, &no_env).unwrap_err();
        assert!(broken.starts_with("secrets.toml has an error"), "{broken}");
    }

    /// Writes to the user's real keyring: run only where that is wanted, with `LENZ_PRIVATE_KEYRING=1`.
    #[test]
    fn the_keyring_holds_a_key_by_agent_id() {
        if std::env::var_os("LENZ_PRIVATE_KEYRING").is_none() { return; }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        let a = agent(&format!("lenz-test-{}", std::process::id()), Key::Keyring);
        write(&a, &file, "sk-ring").unwrap();
        assert_eq!(read(&a, &file, &no_env), Ok(Some("sk-ring".into())));
        remove(&a, &file).unwrap();
        assert_eq!(read(&a, &file, &no_env), Ok(None));
        assert!(!file.exists());
    }
}
