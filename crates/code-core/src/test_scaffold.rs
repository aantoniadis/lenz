//! Create Test for Ruby: where a file's missing test goes and what it starts with, as Rails' and RSpec's generators
//! would write it. The caller opens the result as an unsaved draft; nothing here touches the disk. Go's, Python's
//! and Java's are with their frameworks, in [`crate::run_config`].

/// What the Ruby project (the folder holding its `Gemfile`) already has, which decides the framework and boilerplate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Layout {
    /// A `spec/` folder: tests are RSpec. Without one, Minitest.
    pub spec: bool,
    /// `config/application.rb`: a Rails application.
    pub rails: bool,
    /// `spec/rails_helper.rb`, `spec/spec_helper.rb` and `test/test_helper.rb`.
    pub rails_helper: bool,
    pub spec_helper: bool,
    pub test_helper: bool,
}

impl Layout {
    /// The layout of a project whose files (relative to its Ruby root) are `files`.
    pub(crate) fn of<'a>(files: impl IntoIterator<Item = &'a str>) -> Self {
        let mut layout = Layout::default();
        for f in files {
            layout.spec |= f.starts_with("spec/");
            layout.rails |= f == "config/application.rb";
            layout.rails_helper |= f == "spec/rails_helper.rb";
            layout.spec_helper |= f == "spec/spec_helper.rb";
            layout.test_helper |= f == "test/test_helper.rb";
        }
        layout
    }
}

/// A proposed test: its path from its project's folder, its text, and where in the text its first test is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTest {
    pub path: String,
    pub text: String,
    pub caret: usize,
}

/// `before` with its closing `end`, the caret at the end of `before`.
fn block(path: String, before: String) -> NewTest {
    NewTest { path, caret: before.len(), text: format!("{before}\nend\n") }
}

/// Whether `rel` is a test or test support (named `_spec`, `_test` or `test_`, or in a `spec` or `test` folder), not
/// something a test is made for.
pub(crate) fn is_test_path(rel: &str) -> bool {
    let (dirs, file) = rel.rsplit_once('/').unwrap_or(("", rel));
    let stem = file.strip_suffix(".rb").unwrap_or(file);
    stem.ends_with("_spec") || stem.ends_with("_test") || stem.starts_with("test_") || dirs.split('/').any(|d| d == "spec" || d == "test")
}

/// The test to create for Ruby source `rel` (relative to the Ruby root); `None` when `rel` is not a Ruby source file
/// or is itself a test ([`is_test_path`]).
pub(crate) fn new_test(rel: &str, layout: Layout) -> Option<NewTest> {
    let stem = rel.strip_suffix(".rb")?;
    let (dirs, name) = stem.rsplit_once('/').unwrap_or(("", stem));
    if name.is_empty() || is_test_path(rel) { return None; }
    let parts: Vec<&str> = if dirs.is_empty() { Vec::new() } else { dirs.split('/').collect() };
    // Where it lives (`models` for app/models), and the folders that are its namespace: only autoloaded `app/*/` and
    // `lib/` folders name modules; elsewhere the file's own name is the constant.
    let (kind, namespace): (Option<&str>, &[&str]) = match parts.as_slice() {
        ["app", kind, rest @ ..] => (Some(kind), rest),
        ["lib", rest @ ..] => (Some("lib"), rest),
        _ => (None, &[]),
    };
    let constant: Vec<String> = namespace.iter().chain(std::iter::once(&name)).map(|p| camelize(p)).collect();
    let constant = constant.join("::");
    let controller = kind == Some("controllers") && name.ends_with("_controller");
    let nested = |root: &str, folder: Option<&str>, file: String| {
        let mut path = vec![root.to_owned()];
        path.extend(folder.map(str::to_owned));
        path.extend(namespace.iter().map(|p| (*p).to_owned()));
        path.push(file);
        path.join("/")
    };
    // `lib/` keeps its folder in a Rails application's tests (spec/lib/…); a gem's tests mirror lib's contents.
    let folder = match kind {
        Some("lib") if !layout.rails => None,
        Some(kind) => Some(kind),
        None => None,
    };
    if layout.spec {
        let helper = if layout.rails_helper { "require \"rails_helper\"\n\n" } else if layout.spec_helper { "require \"spec_helper\"\n\n" } else { "" };
        if controller {
            // Request specs, as rspec-rails generates for controllers since Rails 5.
            let resource = name.trim_end_matches("_controller");
            let described = constant.trim_end_matches("Controller");
            return Some(block(nested("spec", Some("requests"), format!("{resource}_spec.rb")), format!("{helper}RSpec.describe \"{described}\", type: :request do")));
        }
        let path = if kind.is_none() && !parts.is_empty() {
            format!("spec/{dirs}/{name}_spec.rb")
        } else {
            nested("spec", folder, format!("{name}_spec.rb"))
        };
        return Some(block(path, format!("{helper}RSpec.describe {constant} do")));
    }
    let helper = if layout.test_helper { "require \"test_helper\"\n\n" } else { "require \"minitest/autorun\"\n\n" };
    let base = match (layout.rails, controller) {
        (true, true) => "ActionDispatch::IntegrationTest",
        (true, false) => "ActiveSupport::TestCase",
        (false, _) => "Minitest::Test",
    };
    let path = if kind.is_none() && !parts.is_empty() { format!("test/{dirs}/{name}_test.rb") } else { nested("test", folder, format!("{name}_test.rb")) };
    Some(block(path, format!("{helper}class {constant}Test < {base}")))
}

/// `user_profile` → `UserProfile`, as Rails' autoloader names constants (acronyms are not known: `api` → `Api`).
fn camelize(part: &str) -> String {
    part.split('_').filter(|w| !w.is_empty()).map(|w| {
        let mut chars = w.chars();
        chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAILS_RSPEC: Layout = Layout { spec: true, rails: true, rails_helper: true, spec_helper: true, test_helper: false };
    const RAILS_MINITEST: Layout = Layout { spec: false, rails: true, rails_helper: false, spec_helper: false, test_helper: true };
    const GEM_MINITEST: Layout = Layout { spec: false, rails: false, rails_helper: false, spec_helper: false, test_helper: true };

    fn made(rel: &str, layout: Layout) -> (String, String) {
        let t = new_test(rel, layout).unwrap();
        assert_eq!(t.text.get(t.caret..), Some("\nend\n"));
        (t.path, t.text)
    }

    #[test]
    fn rails_rspec_tests_mirror_app_folders_and_controllers_get_request_specs() {
        assert_eq!(made("app/models/admin/user_profile.rb", RAILS_RSPEC), ("spec/models/admin/user_profile_spec.rb".into(),
            "require \"rails_helper\"\n\nRSpec.describe Admin::UserProfile do\nend\n".into()));
        assert_eq!(made("app/controllers/api/users_controller.rb", RAILS_RSPEC), ("spec/requests/api/users_spec.rb".into(),
            "require \"rails_helper\"\n\nRSpec.describe \"Api::Users\", type: :request do\nend\n".into()));
        assert_eq!(made("lib/reports/weekly.rb", RAILS_RSPEC).0, "spec/lib/reports/weekly_spec.rb");
    }

    #[test]
    fn rails_minitest_uses_the_generators_base_classes() {
        assert_eq!(made("app/models/post.rb", RAILS_MINITEST), ("test/models/post_test.rb".into(),
            "require \"test_helper\"\n\nclass PostTest < ActiveSupport::TestCase\nend\n".into()));
        assert_eq!(made("app/controllers/admin/posts_controller.rb", RAILS_MINITEST), ("test/controllers/admin/posts_controller_test.rb".into(),
            "require \"test_helper\"\n\nclass Admin::PostsControllerTest < ActionDispatch::IntegrationTest\nend\n".into()));
    }

    #[test]
    fn a_gems_tests_mirror_lib_and_other_folders_keep_their_path() {
        assert_eq!(made("lib/acme/parser.rb", GEM_MINITEST), ("test/acme/parser_test.rb".into(),
            "require \"test_helper\"\n\nclass Acme::ParserTest < Minitest::Test\nend\n".into()));
        let rspec_gem = Layout { spec: true, spec_helper: true, ..Layout::default() };
        assert_eq!(made("lib/acme/parser.rb", rspec_gem).0, "spec/acme/parser_spec.rb");
        assert_eq!(made("tools/check_links.rb", Layout::default()), ("test/tools/check_links_test.rb".into(),
            "require \"minitest/autorun\"\n\nclass CheckLinksTest < Minitest::Test\nend\n".into()));
        assert_eq!(made("script.rb", rspec_gem).0, "spec/script_spec.rb");
    }

    #[test]
    fn tests_and_non_ruby_files_get_no_new_test() {
        for rel in ["spec/models/user_spec.rb", "test/models/user_test.rb", "test/gem/test_parser.rb", "spec/support/helpers.rb", "app/models/user.py", ".rb"] {
            assert_eq!(new_test(rel, RAILS_RSPEC), None, "{rel}");
        }
    }

    #[test]
    fn the_layout_is_read_from_the_inventory() {
        let files = ["Gemfile", "config/application.rb", "spec/rails_helper.rb", "spec/spec_helper.rb", "app/models/user.rb"];
        assert_eq!(Layout::of(files), RAILS_RSPEC);
        assert_eq!(Layout::of(["lib/acme.rb", "test/test_helper.rb"]), GEM_MINITEST);
    }
}
