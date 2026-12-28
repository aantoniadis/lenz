//! Maven's and Gradle's builds: which one a folder belongs to, its modules, and the command lines that run its parts.

use std::{ffi::{OsStr, OsString}, path::{Path, PathBuf}};

use super::super::{head, nearest, normal};
use crate::semantics::provider::find_executable;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Maven,
    Gradle,
}

/// What every run of Gradle has: lines, as a terminal keeps them.
pub const PLAIN: &str = "--console=plain";
/// The files that make their folder a build, or a module of one: Maven's, then Gradle's.
pub const MANIFESTS: &[&str] = &["pom.xml", "build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"];
/// Where Gradle begins a build.
const SETTINGS: [&str; 2] = ["settings.gradle", "settings.gradle.kts"];
/// The largest build file read.
const MAX_FILE: u64 = 1 << 20;
/// The most modules of one build looked at.
const MODULES: usize = 500;

impl Tool {
    fn program(self) -> (&'static str, &'static str, &'static str) {
        match self { Tool::Maven => ("mvn", "Maven", "mvnw"), Tool::Gradle => ("gradle", "Gradle", "gradlew") }
    }

    fn files(self) -> &'static [&'static str] {
        let (maven, gradle) = MANIFESTS.split_first_chunk::<1>().map_or((&[][..], &[][..]), |(m, g)| (m, g));
        match self { Tool::Maven => maven, Tool::Gradle => gradle }
    }
}

/// The module a folder is in, and the folder its build begins in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    pub tool: Tool,
    pub top: PathBuf,
    pub module: PathBuf,
}

fn has(dir: &Path, files: &[&str]) -> bool { files.iter().any(|f| dir.join(f).is_file()) }

/// The build that holds `dir`, not above the opened folder `root`; `None` where no folder has a build file.
pub fn of(dir: &Path, root: &Path) -> Option<Build> {
    let module = nearest(dir, root, |d| has(d, MANIFESTS))?;
    let above = |file: &str| module.ancestors().take_while(|d| d.starts_with(root)).any(|d| has(d, &[file]));
    // With files of both, Maven's, unless the project brings Gradle alone.
    let maven = has(&module, Tool::Maven.files()) && !(has(&module, Tool::Gradle.files()) && above("gradlew") && !above("mvnw"));
    with(if maven { Tool::Maven } else { Tool::Gradle }, &module, root)
}

/// The same for the files of `tool` alone.
pub fn with(tool: Tool, dir: &Path, root: &Path) -> Option<Build> {
    let module = nearest(dir, root, |d| has(d, tool.files()))?;
    let above = module.ancestors().take_while(|d| d.starts_with(root));
    let top = match tool {
        Tool::Maven => above.skip(1).fold(module.clone(), |top, d| if listed(d).contains(&top) { d.to_path_buf() } else { top }),
        Tool::Gradle => above.into_iter().find(|d| has(d, &SETTINGS)).map_or_else(|| module.clone(), Path::to_path_buf),
    };
    Some(Build { tool, top, module })
}

impl Build {
    /// Its top folder, then its modules'.
    pub fn modules(&self) -> Vec<PathBuf> {
        let mut all = vec![self.top.clone()];
        let mut next = 0;
        while let Some(dir) = all.get(next).cloned() {
            let more = match self.tool { Tool::Maven => listed(&dir), Tool::Gradle if next == 0 => included(&dir), Tool::Gradle => break };
            for module in more { if all.len() < MODULES && !all.contains(&module) { all.push(module) } }
            next += 1;
        }
        all
    }

    /// The words that start its tool, its wrapper or the one on `path`, from the folder `cwd` for these `modules` alone; with
    /// `needed`, Maven builds the modules they need too (Gradle always does).
    pub fn start(&self, cwd: &Path, path: Option<&OsStr>, modules: &[PathBuf], needed: bool) -> Result<Vec<OsString>, String> {
        let (name, shown, wrapper) = self.tool.program();
        let own = self.top.join(wrapper);
        let mut words: Vec<OsString> = if crate::preferences::runnable(&own) { vec![own.into()] }
            // Some projects keep it without leave to run it.
            else if own.is_file() { vec!["sh".into(), own.into()] }
            else { vec![find_executable(Path::new(name), path).ok_or_else(|| format!("{name} is not on PATH. Install {shown}, or add its wrapper ({wrapper}) to the project"))?.into()] };
        match self.tool {
            Tool::Maven => {
                if cwd != self.top { words.extend(["-f".into(), self.top.join("pom.xml").into()]) }
                if !modules.contains(&self.top) {
                    let modules: Vec<_> = modules.iter().map(|m| m.strip_prefix(&self.top).unwrap_or(m).to_string_lossy()).collect();
                    words.extend(["-pl".into(), modules.join(",").into()]);
                    if needed { words.push("-am".into()) }
                }
            }
            Tool::Gradle => {
                // From the top, a task's name stands for that task of every module.
                let from = if let [one] = modules { one } else { &self.top };
                if cwd != from { words.extend(["-p".into(), from.into()]) }
                // With its configuration cache, a run would get the properties of the run before.
                words.extend([PLAIN, "-Dorg.gradle.configuration-cache=false", "-Dorg.gradle.unsafe.configuration-cache=false"].map(Into::into));
            }
        }
        Ok(words)
    }
}

/// What `tool` is told to run the tests of these source sets that have these names, all without one: a method
/// (`shop.CartTest#adds`), a class or a package with those in it (`shop.deep.*`).
pub fn tests(tool: Tool, sets: &[(String, Vec<String>)]) -> Vec<OsString> {
    match tool {
        Tool::Maven => {
            let mut words: Vec<OsString> = ["-B", "test", "-Dsurefire.failIfNoSpecifiedTests=false", "-DfailIfNoTests=false", "-DtrimStackTrace=false"].map(Into::into).into();
            // One entry for each class: Surefire runs only the last one's methods.
            let mut classes: Vec<(&str, Vec<&str>)> = Vec::new();
            let names: Vec<String> = sets.iter().flat_map(|(_, names)| names).map(|n| surefire(n)).collect();
            for name in &names {
                let (class, method) = name.split_once('#').map_or((&**name, None), |(c, m)| (c, Some(m)));
                match classes.iter_mut().find(|(c, methods)| *c == class && methods.is_empty() == method.is_none()) {
                    Some((_, methods)) => methods.extend(method.filter(|m| !methods.contains(m))),
                    None => classes.push((class, method.into_iter().collect())),
                }
            }
            let chosen: Vec<String> = classes.iter().map(|(class, methods)| match (class.strip_suffix(".*"), methods.is_empty()) {
                (Some(package), _) => format!("{package}.**"),
                // Older versions leave out the classes inside.
                (None, true) => format!("{class},{class}$*"),
                (None, false) => format!("{class}#{}", methods.join("+")),
            }).collect();
            if !chosen.is_empty() { words.push(format!("-Dtest={}", chosen.join(",")).into()) }
            words
        }
        // The task of a source set has its name (`src/integrationTest`).
        Tool::Gradle => sets.iter().flat_map(|(set, names)| {
            std::iter::once(set.into()).chain(names.iter().flat_map(|name| {
                // A class's name does not stand for JUnit 4's classes inside it.
                let inside = (!name.contains('#') && !name.ends_with(".*")).then(|| format!("{name}$*"));
                [Some(name.replacen('#', ".", 1)), inside].into_iter().flatten().flat_map(|name| ["--tests".into(), name.into()])
            }))
        }).collect(),
    }
}

/// `name` as Surefire reads it, where one of Kotlin's holds what stands for something else there: `?` is any character.
fn surefire(name: &str) -> String {
    let (class, method) = name.split_once('#').map_or((name, None), |(c, m)| (c, Some(m)));
    let plain = |part: &str| if !part.contains([' ', ',', '(', ')', '{', '}', '%', '!', '#', '+']) { part.to_owned() } else {
        part.chars().map(|c| if c.is_alphanumeric() || " _$.*?".contains(c) { c } else { '?' }).collect()
    };
    method.map_or_else(|| plain(class), |m| format!("{}#{}", plain(class), plain(m)))
}

/// The file that describes the build in `dir`.
pub fn file(dir: &Path) -> PathBuf {
    MANIFESTS.iter().map(|f| dir.join(f)).find(|f| f.is_file()).unwrap_or_else(|| dir.to_path_buf())
}

/// The folders of Java and Kotlin sources in `module`: the one for tests that its `pom.xml` names, and each `src/…/java` and
/// `src/…/kotlin`, those of `src/test` first.
pub fn sources(module: &Path) -> Vec<PathBuf> {
    let named = head(&module.join("pom.xml"), MAX_FILE).and_then(|text| {
        let pom = roxmltree::Document::parse(&text).ok()?;
        pom.descendants().find(|n| n.has_tag_name("testSourceDirectory") || n.tag_name().name() == "testSourceDirectory").and_then(|n| Some(module.join(n.text()?.trim())))
    });
    let mut sets: Vec<PathBuf> = std::fs::read_dir(module.join("src")).into_iter().flatten().flatten().flat_map(|e| ["java", "kotlin"].map(|l| e.path().join(l))).filter(|d| d.is_dir()).collect();
    sets.sort_by_key(|d| (!["test/java", "test/kotlin"].iter().any(|t| d.ends_with(t)), d.clone()));
    named.into_iter().chain(sets).collect()
}

/// The folders of the modules that the `pom.xml` in `dir` lists, those of its profiles too.
fn listed(dir: &Path) -> Vec<PathBuf> {
    let Some(text) = head(&dir.join("pom.xml"), MAX_FILE) else { return Vec::new() };
    let Ok(pom) = roxmltree::Document::parse(&text) else { return Vec::new() };
    // `subproject` is Maven 4's word.
    pom.descendants().filter(|n| ["module", "subproject"].contains(&n.tag_name().name())).filter_map(|n| {
        let path = normal(&dir.join(n.text()?.trim()));
        Some(if path.extension().is_some_and(|e| e == "xml") { path.parent()?.to_path_buf() } else { path })
    }).collect()
}

/// The folders of the projects that the settings in `dir` include: `include 'app', ':lib:core'`.
fn included(dir: &Path) -> Vec<PathBuf> {
    let Some(text) = SETTINGS.iter().find_map(|f| head(&dir.join(f), MAX_FILE)) else { return Vec::new() };
    let mut parts = text.split("include");
    let mut before = parts.next().unwrap_or_default();
    let mut found = Vec::new();
    for part in parts {
        let begins = before.rsplit('\n').next().is_some_and(|line| line.trim().is_empty());
        before = part;
        if !begins { continue }
        let mut rest = part;
        loop {
            rest = rest.trim_start_matches(|c: char| c.is_whitespace() || "(,[".contains(c));
            let quote = if rest.starts_with('"') { '"' } else { '\'' };
            let Some((path, after)) = rest.strip_prefix(quote).and_then(|r| r.split_once(quote)) else { break };
            found.push(dir.join(path.trim_start_matches(':').replace(':', "/")));
            rest = after;
        }
    }
    found
}

/// Whether the build file in `module` names Spring Boot: a dependency, a plugin, or a name of a version catalogue.
pub fn names_spring_boot(module: &Path) -> bool {
    let named = |text: String| ["spring-boot", "springframework.boot", "spring.boot"].iter().any(|n| text.contains(n));
    MANIFESTS.iter().any(|f| head(&module.join(f), MAX_FILE).is_some_and(named))
}

#[cfg(test)]
mod tests {
    #[test]
    fn surefire_gets_a_name_without_its_own_signs() {
        for (name, is) in [("shop.CartTest#adds", "shop.CartTest#adds"), ("CartTest#1+1", "CartTest#1?1"), ("CartTest#a, (b)", "CartTest#a? ?b?")] { assert_eq!(super::surefire(name), is) }
    }

    use super::*;
    use super::super::tests::put;

    #[test]
    fn a_folder_belongs_to_its_build() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, "pom.xml", "<project><artifactId>none of them</artifactId></project>");
        put(root, "shop/pom.xml", "<project xmlns=\"http://maven.apache.org/POM/4.0.0\"><modules><module>services</module><module> app/pom.xml </module></modules>\
            <profiles><profile><modules><module>extra</module></modules></profile></profiles></project>");
        put(root, "shop/services/pom.xml", "<project><modules><module>deep/core</module></modules></project>");
        for module in ["services/deep/core", "app", "extra", "other"] { put(root, &format!("shop/{module}/pom.xml"), "<project/>") }
        put(root, "jobs/settings.gradle.kts", "rootProject.name = \"jobs\"\n// include(\"gone\")\ninclude(\":a\", \"lib:b\")\nincludeBuild(\"tools\")\n  include(\n    \"c\",\n  )\n");
        for module in ["a", "lib/b", "c"] { put(root, &format!("jobs/{module}/build.gradle.kts"), "") }
        put(root, "alone/build.gradle", "");
        let of = |dir: &str| of(&root.join(dir), root).map(|b| {
            let rel = |p: &Path| p.strip_prefix(root).unwrap().to_string_lossy().into_owned();
            (b.tool, rel(&b.top), rel(&b.module), b.modules().iter().map(|m| rel(m)).collect::<Vec<_>>())
        });
        let shop = ["shop", "shop/services", "shop/app", "shop/extra", "shop/services/deep/core"].map(str::to_owned).to_vec();
        for (dir, module) in [("shop", "shop"), ("shop/services/deep/core/src/main", "shop/services/deep/core"), ("shop/app", "shop/app"), ("shop/extra", "shop/extra")] {
            assert_eq!(of(dir), Some((Tool::Maven, "shop".into(), module.into(), shop.clone())), "{dir}");
        }
        assert_eq!(of("shop/other"), Some((Tool::Maven, "shop/other".into(), "shop/other".into(), vec!["shop/other".into()])), "its parent does not list it");
        let jobs = ["jobs", "jobs/a", "jobs/lib/b", "jobs/c"].map(str::to_owned).to_vec();
        for (dir, module) in [("jobs", "jobs"), ("jobs/lib/b/src", "jobs/lib/b"), ("jobs/a", "jobs/a")] {
            assert_eq!(of(dir), Some((Tool::Gradle, "jobs".into(), module.into(), jobs.clone())), "{dir}");
        }
        assert_eq!(of("alone").map(|b| (b.0, b.1)), Some((Tool::Gradle, "alone".into())));
        std::fs::remove_file(root.join("pom.xml")).unwrap();
        assert_eq!(of("docs"), None);
        assert_eq!(super::of(&root.join("shop/app"), &root.join("shop/app")).unwrap().top, root.join("shop/app"), "nothing above the opened folder is read");
        // Files of both: Maven's, unless the project brings Gradle alone.
        put(root, "alone/pom.xml", "<project/>");
        assert_eq!(of("alone").unwrap().0, Tool::Maven);
        put(root, "alone/gradlew", "");
        assert_eq!(of("alone").unwrap().0, Tool::Gradle);
        put(root, "alone/mvnw", "");
        assert_eq!(of("alone").unwrap().0, Tool::Maven);
    }

    #[test]
    fn modules_that_list_each_other_end() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "pom.xml", "<project><modules><module>a</module><module>.</module></modules></project>");
        put(d.path(), "a/pom.xml", "<project><modules><module>..</module></modules></project>");
        assert_eq!(of(d.path(), d.path()).unwrap().modules().len(), 2);
        put(d.path(), "a/pom.xml", "<project><modules>");
        assert_eq!(of(&d.path().join("a"), d.path()).unwrap().top, d.path(), "a file that cannot be read lists none");
    }
}
