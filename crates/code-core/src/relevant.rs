//! Go to Test: the test of the active file, or the file a test tests, found by name in the project inventory, as
//! RubyMine's and IntelliJ's Navigate › Test do. Naming conventions decide the names (`user.rb` ↔ `user_spec.rb` /
//! `user_test.rb`, `mod.py` ↔ `test_mod.py`, `Box.java` ↔ `BoxTest.java`, `a.ts` ↔ `a.test.ts`, `x.go` ↔
//! `x_test.go`, `a.sh` ↔ `a.bats`); among files with such a name, the one whose folders match the file's best wins
//! (`app/models/user.rb` → `spec/models/user_spec.rb` before `spec/requests/user_spec.rb`). A Rails controller's
//! request or integration test is named for its resource (`users_controller.rb` ↔ `spec/requests/users_spec.rb`), so
//! that name is looked for in those folders only. Nothing is parsed and no language server is asked; one pass over
//! the inventory per use.

/// Folders that say where code or tests live rather than what they are about: left out when folders are compared.
const ROOTS: &[&str] = &["app", "lib", "src", "spec", "specs", "test", "tests", "__tests__", "main", "java", "kotlin", "scala", "unit", "integration"];

/// A file name looked for, and the folders a candidate must be in to count (any folder when empty).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Wanted {
    name: String,
    /// With `within`, the folders a candidate must have between that folder and its name: the namespace
    /// (`admin` for `app/controllers/admin/users_controller.rb` ↔ `spec/requests/admin/users_spec.rb`).
    within: &'static [&'static str],
    namespace: String,
}

impl Wanted {
    fn any(name: String) -> Self {
        Wanted { name, within: &[], namespace: String::new() }
    }

    /// Whether a file named `name` in folders `dirs` is this one.
    fn matches(&self, dirs: &str, name: &str) -> bool {
        self.name == name && (self.within.is_empty() || namespace(dirs, self.within).is_some_and(|n| n == self.namespace))
    }
}

/// The folders of `dirs` after the last one named in `roots`, joined; `None` when no folder is one of `roots`.
fn namespace<'a>(dirs: &'a str, roots: &[&str]) -> Option<&'a str> {
    let mut at = None;
    let mut offset = 0;
    for folder in dirs.split('/') {
        offset += folder.len() + 1;
        if roots.contains(&folder) { at = Some(offset); }
    }
    at.map(|at| dirs.get(at.min(dirs.len())..).unwrap_or_default())
}

/// Folders holding a Rails controller's tests that are named for its resource rather than for the controller.
const RESOURCE_TESTS: &[&str] = &["requests", "integration"];

/// What the file is (project-relative `rel`): a test and the subject names it tests, or a subject and the test
/// names it may have.
fn names(rel: &str) -> (bool, Vec<Wanted>) {
    let file = rel.rsplit('/').next().unwrap_or(rel);
    let (stem, ext) = file.rsplit_once('.').map_or((file, ""), |(s, e)| (s, e));
    if ext == "rb" { return ruby_names(rel, stem); }
    let (test, names) = generic_names(stem, ext);
    (test, names.into_iter().map(Wanted::any).collect())
}

/// Ruby's names: RSpec's `_spec`, Minitest's `_test` and gem-style `test_` prefix, and a controller's resource tests.
fn ruby_names(rel: &str, stem: &str) -> (bool, Vec<Wanted>) {
    let rb = |stem: &str| format!("{stem}.rb");
    let dirs = rel.rsplit_once('/').map_or("", |(d, _)| d);
    let subject = ["_spec", "_test"].iter().find_map(|s| stem.strip_suffix(s)).or_else(|| stem.strip_prefix("test_").filter(|_| stem != "test_helper"));
    if let Some(subject) = subject.filter(|s| !s.is_empty()) {
        let mut wanted = vec![Wanted::any(rb(subject))];
        // `spec/requests/admin/users_spec.rb` tests `app/controllers/admin/users_controller.rb`.
        if let Some(space) = namespace(dirs, RESOURCE_TESTS).filter(|_| !subject.ends_with("_controller")) {
            wanted.push(Wanted { name: rb(&format!("{subject}_controller")), within: &["controllers"], namespace: space.to_owned() });
        }
        return (true, wanted);
    }
    let mut wanted: Vec<Wanted> = [rb(&format!("{stem}_spec")), rb(&format!("{stem}_test")), rb(&format!("test_{stem}"))].map(Wanted::any).into();
    if let Some(resource) = stem.strip_suffix("_controller").filter(|r| !r.is_empty()) && let Some(space) = namespace(dirs, &["controllers"]) {
        wanted.extend([rb(&format!("{resource}_spec")), rb(&format!("{resource}_test"))].map(|name| Wanted { name, within: RESOURCE_TESTS, namespace: space.to_owned() }));
    }
    (false, wanted)
}

/// Every other language's names, by `file`'s stem and extension.
fn generic_names(stem: &str, ext: &str) -> (bool, Vec<String>) {
    let with = |stem: &str, ext: &str| if ext.is_empty() { stem.to_owned() } else { format!("{stem}.{ext}") };
    let scripts: &[&str] = if matches!(ext, "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs") { &["ts", "tsx", "js", "jsx", "mjs", "cjs"] } else { &[] };
    let exts: Vec<&str> = if scripts.is_empty() { vec![ext] } else { scripts.to_vec() };
    if ext == "bats" {
        let subject = stem.strip_suffix("_test").or_else(|| stem.strip_prefix("test_")).filter(|s| !s.is_empty()).unwrap_or(stem);
        return (true, ["sh", "bash", ""].iter().map(|e| with(subject, e)).collect());
    }
    // Tests.
    for suffix in ["_spec", "_test", "_tests"] {
        if let Some(subject) = stem.strip_suffix(suffix).filter(|s| !s.is_empty()) {
            // Elixir's tests are `.exs` scripts of `.ex` modules.
            let exts: Vec<&str> = if ext == "exs" { vec!["ex", "exs"] } else { exts.clone() };
            return (true, exts.iter().map(|e| with(subject, e)).collect());
        }
    }
    if let Some(subject) = stem.strip_prefix("test_").filter(|s| !s.is_empty() && ext == "py") { return (true, vec![with(subject, ext)]); }
    for suffix in [".test", ".spec"] {
        if let Some(subject) = stem.strip_suffix(suffix).filter(|s| !s.is_empty()) { return (true, exts.iter().map(|e| with(subject, e)).collect()); }
    }
    if matches!(ext, "java" | "kt" | "kts" | "scala" | "php" | "cs" | "swift" | "groovy") {
        for suffix in ["Tests", "Test", "Spec"] {
            if let Some(subject) = stem.strip_suffix(suffix).filter(|s| !s.is_empty()) { return (true, vec![with(subject, ext)]); }
        }
    }
    // A subject: the names its tests may have.
    let tests = match ext {
        "py" => vec![with(&format!("test_{stem}"), ext), with(&format!("{stem}_test"), ext)],
        "go" | "rs" | "zig" | "c" | "cc" | "cpp" | "h" | "hpp" => vec![with(&format!("{stem}_test"), ext)],
        "blood" => vec![with(&format!("{stem}_tests"), ext), with(&format!("{stem}_spec"), ext)],
        "ex" | "exs" => vec![with(&format!("{stem}_test"), "exs")],
        "java" | "kt" | "kts" | "scala" | "php" | "cs" | "swift" | "groovy" => ["Test", "Tests", "Spec"].iter().map(|s| with(&format!("{stem}{s}"), ext)).collect(),
        "sh" | "bash" => vec![with(stem, "bats"), with(&format!("{stem}_test"), "bats"), with(&format!("test_{stem}"), "bats"), with(&format!("{stem}_test"), ext), with(&format!("{stem}_spec"), ext), with(&format!("test_{stem}"), ext)],
        _ if !scripts.is_empty() => [".test", ".spec"].iter().flat_map(|s| exts.iter().map(move |e| with(&format!("{stem}{s}"), e))).collect(),
        _ => vec![with(&format!("{stem}_test"), ext), with(&format!("{stem}_spec"), ext), with(&format!("test_{stem}"), ext)],
    };
    (false, tests)
}

/// How many folders, from the innermost out, two paths share once the code and test roots are left out.
fn shared(a: &str, b: &str) -> usize {
    let folders = |p: &str| -> Vec<String> {
        let mut parts: Vec<&str> = p.split('/').collect();
        parts.pop();
        parts.into_iter().filter(|f| !ROOTS.contains(f)).map(str::to_owned).collect()
    };
    let (a, b) = (folders(a), folders(b));
    a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count()
}

/// How well a candidate matches: shared folders, a name looked for in particular folders (a controller's request
/// spec), the same folder, then a shorter path.
type Rank = (usize, bool, bool, std::cmp::Reverse<usize>);

/// Candidates kept at most, best first.
const MAX_CANDIDATES: usize = 50;

/// The counterparts of a file, best first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Counterparts {
    /// The file is a test, so these are what it tests.
    pub test: bool,
    /// Project-relative paths, best match first, then by path.
    pub candidates: Vec<String>,
    /// How many of the first candidates match equally well: more than one is a choice, not an answer.
    pub best: usize,
}

/// The counterparts of project-relative file `rel` among `files` (the inventory, also project-relative): its tests, or
/// the files it tests, best first. `Err` says what was looked for.
pub(crate) fn counterparts<'a>(rel: &str, files: impl IntoIterator<Item = &'a str>) -> Result<Counterparts, String> {
    let (test, wanted) = names(rel);
    // Best by [`Rank`], then by path.
    let parent = |p: &str| p.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
    let mut found: Vec<(Rank, &str)> = Vec::new();
    for candidate in files {
        let (dirs, name) = candidate.rsplit_once('/').map_or(("", candidate), |(d, n)| (d, n));
        let Some(want) = wanted.iter().find(|w| w.matches(dirs, name)).filter(|_| candidate != rel) else { continue };
        let scoped = !want.within.is_empty();
        found.push(((shared(rel, candidate), scoped, parent(rel) == parent(candidate), std::cmp::Reverse(candidate.len())), candidate));
    }
    if found.is_empty() {
        let what = if test { "No file found for this test" } else { "No test found for this file" };
        let names: Vec<&str> = wanted.iter().map(|w| w.name.as_str()).collect();
        return Err(format!("{what} (looked for {})", names.join(", ")));
    }
    found.sort_by(|(a, x), (b, y)| b.cmp(a).then(x.cmp(y)));
    let top = found.first().map(|(rank, _)| *rank);
    let best = found.iter().take_while(|(rank, _)| Some(*rank) == top).count();
    let candidates = found.into_iter().take(MAX_CANDIDATES).map(|(_, c)| c.to_owned()).collect();
    Ok(Counterparts { test, candidates, best: best.min(MAX_CANDIDATES) })
}

#[cfg(test)]
mod tests {
    use super::{Counterparts, counterparts};

    /// The best counterpart; among equally good ones, the first by path (what Go to Test opens).
    fn counterpart<'a>(rel: &str, files: impl IntoIterator<Item = &'a str>) -> Result<String, String> {
        counterparts(rel, files).map(|f| f.candidates.into_iter().next().unwrap_or_default())
    }

    const FILES: &[&str] = &[
        "app/models/user.rb", "spec/models/user_spec.rb", "spec/requests/user_spec.rb", "app/services/foo/bar/baz.rb",
        "spec/services/foo/bar/baz_spec.rb", "lib/tools/report.rb", "test/tools/report_test.rb", "pkg/shapes.py",
        "tests/pkg/test_shapes.py", "src/main/java/com/acme/Box.java", "src/test/java/com/acme/BoxTest.java",
        "web/src/store.ts", "web/src/store.test.ts", "web/src/__tests__/view.test.tsx", "web/src/view.tsx",
        "cmd/server.go", "cmd/server_test.go", "lib/alone.rb", "lib/x/user.rb",
    ];

    fn go(rel: &str) -> Result<String, String> { counterpart(rel, FILES.iter().copied()) }

    #[test]
    fn subjects_find_their_tests_and_tests_their_subjects() {
        assert_eq!(go("app/models/user.rb").as_deref(), Ok("spec/models/user_spec.rb"), "the folder that matches wins");
        assert_eq!(go("spec/models/user_spec.rb").as_deref(), Ok("app/models/user.rb"), "and back, before lib/x/user.rb");
        assert_eq!(go("app/services/foo/bar/baz.rb").as_deref(), Ok("spec/services/foo/bar/baz_spec.rb"));
        assert_eq!(go("lib/tools/report.rb").as_deref(), Ok("test/tools/report_test.rb"));
        assert_eq!(go("test/tools/report_test.rb").as_deref(), Ok("lib/tools/report.rb"));
        assert_eq!(go("pkg/shapes.py").as_deref(), Ok("tests/pkg/test_shapes.py"));
        assert_eq!(go("tests/pkg/test_shapes.py").as_deref(), Ok("pkg/shapes.py"));
        assert_eq!(go("src/main/java/com/acme/Box.java").as_deref(), Ok("src/test/java/com/acme/BoxTest.java"));
        assert_eq!(go("src/test/java/com/acme/BoxTest.java").as_deref(), Ok("src/main/java/com/acme/Box.java"));
        assert_eq!(go("web/src/store.ts").as_deref(), Ok("web/src/store.test.ts"));
        assert_eq!(go("web/src/store.test.ts").as_deref(), Ok("web/src/store.ts"));
        assert_eq!(go("web/src/view.tsx").as_deref(), Ok("web/src/__tests__/view.test.tsx"));
        assert_eq!(go("web/src/__tests__/view.test.tsx").as_deref(), Ok("web/src/view.tsx"));
        assert_eq!(go("cmd/server.go").as_deref(), Ok("cmd/server_test.go"));
        assert_eq!(go("cmd/server_test.go").as_deref(), Ok("cmd/server.go"));
    }

    #[test]
    fn a_file_without_a_counterpart_says_what_was_looked_for() {
        assert_eq!(go("lib/alone.rb"), Err("No test found for this file (looked for alone_spec.rb, alone_test.rb, test_alone.rb)".into()));
        assert_eq!(go("bin/alone.sh"), Err("No test found for this file (looked for alone.bats, alone_test.bats, test_alone.bats, alone_test.sh, alone_spec.sh, test_alone.sh)".into()));
        assert_eq!(counterpart("bin/cart.sh", ["spec/cart_spec.sh"]), Ok("spec/cart_spec.sh".into()));
        assert_eq!(counterpart("test/cart.bats", ["bin/cart", "test/cart.bats"]), Ok("bin/cart".into()));
        assert_eq!(counterpart("bin/cart.sh", ["test/cart.bats", "test/tax.bats"]), Ok("test/cart.bats".into()));
        assert_eq!(go("spec/gone_spec.rb"), Err("No file found for this test (looked for gone.rb)".into()));
    }

    const RAILS: &[&str] = &[
        "app/controllers/users_controller.rb", "app/controllers/admin/users_controller.rb", "app/models/users.rb",
        "spec/requests/users_spec.rb", "spec/requests/admin/users_spec.rb", "spec/models/users_spec.rb",
        "test/integration/users_test.rb", "test/controllers/users_controller_test.rb", "test/test_helper.rb",
        "app/models/post.rb", "spec/models/post_spec.rb", "test/models/post_test.rb",
        "lib/gem/parser.rb", "test/gem/test_parser.rb",
    ];

    fn rails(rel: &str) -> Result<Counterparts, String> { counterparts(rel, RAILS.iter().copied()) }

    #[test]
    fn a_controller_and_its_resource_named_tests_find_each_other() {
        let found = rails("app/controllers/users_controller.rb").unwrap();
        assert_eq!(found.candidates, ["test/controllers/users_controller_test.rb", "spec/requests/users_spec.rb", "test/integration/users_test.rb"]);
        assert_eq!(found.best, 1, "the test named for the controller in its own folder is the answer");
        let admin = rails("app/controllers/admin/users_controller.rb").unwrap();
        assert_eq!((admin.candidates.as_slice(), admin.best), (&["spec/requests/admin/users_spec.rb".to_owned(), "test/controllers/users_controller_test.rb".to_owned()][..], 1),
            "its namespace's request spec first; a same-named test elsewhere only after it");
        assert!(!admin.candidates.iter().any(|c| c.contains("models") || c == "spec/requests/users_spec.rb"), "a resource name counts only in request and integration folders of the same namespace");
        let back = rails("spec/requests/admin/users_spec.rb").unwrap();
        assert_eq!((back.test, back.candidates.first().map(String::as_str)), (true, Some("app/controllers/admin/users_controller.rb")));
        assert_eq!(rails("spec/models/users_spec.rb").unwrap().candidates, ["app/models/users.rb"], "outside request folders a spec tests its namesake only");
        assert_eq!(rails("spec/requests/users_spec.rb").unwrap().candidates, ["app/controllers/users_controller.rb", "app/models/users.rb"], "a namespace must match exactly");
    }

    #[test]
    fn equally_good_counterparts_are_a_choice() {
        let found = rails("app/models/post.rb").unwrap();
        assert_eq!(found.candidates, ["spec/models/post_spec.rb", "test/models/post_test.rb"]);
        assert_eq!(found.best, 2);
        assert_eq!(counterpart("app/models/post.rb", RAILS.iter().copied()).as_deref(), Ok("spec/models/post_spec.rb"), "the single answer stays the first by path");
    }

    #[test]
    fn gem_style_minitest_names_count_and_the_test_helper_is_not_a_test() {
        assert_eq!(rails("lib/gem/parser.rb").unwrap().candidates, ["test/gem/test_parser.rb"]);
        assert_eq!(rails("test/gem/test_parser.rb").unwrap().candidates, ["lib/gem/parser.rb"]);
        assert_eq!(rails("test/test_helper.rb"), Err("No test found for this file (looked for test_helper_spec.rb, test_helper_test.rb, test_test_helper.rb)".into()));
    }
}
