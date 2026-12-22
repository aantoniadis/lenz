#![forbid(unsafe_code)]
use std::{env, ffi::OsString, io, path::{Path, PathBuf}, process::{Command, ExitCode}};

const HELP: &str = "Lenz — code, comparisons and SQL

Usage: lenz [file-or-folder]
       lenz --tui [file-or-folder]
       lenz --version
       lenz diff [comparison arguments]
       lenz diff --tui [comparison arguments]
       lenz sql [arguments]
       lenz sql --tui [arguments]

Use lenz diff --help for comparison options.
With no path, lenz opens the Lenz Code editor in the current directory.
Use lenz diff log and lenz diff merge for repository and merge workflows.
Use lenz diff show <commit> to compare a commit with its first parent.
Existing difftool/mergetool commands must add the diff prefix, or use lenz-diff directly.
lenz sql starts Lenz SQL, for querying and inspecting databases.
To open a file or folder named diff or sql, use lenz ./diff or lenz ./sql.
After --, all arguments are passed unchanged (including a file named --tui).";

fn main() -> ExitCode {
    let mut args: Vec<OsString> = env::args_os().skip(1).collect();
    if args.first().is_some_and(|s| s == "--help" || s == "-h") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    // The launcher's own: no app starts. (No dependencies here, so the build ID is read as the apps read it.)
    if matches!(args.as_slice(), [a] if a == "--version" || a == "-V") {
        println!("lenz {}", option_env!("LENZ_BUILD_ID").unwrap_or(env!("CARGO_PKG_VERSION")));
        return ExitCode::SUCCESS;
    }
    let binary = match args.first().and_then(|s| s.to_str()) {
        Some("--tui") => {
            args.remove(0);
            "lenz-code-tui"
        }
        Some(app @ ("diff" | "sql")) => {
            let (gui, tui) = if app == "diff" { ("lenz-diff", "lenz-diff-tui") } else { ("lenz-sql", "lenz-sql-tui") };
            args.remove(0);
            if args.first().is_some_and(|s| s == "--tui") {
                args.remove(0);
                tui
            } else { gui }
        }
        _ => "lenz-code",
    };
    // The apps sit beside the real launcher: `lenz` on PATH may be a symlink to it (Homebrew, the macOS bundle), and
    // macOS reports the symlink's path.
    let error = match env::current_exe().map(|path| std::fs::canonicalize(&path).unwrap_or(path)) {
        Ok(launcher) => {
            let path = app(&launcher, &format!("{binary}{}", env::consts::EXE_SUFFIX));
            match run(&path, args) { Ok(code) => return code, Err(error) => error }
        }
        Err(error) => error,
    };
    eprintln!("lenz: cannot start {binary}: {error}. Keep the Lenz executables together: reinstall Lenz, or rebuild with scripts/try-launcher.sh.");
    ExitCode::from(if error.kind() == io::ErrorKind::NotFound { 127 } else { 126 })
}

/// The app named `file`, beside `launcher`. macOS takes an app's icon and name from the bundle its program is in, so there
/// Lenz Diff and Lenz SQL have bundles of their own, beside the launcher's.
fn app(launcher: &Path, file: &str) -> PathBuf {
    let beside = launcher.with_file_name(file);
    let bundle = match file { "lenz-diff" => "Lenz Diff.app", "lenz-sql" => "Lenz SQL.app", _ => return beside };
    launcher.ancestors().nth(4).map(|folder| folder.join(bundle).join("Contents/MacOS").join(file))
        .filter(|own| !beside.is_file() && own.is_file()).unwrap_or(beside)
}

/// Unix: becomes the app, so its process ID, signals and exit status are the app's own.
#[cfg(unix)]
fn run(path: &Path, args: Vec<OsString>) -> io::Result<ExitCode> {
    use std::os::unix::process::CommandExt;
    Err(Command::new(path).args(args).exec())
}

/// Windows has no `exec`: the app runs as a child sharing this console, and its exit code is passed on.
#[cfg(not(unix))]
fn run(path: &Path, args: Vec<OsString>) -> io::Result<ExitCode> {
    let status = Command::new(path).args(args).status()?;
    // Exit codes above 255 (an NTSTATUS from a crash) don't fit `ExitCode`; they report as 1.
    Ok(ExitCode::from(status.code().and_then(|code| u8::try_from(code).ok()).unwrap_or(1)))
}
