//! What a project says in its `package.json` and beside it: its scripts, its package manager, the test runners it has, and
//! where the packages it installed are. Everything is read from disk; nothing is run.

use std::path::{Path, PathBuf};

use super::{BUN_TEST, JEST, NODE_TEST, VITEST};
use crate::run_config::{Kind, nearest};

/// The file that makes a folder a package.
pub const MANIFEST: &str = "package.json";
/// The endings of a runner's own settings file, after `vitest.config.`.
const SETTINGS: [&str; 7] = ["ts", "mts", "js", "mjs", "cts", "cjs", "json"];

/// Who installs a project's packages and runs its scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Manager {
    Npm,
    Pnpm,
    Yarn,
    Bun,
}

impl Manager {
    pub fn program(self) -> &'static str {
        match self { Self::Npm => "npm", Self::Pnpm => "pnpm", Self::Yarn => "yarn", Self::Bun => "bun" }
    }

    /// The one of the project in `dir`: by the nearest lockfile, else by what the nearest `package.json` names, else npm.
    pub fn of(dir: &Path, root: &Path) -> Self {
        const LOCKS: [(&str, Manager); 6] = [("package-lock.json", Manager::Npm), ("pnpm-lock.yaml", Manager::Pnpm), ("yarn.lock", Manager::Yarn), ("bun.lock", Manager::Bun), ("bun.lockb", Manager::Bun), ("npm-shrinkwrap.json", Manager::Npm)];
        let locked = |dir: &Path| LOCKS.iter().find(|(lock, _)| dir.join(lock).is_file()).map(|(_, m)| *m);
        let named = |dir: &Path| {
            let named = json(dir)?.get("packageManager")?.as_str()?.split('@').next()?.to_owned();
            [Self::Npm, Self::Pnpm, Self::Yarn, Self::Bun].into_iter().find(|m| m.program() == named)
        };
        let up = |of: &dyn Fn(&Path) -> Option<Manager>| dir.ancestors().take_while(|d| d.starts_with(root)).find_map(of);
        up(&locked).or_else(|| up(&named)).unwrap_or(Self::Npm)
    }
}

/// A folder with a `package.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub dir: PathBuf,
    /// Its scripts, by name, with the command of each.
    pub scripts: Vec<(String, String)>,
    /// The test runners it has itself, the one that runs its tests first.
    pub runners: Vec<Kind>,
    /// It has another, for some of its files, that Lenz does not know.
    pub other: bool,
}

impl Package {
    /// The one in `dir`; `None` without a `package.json` that can be read.
    pub fn read(dir: &Path) -> Option<Self> {
        let json = json(dir)?;
        let object = |key: &str| json.get(key).and_then(|v| v.as_object());
        let scripts: Vec<(String, String)> = object("scripts").into_iter().flatten().filter_map(|(name, command)| Some((name.clone(), command.as_str()?.to_owned()))).collect();
        let needs = |name: &str| ["dependencies", "devDependencies"].iter().any(|key| object(key).is_some_and(|all| all.contains_key(name)));
        let says = |is: &dyn Fn(&[&str]) -> bool| scripts.iter().any(|(_, command)| is(&command.split_whitespace().collect::<Vec<_>>()));
        let vitest = needs("vitest") || settings(dir, "vitest");
        let jest = needs("jest") || json.get("jest").is_some() || settings(dir, "jest");
        let bun = says(&|words| words.windows(2).any(|w| w == ["bun", "test"])) || !vitest && !jest && ["bun.lock", "bun.lockb"].iter().any(|lock| dir.join(lock).is_file());
        let node = says(&|words| words.contains(&"--test"));
        let runners = [(vitest, &VITEST), (jest, &JEST), (bun, &BUN_TEST), (node, &NODE_TEST)].into_iter().filter(|(has, _)| *has).map(|(_, kind)| kind as Kind).collect();
        Some(Self { dir: dir.to_path_buf(), scripts, runners, other: needs("@playwright/test") })
    }

    /// The one that holds `dir`, not above `root`.
    pub fn of(dir: &Path, root: &Path) -> Option<Self> {
        Self::read(&nearest(dir, root, |d| d.join(MANIFEST).is_file())?)
    }

    pub fn script(&self, name: &str) -> Option<&str> {
        self.scripts.iter().find(|(n, _)| n == name).map(|(_, command)| command.as_str())
    }
}

/// The runners of the package that holds `dir`, or, when it names none, of the nearest one above it that does; and whether a
/// file may have another than the first.
pub fn runners(dir: &Path, root: &Path) -> (Vec<Kind>, bool) {
    let mut other = false;
    for package in dir.ancestors().take_while(|d| d.starts_with(root)).filter_map(Package::read) {
        other |= package.other;
        if !package.runners.is_empty() { other |= package.runners.len() > 1; return (package.runners, other) }
    }
    (Vec::new(), true)
}

/// `node_modules/<path>` of `dir` or of a folder above it, wherever the opened one is: Node and npm look there too.
pub fn installed(path: &str, dir: &Path) -> Option<PathBuf> {
    dir.ancestors().map(|d| d.join("node_modules").join(path)).find(|p| p.exists())
}

/// The version of `package` that `dir` has installed.
pub fn version(package: &str, dir: &Path) -> Option<String> {
    Some(json(&installed(package, dir)?)?.get("version")?.as_str()?.to_owned())
}

/// Whether `dir` has a settings file of `runner` (`vitest.config.ts`).
pub fn settings(dir: &Path, runner: &str) -> bool {
    SETTINGS.iter().any(|end| dir.join(format!("{runner}.config.{end}")).is_file())
}

/// The `package.json` in `dir`, unless it is larger than any that people write.
pub(super) fn json(dir: &Path) -> Option<serde_json::Value> {
    const MOST: u64 = 1 << 20;
    let file = dir.join(MANIFEST);
    if std::fs::metadata(&file).ok()?.len() > MOST { return None }
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::fixture::put;

    fn ids(kinds: &[Kind]) -> Vec<&'static str> {
        kinds.iter().map(|k| k.id).collect()
    }

    #[test]
    fn the_lockfile_names_the_manager() {
        for (lock, manager) in [("package-lock.json", Manager::Npm), ("pnpm-lock.yaml", Manager::Pnpm), ("yarn.lock", Manager::Yarn), ("bun.lock", Manager::Bun), ("bun.lockb", Manager::Bun)] {
            let d = tempfile::tempdir().unwrap();
            put(d.path(), "repo/packages/web/package.json", r#"{"packageManager": "yarn@4.1.0"}"#);
            put(d.path(), &format!("repo/{lock}"), "");
            let root = d.path().join("repo");
            assert_eq!(Manager::of(&root.join("packages/web"), &root), manager, "{lock} of the workspace");
        }
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "pnpm-lock.yaml", "");
        put(d.path(), "repo/package.json", r#"{"packageManager": "bun@1.3.14"}"#);
        assert_eq!(Manager::of(&d.path().join("repo"), &d.path().join("repo")), Manager::Bun, "named, and nothing above the opened folder");
        put(d.path(), "repo/package.json", "{}");
        assert_eq!(Manager::of(&d.path().join("repo"), &d.path().join("repo")), Manager::Npm);
    }

    #[test]
    fn a_package_knows_its_runners() {
        let of = |files: &[(&str, &str)]| {
            let d = tempfile::tempdir().unwrap();
            for (file, text) in files { put(d.path(), file, text) }
            ids(&runners(d.path(), d.path()).0)
        };
        assert_eq!(of(&[("package.json", r#"{"devDependencies": {"vitest": "^4", "jest": "^30"}}"#)]), ["vitest", "jest"]);
        assert_eq!(of(&[("package.json", "{}"), ("vitest.config.mts", "")]), ["vitest"]);
        assert_eq!(of(&[("package.json", r#"{"jest": {}}"#)]), ["jest"]);
        assert_eq!(of(&[("package.json", "{}"), ("jest.config.js", "")]), ["jest"]);
        assert_eq!(of(&[("package.json", "{}"), ("bun.lock", "")]), ["bun-test"]);
        assert_eq!(of(&[("package.json", r#"{"dependencies": {"vitest": "4"}}"#), ("bun.lock", "")]), ["vitest"]);
        assert_eq!(of(&[("package.json", r#"{"dependencies": {"vitest": "4"}, "scripts": {"unit": "NODE_ENV=x bun test unit"}}"#)]), ["vitest", "bun-test"]);
        assert_eq!(of(&[("package.json", r#"{"scripts": {"test": "node --import tsx --test test/*.ts"}}"#)]), ["node-test"]);
        assert_eq!(of(&[("package.json", r#"{"scripts": {"test": "jest --testPathPattern x", "b": "bun run test"}}"#)]), [""; 0]);
        assert_eq!(of(&[]), [""; 0]);

        // A package without any is tested by its workspace's.
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "package.json", r#"{"devDependencies": {"vitest": "4"}}"#);
        put(d.path(), "packages/a/package.json", "{}");
        put(d.path(), "packages/b/package.json", r#"{"devDependencies": {"jest": "30"}}"#);
        assert_eq!(ids(&runners(&d.path().join("packages/a/src"), d.path()).0), ["vitest"]);
        assert_eq!(ids(&runners(&d.path().join("packages/b/src"), d.path()).0), ["jest"]);
        assert_eq!(ids(&runners(&d.path().join("packages/a"), &d.path().join("packages/a")).0), [""; 0], "nothing above the opened folder");
    }

    #[test]
    fn a_broken_package_json_offers_nothing() {
        for text in ["{\"scripts\": {\"dev\": \"x\"", "[]", "", "null", &format!("{{\"scripts\": {{\"dev\": \"{}\"}}}}", "x".repeat(2 << 20))] {
            let d = tempfile::tempdir().unwrap();
            put(d.path(), MANIFEST, text);
            assert!((super::super::GROUP.offers)(d.path(), d.path(), &Default::default()).is_empty(), "{:.40}", text);
        }
        let d = tempfile::tempdir().unwrap();
        put(d.path(), MANIFEST, r#"{"scripts": ["dev"], "devDependencies": "vitest", "packageManager": 3}"#);
        assert_eq!(Package::read(d.path()), Some(Package { dir: d.path().to_path_buf(), scripts: Vec::new(), runners: Vec::new(), other: false }));
    }
}
