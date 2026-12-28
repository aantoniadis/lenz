//! Finds the projects in an opened folder: the root, and the subfolders holding a manifest a language's frameworks run
//! from, with what each offers. It reads the project's file list and looks for the programs on disk; nothing is run.

use std::{collections::BTreeSet, path::Path};

use super::{Configuration, GROUPS, Group};
use crate::semantics::provider::Settings;

/// The most subprojects of one language that are offered, nearest the root first.
pub const SUBPROJECTS: usize = 20;

/// What a project offers without a file of its own.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub configurations: Vec<Configuration>,
    /// The languages it has, by their groups' names.
    groups: Vec<&'static str>,
    projects: Vec<Project>,
}

/// A language of a project, which the user can choose the version of.
#[derive(Clone, Debug)]
pub struct Project {
    pub group: &'static Group,
    /// Its folder in the opened one, which is empty itself.
    pub dir: String,
}

impl Found {
    /// Whether the project has `group`'s language.
    pub fn has(&self, group: &Group) -> bool {
        self.groups.contains(&group.name)
    }

    /// The projects of each language whose tools can be chosen, in the order of the languages, then of their folders.
    pub fn projects(&self) -> &[Project] {
        &self.projects
    }
}

/// What the opened folder `root` holds, `files` being its file list (relative to it). The root itself is looked at on
/// disk, so it can be asked about before its files are listed. Tests are offered with the framework that the `settings` choose.
pub fn find<'a>(root: &Path, files: impl IntoIterator<Item = &'a str>, settings: &Settings) -> Found {
    let mut seen: Vec<_> = GROUPS.iter()
        .map(|&g| (g, g.manifests.iter().any(|m| root.join(m).is_file()), BTreeSet::new())).collect();
    for file in files {
        for (group, has, folders) in &mut seen {
            let holding = group.manifests.iter().find_map(|m| file.strip_suffix(m)?.strip_suffix('/'));
            // A project kept as data for tests is not one to run, nor is an installed package.
            if let Some(dir) = holding.filter(|dir| !dir.split('/').any(|part| part == "testdata" || part == "node_modules")) { folders.insert((dir.matches('/').count(), dir)); }
            *has |= holding.is_some() || (group.file)(file);
        }
    }
    let mut found = Found::default();
    let mut list: Vec<(&str, Configuration)> = Vec::new();
    for (group, has, folders) in seen {
        if has { found.groups.push(group.name) }
        if has && group.has_tools() {
            let own = folders.is_empty() || group.manifests.iter().any(|m| root.join(m).is_file());
            let mut dirs: Vec<&str> = own.then_some("").into_iter().chain(folders.iter().map(|&(_, dir)| dir).take(SUBPROJECTS)).collect();
            dirs.sort_unstable_by_key(|dir| dir.split('/').collect::<Vec<_>>());
            found.projects.extend(dirs.into_iter().map(|dir| Project { group, dir: dir.to_owned() }));
        }
        let offers = |dir: &Path| (group.offers)(dir, root, settings);
        list.extend(offers(root).into_iter().map(|c| (group.name, c)));
        // Some offer nothing by themselves: the packages of a Cargo workspace.
        let offers = folders.into_iter().take(10 * SUBPROJECTS).map(|(_, dir)| (dir, offers(&root.join(dir)))).filter(|(_, all)| !all.is_empty());
        for (dir, all) in offers.take(SUBPROJECTS) {
            for c in all {
                // A program called what its folder is called: once is enough, unless that name is taken.
                let own = dir.rsplit('/').next() == Some(c.name.as_str()) && !list.iter().any(|(g, other)| *g == group.name && other.name == dir);
                let name = if own { dir.to_owned() } else { format!("{dir}: {}", c.name) };
                list.push((group.name, Configuration { name, cwd: Some(dir.to_owned()), ..c }));
            }
        }
    }
    found.configurations = tell_apart(list);
    found
}

/// `list` with the group's name added to those that several languages call the same: `api (Go)`.
fn tell_apart(list: Vec<(&str, Configuration)>) -> Vec<Configuration> {
    let shared: Vec<bool> = list.iter().map(|(group, c)| list.iter().any(|(other, o)| other != group && o.name == c.name)).collect();
    list.into_iter().zip(shared).map(|((group, c), shared)| if shared { Configuration { name: format!("{} ({group})", c.name), ..c } } else { c }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{open_file, ruby};

    fn app(root: &Path, dir: &str, executable: bool) {
        std::fs::create_dir_all(root.join(dir).join("bin")).unwrap();
        std::fs::write(root.join(dir).join("Gemfile"), "").unwrap();
        let rails = root.join(dir).join("bin/rails");
        std::fs::write(&rails, "").unwrap();
        #[cfg(unix)]
        if executable {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&rails, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn each_subproject_offers_its_own_configurations_nearest_first() {
        let d = tempfile::tempdir().unwrap();
        app(d.path(), "backend", true);
        app(d.path(), "apps/admin", true);
        app(d.path(), "api", false);
        let files = ["apps/admin/Gemfile", "apps/admin/bin/rails", "backend/Gemfile", "backend/bin/rails", "api/bin/rails", "web/package.json"];
        let found = find(d.path(), files, &Settings::default());
        assert_eq!(found.configurations.iter().map(|c| (&*c.name, c.cwd.as_deref())).collect::<Vec<_>>(), [
            ("backend: Rails server", Some("backend")), ("backend: Rails console", Some("backend")),
            ("apps/admin: Rails server", Some("apps/admin")), ("apps/admin: Rails console", Some("apps/admin"))]);
        assert!(found.has(&ruby::GROUP));
        assert!(!find(d.path(), ["main.go", "go.mod"], &Settings::default()).has(&ruby::GROUP));
        assert!(find(d.path(), ["main.go", "lib/a.rb"], &Settings::default()).has(&ruby::GROUP), "one Ruby file is enough");
        // The root is looked at on disk, before any file list.
        app(d.path(), "", true);
        let root = find(d.path(), [], &Settings::default());
        assert_eq!(root.configurations.iter().map(|c| (&*c.name, c.cwd.as_deref())).collect::<Vec<_>>(), [("Rails server", None), ("Rails console", None)]);
        assert!(root.has(&ruby::GROUP));
    }

    #[test]
    fn a_folder_of_many_projects_offers_the_nearest_twenty() {
        let d = tempfile::tempdir().unwrap();
        let dirs: Vec<String> = (0..30).map(|i| if i % 2 == 0 { format!("p{i:02}") } else { format!("deep/p{i:02}") }).collect();
        for dir in &dirs { app(d.path(), dir, true) }
        let files: Vec<String> = dirs.iter().flat_map(|dir| [format!("{dir}/Gemfile"), format!("{dir}/bin/rails")]).collect();
        let found = find(d.path(), files.iter().map(String::as_str), &Settings::default());
        let shown: Vec<&str> = found.configurations.iter().step_by(2).filter_map(|c| c.cwd.as_deref()).collect();
        assert_eq!(shown.len(), SUBPROJECTS);
        assert!(shown.iter().take(15).all(|dir| !dir.contains('/')) && shown.iter().skip(15).all(|dir| dir.starts_with("deep/")), "{shown:?}");
    }

    #[test]
    fn the_open_file_runs_from_its_own_subproject() {
        let d = tempfile::tempdir().unwrap();
        app(d.path(), "backend", true);
        std::fs::create_dir_all(d.path().join("backend/lib")).unwrap();
        let c = open_file(d.path(), &d.path().join("backend/lib/a.rb"), "").unwrap();
        assert_eq!((c.name.as_str(), c.cwd.as_deref(), c.text("script")), ("Ruby: backend/lib/a.rb", Some("backend"), Some("lib/a.rb")));
        let c = open_file(d.path(), &d.path().join("tools/b.rb"), "").unwrap();
        assert_eq!((c.name.as_str(), c.cwd.as_deref(), c.text("script")), ("Ruby: tools/b.rb", None, Some("tools/b.rb")));
        assert_eq!(open_file(d.path(), &d.path().join("main.zig"), ""), Err("Lenz cannot run this kind of file yet"));
    }

    #[test]
    fn each_language_of_each_project_is_found_once() {
        let d = tempfile::tempdir().unwrap();
        for name in ["Gemfile", "package.json"] { std::fs::write(d.path().join(name), "").unwrap() }
        let projects = |root: &Path, files: &[&str]| find(root, files.iter().copied(), &Settings::default()).projects().iter().map(|p| (p.group.name, p.dir.clone())).collect::<Vec<_>>();
        const JS: &str = "JavaScript, TypeScript";
        let files = ["Gemfile", "package.json", "web/packages/a/package.json", "web/package.json", "web/src/a.ts", "web/node_modules/x/package.json", "app/a.rb", "api/go.mod", "api/main.go", "api/testdata/m/go.mod"];
        assert_eq!(projects(d.path(), &files), [("Ruby", "".into()), ("Go", "api".into()), (JS, "".into()), (JS, "web".into()), (JS, "web/packages/a".into())]);
        // A language without a manifest anywhere runs in the opened folder; one that no version is chosen for has none.
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(projects(empty.path(), &["tools/a.py", "undebugged.toml", "x/undebugged.toml"]), [("Python", String::new())]);
        let many: Vec<String> = (0..30).map(|i| if i < 15 { format!("deep/p{i:02}/go.mod") } else { format!("p{i:02}/go.mod") }).collect();
        let many = projects(empty.path(), &many.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!((many.len(), many.iter().filter(|(_, dir)| dir.starts_with("deep/")).count()), (SUBPROJECTS, 5), "the nearest ones, {many:?}");
        assert!(many.is_sorted_by_key(|(_, dir)| dir.clone()), "by their paths");
    }

    #[test]
    fn two_languages_finding_one_name_say_which() {
        let named = |name: &str| Configuration::new(name, &super::super::COMMAND);
        let list = vec![("Go", named("api")), ("Go", named("go test")), ("Python", named("api")), ("Python", named("web"))];
        assert_eq!(tell_apart(list).into_iter().map(|c| c.name).collect::<Vec<_>>(), ["api (Go)", "go test", "api (Python)", "web"]);
    }
}
