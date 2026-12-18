//! JavaScript's and TypeScript's recipes: a scratch ES module driver run by Node, on the Node.js the TypeScript language
//! server's settings select. Lenz's helper ([`HELPER`]) records the values through Node's inspector from a worker
//! thread: a breakpoint at each step, stepped over and read in the same frame. TypeScript runs with Node's type
//! stripping, which keeps every line where it is, so no source maps are needed; TypeScript that needs more than that
//! (enums, namespaces) and code that only runs in a browser are not recordable, and the Agent says so.
use super::{Driver, Helper, Recipe, Runtime, Steps};

/// The helper the driver requires.
pub const HELPER: Helper = Helper { file: "lenz_probe.cjs", source: include_str!("lenz_probe.cjs"), steps: Steps::Json, runs_driver: false };

const INSTRUCTIONS: &str = "\
Write an ES module (it runs as a .mjs file; top-level await works); it is a scratch file outside the project, and the \
working directory is the project's root.
- Start with: import { createRequire } from 'node:module'; const require = createRequire(process.cwd() + '/'); const \
probe = require(process.env.LENZ_PROBE_HELPER); — Lenz's helper writes every step's value itself, so write no probes \
and do not touch LENZ_PROBE_FILE.
- Load the code the steps are in from the working directory: require('./lib/cart.js') for CommonJS, or await \
import(new URL('./src/cart.mjs', 'file://' + process.cwd() + '/').href) for ES modules.
- Build one realistic example input, then make the call that runs the steps inside await probe.record(() => ...) \
(return its promise for async code). Keep setup outside it.
- Replace network, mail, payment, job-queue and child-process calls the steps reach with stand-ins that only record \
their arguments, and name each in stand_ins.
- Code that only runs in a browser (it needs window, document or the DOM) or needs a build step first (JSX, a \
bundler's aliases) is not recordable: answer not_recordable instead of a driver.
- Do not write files, change data that outlives the run or print secrets.";

const TYPESCRIPT: &str = "\
The steps are TypeScript, run by Node's type stripping: import .ts files by their own name with their extension \
(await import(new URL('./src/cart.ts', 'file://' + process.cwd() + '/').href)), and the project's imports must name \
.ts files too. TypeScript that needs more than removing types (enum, namespace, parameter properties, decorators) or \
path aliases is not recordable this way: answer not_recordable.";

/// JavaScript's recipe.
pub const JAVASCRIPT: Recipe = Recipe {
    language: "JavaScript",
    extensions: &["js", "mjs", "cjs"],
    driver: Driver::Scratch { extension: "mjs" },
    command: &["node", "{driver}"],
    variants: &[],
    env: &[],
    runtime: Runtime::Node,
    helper: Some(HELPER),
    instructions: INSTRUCTIONS,
    note: "",
    create: false,
    edit: false,
    stand_ins: &[],
    build: "",
};

/// TypeScript's recipe: JavaScript's, with types stripped (Node 22.6 or later; on by default from 23.6).
pub const TYPESCRIPT_RECIPE: Recipe = Recipe {
    language: "TypeScript",
    extensions: &["ts", "mts", "cts"],
    command: &["node", "--experimental-strip-types", "--disable-warning=ExperimentalWarning", "{driver}"],
    note: TYPESCRIPT,
    ..JAVASCRIPT
};
