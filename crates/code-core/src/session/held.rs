//! A program that its own tool starts and that waits in its tab for its debugger
//! ([`Way::Held`](crate::run_config::debuggers::Way::Held)): the script that holds it, and what Lenz and the script tell each
//! other in the debug session's own folder.

use std::{ffi::OsString, path::{Path, PathBuf}, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::Duration};

use debug_core::connection::ConnectError;

const SCRIPT: &str = include_str!("../../lldb/lenz-runner.sh");
/// How often each side's file is looked for.
const LOOK: Duration = Duration::from_millis(20);

/// Puts the script in `folder`.
pub(super) fn script(folder: &Path) -> Result<PathBuf, String> {
    let file = folder.join("run");
    std::fs::write(&file, SCRIPT).map_err(|e| format!("Debug needs a private folder for its socket: {e}"))?;
    Ok(file)
}

/// Waits, however long the build takes, until the script has a program.
pub(super) fn wait(folder: &Path, cancel: &AtomicBool) -> Result<(), ConnectError> {
    while !came(folder) {
        if cancel.load(Ordering::Relaxed) { return Err(ConnectError::Cancelled) }
        std::thread::sleep(LOOK);
    }
    Ok(())
}

pub(super) fn came(folder: &Path) -> bool { folder.join("program").exists() }

/// Has the script start no further program: Cargo may come to its next one before its tab has ended.
pub(super) fn end(folder: &Path) { let _ = std::fs::write(folder.join("stopped"), ""); }

/// The program that waits.
pub(super) fn program(folder: &Path) -> Option<String> {
    std::fs::read(folder.join("program")).ok().map(|path| String::from_utf8_lossy(&path).into_owned())
}

/// All that the debugger is told of the program that waits, when the debugger starts it itself (GDB): its arguments and
/// variables too.
pub(super) fn whole(folder: &Path) -> Option<serde_json::Value> {
    let list = |file: &str| Some(std::fs::read(folder.join(file)).ok()?.split(|b| *b == 0).map(|w| String::from_utf8_lossy(w).into_owned()).collect::<Vec<_>>());
    let (mut args, vars) = (list("args")?, list("env")?);
    // Each ends with a zero.
    args.pop();
    let vars: serde_json::Map<_, _> = vars.iter().filter_map(|v| v.split_once('=')).map(|(k, v)| (k.to_owned(), v.into())).collect();
    Some(serde_json::json!({"program": program(folder)?, "args": args, "env": vars}))
}

/// The debugger's program ended with `code`: so does the script in its tab.
pub(super) fn finish(folder: PathBuf, code: i64, cancel: Arc<AtomicBool>) { answer(folder, format!("exit {}\n", code & 0xff), cancel) }

/// Makes the program that waits `launcher`'s, which are its command's words before the program. The script may be about to
/// look for the answer: a thread waits for that, not the window.
pub(super) fn begin(folder: PathBuf, launcher: &[OsString], cancel: Arc<AtomicBool>) {
    let words: Vec<String> = launcher.iter().map(|a| crate::run_config::quote_arg(&a.to_string_lossy())).collect();
    answer(folder, format!("set -- {} \"$p\" \"$@\"\n", words.join(" ")), cancel)
}

fn answer(folder: PathBuf, answer: String, cancel: Arc<AtomicBool>) {
    // Without the thread the adapter gives up by itself, and says so.
    let _ = std::thread::Builder::new().name("debug-held".into()).spawn(move || while !given(&folder.join("go"), &answer) && !cancel.load(Ordering::Relaxed) { std::thread::sleep(LOOK) });
}

/// Whether the script at the other end of `pipe` was given `answer`, or never will be.
#[cfg(unix)]
fn given(pipe: &Path, answer: &str) -> bool {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    match std::fs::OpenOptions::new().write(true).custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32).open(pipe) {
        Ok(mut pipe) => { let _ = pipe.write_all(answer.as_bytes()); true }
        // Nobody reads yet.
        Err(e) => e.raw_os_error() != Some(rustix::io::Errno::NXIO.raw_os_error()),
    }
}

#[cfg(not(unix))]
fn given(_: &Path, _: &str) -> bool { true }
