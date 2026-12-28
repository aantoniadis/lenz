//! The `PATH` Lenz runs with. Finder, the Dock and Spotlight start a macOS app with launchd's `PATH` only
//! (`/usr/bin:/bin:/usr/sbin:/sbin`), so what Homebrew, npm or `~/.local/bin` hold is not on it. [`extend`] adds the
//! usual folders then, and the user's own always. It runs no shell and reads no shell startup file.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

/// What launchd gives every app. A shell's has more: macOS's `/etc/paths` alone adds `/usr/local/bin`.
const LAUNCHD: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];
/// Where installers put programs, first the ones that win.
const USUAL: [&str; 3] = ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"];
/// The same under the home folder: Claude Code's installer, rustup, Go, Bun, Volta, Blood and mise.
const USUAL_HOME: [&str; 7] = [".local/bin", ".cargo/bin", "go/bin", ".bun/bin", ".volta/bin", ".blood/bin", ".local/share/mise/shims"];

/// Puts the `user`'s folders first on this process's `PATH`, then on macOS, opened from the desktop, the usual ones.
/// Call in `main`, before anything starts a thread.
#[allow(unsafe_code)] // one set_var, see SAFETY
pub fn extend(user: &[PathBuf]) {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let home = crate::dirs::home().map(PathBuf::from);
    if let Some(path) = extended(&path, user, home.as_deref(), cfg!(target_os = "macos")) {
        // SAFETY: called from `main` before any thread starts, so nothing reads the environment meanwhile.
        unsafe { std::env::set_var("PATH", path) };
    }
}

/// `path` with the folders [`extend`] adds, each once; None when there is none to add. Left out: a relative folder, which
/// would mean another one in every project, and one whose name no `PATH` can hold.
fn extended(path: &OsStr, user: &[PathBuf], home: Option<&Path>, macos: bool) -> Option<OsString> {
    let mut dirs: Vec<PathBuf> = user.to_vec();
    if macos && std::env::split_paths(path).all(|dir| dir.as_os_str().is_empty() || LAUNCHD.iter().any(|known| dir == Path::new(known))) {
        dirs.extend(home.into_iter().flat_map(|home| USUAL_HOME.map(|dir| home.join(dir))));
        dirs.extend(USUAL.map(PathBuf::from));
    }
    dirs.retain(|dir| dir.is_absolute() && std::env::join_paths([dir]).is_ok());
    if dirs.is_empty() { return None; }
    let mut all: Vec<PathBuf> = Vec::new();
    for dir in dirs.into_iter().chain(std::env::split_paths(path)) {
        if !dir.as_os_str().is_empty() && !all.contains(&dir) { all.push(dir); }
    }
    std::env::join_paths(all).ok()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const BARE: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

    fn added(path: &str, user: &[&str], macos: bool) -> Option<String> {
        let user: Vec<PathBuf> = user.iter().map(PathBuf::from).collect();
        extended(path.as_ref(), &user, Some(Path::new("/Users/me")), macos).map(|path| path.into_string().unwrap())
    }

    #[test]
    fn a_mac_app_opened_from_the_desktop_gets_the_usual_folders() {
        let path = added(BARE, &[], true).unwrap();
        assert!(path.starts_with("/Users/me/.local/bin:") && path.contains(":/opt/homebrew/bin:/usr/local/bin:") && path.ends_with(BARE), "{path}");
        assert!(!added("", &[], true).unwrap().ends_with(':'), "an empty entry would be the current folder");
    }

    #[test]
    fn a_shells_path_and_other_systems_stay_as_they_are() {
        assert_eq!(added(&format!("/usr/local/bin:{BARE}"), &[], true), None);
        assert_eq!(added(BARE, &[], false), None);
    }

    #[test]
    fn the_users_folders_come_first_once_and_only_absolute_ones() {
        assert_eq!(added("/usr/local/bin:/tools:/bin", &["/tools", "bin", "/n v/bin", "/tools"], false).as_deref(), Some("/tools:/n v/bin:/usr/local/bin:/bin"));
        assert_eq!(added("/bin", &["bin"], false), None);
        assert!(added(BARE, &["/mine"], true).unwrap().starts_with("/mine:/Users/me/.local/bin:"));
        assert_eq!(added("/bin", &["/a:b", "/c"], false).as_deref(), Some("/c:/bin"), "no PATH can hold a colon");
    }
}
