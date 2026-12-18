//! Rust's recipe: the driver is a test module Lenz adds at the end of an existing project file the Agent names, in a
//! throwaway worktree, so it reaches that file's private items. Lenz's helper ([`HELPER`], a Python script) builds the
//! package's tests with cargo in a `lenz-recording` profile (full debug info) in the project's own target folder, then
//! runs the driver's test under gdb and reads each step there: a breakpoint at the step, stepped over and read in the
//! same frame. Linux only: macOS's debugger is lldb and Windows' is neither.
use super::{Driver, Helper, Recipe, Runtime, Steps};

/// The helper: the command runs it, and it builds and runs the driver.
pub const HELPER: Helper = Helper { file: "lenz_probe_gdb.py", source: include_str!("lenz_probe_gdb.py"), steps: Steps::Tabs, runs_driver: true };

const INSTRUCTIONS: &str = "\
Write a Rust test module. Lenz adds it as `mod lenz_recording` at the end of an existing .rs file of the project that \
a library or binary target compiles (not under tests/, examples/ or benches/, and not build.rs); name that file, \
relative to the project, in module. Choose the file that defines the steps' code or one that can reach it.
- Start with use super::*; so the module reaches that file's items, private ones included; reach the rest of the \
crate through crate::.
- Define exactly one #[test] fn record() that builds one realistic example input and makes the call that runs the \
steps. Lenz's helper builds the tests and reads every step's value itself through the debugger while record is \
running: write no probes and do not touch LENZ_PROBE_FILE.
- Use only crates the package already depends on (dev-dependencies included); add none.
- When the call is async, run it on the test's own thread with the runtime the crate already uses (a current-thread \
runtime's block_on); values on other threads (spawned tasks of a multi-thread runtime, thread pools) are not read.
- Replace network, mail, payment, database, job-queue and process calls the steps reach with stand-ins (a trait \
implementation or a closure) that only record their arguments, and name each in stand_ins.
- Code that only builds for another target (no_std, embedded, wasm), a proc-macro crate, or code that can only run \
inside a running server is not recordable: answer not_recordable instead of a driver.
- Do not write files, change data that outlives the run or print secrets.";

/// Rust's recipe.
pub const RECIPE: Recipe = Recipe {
    language: "Rust",
    extensions: &["rs"],
    driver: Driver::Module { extension: "rs" },
    command: &["python3", "{helper}", "{module}", "{driver}"],
    variants: &[],
    env: &[],
    runtime: Runtime::Rust,
    helper: Some(HELPER),
    instructions: INSTRUCTIONS,
    note: "",
    create: false,
    edit: false,
    stand_ins: &[],
    build: "cargo builds the package's tests with full debug info into the project's target folder (profile \
lenz-recording, kept so later builds are quicker; cargo clean removes it), then gdb runs the driver's test",
};
