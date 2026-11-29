//! The desktop apps' console on Windows. They are GUI-subsystem executables there, so starting one from
//! Explorer opens no console window beside it; started from a terminal (or by `lenz`, or git), it has
//! no console of its own either, so [`attach_parent`] gives `--version`, `--help` and diagnostics the
//! parent's. Elsewhere a no-op.

/// Writes standard output and error to the parent process's console where they were not redirected.
/// Call first in `main`. Without a parent console (started from Explorer), nothing changes and
/// output goes nowhere, as for any GUI program.
pub fn attach_parent() {
    #[cfg(windows)]
    windows::attach_parent();
}

#[cfg(windows)]
#[allow(unsafe_code)] // AttachConsole, GetStdHandle and SetStdHandle
mod windows {
    use std::os::windows::io::IntoRawHandle;
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle},
    };

    pub(super) fn attach_parent() {
        // Handles a parent passed in (a pipe, a file: `lenz-code --version > out`) stay as they are.
        let missing = |which: STD_HANDLE| {
            // SAFETY: GetStdHandle only reads this process's standard handle table.
            let handle = unsafe { GetStdHandle(which) };
            handle.is_null() || handle == INVALID_HANDLE_VALUE
        };
        let wanted: Vec<STD_HANDLE> = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].into_iter().filter(|&h| missing(h)).collect();
        // SAFETY: AttachConsole takes a process ID constant and fails harmlessly without a parent console.
        if wanted.is_empty() || unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
            return;
        }
        for which in wanted {
            // Still missing once attached: the console's own output buffer. The handle stays open for the process.
            if !missing(which) { continue; }
            let Ok(console) = std::fs::OpenOptions::new().read(true).write(true).open("CONOUT$") else { return };
            // SAFETY: a valid handle this process owns and never closes; Rust's stdout and stderr look the
            // standard handle up on each write.
            unsafe { SetStdHandle(which, console.into_raw_handle()) };
        }
    }
}
