//! Bash's recipe: a scratch driver run by `bash` that sources the script it observes, or calls its function. Lenz's
//! helper ([`HELPER`]) records the values with `DEBUG` and `RETURN` traps (Bash 4.2 or later). Commands that change
//! files, data or other machines are stand-ins the plan lists: Lenz puts a program that only logs its arguments in
//! front of each on `PATH`, so a script's `rm`, `command rm`, `xargs rm` and child scripts reach the stand-in. A
//! command named by its full path (`/bin/rm`) is not replaced; the plan shows the whole driver before it runs.
use super::{Driver, Helper, Recipe, Runtime, Steps};

/// The helper the driver sources.
pub const HELPER: Helper = Helper { file: "lenz_probe.sh", source: include_str!("lenz_probe.sh"), steps: Steps::Tabs, runs_driver: false };

const INSTRUCTIONS: &str = "\
Write a Bash script; it is a scratch file outside the project, and the working directory is the project's root.
- First line: source \"$LENZ_PROBE_HELPER\" — Lenz's helper writes every step's value itself, so write no probes and \
do not touch LENZ_PROBE_FILE.
- To observe a script, run it with lenz_probe_record source \"$PWD/path/to/script.sh\" with realistic arguments. To \
observe a function, source its file first when that runs nothing else, then lenz_probe_record the_function args.
- Set the variables the script reads from its environment to realistic example values first.
- Lenz puts a stand-in that only logs its arguments in front of each command named in stand_ins; rm, mv, curl, wget, \
git, ssh, scp, rsync and sudo always are. Add any other command the steps reach that changes files, data or other \
machines (a deploy tool, a database client).
- Do not call commands by their full path, write files or print secrets.";

/// Bash's recipe.
pub const RECIPE: Recipe = Recipe {
    language: "Bash",
    extensions: &["sh", "bash"],
    driver: Driver::Scratch { extension: "sh" },
    command: &["bash", "{driver}"],
    variants: &[],
    env: &[],
    runtime: Runtime::Plain,
    helper: Some(HELPER),
    instructions: INSTRUCTIONS,
    note: "",
    create: false,
    edit: false,
    stand_ins: &["rm", "mv", "curl", "wget", "git", "ssh", "scp", "rsync", "sudo"],
    build: "",
};
