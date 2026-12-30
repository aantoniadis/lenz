//! The versions of a language that are installed, and what choosing one sets for the programs that Lenz starts. Versions are
//! found by reading folders: no version manager is run.

use std::{cmp::Reverse, collections::HashSet, ffi::OsString, path::{Path, PathBuf}};

use super::frameworks::{Env, GROUPS, Group, Own};
use crate::semantics::{provider::{Chosen, Launch, Settings, find_executable, path_in, provider_env}, runtime::shown_path};

/// Variables of a program that Lenz starts.
pub type Vars = Vec<(String, String)>;

/// What a language's programs run on, and how one is chosen.
pub struct Environment {
    /// What its row is called.
    pub row: &'static str,
    /// Its language in the settings (`Settings::environment`).
    pub key: &'static str,
    /// What a file of its language may be called, for its icon.
    pub file: &'static str,
    /// What its program is called, the usual name first.
    pub programs: &'static [&'static str],
    /// Asks the program for its version.
    pub version: &'static [&'static str],
    /// The variable naming the folder it is installed in, and what such a folder holds, one of them.
    pub home: Option<(&'static str, &'static [&'static str])>,
    /// Its programs are looked for there first, then on the `PATH`.
    pub home_first: bool,
    /// The variables that choose a version for the stand-ins of version managers.
    pub managed: &'static [&'static str],
    /// What the list says beside an environment of a project, for a language that has them (Python): they are listed as
    /// found, and started by their own path, so that a program called `python3.12` will do.
    pub of_project: Option<fn(&Path) -> String>,
    /// The folders its versions are installed in, some perhaps broken.
    pub installed: fn(&Look) -> Vec<PathBuf>,
    /// What else a choice sets, and a folder of programs that goes before its own.
    pub adds: fn(&Home, &Look, &mut Vars) -> Option<PathBuf>,
    /// The language server that a choice reaches.
    pub server: Option<Server>,
}

impl PartialEq for Environment {
    fn eq(&self, other: &Self) -> bool { self.key == other.key }
}

impl Eq for Environment {}

impl std::fmt::Debug for Environment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.key) }
}

/// A language server that runs with the chosen version.
pub struct Server {
    /// Its provider's id.
    pub provider: &'static str,
    pub takes: Takes,
}

/// What a language server takes of the chosen version.
pub enum Takes {
    /// Its variables.
    Variables,
    /// Those, and the server's own program, or why there is none, with what installs it. The variables are in the launch already.
    Program(fn(&Home, &Look, &Launch) -> Result<PathBuf, String>),
    /// Only the version's program, in this one of the server's settings.
    Setting(&'static str),
}

/// The environment that the server of `provider` runs in, and what it takes of it.
pub fn of_server(provider: &str) -> Option<(&'static Environment, &'static Takes)> {
    GROUPS.iter().filter_map(|g| g.environment).find_map(|e| Some((e, &e.server.as_ref().filter(|s| s.provider == provider)?.takes)))
}

/// Where versions are looked for: the project in `dir` of the opened folder, the user's home folder and variables, and the
/// system.
pub struct Look<'a> {
    pub root: &'a Path,
    pub dir: &'a Path,
    pub home: &'a Path,
    pub system: &'a Path,
    pub var: &'a dyn Fn(&str) -> Option<OsString>,
}

/// An installed version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home {
    /// The folder it is installed in, whose `bin` holds the program, or the program's own folder.
    pub folder: PathBuf,
    pub bin: PathBuf,
    pub program: PathBuf,
}

/// One entry of the list of versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub path: PathBuf,
    pub name: String,
    /// The version manager or the folder it comes from.
    pub from: String,
}

/// Versions listed, and entries read of one folder.
const LISTED: usize = 64;
const READ: usize = 256;

/// Where the program's folder can lie in the one a version manager made.
const INNER: [&str; 4] = ["", "Contents/Home", "go", "installation"];

impl Environment {
    /// The version that `path`, its folder or its program, stands for, or why it is none.
    pub fn at(&self, path: &Path) -> Result<Home, String> {
        let name = self.programs.first().copied().unwrap_or_default();
        if !path.exists() { return Err(format!("{} does not exist", shown_path(path))) }
        let program = if path.is_file() {
            let called = path.file_name().unwrap_or_default().to_string_lossy();
            let versioned = |p: &str| self.of_project.is_some() && called.strip_prefix(p).is_some_and(|v| v.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
            if !self.programs.iter().any(|p| called == *p || versioned(p)) { return Err(format!("{} is not {name}", shown_path(path))) }
            path.to_owned()
        } else {
            let bins = INNER.iter().map(|inner| path.join(inner).join("bin")).chain([path.to_owned()]);
            bins.flat_map(|bin| self.programs.iter().map(move |p| bin.join(p))).find(|p| p.is_file()).ok_or_else(|| format!("There is no {name} in {}", shown_path(path)))?
        };
        if let Some(manager) = stand_in(&program) { return Err(format!("This {name} is a stand-in of {manager}, which picks the version itself")) }
        let bin = program.parent().unwrap_or(path).to_owned();
        let folder = bin.parent().filter(|_| bin.ends_with("bin")).unwrap_or(&bin).to_owned();
        Ok(Home { folder, bin, program })
    }

    /// The versions installed, each once: newest first, a project's own environments as they were found.
    pub fn list(&self, look: &Look) -> Vec<Installed> {
        let mut seen = HashSet::new();
        let mut list: Vec<Installed> = (self.installed)(look).into_iter()
            .filter(|path| self.at(path).is_ok_and(|home| seen.insert(std::fs::canonicalize(&home.folder).unwrap_or(home.folder))))
            .map(|path| self.entry(&path, look))
            .collect();
        if self.of_project.is_none() { list.sort_by_cached_key(|i| (Reverse(numbers(&i.name)), i.name.clone())); }
        list.truncate(LISTED);
        list
    }

    /// How the version at `path` is shown.
    pub fn entry(&self, path: &Path, look: &Look) -> Installed {
        let (name, from) = match self.of_project {
            Some(about) if path.is_dir() => {
                let inside = [look.dir, look.root].iter().find_map(|d| path.strip_prefix(d).ok());
                (inside.or(path.file_name().map(Path::new)).unwrap_or(path).display().to_string(), about(path))
            }
            _ => title(path),
        };
        Installed { path: path.to_owned(), name, from }
    }
}

/// The first version number in `name`; one without comes before all (`stable`).
fn numbers(name: &str) -> Vec<u64> {
    let number = name.trim_start_matches(|c: char| !c.is_ascii_digit()).split(|c: char| !c.is_ascii_digit() && c != '.').next().unwrap_or_default();
    if number.is_empty() || name.contains('/') { return vec![u64::MAX] }
    number.split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

impl<'a> Look<'a> {
    /// On this computer, `home` being the user's home folder.
    pub fn here(root: &'a Path, dir: &'a Path, home: &'a Path) -> Self {
        Self { root, dir, home, system: Path::new("/"), var: &|name| std::env::var_os(name) }
    }

    /// The folder that variable `name` moves, else `usual` in the home folder.
    pub fn folder(&self, name: &str, usual: &str) -> PathBuf {
        self.set(name).unwrap_or_else(|| self.home.join(usual))
    }

    fn set(&self, name: &str) -> Option<PathBuf> {
        (self.var)(name).map(PathBuf::from).filter(|p| p.is_absolute())
    }

    /// Where programs keep their data, in the folder `app`.
    pub fn data(&self, app: &str) -> PathBuf {
        self.folder("XDG_DATA_HOME", ".local/share").join(app)
    }

    /// The versions of `tool` that mise installed.
    pub fn mise(&self, tool: &str) -> Vec<PathBuf> {
        self.versions(self.set("MISE_DATA_DIR").unwrap_or_else(|| self.data("mise")).join("installs").join(tool))
    }

    pub fn asdf(&self, tool: &str) -> Vec<PathBuf> {
        self.versions(self.folder("ASDF_DATA_DIR", ".asdf").join("installs").join(tool))
    }

    /// The folders in `parent`, without the links that only name another one of them (`latest`).
    pub fn versions(&self, parent: PathBuf) -> Vec<PathBuf> {
        let Some(real) = parent.is_absolute().then(|| std::fs::canonicalize(&parent).ok()).flatten() else { return Vec::new() };
        let Ok(entries) = std::fs::read_dir(&parent) else { return Vec::new() };
        let mut found: Vec<PathBuf> = entries.take(READ).filter_map(Result::ok).filter(|e| match e.file_type() {
            Ok(kind) if kind.is_symlink() => {
                let beside = std::fs::read_link(e.path()).is_ok_and(|to| parent.join(to).parent() == Some(&parent));
                !beside && std::fs::canonicalize(e.path()).is_ok_and(|to| to.is_dir() && !to.starts_with(&real))
            }
            kind => kind.is_ok_and(|k| k.is_dir()),
        }).map(|e| e.path()).collect();
        found.sort();
        found
    }

    /// The project's folder and those above it, up to the opened one.
    pub fn folders(&self) -> impl Iterator<Item = &Path> {
        let inside = self.dir.starts_with(self.root);
        self.dir.ancestors().take_while(move |d| if inside { d.starts_with(self.root) } else { *d == self.dir })
    }
}

/// Sets `name` in `vars`, instead of what it was.
pub(super) fn set_var(vars: &mut Vars, name: &str, value: impl Into<String>) {
    vars.retain(|(k, _)| k != name);
    vars.push((name.into(), value.into()));
}

impl Environment {
    /// The folder that the variable [`Self::home`] names for `home`.
    fn folder(&self, home: &Home) -> Option<PathBuf> {
        let (_, holds) = self.home?;
        let real = std::fs::canonicalize(&home.program).ok().and_then(|p| Some(p.parent()?.parent()?.to_owned()));
        [Some(home.folder.clone()), real].into_iter().flatten().find(|f| holds.iter().any(|h| f.join(h).exists()))
    }

    /// Lays the version `home` over the variables of a program or a server.
    pub fn lay(&self, home: &Home, look: &Look, vars: &mut Vars) {
        let before = (self.adds)(home, look, vars);
        let path = path_in(vars).map(ToOwned::to_owned).or_else(|| (look.var)("PATH")).unwrap_or_default();
        let found = self.programs.first().and_then(|name| find_executable(Path::new(name), Some(&path)));
        let there = found.as_ref() == Some(&home.program) && before.as_ref().is_none_or(|b| std::env::split_paths(&path).any(|d| d == *b));
        // A folder with a `:` in its name cannot be on a PATH.
        if !there && let Ok(path) = std::env::join_paths(before.into_iter().chain([home.bin.clone()]).chain(std::env::split_paths(&path))) { set_var(vars, "PATH", path.to_string_lossy()) }
        let folder = self.folder(home);
        if let Some((name, _)) = self.home {
            match &folder {
                Some(folder) => set_var(vars, name, folder.to_string_lossy()),
                // Empty, it is as if it were not set.
                None if (look.var)(name).is_some() || vars.iter().any(|(k, _)| k == name) => set_var(vars, name, ""),
                None => {}
            }
        }
        for name in self.managed { set_var(vars, name, format!("path:{}", folder.as_deref().unwrap_or(&home.folder).display())) }
    }

    /// What is said when the version chosen at `path` cannot run, and what to do.
    pub(crate) fn gone(&self, path: &Path, root: &Path, why: String) -> String {
        format!("{}. Choose another with Run › Choose Tools for This Project…", self.missing(path, root, why))
    }

    pub(crate) fn missing(&self, path: &Path, root: &Path, why: String) -> String {
        if path.is_file() { why } else { format!("{} {} is gone", self.row, named(path, root)) }
    }
}

/// How messages call the version at `path`: by its place in the opened folder, else `26.10.0 (mise)`.
pub(crate) fn named(path: &Path, root: &Path) -> String {
    if let Ok(inside) = path.strip_prefix(root) { return inside.display().to_string() }
    match title(path) { (name, from) if from.is_empty() => name, (name, from) => format!("{name} ({from})") }
}

/// What the user chose for the server of `provider` in the workspace `root`, for Server Details.
pub(crate) fn of_server_said(settings: &Settings, provider: &str, root: &Path) -> Option<String> {
    let (environment, _) = of_server(provider)?;
    let (folder, Chosen::At(path)) = settings.environment(environment.key, root)? else { return None };
    let withheld = matches!(settings.chosen(environment, root), Ok(None));
    let more = if withheld { ". It is in the project or beside it, so the server gets it only in a folder you trust" } else { "" };
    Some(format!("{}: {}, chosen for {}{more}", environment.row, named(&path, folder), folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy()))
}

/// Lays what the user chose for the project in `look.dir` over `env`, the environment of a program of `own`'s language: every
/// language's choice, for a program may start another's; its own first. A configuration that sets its own `PATH` or `JAVA_HOME`,
/// among its variables `given`, finds those programs itself. `Err`: a chosen version is gone.
pub fn choose(env: &mut Env, own: Option<&'static Group>, settings: &Settings, given: &[(String, String)], look: &Look) -> Result<(), String> {
    let sets = |name: &str| given.iter().any(|(k, _)| k == name);
    let is_own = |g: &Group| own.is_some_and(|o| std::ptr::eq(o, g));
    let mut chosen = Vec::new();
    for group in own.into_iter().chain(GROUPS.iter().copied().filter(|g| !is_own(g))) {
        let Some(environment) = group.environment else { continue };
        let Some((_, Chosen::At(path))) = settings.environment(environment.key, look.dir) else { continue };
        let by_path = is_own(group) && environment.of_project.is_some();
        if sets("PATH") && !by_path || environment.home.is_some_and(|(name, _)| sets(name)) { continue }
        let home = environment.at(&path).map_err(|why| environment.gone(&path, look.root, why))?;
        if let Some(tool) = group.tool.as_ref().filter(|_| by_path) {
            // Instead of the environment that Lenz finds in the project.
            let shown = home.program.strip_prefix(look.root).unwrap_or(&home.program).display().to_string();
            *env = Env { vars: provider_env(settings, tool.provider), own: Some(Ok(Own { program: home.program.clone(), shown })), said: None };
        }
        chosen.push((group, environment, home, format!("{}: {}", environment.row, named(&path, look.root))));
    }
    if chosen.is_empty() { return Ok(()) }
    let found = own.filter(|o| !chosen.iter().any(|(g, ..)| std::ptr::eq(*g, *o))).and_then(|g| g.from(env));
    env.said = Some(found.into_iter().chain(chosen.iter().map(|(.., said)| said.clone())).collect::<Vec<_>>().join(", "));
    // Twice, for a folder that holds several languages' programs hides one laid before it.
    for (_, environment, home, _) in chosen.iter().rev().chain(chosen.iter().rev()) { environment.lay(home, look, &mut env.vars) }
    Ok(())
}

/// Where version managers keep versions, and what each is called; without a name, the folder says it.
const PLACES: &[(&[&str], &str)] = &[
    (&[".rbenv", "versions"], "rbenv"), (&[".pyenv", "versions"], "pyenv"), (&["versions", "node"], "nvm"), (&["node-versions"], "fnm"), (&["tools", "image", "node"], "Volta"),
    (&["candidates", "java"], "SDKMAN"), (&["toolchains"], "rustup"), (&["virtualenvs"], "Pipenv"), (&["envs"], "conda"),
    (&[".rubies"], ""), (&["rubies"], ""), (&["sdk"], ""), (&["jvm"], ""), (&[".jdks"], ""), (&["JavaVirtualMachines"], ""), (&["versions"], ""),
];

/// A version's name and where it comes from, by the path of its folder or program: `26.10.0` and `mise`. A path that says
/// neither is its own name.
pub fn title(path: &Path) -> (String, String) {
    let folder = path.parent().filter(|bin| bin.ends_with("bin")).and_then(Path::parent).unwrap_or(path);
    let known = INNER.iter().find_map(|inner| {
        let folder = if inner.is_empty() { Some(folder) } else { folder.ends_with(inner).then(|| folder.ancestors().nth(inner.split('/').count())).flatten() }?;
        let (name, parent) = (folder.file_name()?.to_str()?, folder.parent()?);
        let from = match parent.parent().filter(|p| p.ends_with("installs")) {
            Some(_) if parent.ends_with("golang") || parent.ends_with("nodejs") || parent.components().any(|c| c.as_os_str().to_string_lossy().contains("asdf")) => "asdf".into(),
            Some(_) => "mise".into(),
            None => match PLACES.iter().find(|(place, _)| parent.ends_with(place.iter().collect::<PathBuf>()))?.1 {
                "Pipenv" if name.contains("-py3.") => "Poetry".into(),
                "" => shown_path(parent),
                manager => manager.to_owned(),
            },
        };
        // `v24.2.0`, `go1.25.1`, `ruby-3.3.1`; `temurin-21.jdk`; `stable-x86_64-unknown-linux-gnu`.
        let name = ["v", "go", "ruby-"].iter().find_map(|p| name.strip_prefix(p).filter(|n| n.starts_with(|c: char| c.is_ascii_digit()))).unwrap_or(name);
        let name = name.strip_suffix(".jdk").unwrap_or(name);
        let host = format!("-{}-", std::env::consts::ARCH);
        Some((name.split_once(&host).filter(|_| from == "rustup").map_or(name, |(n, _)| n).to_owned(), from))
    });
    known.unwrap_or_else(|| (shown_path(path), String::new()))
}

/// The version manager whose stand-in `program` is: it starts the version that the project's files name, not a fixed one.
pub fn stand_in(program: &Path) -> Option<&'static str> {
    let folder = program.parent()?;
    let real = std::fs::canonicalize(program).ok()?;
    match real.file_name()?.to_str()? {
        "mise" => return Some("mise"),
        "rustup" => return Some("rustup"),
        "volta-shim" => return Some("Volta"),
        _ => {}
    }
    // rustup's may be the same file under each name.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let file = |p: &Path| std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
        if file(&folder.join("rustup")).is_some_and(|r| Some(r) == file(program)) { return Some("rustup") }
    }
    if !folder.ends_with("shims") { return None }
    let owner = folder.parent()?.file_name()?.to_str()?.trim_start_matches('.');
    Some(["mise", "asdf", "rbenv", "pyenv", "nodenv", "goenv", "jenv"].into_iter().find(|m| *m == owner).unwrap_or("a version manager"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use super::super::{go, java, javascript, python, ruby, rust};
    use crate::semantics::provider::{find_executable, path_in};
    use std::ffi::OsString;

    /// A home folder and a system of their own, with the version managers the test puts there.
    pub(crate) struct Scratch { dir: tempfile::TempDir, vars: Vec<(&'static str, String)> }

    impl Scratch {
        pub(crate) fn new() -> Self {
            let scratch = Self { dir: tempfile::tempdir().unwrap(), vars: Vec::new() };
            for folder in ["home", "sys", "shop"] { std::fs::create_dir(scratch.path(folder)).unwrap(); }
            scratch
        }
        pub(crate) fn path(&self, rel: &str) -> PathBuf { std::fs::canonicalize(self.dir.path()).unwrap().join(rel) }
        pub(crate) fn write(&self, rel: &str, text: &str) -> PathBuf {
            let path = self.path(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
        }
        pub(crate) fn programs(&self, all: &[&str]) { for rel in all { self.write(rel, ""); } }
        #[cfg(unix)]
        pub(crate) fn link(&self, rel: &str, to: &str) {
            std::fs::create_dir_all(self.path(rel).parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(to, self.path(rel)).unwrap();
        }
        pub(crate) fn set(&mut self, name: &'static str, rel: &str) { self.vars.push((name, self.path(rel).to_str().unwrap().into())); }
        pub(crate) fn look<R>(&self, dir: &str, f: impl FnOnce(&Look) -> R) -> R {
            let (root, dir, home, system) = (self.path("shop"), self.path(dir), self.path("home"), self.path("sys"));
            let var = |name: &str| self.vars.iter().find(|(n, _)| *n == name).map(|(_, v)| OsString::from(v));
            f(&Look { root: &root, dir: &dir, home: &home, system: &system, var: &var })
        }
        fn names(&self, environment: &Environment, dir: &str) -> Vec<String> {
            let here = format!("{}/", self.path("").to_str().unwrap().trim_end_matches('/'));
            self.look(dir, |look| environment.list(look)).into_iter().map(|i| format!("{} ({})", i.name, i.from).replace(&here, "")).collect()
        }
    }

    #[test]
    fn versions_are_found_where_each_manager_keeps_them() {
        let s = Scratch::new();
        s.programs(&["home/.local/share/mise/installs/go/1.27.3/bin/go", "home/.asdf/installs/golang/1.26.0/go/bin/go", "home/sdk/go1.25.1/bin/go", "sys/usr/local/go/bin/go"]);
        assert_eq!(s.names(&go::ENVIRONMENT, "shop"), ["sys/usr/local/go ()", "1.27.3 (mise)", "1.26.0 (asdf)", "1.25.1 (home/sdk)"]);

        s.programs(&["home/.local/share/mise/installs/node/26.10.0/bin/node", "home/.nvm/versions/node/v24.2.0/bin/node", "home/.local/share/fnm/node-versions/v24.1.0/installation/bin/node",
            "home/.volta/tools/image/node/22.5.1/bin/node", "home/.asdf/installs/nodejs/20.16.0/bin/node", "home/.asdf/installs/nodejs/broken/lib/node"]);
        assert_eq!(s.names(&javascript::ENVIRONMENT, "shop"), ["26.10.0 (mise)", "24.2.0 (nvm)", "24.1.0 (fnm)", "22.5.1 (Volta)", "20.16.0 (asdf)"]);

        s.programs(&["home/.local/share/mise/installs/ruby/3.4.13/bin/ruby", "home/.asdf/installs/ruby/3.4.2/bin/ruby", "home/.rbenv/versions/3.3.9/bin/ruby", "home/.rubies/ruby-3.3.1/bin/ruby", "sys/opt/rubies/jruby-9.4.8/bin/ruby"]);
        assert_eq!(s.names(&ruby::ENVIRONMENT, "shop"), ["jruby-9.4.8 (sys/opt/rubies)", "3.4.13 (mise)", "3.4.2 (asdf)", "3.3.9 (rbenv)", "3.3.1 (home/.rubies)"]);

        for java in ["home/.sdkman/candidates/java/25.0.1-tem", "home/.local/share/mise/installs/java/temurin-24.0.2+12", "home/.asdf/installs/java/zulu-21.0.4", "sys/usr/lib/jvm/java-17-openjdk", "home/.jdks/corretto-11.0.24",
            "sys/Library/Java/JavaVirtualMachines/temurin-22.jdk/Contents/Home", "home/Library/Java/JavaVirtualMachines/openjdk-23.jdk/Contents/Home"] {
            s.programs(&[&format!("{java}/bin/java"), &format!("{java}/bin/javac")]);
        }
        assert_eq!(s.names(&java::ENVIRONMENT, "shop"), ["25.0.1-tem (SDKMAN)", "temurin-24.0.2+12 (mise)", "openjdk-23 (home/Library/Java/JavaVirtualMachines)", "temurin-22 (sys/Library/Java/JavaVirtualMachines)",
            "zulu-21.0.4 (asdf)", "java-17-openjdk (sys/usr/lib/jvm)", "corretto-11.0.24 (home/.jdks)"]);

        let host = format!("{}-unknown-linux-gnu", std::env::consts::ARCH);
        s.programs(&[&format!("home/.rustup/toolchains/1.83.0-{host}/bin/cargo"), &format!("home/.rustup/toolchains/stable-{host}/bin/cargo"), "home/.rustup/toolchains/mine/bin/cargo"]);
        assert_eq!(s.names(&rust::ENVIRONMENT, "shop"), ["mine (rustup)", "stable (rustup)", "1.83.0 (rustup)"]);
    }

    #[test]
    fn versions_sort_by_number_newest_first() {
        let s = Scratch::new();
        for v in ["9.1.0", "26.9.1", "26.10.0", "26.10.0-rc1"] { s.programs(&[&format!("home/.nvm/versions/node/v{v}/bin/node")]); }
        assert_eq!(s.names(&javascript::ENVIRONMENT, "shop"), ["26.10.0 (nvm)", "26.10.0-rc1 (nvm)", "26.9.1 (nvm)", "9.1.0 (nvm)"]);
    }

    #[cfg(unix)]
    #[test]
    fn an_alias_is_no_version_of_its_own_and_a_linked_one_is() {
        let s = Scratch::new();
        s.programs(&["home/.local/share/mise/installs/node/26.10.0/bin/node", "elsewhere/node/bin/node"]);
        for alias in ["26", "latest"] { s.link(&format!("home/.local/share/mise/installs/node/{alias}"), "./26.10.0"); }
        s.link("home/.local/share/mise/installs/node/lts", "latest");
        s.link("home/.local/share/mise/installs/node/24.0.0", s.path("elsewhere/node").to_str().unwrap());
        s.link("home/.local/share/mise/installs/node/24", "./24.0.0");
        s.link("home/.nvm/versions/node/v24.0.0", s.path("elsewhere/node").to_str().unwrap());
        assert_eq!(s.names(&javascript::ENVIRONMENT, "shop"), ["26.10.0 (mise)", "24.0.0 (mise)"], "and the same folder is listed once");
    }

    #[cfg(unix)]
    #[test]
    fn python_lists_the_environments_of_this_project_only() {
        let mut s = Scratch::new();
        s.set("POETRY_CACHE_DIR", "poetry");
        let env = |rel: &str, cfg: &str| { s.programs(&[&format!("{rel}/bin/python3")]); s.write(&format!("{rel}/pyvenv.cfg"), cfg); };
        env("shop/api/.venv", "home = /usr/bin\nversion = 3.13.12\n");
        env("shop/venv", "home = /usr/bin\nversion_info = 3.14.0\n");
        env("shop/web/.venv", "version = 3.11.0\n");
        assert_eq!((python::poetry_hash(Path::new("/home/me/shop")), python::poetry_hash(Path::new("/srv/app"))), ("SmjHJqoF".to_owned(), "2uZo5AhP".to_owned()), "as Poetry has it");
        let hash = python::poetry_hash(&s.path("shop/api"));
        env(&format!("poetry/virtualenvs/api-{hash}-py3.12"), "version_info = 3.12.16.final.0\n");
        env("poetry/virtualenvs/api-AAAAAAAA-py3.12", "version = 3.12.16\n");
        env("home/.local/share/virtualenvs/shop-Xy12_abc", "version_info = 3.12.4.final.0\n");
        s.write("home/.local/share/virtualenvs/shop-Xy12_abc/.project", s.path("shop").to_str().unwrap());
        env("home/.local/share/virtualenvs/other-Xy12_abc", "version = 3.12.4\n");
        s.write("home/.local/share/virtualenvs/other-Xy12_abc/.project", "/elsewhere");
        s.programs(&["conda/envs/data/bin/python3", "conda/bin/python3"]);
        s.write("conda/envs/data/conda-meta/python-3.12.16-h5f976f7_0_cpython.json", "{}");
        s.write("conda/envs/data/conda-meta/python-dateutil-2.9.0-py312.json", "{}");
        s.write("home/.conda/environments.txt", &format!("{}\n{}\n/gone\n\n", s.path("conda").display(), s.path("conda/envs/data").display()));
        assert_eq!(s.names(&python::ENVIRONMENT, "shop/api"), [".venv (3.13.12)".to_owned(), "venv (3.14.0)".into(), format!("api-{hash}-py3.12 (Poetry · 3.12.16)"), "shop-Xy12_abc (Pipenv · 3.12.4)".into(), "conda (conda)".into(), "data (conda · 3.12.16)".into()]);
    }

    #[test]
    fn a_jdk_without_a_compiler_is_left_out() {
        let s = Scratch::new();
        s.programs(&["sys/usr/lib/jvm/java-21-jre/bin/java", "sys/usr/lib/jvm/java-17/bin/java", "sys/usr/lib/jvm/java-17/bin/javac"]);
        assert_eq!(s.names(&java::ENVIRONMENT, "shop"), ["java-17 (sys/usr/lib/jvm)"]);
    }

    #[test]
    fn folders_that_moved_by_a_variable_are_followed() {
        let mut s = Scratch::new();
        s.programs(&["home/.local/share/mise/installs/node/1.0.0/bin/node", "home/.nvm/versions/node/v2.0.0/bin/node", "home/.local/share/fnm/node-versions/v3.0.0/installation/bin/node", "home/.volta/tools/image/node/4.0.0/bin/node", "home/.asdf/installs/nodejs/5.0.0/bin/node",
            "mise/installs/node/11.0.0/bin/node", "nvm/versions/node/v12.0.0/bin/node", "fnm/node-versions/v13.0.0/installation/bin/node", "volta/tools/image/node/14.0.0/bin/node", "asdf/installs/nodejs/15.0.0/bin/node", "data/mise/installs/node/16.0.0/bin/node", "data/fnm/node-versions/v17.0.0/installation/bin/node"]);
        s.set("XDG_DATA_HOME", "data");
        let number = |s: &Scratch| s.names(&javascript::ENVIRONMENT, "shop").iter().map(|n| n.split('.').next().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(number(&s), ["17", "16", "5", "4", "2"], "fnm's and mise's follow XDG_DATA_HOME");
        for (name, folder) in [("MISE_DATA_DIR", "mise"), ("NVM_DIR", "nvm"), ("FNM_DIR", "fnm"), ("VOLTA_HOME", "volta"), ("ASDF_DATA_DIR", "asdf")] { s.set(name, folder); }
        assert_eq!(number(&s), ["15", "14", "13", "12", "11"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_typed_path_is_a_program_or_its_folder() {
        let s = Scratch::new();
        s.programs(&["n/24/bin/node", "n/24/bin/npm", "mac.jdk/Contents/Home/bin/java", "asdf/1.26/go/bin/go", "py/bin/python3.12", "usr/bin/ruby3.2", "flat/node"]);
        let at = |environment: &Environment, rel: &str| environment.at(&s.path(rel)).map(|h| (h.folder, h.program)).map_err(|e| e.replace(s.path("").to_str().unwrap(), ""));
        assert_eq!(at(&javascript::ENVIRONMENT, "n/24/bin/node"), Ok((s.path("n/24"), s.path("n/24/bin/node"))));
        assert_eq!(at(&javascript::ENVIRONMENT, "n/24"), Ok((s.path("n/24"), s.path("n/24/bin/node"))));
        assert_eq!(at(&javascript::ENVIRONMENT, "n/24/bin"), Ok((s.path("n/24"), s.path("n/24/bin/node"))));
        assert_eq!(at(&javascript::ENVIRONMENT, "flat"), Ok((s.path("flat"), s.path("flat/node"))));
        assert_eq!(at(&java::ENVIRONMENT, "mac.jdk"), Ok((s.path("mac.jdk/Contents/Home"), s.path("mac.jdk/Contents/Home/bin/java"))));
        assert_eq!(at(&go::ENVIRONMENT, "asdf/1.26"), Ok((s.path("asdf/1.26/go"), s.path("asdf/1.26/go/bin/go"))));
        assert_eq!(at(&python::ENVIRONMENT, "py/bin/python3.12"), Ok((s.path("py"), s.path("py/bin/python3.12"))), "it is started by its own path");
        assert_eq!(at(&javascript::ENVIRONMENT, "n/none").unwrap_err(), "n/none does not exist");
        assert_eq!(at(&javascript::ENVIRONMENT, "n").unwrap_err(), "There is no node in n");
        assert_eq!(at(&javascript::ENVIRONMENT, "n/24/bin/npm").unwrap_err(), "n/24/bin/npm is not node");
        assert_eq!(at(&ruby::ENVIRONMENT, "usr/bin/ruby3.2").unwrap_err(), "usr/bin/ruby3.2 is not ruby");
    }

    #[cfg(unix)]
    #[test]
    fn a_version_managers_stand_in_is_known_and_refused() {
        let s = Scratch::new();
        s.programs(&["usr/bin/mise", "usr/bin/ruby", "home/.rbenv/shims/ruby", "home/.asdf/shims/go", "x/shims/java", "home/.volta/bin/volta-shim", "home/.cargo/bin/rustup"]);
        s.link("home/.local/share/mise/shims/node", s.path("usr/bin/mise").to_str().unwrap());
        s.link("home/.volta/bin/node", "volta-shim");
        std::fs::hard_link(s.path("home/.cargo/bin/rustup"), s.path("home/.cargo/bin/cargo")).unwrap();
        s.link("cargo/bin/rustup", s.path("home/.cargo/bin/rustup").to_str().unwrap());
        s.link("cargo/bin/cargo", "rustup");
        for (program, manager) in [("home/.local/share/mise/shims/node", "mise"), ("home/.rbenv/shims/ruby", "rbenv"), ("home/.asdf/shims/go", "asdf"), ("home/.volta/bin/node", "Volta"), ("home/.cargo/bin/cargo", "rustup"), ("cargo/bin/cargo", "rustup"), ("x/shims/java", "a version manager")] {
            assert_eq!(stand_in(&s.path(program)), Some(manager), "{program}");
        }
        assert_eq!(stand_in(&s.path("usr/bin/ruby")), None);
        assert_eq!(javascript::ENVIRONMENT.at(&s.path("home/.local/share/mise/shims/node")).unwrap_err(), "This node is a stand-in of mise, which picks the version itself");
    }

    #[test]
    fn a_version_is_named_by_its_path() {
        for (path, name, from) in [("/h/.local/share/mise/installs/node/26.10.0", "26.10.0", "mise"), ("/h/.local/share/mise/installs/node/26.10.0/bin/node", "26.10.0", "mise"), ("/h/.asdf/installs/golang/1.26.0/go/bin/go", "1.26.0", "asdf"),
            ("/h/.nvm/versions/node/v24.2.0", "24.2.0", "nvm"), ("/h/.pyenv/versions/3.12.1/bin/python3.12", "3.12.1", "pyenv"), ("/usr/lib/jvm/java-21-openjdk", "java-21-openjdk", "/usr/lib/jvm"),
            ("/Library/Java/JavaVirtualMachines/temurin-21.jdk/Contents/Home/bin/java", "temurin-21", "/Library/Java/JavaVirtualMachines"), ("/usr/bin/node", "/usr/bin/node", ""), ("/usr/local/go", "/usr/local/go", ""), ("/h/envs/shop/.venv", "/h/envs/shop/.venv", "")] {
            assert_eq!(title(Path::new(path)), (name.to_owned(), from.to_owned()), "{path}");
        }
    }

    /// What the programs of `own`'s language get in `dir` of the project `shop`, with the `tools` chosen: (language, folder,
    /// version), and the configuration's own variables.
    fn choose_in(s: &Scratch, own: Option<&'static Group>, dir: &str, tools: &[(&str, &str, &str)], given: &[(&str, &str)]) -> Result<Env, String> {
        let mut settings = Settings::default();
        for (key, folder, version) in tools {
            let version = if *version == "automatic" { "automatic".to_owned() } else { s.path(version).to_str().unwrap().to_owned() };
            settings.tools[s.path(folder).to_str().unwrap()][*key]["environment"] = version.into();
        }
        let mut env = Env::default();
        let given: Vec<(String, String)> = given.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect();
        s.look(dir, |look| choose(&mut env, own, &settings, &given, look)).map(|()| env)
    }

    /// The variables of `env`, sorted, with the scratch folder left out.
    fn set(s: &Scratch, env: &Env) -> Vec<String> {
        let here = format!("{}/", s.path("").to_str().unwrap().trim_end_matches('/'));
        let mut all: Vec<String> = env.vars.iter().map(|(k, v)| format!("{k}={}", v.replace(&here, ""))).collect();
        all.sort();
        all
    }

    #[test]
    fn a_choice_comes_first_and_sets_what_its_language_needs() {
        let mut s = Scratch::new();
        s.vars.push(("PATH", "/usr/bin".into()));
        let (go, node, jdk, ruby, conda) = ("home/.local/share/mise/installs/go/1.26.0", "home/.nvm/versions/node/v24.2.0", "sys/usr/lib/jvm/java-21", "home/.rbenv/versions/3.4.1", "conda/envs/data");
        let rust = format!("home/.rustup/toolchains/1.83.0-{}-unknown-linux-gnu", std::env::consts::ARCH);
        s.programs(&[&format!("{go}/bin/go"), &format!("{go}/src/runtime/runtime.go"), &format!("{node}/bin/node"), &format!("{jdk}/bin/java"), &format!("{jdk}/lib/modules"), &format!("{ruby}/bin/ruby"), &format!("{conda}/bin/python3"),
            "shop/.venv/bin/python3", "shop/.venv/pyvenv.cfg", &format!("{rust}/bin/cargo")]);
        let one = |group: &'static Group, key: &str, version: &str| {
            let env = choose_in(&s, Some(group), "shop", &[(key, "shop", version)], &[]).unwrap();
            (set(&s, &env), env.said.clone().unwrap().replace(s.path("").to_str().unwrap(), ""))
        };
        assert_eq!(one(&go::GROUP, "go", go), (vec![format!("ASDF_GOLANG_VERSION=path:{go}"), format!("GOROOT={go}"), format!("MISE_GO_VERSION=path:{go}"), format!("PATH={go}/bin:/usr/bin")], "Go: 1.26.0 (mise)".into()));
        assert_eq!(one(&javascript::GROUP, "javascript", node), (vec![format!("ASDF_NODEJS_VERSION=path:{node}"), format!("MISE_NODE_VERSION=path:{node}"), format!("PATH={node}/bin:/usr/bin")], "Node: 24.2.0 (nvm)".into()));
        assert_eq!(one(&java::GROUP, "java", jdk), (vec![format!("ASDF_JAVA_VERSION=path:{jdk}"), format!("JAVA_HOME={jdk}"), format!("MISE_JAVA_VERSION=path:{jdk}"), format!("PATH={jdk}/bin:/usr/bin")], "JDK: java-21 (sys/usr/lib/jvm)".into()));
        assert_eq!(one(&ruby::GROUP, "ruby", ruby), (vec![format!("ASDF_RUBY_VERSION=path:{ruby}"), format!("MISE_RUBY_VERSION=path:{ruby}"), format!("PATH={ruby}/bin:/usr/bin"), "RBENV_VERSION=3.4.1".into()], "Ruby: 3.4.1 (rbenv)".into()));
        assert_eq!(one(&rust::GROUP, "rust", &rust), (vec![format!("PATH={rust}/bin:/usr/bin"), format!("RUSTUP_TOOLCHAIN={}", rust.rsplit_once('/').unwrap().1)], "Toolchain: 1.83.0 (rustup)".into()));
        assert_eq!(one(&python::GROUP, "python", conda), (vec![format!("ASDF_PYTHON_VERSION=path:{conda}"), format!("MISE_PYTHON_VERSION=path:{conda}"), format!("PATH={conda}/bin:/usr/bin")], "Python: data (conda)".into()));
        let venv = one(&python::GROUP, "python", "shop/.venv");
        assert!(venv.0.contains(&"VIRTUAL_ENV=shop/.venv".to_owned()) && venv.1 == "Python: .venv", "{venv:?}");
        let env = choose_in(&s, Some(&python::GROUP), "shop", &[("python", "shop", conda)], &[]).unwrap();
        assert_eq!(env.own.unwrap().unwrap().program, s.path(conda).join("bin/python3"), "it is started by its own path");
    }

    #[test]
    fn another_rubys_gems_are_replaced_only_when_they_are_set() {
        let mut s = Scratch::new();
        s.programs(&["r/3.4.13/bin/ruby", "r/3.4.13/lib/ruby/gems/3.4.0/x", "home/.rubies/ruby-3.3.1/bin/ruby", "home/.rubies/ruby-3.3.1/lib/ruby/gems/3.3.0/x"]);
        let gems = |s: &Scratch, version: &str, vars: &[(&str, &str)]| {
            let mut settings = Settings::default();
            settings.tools[s.path("shop").to_str().unwrap()]["ruby"]["environment"] = s.path(version).to_str().into();
            let mut env = Env { vars: vars.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect(), ..Env::default() };
            s.look("shop", |look| choose(&mut env, Some(&ruby::GROUP), &settings, &[], look)).unwrap();
            set(s, &env).into_iter().filter(|v| v.starts_with("GEM") || v.starts_with("PATH")).collect::<Vec<_>>()
        };
        s.vars.push(("PATH", "/usr/bin".into()));
        assert_eq!(gems(&s, "r/3.4.13", &[]), ["PATH=r/3.4.13/bin:/usr/bin"]);
        assert_eq!(gems(&s, "r/3.4.13", &[("GEM_HOME", "/lenz/gems"), ("GEM_PATH", "/lenz/gems")]), ["PATH=r/3.4.13/bin:/usr/bin"], "those of Lenz's own Ruby LSP go");
        s.vars.push(("GEM_HOME", "/other/gems".into()));
        assert_eq!(gems(&s, "r/3.4.13", &[]), ["GEM_HOME=r/3.4.13/lib/ruby/gems/3.4.0", "GEM_PATH=home/.local/share/gem/ruby/3.4.0:r/3.4.13/lib/ruby/gems/3.4.0", "PATH=r/3.4.13/bin:/usr/bin"], "Lenz's own cannot be taken away");
        std::fs::create_dir_all(s.path("home/.gem")).unwrap();
        assert_eq!(gems(&s, "r/3.4.13", &[])[1], "GEM_PATH=home/.gem/ruby/3.4.0:r/3.4.13/lib/ruby/gems/3.4.0");
        s.vars.pop();
        assert_eq!(gems(&s, "home/.rubies/ruby-3.3.1", &[]), ["PATH=home/.rubies/ruby-3.3.1/bin:/usr/bin"]);
        std::fs::create_dir_all(s.path("home/.gem/ruby/3.3.1")).unwrap();
        assert_eq!(gems(&s, "home/.rubies/ruby-3.3.1", &[]), ["GEM_HOME=home/.gem/ruby/3.3.1", "GEM_PATH=home/.gem/ruby/3.3.1:home/.rubies/ruby-3.3.1/lib/ruby/gems/3.3.0", "PATH=home/.gem/ruby/3.3.1/bin:home/.rubies/ruby-3.3.1/bin:/usr/bin"], "as chruby sets them");
    }

    #[test]
    fn a_run_gets_the_choices_of_every_language_its_own_first() {
        let mut s = Scratch::new();
        s.vars.push(("PATH", "/usr/bin".into()));
        s.programs(&["r/3/bin/ruby", "n/24/bin/node", "g/1/bin/go", "shared/bin/ruby", "shared/bin/node"]);
        let path = |env: Result<Env, String>| set(&s, &env.unwrap()).into_iter().find(|v| v.starts_with("PATH=")).unwrap();
        let both = [("ruby", "shop", "r/3"), ("javascript", "shop", "n/24")];
        assert_eq!(path(choose_in(&s, Some(&ruby::GROUP), "shop", &both, &[])), "PATH=r/3/bin:n/24/bin:/usr/bin");
        assert_eq!(path(choose_in(&s, Some(&javascript::GROUP), "shop", &both, &[])), "PATH=n/24/bin:r/3/bin:/usr/bin");
        assert_eq!(choose_in(&s, Some(&javascript::GROUP), "shop", &both, &[]).unwrap().said.unwrap().replace(s.path("").to_str().unwrap(), ""), "Node: n/24, Ruby: r/3");
        // A folder that holds another chosen program does not hide it.
        let mixed = [("ruby", "shop", "shared"), ("javascript", "shop", "n/24")];
        let env = choose_in(&s, Some(&ruby::GROUP), "shop", &mixed, &[]).unwrap();
        for (program, of) in [("ruby", "shared/bin/ruby"), ("node", "n/24/bin/node")] { assert_eq!(find_executable(Path::new(program), path_in(&env.vars)), Some(s.path(of)), "{:?}", env.vars); }
        // An inner project: the outer choice, its own, or none.
        let tools = [("javascript", "shop", "n/24"), ("javascript", "shop/web", "shared"), ("javascript", "shop/old", "automatic")];
        assert_eq!(path(choose_in(&s, Some(&javascript::GROUP), "shop/api", &tools, &[])), "PATH=n/24/bin:/usr/bin");
        assert_eq!(path(choose_in(&s, Some(&javascript::GROUP), "shop/web/src", &tools, &[])), "PATH=shared/bin:/usr/bin");
        assert_eq!(choose_in(&s, Some(&javascript::GROUP), "shop/old", &tools, &[]), Ok(Env::default()));
    }

    #[test]
    fn a_program_that_is_first_already_leaves_the_path_alone() {
        let mut s = Scratch::new();
        s.programs(&["sys/usr/bin/node", "sys/tools/bin/npm"]);
        s.vars.push(("PATH", format!("{}:{}", s.path("sys/tools/bin").display(), s.path("sys/usr/bin").display())));
        let env = choose_in(&s, Some(&javascript::GROUP), "shop", &[("javascript", "shop", "sys/usr/bin/node")], &[]).unwrap();
        assert!(!env.vars.iter().any(|(k, _)| k == "PATH"), "{:?}", env.vars);
    }

    #[test]
    fn a_configuration_that_sets_its_path_or_home_finds_its_programs_itself() {
        let s = Scratch::new();
        s.programs(&["g/1/bin/go", "g/1/src/runtime/x", "j/21/bin/java", "conda/envs/data/bin/python3"]);
        let tools = [("go", "shop", "g/1"), ("java", "shop", "j/21"), ("python", "shop", "conda/envs/data")];
        let given = |group: &'static Group, given: &[(&str, &str)]| choose_in(&s, Some(group), "shop", &tools, given).unwrap();
        assert_eq!(given(&go::GROUP, &[("PATH", "/own")]), Env::default(), "the chosen Go's GOROOT would not fit another Go");
        assert_eq!(given(&go::GROUP, &[("GOROOT", "/own")]).said.unwrap().split(", ").map(|p| p.split(':').next().unwrap()).collect::<Vec<_>>(), ["Python", "JDK"]);
        assert_eq!(given(&java::GROUP, &[("JAVA_HOME", "/own")]).said.unwrap().split(", ").map(|p| p.split(':').next().unwrap()).collect::<Vec<_>>(), ["Go", "Python"]);
        assert_eq!(given(&python::GROUP, &[("PATH", "/own")]).own.unwrap().unwrap().program, s.path("conda/envs/data/bin/python3"), "a Python is started by its path, as the project's own");
    }

    #[cfg(unix)]
    #[test]
    fn a_home_is_the_folder_of_the_real_program() {
        let mut s = Scratch::new();
        s.programs(&["sys/usr/lib/go/bin/go", "sys/usr/lib/go/src/runtime/x", "odd/bin/go"]);
        s.link("sys/usr/bin/go", "../lib/go/bin/go");
        let env = choose_in(&s, Some(&go::GROUP), "shop", &[("go", "shop", "sys/usr/bin/go")], &[]).unwrap();
        assert!(set(&s, &env).contains(&"GOROOT=sys/usr/lib/go".to_owned()), "{:?}", env.vars);
        // One whose folder is not to be seen: another's is taken away, as Go and Java read an empty one.
        assert!(!set(&s, &choose_in(&s, Some(&go::GROUP), "shop", &[("go", "shop", "odd")], &[]).unwrap()).iter().any(|v| v.starts_with("GOROOT")));
        s.vars.push(("GOROOT", "/another".into()));
        assert!(set(&s, &choose_in(&s, Some(&go::GROUP), "shop", &[("go", "shop", "odd")], &[]).unwrap()).contains(&"GOROOT=".to_owned()));
    }

    #[test]
    fn a_chosen_version_that_is_gone_is_named() {
        let s = Scratch::new();
        s.programs(&["n/26/bin/npm", "x/shims/node"]);
        let why = |group: &'static Group, version: &str| choose_in(&s, Some(group), "shop", &[("javascript", "shop", version)], &[]).unwrap_err().replace(s.path("").to_str().unwrap(), "");
        let again = "Choose another with Run › Choose Tools for This Project…";
        assert_eq!(why(&javascript::GROUP, "home/.local/share/mise/installs/node/26.10.0"), format!("Node 26.10.0 (mise) is gone. {again}"));
        assert_eq!(why(&ruby::GROUP, "n/26"), format!("Node n/26 is gone. {again}"), "another language's too");
        assert_eq!(why(&javascript::GROUP, "x/shims/node"), format!("This node is a stand-in of a version manager, which picks the version itself. {again}"));
    }

    #[test]
    fn without_a_choice_every_language_runs_as_before() {
        let s = Scratch::new();
        s.programs(&["shop/.venv/bin/python3", "shop/.venv/bin/python", "shop/.venv/pyvenv.cfg", "n/24/bin/node"]);
        let root = s.path("shop");
        let mut chosen: Settings = serde_json::from_value(serde_json::json!({ "providers": { "ruby-lsp": { "env": { "GEM_HOME": "/gems", "PATH": "/r/bin" } }, "gopls": { "env": { "PATH": "/g/bin" } } } })).unwrap();
        let plain = chosen.clone();
        for key in ["ruby", "go", "python", "java", "javascript", "rust"] {
            chosen.tools[root.to_str().unwrap()][key]["environment"] = "automatic".into();
            chosen.tools[s.path("other").to_str().unwrap()][key]["environment"] = "/gone".into();
        }
        for kind in crate::run_config::frameworks() {
            let env = |settings: &Settings| crate::run_config::env(kind, &Default::default(), settings, &root, &root, &[]);
            assert_eq!(env(&chosen), env(&plain), "{}", kind.id);
            // dbt is a Python program.
            let group = if crate::run_config::dbt::is(kind) { &crate::run_config::python::GROUP } else { super::super::frameworks::group_of(kind).unwrap() };
            let before = group.env(&plain, &root, &root);
            assert_eq!(env(&plain), Ok(before), "{}", kind.id);
        }
    }

    #[test]
    fn automatic_inside_a_project_with_a_choice_runs_as_without_one() {
        let s = Scratch::new();
        s.programs(&["home/envs/data/bin/python3", "shop/api/.venv/bin/python3", "shop/api/.venv/bin/python", "shop/api/.venv/pyvenv.cfg"]);
        // Pyright runs for `shop`, whose choice it gets.
        s.write("shop/api/requirements.txt", "");
        let mut settings = Settings::default();
        for (folder, chosen) in [("shop", s.path("home/envs/data").to_str().unwrap().to_owned()), ("shop/api", "automatic".to_owned())] {
            settings.tools[s.path(folder).to_str().unwrap()]["python"]["environment"] = chosen.into();
        }
        let kind = crate::run_config::frameworks().find(|k| k.id == "python").unwrap();
        let runs = |settings: &Settings| crate::run_config::env(kind, &Default::default(), settings, &s.path("shop"), &s.path("shop/api"), &[]).unwrap();
        assert!(runs(&Settings::default()).own.unwrap().unwrap().program.starts_with(s.path("shop/api/.venv")));
        assert_eq!(runs(&settings), runs(&Settings::default()));
    }

    /// `LENZ_TOOL_TESTS` names a home folder with real version managers' folders in it.
    #[test]
    fn real_managers_are_read() {
        let Some(home) = std::env::var_os("LENZ_TOOL_TESTS").map(PathBuf::from) else { return };
        let mut asked = 0;
        for environment in [&ruby::ENVIRONMENT, &go::ENVIRONMENT, &java::ENVIRONMENT, &javascript::ENVIRONMENT, &rust::ENVIRONMENT] {
            let found = environment.list(&Look { root: Path::new("/"), dir: Path::new("/"), home: &home, system: Path::new("/"), var: &|_| None });
            for i in found {
                let program = environment.at(&i.path).unwrap().program;
                let out = crate::semantics::runtime::version_args_in(&program, environment.version, &[], Some(Path::new("/"))).unwrap();
                eprintln!("{} {} ({}): {}", environment.row, i.name, i.from, out.lines().next().unwrap_or_default());
                let number: String = i.name.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                assert!(out.contains(&number), "{}: {out}", i.name);
                asked += 1;
            }
        }
        assert!(asked > 3, "{asked}");
    }

    /// `LENZ_TOOL_TESTS` as above; `LENZ_TOOL_SHIM` names mise's stand-in for a program that starts `node`, such as `bun`.
    #[test]
    fn real_programs_run_on_the_chosen_version() {
        let Some(home) = std::env::var_os("LENZ_TOOL_TESTS").map(PathBuf::from) else { return };
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap();
        std::fs::write(root.join("go.mod"), "module t\n\ngo 1.26\n").unwrap();
        std::fs::write(root.join("main.go"), "package main\n\nimport (\"fmt\"; \"runtime\")\n\nfunc main() { fmt.Println(runtime.Version()) }\n").unwrap();
        let var = |name: &str| match name {
            // Those of other versions, as a shell or a version manager leaves them.
            "GOROOT" => Some("/usr/lib/go".into()), "GEM_HOME" => Some("/usr/lib/ruby/gems/3.4.0".into()), "JAVA_HOME" => Some("/usr/lib/jvm/default".into()), "PATH" => std::env::var_os(name), _ => None,
        };
        let look = Look { root: &root, dir: &root, home: &home, system: Path::new("/"), var: &var };
        let run = |group: &'static Group, version: &str, program: &Path, args: &[&str]| {
            let environment = group.environment.unwrap();
            let found = environment.list(&look).into_iter().find(|i| i.name == version).unwrap_or_else(|| panic!("{version}"));
            let mut settings = Settings::default();
            settings.tools[root.to_str().unwrap()][environment.key]["environment"] = found.path.to_str().into();
            let mut env = Env::default();
            choose(&mut env, Some(group), &settings, &[], &look).unwrap();
            let program = if program.is_absolute() { program.to_owned() } else { find_executable(program, path_in(&env.vars)).unwrap() };
            let out = std::process::Command::new(program).args(args).current_dir(&root).env("GOROOT", "/usr/lib/go").env("GEM_HOME", "/usr/lib/ruby/gems/3.4.0").env("GOCACHE", root.join("cache")).env("GOFLAGS", "-modcacherw").envs(env.vars).output().unwrap();
            format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)).trim().to_owned()
        };
        assert_eq!(run(&go::GROUP, "1.26.0", Path::new("go"), &["run", "."]), "go1.26.0");
        let gems = run(&ruby::GROUP, "3.4.13", Path::new("ruby"), &["-e", "print RUBY_VERSION, ' ', Gem.path.join(':')"]);
        assert!(gems.starts_with("3.4.13 ") && gems.contains("3.4.13/lib/ruby/gems") && !gems.contains("/usr/lib/ruby"), "{gems}");
        assert!(run(&python::GROUP, "data", Path::new("python3"), &["--version"]).starts_with("Python 3.12."));
        assert!(run(&java::GROUP, "java-21-openjdk", Path::new("sh"), &["-c", "\"$JAVA_HOME/bin/java\" -version; java -version"]).matches("\"21.").count() == 2);
        let node = "console.log((require('child_process').execSync('node --version')+'').trim())";
        assert_eq!(run(&javascript::GROUP, "26.10.0", Path::new("node"), &["-e", node]), "v26.10.0");
        if let Some(shim) = std::env::var_os("LENZ_TOOL_SHIM") { assert_eq!(run(&javascript::GROUP, "26.10.0", Path::new(&shim), &["-e", node]), "v26.10.0"); }
    }

    /// `LENZ_TOOL_MANAGERS` names a folder with a home folder each for fnm, Volta and asdf (`fnm/home`), with Node 24.2.0 in
    /// use there and 22.11.0 beside it. Volta's and asdf's stand-ins are first on the `PATH`, as their setup puts them.
    #[test]
    fn a_choice_wins_over_the_stand_ins_of_other_managers() {
        let Some(managers) = std::env::var_os("LENZ_TOOL_MANAGERS").map(PathBuf::from) else { return };
        for (manager, stand_ins) in [("fnm", ".local/share/fnm/aliases/default/bin"), ("volta", ".volta/bin"), ("asdf", ".asdf/shims")] {
            let home = managers.join(manager).join("home");
            let d = tempfile::tempdir().unwrap();
            let root = std::fs::canonicalize(d.path()).unwrap();
            // The project asks for the other version in each manager's own way.
            std::fs::write(root.join("package.json"), r#"{"name":"t","version":"1.0.0","scripts":{"v":"node --version"},"volta":{"node":"24.2.0"}}"#).unwrap();
            std::fs::write(root.join(".tool-versions"), "nodejs 24.2.0\n").unwrap();
            let path = std::env::join_paths([home.join(stand_ins), managers.join("asdf/bin"), "/usr/bin".into(), "/bin".into()]).unwrap();
            let var = |name: &str| (name == "PATH").then(|| path.clone());
            let look = Look { root: &root, dir: &root, home: &home, system: Path::new("/"), var: &var };
            let run = |settings: &Settings, args: &[&str]| {
                let mut env = Env::default();
                choose(&mut env, Some(&javascript::GROUP), settings, &[], &look).unwrap();
                let program = find_executable(Path::new(args[0]), path_in(&env.vars).or(Some(&path))).unwrap();
                let out = std::process::Command::new(program).args(&args[1..]).current_dir(&root).env_clear().env("HOME", &home).env("PATH", &path).envs(env.vars).output().unwrap();
                format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)).trim().to_owned()
            };
            let nested = "console.log((require('child_process').execSync('node --version')+'').trim())";
            assert_eq!(run(&Settings::default(), &["node", "--version"]), "v24.2.0", "{manager}: nothing chosen");
            let listed = javascript::ENVIRONMENT.list(&look);
            let found = listed.iter().find(|i| i.name == "22.11.0").unwrap_or_else(|| panic!("{manager}: {:?}", listed.iter().map(|i| &i.name).collect::<Vec<_>>()));
            assert_eq!(found.from.to_lowercase(), manager);
            let mut settings = Settings::default();
            settings.tools[root.to_str().unwrap()]["javascript"]["environment"] = found.path.to_str().into();
            assert_eq!(run(&settings, &["node", "--version"]), "v22.11.0", "{manager}");
            assert_eq!(run(&settings, &["node", "-e", nested]), "v22.11.0", "{manager}: a program it starts");
            assert_eq!(run(&settings, &["npm", "run", "--silent", "v"]), "v22.11.0", "{manager}: a script");
        }
    }
}
