//! Where server connections' passwords live, behind one small interface: the OS keyring (service `lenz-sql`, the
//! connection's id as the account) or `secrets.toml` beside the connection list, written readable by the user only.
//! A password never goes into the list, a notice, the history or a log.
//!
//! ```toml
//! # Lenz SQL's plaintext passwords by connection id.
//! [passwords]
//! Warehouse = "…"
//! ```
use std::path::Path;

use crate::connections::Secret;

/// The keyring service every Lenz SQL password is filed under.
pub const SERVICE: &str = "lenz-sql";

/// The plaintext file's mode: the user alone reads and writes it.
const PRIVATE: u32 = 0o600;

/// The one-line warning choosing plaintext shows.
pub const PLAINTEXT: &str = "Stored unencrypted in secrets.toml, which only your user can read";

/// Connection `id`'s password from `source`, none when none is stored; `file` is `secrets.toml`.
pub fn read(source: Secret, id: &str, file: &Path) -> Result<Option<String>, String> {
    match source {
        Secret::None => Ok(None),
        Secret::Keyring => match entry(id)?.get_password() {
            Ok(password) => Ok(Some(password)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(keyring_error(&e)),
        },
        Secret::Plaintext => {
            let text = match std::fs::read_to_string(file) {
                Ok(text) => text,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(format!("secrets.toml cannot be read: {e}")),
            };
            let doc: toml::Table = toml::from_str(&text).map_err(|e| format!("secrets.toml has an error: {}", e.message()))?;
            Ok(doc.get("passwords").and_then(|p| p.get(id)).and_then(|p| p.as_str()).map(str::to_owned))
        }
    }
}

/// Stores `password` as connection `id`'s in `source`.
pub fn write(source: Secret, id: &str, file: &Path, password: &str) -> Result<(), String> {
    match source {
        Secret::None => Ok(()),
        Secret::Keyring => entry(id)?.set_password(password).map_err(|e| keyring_error(&e)),
        Secret::Plaintext => change(file, |passwords| { passwords.insert(id, toml_edit::value(password)); }),
    }
}

/// Removes connection `id`'s password from `source`; one that is not there is fine.
pub fn remove(source: Secret, id: &str, file: &Path) -> Result<(), String> {
    match source {
        Secret::None => Ok(()),
        Secret::Keyring => match entry(id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(keyring_error(&e)),
        },
        Secret::Plaintext if !file.exists() => Ok(()),
        Secret::Plaintext => change(file, |passwords| { passwords.remove(id); }),
    }
}

fn entry(id: &str) -> Result<keyring::Entry, String> { keyring::Entry::new(SERVICE, id).map_err(|e| keyring_error(&e)) }

/// The keyring's error, which never holds the password.
fn keyring_error(e: &keyring::Error) -> String { format!("The OS keyring: {e}") }

/// Reads `secrets.toml`, changes its `[passwords]` table and writes it back with the user-only mode, keeping its
/// comments and other entries.
fn change(file: &Path, edit: impl FnOnce(&mut toml_edit::Table)) -> Result<(), String> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "# Lenz SQL's plaintext passwords by connection id.\n[passwords]\n".to_owned(),
        Err(e) => return Err(format!("secrets.toml cannot be read: {e}")),
    };
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| format!("secrets.toml has an error; fix it by hand first: {}", e.message()))?;
    if !doc.contains_key("passwords") { doc.insert("passwords", toml_edit::table()); }
    let passwords = doc.get_mut("passwords").and_then(toml_edit::Item::as_table_mut).ok_or("secrets.toml's passwords are not a table: fix it by hand")?;
    edit(passwords);
    if let Some(dir) = file.parent() { std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?; }
    lenz_content::write::put(file, &lenz_content::write::Entry::File { bytes: doc.to_string().into_bytes(), mode: Some(PRIVATE) }).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plaintext_passwords_live_in_a_user_only_file_and_keep_its_comments() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("secrets.toml");
        assert_eq!(read(Secret::Plaintext, "a", &file), Ok(None));
        write(Secret::Plaintext, "a", &file, "pa\"ss").unwrap();
        write(Secret::Plaintext, "b", &file, "other").unwrap();
        assert_eq!(read(Secret::Plaintext, "a", &file), Ok(Some("pa\"ss".into())));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, PRIVATE);
        }
        let text = std::fs::read_to_string(&file).unwrap().replace("[passwords]", "# Mine.\n[passwords]");
        std::fs::write(&file, &text).unwrap();
        remove(Secret::Plaintext, "a", &file).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text.lines().filter(|l| !l.starts_with("a = ")).map(|l| format!("{l}\n")).collect::<String>());
        assert!(text.starts_with("# Lenz SQL's plaintext passwords by connection id.\n# Mine.\n[passwords]\n"), "{text}");
        assert_eq!(read(Secret::Plaintext, "a", &file), Ok(None));
        assert_eq!(read(Secret::Plaintext, "b", &file), Ok(Some("other".into())));
        assert_eq!(read(Secret::None, "b", &file), Ok(None));
    }

    /// The OS keyring, on a private Secret Service bus only: `scripts/sql-keyring-test.sh` starts one and sets
    /// `LENZ_PRIVATE_KEYRING`. Never run against the user's own keyring.
    #[test]
    fn keyring_passwords_round_trip_on_a_private_bus() {
        if std::env::var_os("LENZ_PRIVATE_KEYRING").is_none() { return; }
        let id = format!("lenz-test-{}", std::process::id());
        let file = Path::new("/nonexistent/secrets.toml");
        assert_eq!(read(Secret::Keyring, &id, file), Ok(None));
        write(Secret::Keyring, &id, file, "s3cret").unwrap();
        assert_eq!(read(Secret::Keyring, &id, file), Ok(Some("s3cret".into())));
        remove(Secret::Keyring, &id, file).unwrap();
        remove(Secret::Keyring, &id, file).unwrap();
        assert_eq!(read(Secret::Keyring, &id, file), Ok(None));
    }
}
