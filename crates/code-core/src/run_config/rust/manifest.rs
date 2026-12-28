//! What a Cargo workspace holds, by its `Cargo.toml` files and the folders Cargo looks in by itself: its packages, their
//! programs, and the program a file belongs to. Everything is read from disk; nothing is run.

use std::{collections::{HashMap, HashSet}, path::{Path, PathBuf}};

use crate::{run_config::{nearest, normal}, semantics::provider::segment};

/// The file that makes a folder a package or a workspace.
pub const MANIFEST: &str = "Cargo.toml";
/// The most packages of a workspace that are read.
const PACKAGES: usize = 200;
/// The largest file read for it.
const LARGEST: u64 = 1 << 20;

/// What Cargo builds from a package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramKind { Lib, Bin, Example, Test }

impl ProgramKind {
    /// As Cargo's options and manifests call it.
    pub fn word(self) -> &'static str {
        match self { Self::Lib => "lib", Self::Bin => "bin", Self::Example => "example", Self::Test => "test" }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub kind: ProgramKind,
    pub name: String,
    /// Its first file.
    pub root: PathBuf,
    /// Whether `cargo test` runs it.
    pub tested: bool,
    /// The features it is only built with.
    pub features: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub dir: PathBuf,
    pub programs: Vec<Program>,
}

impl Package {
    pub fn of_kind(&self, kind: ProgramKind) -> impl Iterator<Item = &Program> {
        self.programs.iter().filter(move |p| p.kind == kind)
    }

    /// The programs that may hold `file`: a program's modules are beside its first file, and below.
    pub fn beside(&self, file: &Path) -> Vec<&Program> {
        let holding = |p: &&Program| p.root.parent().is_some_and(|dir| file.starts_with(dir));
        let depth = |p: &Program| p.root.components().count();
        let deepest = self.programs.iter().filter(holding).map(depth).max();
        self.programs.iter().filter(holding).filter(|p| Some(depth(p)) == deepest).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub dir: PathBuf,
    /// It says `[workspace]`: its packages are named in commands.
    pub several: bool,
    pub packages: Vec<Package>,
}

/// Where a file stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home<'a> {
    pub package: &'a Package,
    /// `None`: several programs may hold it.
    pub program: Option<&'a Program>,
    /// Its module (`cart::price`); empty for a program's first file.
    pub module: String,
}

/// The workspace that `dir` belongs to, or its package alone, not above `root`.
pub fn workspace(dir: &Path, root: &Path) -> Option<Workspace> {
    let own = nearest(dir, root, |d| d.join(MANIFEST).is_file())?;
    let top = top(&own, root)?;
    let table = read(&top)?;
    let of = table.get("workspace").and_then(|w| w.as_table());
    let excluded = of.map(|ws| Members::of(ws, &top));
    // The package asked about is one, whatever the lists say of it.
    let mut waiting: Vec<PathBuf> = vec![top.clone()];
    waiting.extend(excluded.iter().flat_map(|m| m.folders()));
    waiting.push(own);
    let shared = of.and_then(|ws| ws.get("dependencies")).and_then(|d| d.as_table());
    let (mut seen, mut packages) = (HashSet::new(), Vec::new());
    let mut waiting = std::collections::VecDeque::from(waiting);
    while let Some(dir) = waiting.pop_front() {
        if seen.len() >= PACKAGES { break }
        if !dir.starts_with(root) || !seen.insert(dir.clone()) { continue }
        let Some(table) = read(&dir) else { continue };
        // What a member needs from the workspace's own folder is a member too.
        if of.is_some() {
            waiting.extend(needed(&table, &dir, shared, &top).into_iter().filter(|d| d.starts_with(&top) && excluded.as_ref().is_none_or(|m| !m.excludes(d))));
        }
        packages.extend(package(&dir, &table));
    }
    Some(Workspace { dir: top, several: of.is_some(), packages })
}

/// The package in `dir` as its workspace has it, without the others: only its own manifest and those above it are read.
pub fn alone(dir: &Path) -> Option<Workspace> {
    let package = package(dir, &read(dir)?)?;
    // Cargo looks for a workspace above the opened folder too.
    let top = top(dir, dir.ancestors().last()?)?;
    Some(Workspace { several: top != dir || read(dir)?.contains_key("workspace"), dir: top, packages: vec![package] })
}

/// The folder of the workspace that the package in `own` is part of, or `own`.
fn top(own: &Path, root: &Path) -> Option<PathBuf> {
    let table = read(own)?;
    if table.contains_key("workspace") { return Some(own.to_path_buf()) }
    let named = table.get("package").and_then(|p| p.get("workspace")).and_then(|w| w.as_str()).map(|w| normal(&own.join(w)));
    if let Some(named) = named { return Some(if named.starts_with(root) && named.join(MANIFEST).is_file() { named } else { own.to_path_buf() }) }
    // The first one above decides.
    let above = own.ancestors().skip(1).take_while(|d| d.starts_with(root)).find_map(|d| {
        let table = read(d)?;
        Some((d.to_path_buf(), Members::of(table.get("workspace")?.as_table()?, d).excludes(own)))
    });
    Some(above.filter(|(_, excluded)| !excluded).map_or_else(|| own.to_path_buf(), |(dir, _)| dir))
}

/// Whether the package in `dir` is part of a workspace above it, not above `root`.
pub fn member(dir: &Path, root: &Path) -> bool {
    top(dir, root).is_some_and(|top| top != dir)
}

/// What a workspace's lists say.
struct Members<'a> {
    dir: &'a Path,
    members: Vec<&'a str>,
    exclude: Vec<&'a str>,
}

impl<'a> Members<'a> {
    fn of(workspace: &'a toml::Table, dir: &'a Path) -> Self {
        let list = |key: &str| workspace.get(key).and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_str()).collect();
        Self { dir, members: list("members"), exclude: list("exclude") }
    }

    fn excludes(&self, dir: &Path) -> bool {
        let under = |list: &[&str]| list.iter().any(|p| dir.starts_with(normal(&self.dir.join(p))));
        under(&self.exclude) && !under(&self.members)
    }

    /// The folders its patterns name that hold a package.
    fn folders(&self) -> Vec<PathBuf> {
        let mut all = Vec::new();
        for pattern in &self.members {
            let mut found = vec![self.dir.to_path_buf()];
            for part in pattern.split('/').filter(|p| !p.is_empty() && *p != ".") {
                found = if part.contains('*') { found.iter().flat_map(|dir| entries(dir)).filter(|(name, _)| segment(part, name)).map(|(_, path)| path).filter(|p| p.is_dir()).collect() }
                    else { found.iter().map(|dir| dir.join(part)).collect() };
            }
            all.extend(found.into_iter().map(|dir| normal(&dir)).filter(|dir| dir.join(MANIFEST).is_file() && !self.excludes(dir)));
        }
        all
    }
}

/// The folders of the packages on this disk that a manifest needs.
fn needed(table: &toml::Table, dir: &Path, shared: Option<&toml::Table>, top: &Path) -> Vec<PathBuf> {
    let targets = table.get("target").and_then(|t| t.as_table()).into_iter().flatten().filter_map(|(_, t)| t.as_table());
    let lists = std::iter::once(table).chain(targets).flat_map(|t| ["dependencies", "dev-dependencies", "build-dependencies"].into_iter().filter_map(|key| t.get(key)?.as_table()));
    let path = |of: &toml::Value, from: &Path| Some(normal(&from.join(of.get("path")?.as_str()?)));
    lists.flatten().filter_map(|(name, of)| {
        if of.get("workspace").and_then(|w| w.as_bool()) == Some(true) { path(shared?.get(name)?, top) } else { path(of, dir) }
    }).collect()
}

/// The `Cargo.toml` in `dir`, unless it is larger than any that people write.
fn read(dir: &Path) -> Option<toml::Table> {
    head(&dir.join(MANIFEST))?.parse().ok()
}

fn head(file: &Path) -> Option<String> {
    if std::fs::metadata(file).ok()?.len() > LARGEST { return None }
    std::fs::read_to_string(file).ok()
}

/// What is in `dir`, by name.
fn entries(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut all: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .filter_map(|e| Some((e.file_name().to_str()?.to_owned(), e.path()))).filter(|(name, _)| !name.starts_with('.')).collect();
    all.sort();
    all
}

fn package(dir: &Path, table: &toml::Table) -> Option<Package> {
    let own = table.get("package")?.as_table()?;
    let name = own.get("name")?.as_str()?.to_owned();
    let auto = |key: &str| own.get(key).and_then(|v| v.as_bool()) != Some(false);
    let mut programs = Vec::new();
    let lib = table.get("lib").and_then(|l| l.as_table());
    let root = lib.and_then(|l| l.get("path")).and_then(|p| p.as_str()).map_or_else(|| dir.join("src/lib.rs"), |p| normal(&dir.join(p)));
    if root.is_file() {
        let named = lib.and_then(|l| l.get("name")).and_then(|n| n.as_str()).map_or_else(|| name.replace('-', "_"), str::to_owned);
        programs.push(Program { kind: ProgramKind::Lib, name: named, root, tested: tested(lib, true), features: Vec::new() });
    }
    for (kind, key, folder, auto) in [(ProgramKind::Bin, "bin", "src/bin", auto("autobins")), (ProgramKind::Example, "example", "examples", auto("autoexamples")), (ProgramKind::Test, "test", "tests", auto("autotests"))] {
        let folder = dir.join(folder);
        let main = (kind == ProgramKind::Bin).then(|| (name.clone(), dir.join("src/main.rs"))).filter(|(_, main)| main.is_file());
        let runs = kind != ProgramKind::Example;
        let mut own: Vec<Program> = Vec::new();
        for entry in table.get(key).and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_table()) {
            let Some(named) = entry.get("name").and_then(|n| n.as_str()) else { continue };
            let usual = || {
                let places = [folder.join(format!("{named}.rs")), folder.join(named).join("main.rs")];
                places.into_iter().find(|p| p.is_file()).or_else(|| main.clone().map(|(_, main)| main))
            };
            let Some(root) = entry.get("path").and_then(|p| p.as_str()).map(|p| normal(&dir.join(p))).or_else(usual) else { continue };
            let features = entry.get("required-features").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_str()).map(str::to_owned).collect();
            own.push(Program { kind, name: named.to_owned(), root, tested: tested(Some(entry), runs), features });
        }
        if auto {
            let inside = entries(&folder).into_iter().filter_map(|(file, path)| match file.strip_suffix(".rs") {
                Some(name) if path.is_file() => Some((name.to_owned(), path)),
                _ => Some((file, path.join("main.rs"))).filter(|(_, main)| main.is_file()),
            });
            for (name, root) in main.into_iter().chain(inside) {
                if !own.iter().any(|p| p.name == name || p.root == root) { own.push(Program { kind, name, root, tested: runs, features: Vec::new() }) }
            }
        }
        programs.extend(own);
    }
    Some(Package { name, dir: dir.to_path_buf(), programs })
}

fn tested(entry: Option<&toml::Table>, usual: bool) -> bool {
    entry.and_then(|e| e.get("test")).and_then(|v| v.as_bool()).unwrap_or(usual)
}

impl Workspace {
    pub fn package(&self, name: &str) -> Option<&Package> {
        self.packages.iter().find(|p| p.name == name)
    }

    /// Where `file` stands; `None` for one in no package's folder.
    pub fn home(&self, file: &Path) -> Option<Home<'_>> {
        let package = self.packages.iter().filter(|p| file.starts_with(&p.dir)).max_by_key(|p| p.dir.components().count())?;
        if let Some(program) = package.programs.iter().find(|p| p.root == file) { return Some(Home { package, program: Some(program), module: String::new() }) }
        let near = package.beside(file);
        let Some(beside) = near.first().and_then(|p| p.root.parent()) else { return Some(Home { package, program: None, module: String::new() }) };
        let mut parts: Vec<String> = file.strip_prefix(beside).unwrap_or(file).with_extension("").components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        if parts.len() > 1 && parts.last().is_some_and(|p| p == "mod") { parts.pop(); }
        for part in &mut parts { if KEYWORDS.split(' ').any(|k| k == part) { part.insert_str(0, "r#") } }
        let says = |p: &&&Program| parts.first().is_some_and(|name| head(&p.root).is_some_and(|text| declares(&text, name)));
        let program = match near.as_slice() {
            // A folder of its own is all its.
            [only] if only.kind != ProgramKind::Test || only.root.ends_with("main.rs") => Some(only),
            // A file that several tests share belongs to none of them.
            [first, ..] if first.kind == ProgramKind::Test => { let mut own = near.iter().filter(says); own.next().filter(|_| own.next().is_none()) }
            all => all.iter().find(says),
        };
        Some(Home { package, program: program.copied(), module: parts.join("::") })
    }

    /// The same, also for a file that another one names by `#[path = "…"]`.
    pub fn home_by(&self, file: &Path, paths: &mut Paths) -> Option<Home<'_>> {
        let own = self.home(file)?;
        if own.module.is_empty() { return Some(own) }
        let (mut at, mut names) = (file.to_path_buf(), Vec::new());
        // Two may name each other.
        while names.len() < 8 && let Some((by, name)) = paths.naming(&at, &own.package.dir) {
            names.insert(0, name);
            at = by;
        }
        if names.is_empty() { return Some(own) }
        let mut home = self.home(&at)?;
        if !home.module.is_empty() { names.insert(0, home.module) }
        home.module = names.join("::");
        Some(home)
    }
}

/// The modules whose files are named by `#[path = "…"]`: of each folder, read once, those files, who names them, and as what.
#[derive(Default)]
pub struct Paths(HashMap<PathBuf, Vec<(PathBuf, PathBuf, String)>>);

impl Paths {
    /// Who names `file`, in its folder or one above it in the package's `top`, and as what module.
    fn naming(&mut self, file: &Path, top: &Path) -> Option<(PathBuf, String)> {
        file.ancestors().skip(1).take_while(|d| d.starts_with(top)).find_map(|dir| {
            let named = self.0.entry(dir.to_path_buf()).or_insert_with(|| {
                let texts = entries(dir).into_iter().filter(|(name, path)| name.ends_with(".rs") && path.is_file()).filter_map(|(_, path)| Some((head(&path)?, path)));
                texts.flat_map(|(text, by)| by_path(&text).into_iter().map(|(name, path)| (normal(&dir.join(path)), by.clone(), name.to_owned())).collect::<Vec<_>>()).collect()
            });
            named.iter().find(|(own, by, _)| own == file && by != file).map(|(_, by, name)| (by.clone(), name.clone()))
        })
    }
}

/// The file that `file` names by `#[path = "…"]` for its module `name`.
pub fn path_of(file: &Path, name: &str) -> Option<PathBuf> {
    let text = head(file)?;
    let path = by_path(&text).into_iter().find(|(own, _)| own.strip_prefix("r#").unwrap_or(own) == name)?.1;
    Some(normal(&file.parent()?.join(path))).filter(|f| f.is_file())
}

/// The modules that `text` has in files it names itself, not within another module: their names and those files.
fn by_path(text: &str) -> Vec<(&str, &str)> {
    let (mut found, mut path) = (Vec::new(), None);
    if !text.contains("#[path") { return found }
    for line in text.lines().filter(|l| !l.is_empty() && !l.starts_with([' ', '\t']) && !l.starts_with("//")) {
        if let Some((_, rest)) = line.split_once("#[path") { path = rest.split('"').nth(1) }
        let module = module(line);
        if let (Some((name, false)), Some(path)) = (module, path) { found.push((name, path)) }
        if module.is_some() || !line.starts_with(['#', ')']) { path = None }
    }
    found
}

/// A module called by one of these has `r#` before its name, also where a test program names its tests.
const KEYWORDS: &str = "abstract as async await become box break const continue do dyn else enum extern false final fn for gen if impl in let loop macro match mod move mut override priv pub ref return static struct trait true try type typeof unsafe unsized use virtual where while yield";

/// Whether `text` has a line like `pub mod name;`.
fn declares(text: &str, name: &str) -> bool {
    text.lines().filter_map(module).any(|(own, _)| own.strip_prefix("r#").unwrap_or(own) == name.strip_prefix("r#").unwrap_or(name))
}

/// Whether `text` has a module in a file of its own.
pub fn has_modules(text: &str) -> bool {
    text.lines().filter_map(module).any(|(_, here)| !here)
}

/// The module that `line` begins, and whether its text follows.
pub fn module(line: &str) -> Option<(&str, bool)> {
    if line.trim_start().starts_with("//") { return None }
    let (before, rest) = line.split_once("mod ")?;
    if before.ends_with(|c: char| c.is_alphanumeric() || c == '_') { return None }
    let rest = rest.trim_start();
    let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '#'))?;
    let (name, after) = rest.split_at(end);
    match after.trim_start().chars().next()? { '{' => Some((name, true)), ';' => Some((name, false)), _ => None }
}

#[cfg(test)]
mod unit {
    use super::*;
    use crate::run_config::javascript::fixture::put;

    fn shown(ws: &Workspace) -> Vec<String> {
        ws.packages.iter().flat_map(|p| p.programs.iter().map(move |t| format!("{} {:?} {} {}", p.name, t.kind, t.name, t.root.strip_prefix(&ws.dir).unwrap().display()))).collect()
    }

    #[test]
    fn programs_are_those_cargo_finds() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), MANIFEST, "[package]\nname = \"my-shop\"\n");
        for file in ["src/lib.rs", "src/main.rs", "src/cart.rs", "src/bin/report.rs", "src/bin/seed/main.rs", "src/bin/seed/util.rs", "src/bin/data/x.rs", "examples/demo.rs", "examples/big/main.rs", "tests/api.rs", "tests/suite/main.rs", "tests/common/mod.rs", "tests/.hidden.rs", "benches/b.rs"] { put(d.path(), file, "") }
        let ws = workspace(d.path(), d.path()).unwrap();
        assert!(!ws.several);
        assert_eq!(shown(&ws), ["my-shop Lib my_shop src/lib.rs", "my-shop Bin my-shop src/main.rs", "my-shop Bin report src/bin/report.rs", "my-shop Bin seed src/bin/seed/main.rs",
            "my-shop Example big examples/big/main.rs", "my-shop Example demo examples/demo.rs", "my-shop Test api tests/api.rs", "my-shop Test suite tests/suite/main.rs"]);
        // Its own words come first.
        put(d.path(), MANIFEST, "[package]\nname = \"my-shop\"\nautotests = false\nautoexamples = false\n[lib]\nname = \"shop\"\npath = \"code/shop.rs\"\ntest = false\n[[bin]]\nname = \"shopd\"\npath = \"src/main.rs\"\nrequired-features = [\"server\", \"tls\"]\n[[bin]]\nname = \"seed\"\ntest = false\n[[test]]\nname = \"whole\"\npath = \"checks/whole.rs\"\n[[bin]]\nname = \"gone\"\n");
        put(d.path(), "code/shop.rs", "");
        put(d.path(), "checks/whole.rs", "");
        std::fs::remove_file(d.path().join("src/bin/report.rs")).unwrap();
        let ws = workspace(d.path(), d.path()).unwrap();
        assert_eq!(shown(&ws), ["my-shop Lib shop code/shop.rs", "my-shop Bin shopd src/main.rs", "my-shop Bin seed src/bin/seed/main.rs", "my-shop Bin gone src/main.rs", "my-shop Test whole checks/whole.rs"]);
        let of = |name: &str| ws.packages[0].programs.iter().find(|p| p.name == name).unwrap();
        assert_eq!((of("shop").tested, of("shopd").tested, of("seed").tested, of("whole").tested), (false, true, false, true));
        assert_eq!(of("shopd").features, ["server", "tls"]);
        put(d.path(), MANIFEST, "[package]\nname = \"my-shop\"\nautobins = false\n");
        assert!(!shown(&workspace(d.path(), d.path()).unwrap()).iter().any(|p| p.contains(" Bin ")));
    }

    #[test]
    fn a_workspace_has_its_members() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, MANIFEST, "[workspace]\nmembers = [\"crates/*\", \"tools/xtask\", \"gone\"]\nexclude = [\"crates/old\"]\n[workspace.dependencies]\nshared = { path = \"lib/shared\" }\n");
        for (dir, more) in [("crates/api", "[dependencies]\nshared.workspace = true\n[target.'cfg(unix)'.dev-dependencies]\nfake = { path = \"../../lib/fake\" }\nserde = \"1\"\n"), ("crates/web", ""), ("crates/old", ""), ("tools/xtask", ""), ("lib/shared", ""), ("lib/fake", ""), ("lib/other", "")] {
            put(root, &format!("{dir}/{MANIFEST}"), &format!("[package]\nname = \"{}\"\n{more}", dir.rsplit('/').next().unwrap()));
        }
        put(root, "crates/notes/readme.md", "");
        let names = |dir: &str| workspace(&root.join(dir), root).map(|ws| (ws.dir.strip_prefix(root).unwrap().to_path_buf(), ws.several, ws.packages.into_iter().map(|p| p.name).collect::<Vec<_>>())).unwrap();
        let all = ["api", "web", "xtask", "shared", "fake"].map(str::to_owned).to_vec();
        for dir in ["", "crates/api", "crates/web/src/deep"] { assert_eq!(names(dir), (PathBuf::new(), true, all.clone()), "{dir}") }
        assert_eq!(names("crates/old"), ("crates/old".into(), false, vec!["old".into()]));
        // Asked about by itself it is there, though Cargo would refuse it.
        assert!(names("lib/other").2.contains(&"other".into()));
        // Opened by itself a member knows nothing of its workspace.
        let own = root.join("crates/api");
        assert_eq!(workspace(&own, &own).unwrap().packages.len(), 1);
        assert!(member(&own, root) && !member(&own, &own) && !member(root, root) && !member(&root.join("crates/old"), root));
        // One that names its workspace.
        put(root, "far/Cargo.toml", "[package]\nname = \"far\"\nworkspace = \"../crates/web\"\n");
        assert_eq!(workspace(&root.join("far"), root).unwrap().dir, root.join("crates/web"));
        assert_eq!(workspace(&root.join("nowhere"), &root.join("nowhere")), None);
    }

    #[test]
    fn a_broken_manifest_is_no_workspace() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "src/main.rs", "");
        let of = |text: &str| { put(d.path(), MANIFEST, text); workspace(d.path(), d.path()).map(|ws| ws.packages.len()) };
        for (text, packages) in [("[package]\nname = \"x", None), ("", Some(0)), ("package = 3", Some(0)), ("[package]\nname = 3", Some(0)), ("[workspace]\nmembers = 3", Some(0)), ("workspace = 3\n[package]\nname = \"x\"", Some(1)),
            ("[workspace]\nmembers = [\".\", \"..\", \"/\", \"*\", 3]\n[package]\nname = \"x\"\n[dependencies]\nx = { path = \".\" }\ny = 4", Some(1)), ("[package]\nname = \"x\"\n[lib]\npath = 3\n[[bin]]\nx = 1", Some(1))] { assert_eq!(of(text), packages, "{text}") }
        assert_eq!(of(&format!("[package]\nname = \"x\"\n#{}", " ".repeat(LARGEST as usize))), None);
    }

    #[test]
    fn a_file_belongs_to_its_program() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), MANIFEST, "[package]\nname = \"shop\"\n");
        put(d.path(), "src/lib.rs", "// mod serve;\npub(crate) mod cart;\n#[cfg(unix)] mod r#type;\nmod modern;\n");
        put(d.path(), "src/main.rs", "mod cart;\nmod serve;\nfn main() { let model = 1; }\n");
        for (file, text) in [("src/cart.rs", ""), ("src/cart/price.rs", ""), ("src/type/mod.rs", ""), ("src/serve/mod.rs", ""), ("src/lost.rs", ""), ("src/bin/seed/main.rs", ""), ("src/bin/seed/util.rs", ""), ("src/bin/report.rs", ""),
            ("tests/api.rs", "mod common;\nmod only;"), ("tests/pay.rs", "mod common;"), ("tests/common/mod.rs", ""), ("tests/only/mod.rs", ""), ("tests/suite/main.rs", ""), ("tests/suite/cart.rs", ""), ("build.rs", "")] { put(d.path(), file, text) }
        let ws = workspace(d.path(), d.path()).unwrap();
        let of = |file: &str| { let h = ws.home(&d.path().join(file)).unwrap(); (h.program.map(|p| format!("{:?} {}", p.kind, p.name)), h.module) };
        let is = |program: &str, module: &str| (Some(program.to_owned()), module.to_owned());
        for (file, expected) in [("src/lib.rs", is("Lib shop", "")), ("src/main.rs", is("Bin shop", "")), ("src/cart.rs", is("Lib shop", "cart")), ("src/cart/price.rs", is("Lib shop", "cart::price")), ("src/type/mod.rs", is("Lib shop", "r#type")),
            ("src/serve/mod.rs", is("Bin shop", "serve")), ("src/lost.rs", (None, "lost".into())), ("src/bin/seed/util.rs", is("Bin seed", "util")), ("src/bin/report.rs", is("Bin report", "")),
            ("tests/api.rs", is("Test api", "")), ("tests/suite/cart.rs", is("Test suite", "cart")), ("tests/common/mod.rs", (None, "common".into())), ("tests/only/mod.rs", is("Test api", "only"))] { assert_eq!(of(file), expected, "{file}") }
        assert_eq!(of("build.rs"), (None, String::new()));
        assert_eq!(ws.home(Path::new("/elsewhere/x.rs")), None);
        // With one program, nobody has to say it.
        std::fs::remove_file(d.path().join("src/main.rs")).unwrap();
        let ws = workspace(d.path(), d.path()).unwrap();
        assert_eq!(ws.home(&d.path().join("src/lost.rs")).unwrap().program.map(|p| p.kind), Some(ProgramKind::Lib));
    }
}
