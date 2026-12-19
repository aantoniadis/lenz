//! Ruby's recipe: a scratch driver run by `bin/rails runner` in a Rails app, `bundle exec ruby` in a bundled project
//! with a lockfile, else `ruby`, on the Ruby the Tests tab uses. Lenz's helper ([`HELPER`]) records the values with
//! a `TracePoint`, so the Agent's driver only sets up the example and makes the call.
//!
//! Bundler runs frozen: it reads the lockfile and never writes it, and a project without one runs on plain `ruby`, as
//! `bundle exec` would make one. Spring stays off, as in the Tests tab, so the run is this process and its probes.
use super::{Driver, Helper, Recipe, Runtime, Steps, Variant};

/// The helper the driver requires: Ruby 2.6 or later (`TracePoint#enable` with a block).
pub const HELPER: Helper = Helper { file: "lenz_probe.rb", source: include_str!("lenz_probe.rb"), steps: Steps::Json, runs_driver: false };

const INSTRUCTIONS: &str = "\
Write a Ruby script; it is a scratch file outside the project, and the working directory is the project's root.
- First line: require ENV.fetch(\"LENZ_PROBE_HELPER\") — Lenz's helper writes every step's value itself, so write no \
probes and do not touch LENZ_PROBE_FILE.
- Load the code the steps are in by path from the working directory, such as \
require File.expand_path(\"lib/cart\", Dir.pwd), or put lib on $LOAD_PATH. Do not use require_relative.
- Build one realistic example input, then make the call that runs the steps inside LenzProbe.record { ... }. Keep \
setup outside the block; only the steps' own code should run inside it.
- Replace network, mail, payment, job-queue and shell calls the steps reach with stand-ins that only record their \
arguments (define a small fake object or stub the method in the script), and name each in stand_ins.
- Do not write files, change data that outlives the run or print secrets. End the script after the call.";

const RAILS: &str = "\
It runs through bin/rails runner, so the Rails application and its autoloaded classes are loaded already: do not \
require them. Wrap the block's call in ActiveRecord::Base.transaction { ...; raise ActiveRecord::Rollback } when it \
saves records, so nothing it writes outlives the run; build records with new rather than create where you can.";

const BUNDLED: &str = "\
It runs with bundle exec, so the Gemfile's gems can be required by name.";

/// Ruby's recipe.
pub const RECIPE: Recipe = Recipe {
    language: "Ruby",
    extensions: &["rb", "rake"],
    driver: Driver::Scratch { extension: "rb" },
    command: &["ruby", "{driver}"],
    variants: &[
        Variant { requires: &["bin/rails"], command: &["bin/rails", "runner", "{driver}"], env: &[("DISABLE_SPRING", "1"), ("DISABLE_BOOTSNAP", "1"), ("BUNDLE_FROZEN", "true")], note: RAILS, build: "" },
        Variant { requires: &["Gemfile", "Gemfile.lock"], command: &["bundle", "exec", "ruby", "{driver}"], env: &[("BUNDLE_FROZEN", "true")], note: BUNDLED, build: "" },
    ],
    env: &[],
    runtime: Runtime::Ruby,
    helper: Some(HELPER),
    instructions: INSTRUCTIONS,
    note: "",
    create: false,
    edit: false,
    stand_ins: &[],
    build: "",
};
