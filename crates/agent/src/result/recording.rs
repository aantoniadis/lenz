//! A Recording's driver, as the agent writes it for one language's recipe: a program that sets up an example and
//! calls the code, with probes that write each observed value as a JSON line to the file named by
//! [`PROBE_ENV`]. Lenz runs it only after the user confirms a plan naming the command, the files it adds and any
//! files it changes (those only in a throwaway copy of the project). The agent writes code here, but nothing runs
//! until then: the check only keeps the driver inside what the recipe allows.
use schemars::JsonSchema;
use serde::Deserialize;

use super::{Problems, Refusal, Snapshot, project_relative};

/// The environment variable that names the file probes append their JSON lines to.
pub const PROBE_ENV: &str = "LENZ_PROBE_FILE";
/// The environment variable that names a recipe's probe helper, which a driver loads in place of writing probes.
pub const HELPER_ENV: &str = "LENZ_PROBE_HELPER";
/// The environment variable that names the steps a probe helper watches: `[{"file": absolute path, "line", "name"}]`.
pub const STEPS_ENV: &str = "LENZ_PROBE_STEPS";

const WHAT: &str = "Recording driver";
const MAX_DRIVER: usize = 64 * 1024;
const MAX_FILE: usize = 64 * 1024;
const MAX_FILES: usize = 8;
const MAX_STAND_INS: usize = 20;
const SUMMARY: usize = 160;
const REASON: usize = 300;

/// A Recording's driver and the files it needs.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct Submission {
    /// What the driver does, in one line, for the user's confirmation: `Calls Cart#add with qty "3" on a new cart`.
    pub summary: String,
    /// The driver: a program in the recipe's language that sets up one example, calls the code and, at each step,
    /// appends one JSON line {"anchor": "file:line", "name": ..., "value": ..., "hit": n} to the file named by the
    /// LENZ_PROBE_FILE environment variable. Empty with `not_recordable`.
    #[serde(default)]
    pub driver: String,
    /// Files the Recording adds to the project, such as a test the recipe needs; each new, its path relative to
    /// the project folder. Empty for a driver Lenz keeps outside the project.
    #[serde(default)]
    pub created: Vec<FileIn>,
    /// Existing project files changed to observe values, when the recipe allows it; Lenz changes them only in a
    /// throwaway copy of the project. Give each whole file as it should read.
    #[serde(default)]
    pub edited: Vec<FileIn>,
    /// Commands the driver replaces with stand-ins that only log their arguments, by name: `rm`, `curl`.
    #[serde(default)]
    pub stand_ins: Vec<String>,
    /// Instead of a driver: why the steps cannot run under the recipe's command, in one sentence for the user
    /// (`The steps need a browser: they read window.location`). Lenz then runs nothing.
    #[serde(default)]
    pub not_recordable: Option<String>,
    /// Only when the recipe's driver is a test module: the existing project file it goes in (`src/cart.rs`), whose
    /// private items it can then use. Lenz adds the module there in a throwaway copy of the project.
    #[serde(default)]
    pub module: Option<String>,
}

/// A file and its whole text.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct FileIn {
    /// Relative to the project folder, with / separators: `test/cart_recording_test.rb`.
    pub path: String,
    pub content: String,
}

/// What a recipe lets a driver do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    /// The driver may add files to the project (a test the language's runner needs).
    pub create: bool,
    /// The driver may change project files, in a throwaway copy.
    pub edit: bool,
    /// Commands a driver must replace with stand-ins, by name; it may add others.
    pub stand_ins: Vec<String>,
    /// Where the probes come from.
    pub probes: Probes,
    /// The driver is a test module Lenz adds to an existing project file the submission names in `module`.
    pub module: bool,
}

/// Where a recipe's probes come from, which decides what its driver must contain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Probes {
    /// The driver writes them to the file in [`PROBE_ENV`].
    #[default]
    Written,
    /// The driver loads the recipe's probe helper ([`HELPER_ENV`]), which writes them.
    Loaded,
    /// The recipe's probe helper runs the driver and records while the driver's own `record(...)` method runs, so
    /// the driver defines it.
    Run,
}

/// A checked driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recording {
    pub summary: String,
    pub driver: String,
    pub created: Vec<File>,
    pub edited: Vec<File>,
    pub stand_ins: Vec<String>,
    /// The Agent's reason the steps cannot be recorded; the rest is then empty.
    pub not_recordable: Option<String>,
    /// The project file the driver goes in as a test module, for a recipe whose driver is one.
    pub module: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: String,
    pub content: String,
}

/// `submit_recording`'s input schema.
pub fn schema() -> serde_json::Value { super::schema_of::<Submission>() }

/// Reads and checks an agent's `submit_recording` JSON against the recipe's `rules`.
pub fn submit(json: &str, rules: &Rules, snapshot: &dyn Snapshot) -> Result<Recording, Refusal> {
    check(&super::parse(json, WHAT)?, rules, snapshot)
}

/// Checks `submission`: a driver within its size, new files only where the recipe adds files, changed files only
/// where it allows changes and only existing ones, every path inside the project and named once, and stand-ins for
/// every command the recipe names.
pub fn check(submission: &Submission, rules: &Rules, snapshot: &dyn Snapshot) -> Result<Recording, Refusal> {
    let mut problems = Problems::default();
    if let Some(why) = submission.not_recordable.as_deref().map(str::trim).filter(|w| !w.is_empty()) {
        problems.text("not_recordable", why, REASON, false);
        if !submission.driver.trim().is_empty() { problems.add("driver", "leave it empty with not_recordable"); }
        let recording = Recording { summary: String::new(), driver: String::new(), created: Vec::new(), edited: Vec::new(), stand_ins: Vec::new(),
            not_recordable: Some(why.to_owned()), module: None };
        return problems.finish(WHAT, recording);
    }
    problems.text("summary", &submission.summary, SUMMARY, false);
    if submission.driver.trim().is_empty() { problems.add("driver", "must not be empty"); }
    if submission.driver.len() > MAX_DRIVER { problems.add("driver", format!("{} KiB; keep it under {} KiB", submission.driver.len() / 1024, MAX_DRIVER / 1024)); }
    match rules.probes {
        Probes::Loaded if !submission.driver.contains(HELPER_ENV) => problems.add("driver", format!("load Lenz's probe helper from the path in the {HELPER_ENV} environment variable")),
        Probes::Written if !submission.driver.contains(PROBE_ENV) => problems.add("driver", format!("write the probes to the file named by the {PROBE_ENV} environment variable")),
        Probes::Run if !submission.driver.contains("record(") => problems.add("driver", "define record(...) and make the call in it: Lenz's helper records while it runs"),
        Probes::Written | Probes::Loaded | Probes::Run => {}
    }
    let module = submission.module.as_deref().map(str::trim).filter(|m| !m.is_empty());
    match (rules.module, module) {
        (true, None) => problems.add("module", "name the existing project file the test module goes in"),
        (true, Some(path)) if !project_relative(path) => problems.add("module", format!("{path:?} is not a path inside the project; give it relative to the project folder")),
        (true, Some(path)) if snapshot.text(path).is_none() => problems.add("module", format!("{path} is not in the project; name an existing file")),
        (false, Some(_)) => problems.add("module", "this recipe's driver is not a test module; leave it out"),
        (true, Some(_)) | (false, None) => {}
    }
    let mut seen: Vec<String> = Vec::new();
    let mut files = |list: &[FileIn], field: &str, allowed: bool, why: &str, existing: bool, problems: &mut Problems| {
        if !list.is_empty() && !allowed { problems.add(field, why); return; }
        if list.len() > MAX_FILES { problems.add(field, format!("{} files; keep it to {MAX_FILES}", list.len())); }
        for (i, f) in list.iter().enumerate() {
            let place = format!("{field}[{i}].path");
            if !project_relative(&f.path) { problems.add(&place, format!("{:?} is not a path inside the project; give it relative to the project folder", f.path)); continue; }
            if seen.contains(&f.path) { problems.add(&place, format!("{} is named twice", f.path)); }
            seen.push(f.path.clone());
            match (existing, snapshot.text(&f.path).is_some()) {
                (true, false) => problems.add(&place, format!("{} is not in the project; only existing files can be changed", f.path)),
                (false, true) => problems.add(&place, format!("{} already exists; a Recording adds only new files", f.path)),
                _ => {}
            }
            if f.content.len() > MAX_FILE { problems.add(&format!("{field}[{i}].content"), format!("keep it under {} KiB", MAX_FILE / 1024)); }
        }
    };
    files(&submission.created, "created", rules.create, "this recipe keeps its driver outside the project; add no files", false, &mut problems);
    files(&submission.edited, "edited", rules.edit, "this recipe observes values without changing project files", true, &mut problems);
    if submission.stand_ins.len() > MAX_STAND_INS { problems.add("stand_ins", format!("keep it to {MAX_STAND_INS}")); }
    for (i, name) in submission.stand_ins.iter().enumerate() {
        if !command_name(name) { problems.add(&format!("stand_ins[{i}]"), format!("{name:?} is not a command name")); }
    }
    for name in &rules.stand_ins {
        if !submission.stand_ins.contains(name) { problems.add("stand_ins", format!("replace {name} with a stand-in")); }
    }
    let copy = |list: &[FileIn]| list.iter().map(|f| File { path: f.path.clone(), content: f.content.clone() }).collect();
    let recording = Recording { summary: submission.summary.trim().to_owned(), driver: submission.driver.clone(), created: copy(&submission.created),
        edited: copy(&submission.edited), stand_ins: submission.stand_ins.clone(), not_recordable: None, module: module.map(str::to_owned) };
    problems.finish(WHAT, recording)
}

/// A plain command name: letters, digits, `_`, `-` and `.`, not starting with `-`.
fn command_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 40 && !name.starts_with('-') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::tests::Files;

    fn files() -> Files { Files::new(&[("cart.rb", "class Cart\nend\n")]) }

    fn submitted(json: serde_json::Value, rules: &Rules) -> Result<Recording, Refusal> { submit(&json.to_string(), rules, &files()) }

    #[test]
    fn a_scratch_driver_needs_its_probe_file_and_adds_no_files() {
        let driver = "File.open(ENV['LENZ_PROBE_FILE'], 'a') { |f| f.puts('{}') }";
        let ok = submitted(serde_json::json!({ "summary": "Calls Cart.new", "driver": driver }), &Rules::default()).unwrap();
        assert_eq!((ok.summary.as_str(), ok.created.len(), ok.edited.len()), ("Calls Cart.new", 0, 0));
        let refused = submitted(serde_json::json!({ "summary": "x", "driver": "puts 1", "created": [{"path": "t.rb", "content": ""}] }), &Rules::default()).unwrap_err();
        assert!(refused.problems.iter().any(|p| p.starts_with("driver: write the probes")), "{refused}");
        assert!(refused.problems.iter().any(|p| p.starts_with("created: this recipe keeps its driver outside")), "{refused}");
    }

    #[test]
    fn created_files_are_new_edited_files_exist_and_paths_stay_inside() {
        let rules = Rules { create: true, edit: true, stand_ins: vec![], probes: Probes::Written, module: false };
        let driver = "ENV['LENZ_PROBE_FILE']";
        let refused = submitted(serde_json::json!({ "summary": "x", "driver": driver,
            "created": [{"path": "cart.rb", "content": ""}, {"path": "../out.rb", "content": ""}, {"path": "t.rb", "content": ""}],
            "edited": [{"path": "missing.rb", "content": ""}, {"path": "t.rb", "content": ""}] }), &rules).unwrap_err();
        let text = refused.to_string();
        assert!(text.contains("created[0].path: cart.rb already exists"), "{text}");
        assert!(text.contains("created[1].path: \"../out.rb\" is not a path inside the project"), "{text}");
        assert!(text.contains("edited[0].path: missing.rb is not in the project"), "{text}");
        assert!(text.contains("edited[1].path: t.rb is named twice"), "{text}");
        let ok = submitted(serde_json::json!({ "summary": "x", "driver": driver, "created": [{"path": "test/t.rb", "content": "t"}],
            "edited": [{"path": "cart.rb", "content": "class Cart\n  # probe\nend\n"}] }), &rules).unwrap();
        assert_eq!((ok.created[0].path.as_str(), ok.edited[0].path.as_str()), ("test/t.rb", "cart.rb"));
    }

    #[test]
    fn the_recipes_stand_ins_are_required_and_named_plainly() {
        let rules = Rules { create: false, edit: false, stand_ins: vec!["rm".into(), "curl".into()], probes: Probes::Written, module: false };
        let driver = "rm() { :; }; echo > \"$LENZ_PROBE_FILE\"";
        let refused = submitted(serde_json::json!({ "summary": "x", "driver": driver, "stand_ins": ["rm", "rm -rf"] }), &rules).unwrap_err();
        let text = refused.to_string();
        assert!(text.contains("stand_ins[1]: \"rm -rf\" is not a command name") && text.contains("stand_ins: replace curl with a stand-in"), "{text}");
        assert!(submitted(serde_json::json!({ "summary": "x", "driver": driver, "stand_ins": ["rm", "curl", "git"] }), &rules).is_ok());
    }

    #[test]
    fn steps_that_cannot_run_are_answered_with_a_reason_and_no_driver() {
        let ok = submitted(serde_json::json!({ "summary": "", "not_recordable": " The steps need a browser: they read window.location. " }), &Rules::default()).unwrap();
        assert_eq!((ok.not_recordable.as_deref(), ok.driver.as_str()), (Some("The steps need a browser: they read window.location."), ""));
        let refused = submitted(serde_json::json!({ "summary": "", "driver": "x", "not_recordable": "No." }), &Rules::default()).unwrap_err();
        assert!(refused.to_string().contains("driver: leave it empty with not_recordable"), "{refused}");
        assert!(submitted(serde_json::json!({ "summary": "x", "driver": "", "not_recordable": "  " }), &Rules::default()).is_err(), "a blank reason is no reason");
    }

    #[test]
    fn with_a_probe_helper_the_driver_loads_it_instead_of_writing_probes() {
        let rules = Rules { probes: Probes::Loaded, ..Rules::default() };
        let refused = submitted(serde_json::json!({ "summary": "x", "driver": "File.write(ENV['LENZ_PROBE_FILE'], 1)" }), &rules).unwrap_err();
        assert!(refused.to_string().contains("driver: load Lenz's probe helper from the path in the LENZ_PROBE_HELPER environment variable"), "{refused}");
        let driver = "require ENV.fetch(\"LENZ_PROBE_HELPER\")\nLenzProbe.record { Cart.new.add(1) }\n";
        assert!(submitted(serde_json::json!({ "summary": "x", "driver": driver }), &rules).is_ok());
    }

    #[test]
    fn a_test_module_driver_names_the_existing_file_it_goes_in() {
        let rules = Rules { probes: Probes::Run, module: true, ..Rules::default() };
        let snapshot = Files::new(&[("src/cart.rs", "pub fn add() {}\n")]);
        let driver = "use super::*;\n#[test]\nfn record() { add(); }\n";
        let submit = |module: serde_json::Value, rules: &Rules| check(&serde_json::from_value(serde_json::json!({ "summary": "x", "driver": driver, "module": module })).unwrap(), rules, &snapshot);
        assert_eq!(submit(serde_json::json!("src/cart.rs"), &rules).unwrap().module.as_deref(), Some("src/cart.rs"));
        let refused = |module, rules: &Rules| submit(module, rules).unwrap_err().to_string();
        assert!(refused(serde_json::Value::Null, &rules).contains("module: name the existing project file the test module goes in"));
        assert!(refused(serde_json::json!("src/missing.rs"), &rules).contains("module: src/missing.rs is not in the project"));
        assert!(refused(serde_json::json!("../x.rs"), &rules).contains("is not a path inside the project"));
        let plain = Rules { probes: Probes::Run, ..Rules::default() };
        assert!(refused(serde_json::json!("src/cart.rs"), &plain).contains("module: this recipe's driver is not a test module; leave it out"));
    }

    #[test]
    fn when_the_helper_runs_the_driver_the_driver_defines_record() {
        let rules = Rules { probes: Probes::Run, ..Rules::default() };
        let refused = submitted(serde_json::json!({ "summary": "x", "driver": "class R { public static void main(String[] a) { new Cart().add(1); } }" }), &rules).unwrap_err();
        assert!(refused.to_string().contains("driver: define record(...) and make the call in it"), "{refused}");
        let driver = "class R { static <T> T record(java.util.concurrent.Callable<T> c) throws Exception { return c.call(); }\n public static void main(String[] a) throws Exception { record(() -> new Cart().add(1)); } }";
        assert!(submitted(serde_json::json!({ "summary": "x", "driver": driver }), &rules).is_ok());
    }
}
