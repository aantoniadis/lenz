// Windows: no console window beside the app; see `lenz_content::console`.
#![cfg_attr(windows, windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use std::{ffi::OsString, path::PathBuf, process::ExitCode};

const USAGE: &str = "Usage: lenz-sql [FILE.sql]
       lenz-sql --help | --version
lenz sql takes the same arguments.";

fn main() -> ExitCode {
    lenz_content::console::attach_parent();
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if lenz_content::about::wants_version(&args) {
        println!("{}", lenz_content::about::version_line("lenz-sql"));
        return ExitCode::SUCCESS;
    }
    let path = match args.as_slice() {
        [] => None,
        [a] if a == "--help" || a == "-h" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        [a] if !a.to_string_lossy().starts_with('-') => Some(PathBuf::from(a)),
        _ => {
            eprintln!("lenz-sql: unexpected arguments\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    lenz_content::launch_path::extend(&[]);
    sql_gui::run(path);
    ExitCode::SUCCESS
}
