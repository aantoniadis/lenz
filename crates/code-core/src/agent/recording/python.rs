//! Python's recipe: a scratch driver run by the project's interpreter (its configured environment, else its `.venv` or
//! `venv`, else `python3` on `PATH`). Lenz's helper ([`HELPER`]) records the values with `sys.settrace`, which every
//! Python 3 has, so the Agent's driver only sets up the example and makes the call. Bytecode caches stay off, so
//! importing the project writes no `__pycache__` into it.
use super::{Driver, Helper, Recipe, Runtime, Steps, Variant};

/// The helper the driver imports.
pub const HELPER: Helper = Helper { file: "lenz_probe.py", source: include_str!("lenz_probe.py"), steps: Steps::Json, runs_driver: false };

const INSTRUCTIONS: &str = "\
Write a Python 3 script; it is a scratch file outside the project, and the working directory is the project's root.
- Start with: import os, sys; sys.path.insert(0, os.path.dirname(os.environ[\"LENZ_PROBE_HELPER\"])); import \
lenz_probe — Lenz's helper writes every step's value itself, so write no probes and do not touch LENZ_PROBE_FILE.
- Then put the project on the path (sys.path.insert(0, os.getcwd()), or its source folder such as src) and import the \
code the steps are in.
- Build one realistic example input, then make the call that runs the steps inside `with lenz_probe.record():`. Keep \
setup outside the block; only the steps' own code should run inside it.
- Replace network, mail, payment, job-queue and subprocess calls the steps reach with stand-ins that only record their \
arguments (unittest.mock.patch works), and name each in stand_ins.
- Do not write files, change data that outlives the run or print secrets. End the script after the call.";

const DJANGO: &str = "\
It is a Django project: before importing models, set DJANGO_SETTINGS_MODULE as manage.py does and call \
django.setup(). Wrap the block's call in django.db.transaction.atomic() and roll it back \
(transaction.set_rollback(True)) when it saves records, so nothing it writes outlives the run.";

/// Python's recipe.
pub const RECIPE: Recipe = Recipe {
    language: "Python",
    extensions: &["py"],
    driver: Driver::Scratch { extension: "py" },
    command: &["python", "{driver}"],
    variants: &[Variant { requires: &["manage.py"], command: &["python", "{driver}"], env: &[("PYTHONDONTWRITEBYTECODE", "1")], note: DJANGO, build: "" }],
    env: &[("PYTHONDONTWRITEBYTECODE", "1")],
    runtime: Runtime::Python,
    helper: Some(HELPER),
    instructions: INSTRUCTIONS,
    note: "",
    create: false,
    edit: false,
    stand_ins: &[],
    build: "",
};
