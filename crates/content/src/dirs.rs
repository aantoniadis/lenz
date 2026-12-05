//! The user's home folder and Lenz's per-user folders: `.config`, `.local/state` and `.cache` under it, or the XDG
//! variables that override them. On Windows the XDG variables fall back to AppData instead (see [`xdg`]).

use std::ffi::OsString;

/// `HOME` on Unix. On Windows `USERPROFILE`: a `HOME` there, when set at all, is often Git Bash's or MSYS's
/// Unix-style path, which native programs cannot open.
pub fn home() -> Option<OsString> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME")
    }
}

/// An XDG base-directory variable (`XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `XDG_CACHE_HOME`) for Lenz's own folders.
/// Unix: the variable itself, unset when unset. Windows, when it is unset: settings in `%APPDATA%` (they follow a
/// roaming profile), state in `%LOCALAPPDATA%`, caches in `%LOCALAPPDATA%\cache` (apart from state, since both put
/// a `lenz-code` folder in their base).
pub fn xdg(var: &str) -> Option<OsString> {
    let set = std::env::var_os(var);
    #[cfg(windows)]
    {
        let local = || std::env::var_os("LOCALAPPDATA");
        set.or_else(|| match var {
            "XDG_CONFIG_HOME" => std::env::var_os("APPDATA"),
            "XDG_STATE_HOME" => local(),
            "XDG_CACHE_HOME" => local().map(|base| std::path::Path::new(&base).join("cache").into_os_string()),
            _ => None,
        })
    }
    #[cfg(not(windows))]
    {
        set
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn xdg_reads_the_variable_itself_outside_windows() {
        #[cfg(not(windows))]
        assert_eq!(super::xdg("XDG_CONFIG_HOME"), std::env::var_os("XDG_CONFIG_HOME"));
        #[cfg(windows)]
        if std::env::var_os("XDG_CONFIG_HOME").is_none() {
            assert_eq!(super::xdg("XDG_CONFIG_HOME"), std::env::var_os("APPDATA"));
        }
        assert_eq!(super::xdg("XDG_NOT_A_BASE_DIRECTORY"), std::env::var_os("XDG_NOT_A_BASE_DIRECTORY"));
    }
}
