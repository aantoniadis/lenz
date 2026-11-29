//! The user's home folder, which Lenz's per-user folders (`.config`, `.local/state`, `.cache`, or the XDG
//! variables that override them) are found under on every platform.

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
