//! Java's and Kotlin's frameworks: a main class, Maven's goals, Gradle's tasks and JUnit's tests, each built and run by the
//! project's own Maven or Gradle ([`builds`]), with the user's own Java. Kotlin's part is in [`super::kotlin`].

use std::{collections::{HashMap, HashSet, VecDeque}, ffi::{OsStr, OsString}, path::{Path, PathBuf}};

use lenz_content::{highlight::{Language, TestItem, TestStyle}, open::shell_word};
use serde_json::json;

use super::{Configuration, Debugger, OpenFile, Origin, Value, Way, debuggers::plain_names, environment::Environment, frameworks::{CWD, ENV, Env, Field, Framework, Group, Icon, Input, Kind, Made, NAME, NewTests, Part, Place, Source, Tests, args}, head, kotlin::{self, KOTLIN}, quote_arg};
use crate::{semantics::provider::{Settings, find_executable, path_in}, test_scaffold::NewTest, test_report::{JavaResults, JavaTap, Tap}, test_run::{Jvm, Plan, Selector, Target}};
use builds::{Build, Tool};

pub mod builds;

pub static GROUP: Group = Group {
    // One build has files of both, and one run their tests.
    name: "Java, Kotlin",
    frameworks: &[&JAVA, &KOTLIN, &MAVEN, &GRADLE, &JUNIT],
    manifests: builds::MANIFESTS,
    file: |path| [".java", ".kt", ".kts"].iter().any(|end| path.ends_with(end)),
    test_path: test_file,
    new_test: Some(Made::File(&NewTests {
        named: |path| surefire_runs(path),
        refusal: "A Java or Kotlin test's name is …Test, …Tests, …TestCase or Test…, before .java or .kt",
        propose: new_test,
        placed: Some(placed),
    })),
    offers,
    open_file,
    test: |style, _| (style == TestStyle::Java).then_some(&JUNIT),
    runner: None,
    // Its programs run with the user's own Java, which may be older than the one its language server needs.
    tool: None,
    environment: Some(&ENVIRONMENT),
    debugger: Some(&JAVA_DEBUG),
};

pub static ENVIRONMENT: Environment = Environment {
    row: "JDK",
    key: "java",
    file: "a.java",
    programs: &["java"],
    version: &["-version"],
    home: Some(("JAVA_HOME", &["lib/modules", "jre/lib"])),
    home_first: true,
    managed: &["MISE_JAVA_VERSION", "ASDF_JAVA_VERSION"],
    of_project: None,
    installed: |look| {
        let machines = "Library/Java/JavaVirtualMachines";
        let mut found = [look.versions(look.folder("SDKMAN_DIR", ".sdkman").join("candidates/java")), look.mise("java"), look.asdf("java"), look.versions(look.system.join("usr/lib/jvm")), look.versions(look.home.join(".jdks")),
            look.versions(look.system.join(machines)), look.versions(look.home.join(machines))].concat();
        // One without a compiler runs programs and builds none.
        found.retain(|dir| ["bin/javac", "Contents/Home/bin/javac"].iter().any(|javac| dir.join(javac).is_file()));
        found
    },
    adds: |_, _, _| None,
    server: None,
};

/// Microsoft's java-debug, in Eclipse JDT LS (`semantics::java_debug`). The program connects to it.
pub static JAVA_DEBUG: Debugger = Debugger {
    adapter: debug_core::Adapter {
        id: "java",
        begin: "attach",
        // Steps go past Java's and Kotlin's own classes and what the compiler added.
        launch: |_| json!({"stepFilters": {"skipClasses": ["java.*", "javax.*", "jdk.*", "sun.*", "com.sun.*", "kotlin.*", "kotlinx.coroutines.*"], "skipSynthetics": true}}),
        // Lenz lists no running Java programs to attach to.
        attach: || json!({}),
        lingers: false,
        name: "java-debug",
        update: "install version 0.53.1 with Install Language Server…",
        threads: "it is running",
        terminal: false,
        no_errors: None, one_thread: true, exit_code: false, settle: None, exceptions: None, library: None, old_threads: false, evaluates: None, context: "repl", names: true, quiet: &[], written: None,
    },
    languages: &[Language::Java, Language::Kotlin],
    templates: &[],
    exceptions: Ok(&["uncaught"]),
    always: &[],
    scripts: false,
    any_command: false,
    names: |line| plain_names(line, "//", "\"'"),
    asked: |_| false,
    fence: "java",
    // java-debug says it.
    expression: |_, _| None,
    tidy: false,
    library,
    hint: " (`x = 1` changes a variable)",
    way: Way::LanguageServer { under },
};

/// The jar a class is in, or its module of Java's own: `spring-web-6.2.7`, `java.base`.
fn library(path: &str) -> Option<String> {
    let place = path.strip_prefix("jdt://contents/")?.split('/').next()?;
    let name = crate::semantics::lsp::decoded(place)?;
    Some(name.strip_suffix(".jar").unwrap_or(&name).to_owned())
}

/// `plan` with its Java program connecting to `port`, and waiting there until Lenz lets it run.
fn under(plan: &mut Plan, port: u16) {
    let agent = format!("-agentlib:jdwp=transport=dt_socket,server=n,suspend=y,address=127.0.0.1:{port}");
    plan.label = format!("Debug {}", plan.label);
    match plan.jvm {
        Some(Jvm::Own) => plan.args.insert(plan.own.min(plan.args.len()), agent.into()),
        // Of a build's test processes only the first is debugged: one runs them all, unless its pom.xml says otherwise.
        Some(Jvm::Maven) => plan.args.extend([format!("-Dmaven.surefire.debug={agent}"), "-DforkCount=1".into(), "-DreuseForks=true".into(), format!("-Dspring-boot.run.jvmArguments={agent}")].map(OsString::from)),
        Some(Jvm::Gradle) => plan.args.push(format!("-Dlenz.debug={port}").into()),
        None => {}
    }
}

pub(super) const VM_ARGS: Field = Field::new("vm_args", "JVM arguments", "-Xmx1g -Dkey=value", Input::Args, Part::How);

pub static JAVA: Framework = Framework {
    id: "java",
    label: "Java application",
    heading: "Application",
    icon: Icon::Terminal,
    fields: &[NAME, Field::new("main_class", "Main class", "shop.Main, or Hello.java", Input::Text, Part::What).needed("A Java application needs its main class"), args("Program arguments"), ENV, VM_ARGS, CWD],
    line: |c| format!("java{} {}", words(c.list("vm_args")), c.text("main_class").unwrap_or_default()),
    plan: application,
    tests: None,
};

pub static MAVEN: Framework = Framework {
    id: "maven",
    label: "Maven",
    heading: "Maven",
    icon: Icon::Task,
    fields: &[NAME, Field::new("goals", "Goals", "spring-boot:run", Input::Args, Part::What).needed("Maven needs its goals"), args("Maven arguments"), ENV, CWD],
    line: |c| format!("mvn{}", words(c.list("goals"))),
    plan: |c, place| {
        let goals = c.list("goals");
        // A plugin's goal would run in the modules this one needs, too.
        build(c, place, Tool::Maven, !goals.iter().any(|g| g.contains(':')), goals)
    },
    tests: None,
};

pub static GRADLE: Framework = Framework {
    id: "gradle",
    label: "Gradle",
    heading: "Gradle",
    icon: Icon::Task,
    fields: &[NAME, Field::new("tasks", "Tasks", "bootRun", Input::Args, Part::What).needed("Gradle needs its tasks"), args("Gradle arguments"), ENV, CWD],
    line: |c| format!("gradle{}", words(c.list("tasks"))),
    plan: |c, place| build(c, place, Tool::Gradle, true, c.list("tasks")),
    tests: None,
};

pub static JUNIT: Framework = Framework {
    id: "junit",
    label: "JUnit",
    heading: "JUnit",
    icon: Icon::Tests,
    fields: &[NAME, Field::new("test", "Test", "shop.CartTest#addsPrices (all tests when empty)", Input::Text, Part::What), args("Build arguments"), ENV, CWD],
    line: |c| c.text("test").unwrap_or("all tests").to_owned(),
    plan: |c, place| {
        let build = builds::of(&place.cwd, &place.root).ok_or(NO_BUILD)?;
        let mut names: Vec<String> = c.text("test").map(asked).unwrap_or_default();
        if names.is_empty() && build.tool == Tool::Maven && build.module != build.top {
            // Maven would run the tests of the modules this one needs too.
            let own: Vec<Target> = test_files(&build.module).into_iter().map(|f| Target::whole(f, &JUNIT)).collect();
            names = self::names(&own.iter().collect::<Vec<_>>(), false);
        }
        let mut words = build.start(&place.cwd, path(c, place), std::slice::from_ref(&build.module), true)?;
        words.extend(builds::tests(build.tool, &[("test".into(), names)]));
        let program = words.remove(0);
        Ok(Plan { jvm: Some(build.tool.into()), tap: Some(results(&build)), ..place.starts(c, program, words) })
    },
    tests: Some(&TESTS),
};

const NO_BUILD: &str = "Java's and Kotlin's tests run through Maven or Gradle, and there is no pom.xml or build.gradle here";

impl From<Tool> for Jvm {
    fn from(tool: Tool) -> Self { match tool { Tool::Maven => Jvm::Maven, Tool::Gradle => Jvm::Gradle } }
}

static TESTS: Tests = Tests {
    file: test_file,
    left_out: |_| false,
    // One command runs the tests of all a build's modules.
    home: |file, stop| {
        let own = file.parent().unwrap_or(file);
        builds::of(own, stop.unwrap_or(own)).map_or_else(|| stop.unwrap_or(own).to_path_buf(), |b| b.top)
    },
    select: |_, test| Some(if test.is_group() { Selector::Class(test.item.name.clone()) } else { Selector::Method(test.item.name.clone()) }),
    // A class's name begins with a capital; a class that could not start is a result too.
    named: |name| Some(if name.rsplit('.').next().is_some_and(|n| n.starts_with(char::is_uppercase)) { Selector::Class(name.to_owned()) } else { Selector::Method(name.to_owned()) }),
    plan: test_plan,
    covers: |c| {
        let path = |name: &str| format!("src/test/java/{}", name.replace('.', "/"));
        let Some(test) = c.text("test") else { return Some((".".into(), true, None)) };
        if let Some(package) = test.strip_suffix(".*") { return Some((path(package), true, None)) }
        // `shop.CartTest$Empty#costsNothing` is the file's `CartTest.Empty.costsNothing`.
        let all = asked(test);
        let first = all.first().map_or(test, String::as_str);
        let class = first.split(['#', '$']).next().unwrap_or(first);
        let own = first.get(class.rfind('.').map_or(0, |dot| dot + 1)..).unwrap_or(first);
        Some((format!("{}.java", path(class)), false, own.contains(['#', '$']).then(|| own.replace(['#', '$'], "."))))
    },
    // A test's cases (`CartTest.positive[1]`), and what is in a class.
    within: |name, of| crate::test_results::within(name, of, &['.', '[']),
    exact: true,
    report: |plan, report| {
        let Some(Tap::Java(tap)) = &mut plan.tap else { return Err("this run has no build".into()) };
        tap.file = report.file.clone();
        if let JavaResults::Gradle(events) = &mut tap.from {
            *events = report.file.with_extension("gradle");
            let mut given = OsString::from("-Dlenz.report=");
            given.push(events);
            // Before the tasks, whose options follow them.
            let at = plan.args.iter().position(|a| a == builds::PLAIN).unwrap_or(0);
            plan.args.splice(at..at, ["-I".into(), init_script(&report.cache)?, given]);
        }
        Ok(())
    },
    starts: None,
};

/// The names in a configuration's Test field. A Kotlin test's own name may hold what stands between two of them: it goes on until
/// the next full name of a class or a test, or a word that looks like a test class.
fn asked(test: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let test_class = |name: &str| name.starts_with(char::is_uppercase) && name.chars().all(|c| c.is_alphanumeric() || "_$*?".contains(c))
        && !["Test", "Tests"].contains(&name) && (name.contains("Test") || name.contains('*') || name.ends_with("IT"));
    for part in test.split_inclusive([',', ' ']) {
        let class = part.split('#').next().unwrap_or_default().trim_end_matches([',', ' ']);
        match names.last_mut() {
            _ if test_class(class) => names.push(part.to_owned()),
            Some(last) if last.contains('#') && (class.is_empty() || !part.contains(['.', '#'])) || !last.contains('#') && last.contains('$') && !class.contains('.') => last.push_str(part),
            _ => names.push(part.to_owned()),
        }
    }
    names.iter().map(|n| n.trim_matches([',', ' ']).to_owned()).filter(|n| !n.is_empty()).collect()
}

/// Where the results of `build`'s tests will be; which run's, its report says.
fn results(build: &Build) -> Tap {
    let from = match build.tool { Tool::Maven => JavaResults::Maven, Tool::Gradle => JavaResults::Gradle(PathBuf::new()) };
    Tap::Java(JavaTap { file: PathBuf::new(), from, modules: build.modules() })
}

/// The files with tests in the module at `dir`.
fn test_files(dir: &Path) -> Vec<PathBuf> {
    let mut left = builds::sources(dir);
    left.retain(|d| test_file(&d.join("T.java").to_string_lossy()));
    let mut found = Vec::new();
    while let Some(folder) = left.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) { left.push(path) } else if is_source(&path) { found.push(path) }
        }
    }
    found.sort();
    found
}

fn is_source(path: &Path) -> bool { path.extension().is_some_and(|e| e == "java" || e == "kt") }

/// The command that runs `targets` from their build's top folder `home`.
fn test_plan(targets: &[Target], home: &Path, env: &Env) -> Result<Plan, String> {
    let first = targets.first().ok_or("No tests to run")?;
    let builds: Vec<_> = targets.iter().filter_map(|t| builds::of(t.file.parent()?, home)).collect();
    let build = builds.first().ok_or(NO_BUILD)?;
    let mut modules: Vec<PathBuf> = Vec::new();
    for b in &builds { if !modules.contains(&b.module) { modules.push(b.module.clone()) } }
    let mut sets: Vec<(String, Vec<&Target>)> = Vec::new();
    for t in targets {
        // A multiplatform project's common tests run with those of its JVM.
        let set = source_set(&t.file.to_string_lossy()).map_or_else(|| "test".to_owned(), |(set, _)| if set == "commonTest" { "jvmTest" } else { set }.to_owned());
        match sets.iter_mut().find(|(s, _)| *s == set) { Some((_, of)) => of.push(t), None => sets.push((set, vec![t])) }
    }
    // The quick ones first.
    sets.sort_by_key(|(set, _)| set != "test");
    // Without a name, Maven runs the tests of the modules these need too, and Gradle's top folder those of every module.
    let all = build.tool == Tool::Gradle && modules.len() == 1 || build.modules().iter().all(|m| modules.contains(m) || !m.join("src").is_dir());
    if all && modules.len() > 1 { modules = vec![build.top.clone()] }
    let sets: Vec<_> = sets.into_iter().map(|(set, of)| (set, names(&of, all))).collect();
    let mut words = build.start(home, path_in(&env.vars), &modules, true)?;
    // One module's failures do not keep the others' tests from running.
    if modules.len() > 1 || modules.first() == Some(&build.top) && build.modules().len() > 1 {
        words.extend(match build.tool { Tool::Maven => &["-fae"][..], Tool::Gradle => &["--continue", "-Dlenz.several=1"] }.iter().map(Into::into));
    }
    words.extend(builds::tests(build.tool, &sets));
    let program = words.remove(0);
    let what = match (targets, &first.selector) {
        ([_], Some(Selector::Method(name) | Selector::Class(name))) => name.clone(),
        ([one], _) => one.file.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        _ if targets.iter().all(|t| t.selector.is_none()) => format!("{} files", targets.len()),
        _ => format!("{} tests", targets.len()),
    };
    let label = format!("{}: {what}", first.framework.label);
    Ok(Plan { cwd: home.to_path_buf(), program, args: words, env: env.vars.iter().map(|(k, v)| (k.into(), v.into())).collect(), label, from: None, tap: Some(results(build)), build: None, start: None, own: 0, jvm: Some(build.tool.into()), debugged: Vec::new(), imports: Vec::new(), under: None })
}

/// A target's name for a build tool: `shop.CartTest$Empty#costsNothing`, and a class's without its method. A Kotlin file may have
/// several.
fn target_names(target: &Target, parsed: &mut HashMap<PathBuf, Vec<TestItem>>) -> Vec<String> {
    if kotlin::is(&target.file.to_string_lossy()) { return kotlin::target_names(target, parsed.entry(target.file.clone()).or_insert_with(|| kotlin::tests(&target.file))) }
    let own = target.file.file_stem().unwrap_or_default().to_string_lossy();
    let (class, method) = match &target.selector {
        // A case (`positive[2]`) has no name there: its method runs.
        Some(Selector::Method(name)) => name.rsplit_once('.').map_or((&*own, Some(&**name)), |(class, method)| (class, Some(method))),
        Some(Selector::Class(name)) => (&**name, None),
        _ => (&*own, None),
    };
    let class = class_name(&target.file, class);
    vec![method.map_or_else(|| class.clone(), |m| format!("{class}#{}", m.split(['[', '(', '{']).next().unwrap_or(m)))]
}

/// The full name of the class that `file` calls `item` (`CartTest.Empty`): `shop.CartTest$Empty`.
pub(crate) fn class_name(file: &Path, item: &str) -> String {
    let own = item.replace('.', "$");
    match package_of(file).filter(|p| !p.is_empty()) { Some(package) => format!("{package}.{own}"), None => own }
}

/// The package that the file at this path says it is in.
fn package_of(file: &Path) -> Option<String> {
    let text = head(file, 64 << 10)?;
    if kotlin::is(&file.to_string_lossy()) { kotlin::package(&text) } else { package(&text).map(str::to_owned) }
}

/// What a build tool is told to run for `targets`: for whole files that are all the tests of a package and of those in it, the
/// package, since a long list of classes would not fit a command line. Nothing at all stands for every test, where it may.
fn names(targets: &[&Target], all: bool) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut parsed = HashMap::new();
    let mut add = |name: String| if !names.contains(&name) { names.push(name) };
    if targets.len() < 2 || targets.iter().any(|t| t.selector.is_some()) {
        targets.iter().flat_map(|t| target_names(t, &mut parsed)).for_each(add);
        return names;
    }
    let asked: HashSet<&Path> = targets.iter().map(|t| &*t.file).collect();
    // By the Java or Kotlin folder they are in: one for each module and source set.
    let mut roots: Vec<(PathBuf, Vec<&Target>)> = Vec::new();
    for t in targets {
        let root = t.file.to_str().and_then(|p| p.strip_suffix(source_set(p)?.1)).map_or_else(PathBuf::new, PathBuf::from);
        match roots.iter_mut().find(|(r, _)| *r == root) { Some((_, of)) => of.push(t), None => roots.push((root, vec![t])) }
    }
    let packages: Vec<Option<String>> = roots.iter().map(|(root, of)| whole_package(root, of, &asked)).collect();
    if all && packages.iter().all(|p| p.as_deref() == Some("")) { return names }
    for ((_, of), package) in roots.iter().zip(packages) {
        match package.filter(|p| !p.is_empty()) { Some(package) => add(format!("{package}.*")), None => of.iter().flat_map(|t| target_names(t, &mut parsed)).for_each(&mut add) }
    }
    names
}

/// The innermost package that holds `targets`, in the Java or Kotlin folder `root`, when all its files are `asked` for: `shop.deep`.
fn whole_package(root: &Path, targets: &[&Target], asked: &HashSet<&Path>) -> Option<String> {
    // Of files in no source set, the folders do not say the package.
    if root.as_os_str().is_empty() { return None }
    let mut folders = targets.iter().map(|t| t.file.parent()?.strip_prefix(root).ok());
    let mut common = folders.next()??.to_path_buf();
    for dir in folders { let dir = dir?; while !dir.starts_with(&common) { common.pop(); } }
    // The package may have files of the other language, in its own folder.
    let other = root.with_file_name(if root.ends_with("java") { "kotlin" } else { "java" }).join(&common);
    let mut left = vec![root.join(&common)];
    left.extend(other.is_dir().then_some(other));
    while let Some(folder) = left.pop() {
        for entry in std::fs::read_dir(folder).ok()?.flatten() {
            let path = entry.path();
            if entry.file_type().ok()?.is_dir() { left.push(path) }
            else if is_source(&path) && !asked.contains(&*path) { return None }
        }
    }
    let common = dotted(&common);
    if common.is_empty() || !targets.iter().any(|t| kotlin::is(&t.file.to_string_lossy())) { return Some(common) }
    let mut before = targets.iter().map(|t| { let package = package_of(&t.file)?; kotlin::left_out(&package, &dotted(t.file.parent()?.strip_prefix(root).ok()?)).map(str::to_owned) });
    let first = before.next()??;
    before.all(|b| b.as_ref() == Some(&first)).then(|| kotlin::joined(&first, &common))
}

/// The package that a folder's path stands for.
fn dotted(folder: &Path) -> String { folder.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join(".") }

pub(super) fn words(list: &[String]) -> String {
    list.iter().map(|a| format!(" {}", quote_arg(a))).collect()
}

/// What `c` runs its programs with: its own `PATH`, else the one it is given, else Lenz's.
fn path<'a>(c: &'a Configuration, place: &'a Place) -> Option<&'a OsStr> { path_in(&c.env).or_else(|| path_in(&place.env.vars)) }

/// The `java` a run of `c` starts, as Maven and Gradle choose theirs: `JAVA_HOME`'s, else the one on `PATH`.
fn java(c: &Configuration, place: &Place) -> Result<PathBuf, String> {
    let home = c.env.iter().rev().chain(place.env.vars.iter().rev()).find(|(k, _)| k == "JAVA_HOME").map(|(_, v)| v.into()).or_else(|| std::env::var_os("JAVA_HOME")).filter(|h| !h.is_empty());
    home.map(|h| Path::new(&h).join("bin/java")).filter(|j| j.is_file()).or_else(|| find_executable(Path::new("java"), path(c, place)))
        .ok_or_else(|| "java is not on PATH. Install a JDK, or set JAVA_HOME or PATH in the configuration".to_owned())
}

/// `tool` with the `goals` of `c`, in the module of its folder.
fn build(c: &Configuration, place: &Place, tool: Tool, needed: bool, goals: &[String]) -> Result<Plan, String> {
    let build = builds::with(tool, &place.cwd, &place.root).ok_or_else(|| match tool {
        Tool::Maven => format!("“{}” needs a pom.xml in its folder", c.name),
        Tool::Gradle => format!("“{}” needs a build.gradle in its folder", c.name),
    })?;
    let mut words = build.start(&place.cwd, path(c, place), std::slice::from_ref(&build.module), needed)?;
    if tool == Tool::Gradle { words.extend(["-I".into(), init_script(&place.cache)?]) }
    words.extend(goals.iter().map(OsString::from));
    let program = words.remove(0);
    Ok(Plan { jvm: Some(tool.into()), ..place.starts(c, program, words) })
}

/// Whether Maven runs a class in the file at `path` by its name.
fn surefire_runs(path: &str) -> bool {
    let Some(name) = Path::new(path).file_name().and_then(|n| { let n = n.to_str()?; n.strip_suffix(".java").or_else(|| n.strip_suffix(".kt")) }) else { return false };
    ["Test", "Tests", "TestCase"].iter().any(|end| name.ends_with(end)) || name.starts_with("Test")
}

/// The test for a Java or Kotlin file, beside it or in the module's folder for tests, for the framework that its build names.
fn new_test(source: &Source) -> Option<NewTest> {
    let kt = kotlin::is(source.rel);
    let ending = if kt { ".kt" } else { ".java" };
    let stem = source.rel.strip_suffix(ending)?;
    let (folder, name) = stem.rsplit_once('/').map_or(("", stem), |(folder, name)| (folder, name));
    // A Kotlin file may be called what no class is: `main.kt`.
    let name = name.chars().enumerate().flat_map(|(i, c)| if kt && i == 0 { c.to_uppercase().collect::<Vec<_>>() } else { vec![c] }).collect::<String>();
    if test_file(source.rel) || ["package-info", "module-info"].contains(&&*name) { return None }
    let path = match source_set(source.rel) {
        Some((set, rest)) => {
            let (module, language) = ["java/", "kotlin/"].into_iter().find_map(|l| Some((source.rel.strip_suffix(rest)?.strip_suffix(l)?.strip_suffix(&*format!("{set}/"))?, l)))?;
            // A multiplatform project's `src/commonMain`.
            let tests = set.strip_suffix("Main").filter(|_| kt).map_or_else(|| "test".to_owned(), |set| format!("{set}Test"));
            format!("{module}{tests}/{language}{}{name}Test{ending}", rest.rsplit_once('/').map_or(String::new(), |(folder, _)| format!("{folder}/")))
        }
        None if folder.is_empty() => format!("{name}Test{ending}"),
        None => format!("{folder}/{name}Test{ending}"),
    };
    let file = source.root.join(source.rel);
    let build = builds::of(file.parent()?, source.root);
    let framework = build.iter().flat_map(|b| b.module.ancestors().take_while(|d| d.starts_with(&b.top))).find_map(|dir| {
        let text = head(&builds::file(dir), 1 << 20)?.to_ascii_lowercase();
        if kt && ["kotlin(\"test", "kotlin('test", "kotlin-test", "kotlin.test"].iter().any(|word| text.contains(word)) { return Some(3) }
        // JUnit 5 has the names of both.
        [("jupiter", 0), ("usejunitplatform", 0), ("spring-boot-starter-test", 0), ("testng", 2), ("junit", 1)].into_iter().find(|(word, _)| text.contains(word)).map(|(_, f)| f)
    }).unwrap_or(0);
    let (assertions, test, public) = match framework {
        0 => ("org.junit.jupiter.api.Assertions", "org.junit.jupiter.api.Test", ""),
        1 => ("org.junit.Assert", "org.junit.Test", "public "),
        3 => ("kotlin.test", "", ""),
        _ => ("org.testng.Assert", "org.testng.annotations.Test", "public "),
    };
    if kt {
        let assertions = format!("{assertions}.*");
        let imports: Vec<&str> = [&*assertions, test].into_iter().filter(|i| !i.is_empty()).collect();
        let (text, caret) = kotlin::new_test(kotlin::package(source.text).as_deref(), &imports, &format!("{name}Test"));
        return Some(NewTest { path, caret, text });
    }
    let package = package(source.text).map_or(String::new(), |p| format!("package {p};\n\n"));
    let before = format!("{package}import static {assertions}.*;\n\nimport {test};\n\n{public}class {name}Test {{\n    @Test\n    {public}void test() {{\n        ");
    Some(NewTest { path, caret: before.len(), text: format!("{before}\n    }}\n}}\n") })
}

/// `new` with the class that its file is named for, in the package of its folder.
fn placed(new: NewTest, before: &str) -> NewTest {
    let name = Path::new(&new.path).file_stem().and_then(|n| n.to_str()).unwrap_or_default();
    let folder = |path: &str| source_set(path).map(|(_, rest)| rest.rsplit_once('/').map_or(String::new(), |(folder, _)| folder.replace('/', ".")));
    let (folder, before) = (folder(&new.path), folder(before).unwrap_or_default());
    let kt = kotlin::is(&new.path);
    let after = new.text.len() - new.caret;
    let text: String = new.text.split_inclusive('\n').map(|line| match (line.split_once("class "), &folder) {
        (Some((public, _)), _) => format!("{public}class {name} {{\n"),
        (None, Some(folder)) if kt && line.starts_with("package ") => {
            let package = line.trim_start_matches("package ").trim();
            format!("package {}\n", kotlin::joined(kotlin::left_out(package, &before).unwrap_or_default(), folder))
        }
        (None, Some(folder)) if line.starts_with("package ") && !folder.is_empty() => format!("package {folder};\n"),
        _ => line.to_owned(),
    }).collect();
    NewTest { caret: text.len() - after, text, path: new.path }
}

/// The Gradle script of Lenz's own, in the folder it keeps its files in.
fn init_script(cache: &Path) -> Result<OsString, String> {
    crate::test_report::install(cache, ("lenz.gradle", include_str!("java/lenz.gradle")), |_| false).map(Into::into).map_err(|e| e.to_string())
}

/// The main class of `c`, built first; one that is a file runs as it is.
pub(super) fn application(c: &Configuration, place: &Place) -> Result<Plan, String> {
    let main = c.text("main_class").unwrap_or_default();
    let jvm = c.list("vm_args");
    let own = |java: &Path| Some(format!("Java: {}", java.display()));
    if main.ends_with(".java") {
        if !place.file(main).is_file() { return Err(format!("“{}”: {main} does not exist", c.name)) }
        let java = java(c, place)?;
        let args = jvm.iter().map(OsString::from).chain([main.into()]).collect();
        return Ok(Plan { from: own(&java), jvm: Some(Jvm::Own), ..place.starts(c, java.into(), args) });
    }
    let build = builds::of(&place.cwd, &place.root).ok_or("There is no pom.xml or build.gradle here: name a .java file instead")?;
    let mut words = build.start(&place.cwd, path(c, place), std::slice::from_ref(&build.module), true)?;
    match build.tool {
        Tool::Maven => {
            let java = java(c, place)?;
            let args = ["-c".into(), script(&words, &build.module), java.clone().into()].into_iter().chain(jvm.iter().map(OsString::from)).chain([main.into()]).collect();
            Ok(Plan { from: own(&java), own: 3, jvm: Some(Jvm::Own), ..place.starts(c, "sh".into(), args) })
        }
        Tool::Gradle => {
            let given = |name: &str, value: &str| OsString::from(format!("-Dlenz.{name}={value}"));
            let list = |name: &str, list: &[String]| (!list.is_empty()).then(|| given(name, &serde_json::to_string(list).unwrap_or_default()));
            words.extend(["-q".into(), "-I".into(), init_script(&place.cache)?, given("main", main), given("dir", &place.cwd.to_string_lossy())]);
            words.extend(list("args", &c.args).into_iter().chain(list("jvm", jvm)));
            words.push("lenzRun".into());
            let program = words.remove(0);
            Ok(Plan { args: words, jvm: Some(Jvm::Gradle), ..place.starts(c, program, Vec::new()) })
        }
    }
}

/// What `sh` runs for a main class of Maven's: it builds the `module` with `maven`, asks it for the class path, and becomes the
/// program, whose `java` is `$0`.
fn script(maven: &[OsString], module: &Path) -> OsString {
    let maven: Vec<String> = maven.iter().map(|w| shell_word(&w.to_string_lossy())).collect();
    let classes = shell_word(&module.join("target/classes").to_string_lossy());
    format!("f=$(mktemp) || exit; trap 'rm -f \"$f\"' EXIT; trap 'exit 129' HUP INT TERM\n\
        {} -q -B compile dependency:build-classpath -DincludeScope=runtime -Dmdep.outputFile=\"$f\" || exit\n\
        cp=$(cat \"$f\"); rm -f \"$f\"; exec \"$0\" -cp {classes}:\"$cp\" \"$@\"", maven.join(" ")).into()
}

/// The source set of a file and its path in that set's Java or Kotlin folder: `src/main/java/shop/Cart.java`.
pub(super) fn source_set(path: &str) -> Option<(&str, &str)> {
    ["/java/", "/kotlin/"].iter().flat_map(|folder| path.match_indices(folder)).filter_map(|(at, folder)| {
        let (above, set) = path.get(..at)?.rsplit_once('/')?;
        (above == "src" || above.ends_with("/src")).then_some((at, (set, path.get(at + folder.len()..)?)))
    }).min_by_key(|(at, _)| *at).map(|(_, found)| found)
}

/// Whether a file, by its path, holds tests: those of a source set for them, else one with a name such classes have.
pub(super) fn test_file(path: &str) -> bool {
    let Some(stem) = path.strip_suffix(".java").or_else(|| path.strip_suffix(".kt")) else { return false };
    if let Some((set, _)) = source_set(path) { return set == "test" || set == "it" || set.ends_with("Test") }
    let name = stem.rsplit_once('/').map_or(stem, |(_, name)| name);
    ["Test", "Tests", "TestCase", "IT"].iter().any(|end| name.ends_with(end)) || name.starts_with("Test")
}

/// The package that a Java file with this text is in.
fn package(text: &str) -> Option<&str> {
    text.lines().find_map(|l| Some(l.trim_start().strip_prefix("package ")?.split_once(';')?.0.trim()))
}

/// The full name of the class that the file at `path` is named for.
fn class(path: &str, text: &str) -> String {
    let stem = path.strip_suffix(".java").unwrap_or(path);
    let name = stem.rsplit_once('/').map_or(stem, |(_, name)| name);
    package(text).map_or_else(|| name.to_owned(), |p| format!("{p}.{name}"))
}

/// Whether the text has a `main` method: Java 25 needs neither `public` nor `static`, nor arguments.
fn has_main(text: &str) -> bool {
    text.lines().map(str::trim_start).filter(|l| !l.starts_with(['/', '*'])).any(|l| {
        l.split_once("void ").and_then(|(_, name)| name.trim_start().strip_prefix("main")).is_some_and(|after| after.trim_start().starts_with('('))
    })
}

/// A class of a build runs by its name, built first; any other file runs by itself.
fn open_file(file: &OpenFile) -> Option<Result<Configuration, &'static str>> {
    /// What [`OpenFile::text`] is cut to, nearly: the method may stand after it.
    const CUT: usize = 60 << 10;
    if let Some(found) = kotlin::open_file(file) { return Some(found) }
    let stem = file.path.strip_suffix(".java")?;
    if test_file(file.path) { return Some(Err("This file holds tests: Run Tests in File runs them")) }
    if !has_main(file.text) && file.text.len() < CUT { return Some(Err("This class has no main method")) }
    // Where its package says it is, in a source folder the build names itself.
    let placed = || package(file.text).is_some_and(|p| stem.rsplit_once('/').is_some_and(|(dir, _)| { let p = p.replace('.', "/"); dir == p || dir.ends_with(&format!("/{p}")) }));
    let built = file.manifest && source_set(file.path).map_or_else(placed, |(set, _)| set == "main");
    let main = if built { class(file.path, file.text) } else { file.path.to_owned() };
    Some(Ok(Configuration::new("Java", &JAVA).with("main_class", Value::Text(main))))
}

/// What the build file in `dir` offers: a Spring Boot application of its module, and all the build's tests at its top.
fn offers(dir: &Path, root: &Path, _: &Settings) -> Vec<Configuration> {
    let Some(build) = builds::of(dir, root).filter(|b| b.module == dir) else { return Vec::new() };
    let found = |name: &str, kind| Configuration { origin: Origin::Detected, ..Configuration::new(name, kind) };
    let spring = builds::names_spring_boot(dir).then(|| spring_application(dir)).flatten().map(|(class, kind)| {
        let name = class.rsplit_once('.').map_or(&*class, |(_, name)| name);
        found(&format!("Spring Boot: {}", name.strip_suffix("Kt").filter(|_| kind == &KOTLIN).unwrap_or(name)), kind).with("main_class", Value::Text(class.clone()))
    });
    let tests = build.top == dir && build.modules().iter().any(|m| m.join("src/test").is_dir());
    spring.into_iter().chain(tests.then(|| found(JUNIT.label, &JUNIT))).collect()
}

/// The class of `module` that Spring Boot starts: the one with its annotation, in the folder nearest the top.
fn spring_application(module: &Path) -> Option<(String, Kind)> {
    let mut left = 500;
    let mut folders = VecDeque::from([module.join("src/main/java"), module.join("src/main/kotlin")]);
    while let Some(folder) = folders.pop_front() {
        let mut entries: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) { folders.push_back(path); continue }
            if !is_source(&path) { continue }
            if left == 0 { return None }
            left -= 1;
            let Some(text) = head(&path, 64 << 10) else { continue };
            if !text.lines().any(|l| l.trim_start().starts_with("@SpringBootApplication")) { continue }
            let path = path.to_str()?;
            // Kotlin's `main` stands beside the class, mostly in the same file.
            let Some(main) = (if kotlin::is(path) { kotlin::main_class(path, &text).map(|c| (c, &KOTLIN)) } else { Some((class(path, &text), &JAVA)) }) else { continue };
            return Some(main);
        }
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use super::super::{find, open_file, parse, plan};

    pub(crate) fn put(root: &Path, file: &str, text: &str) {
        let file = root.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn found(root: &Path, files: &[&str]) -> Vec<(String, Option<String>, String)> {
        find(root, files.iter().copied(), &Settings::default()).configurations.iter().map(|c| (c.name.clone(), c.cwd.clone(), c.detail())).collect()
    }

    fn strings(v: &[OsString]) -> Vec<String> { v.iter().map(|a| a.to_string_lossy().into_owned()).collect() }

    /// A program that does what `script` says.
    #[cfg(unix)]
    pub(crate) fn stand_in(path: &Path, script: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn a_java_build_offers_its_tests_once() {
        let d = tempfile::tempdir().unwrap();
        let mut files = vec!["api/pom.xml".to_owned(), "jobs/settings.gradle".to_owned(), "docs/pom.xml".to_owned()];
        files.extend((0..40).map(|i| format!("api/m{i}/pom.xml")));
        for f in &files { put(d.path(), f, "<project/>") }
        put(d.path(), "api/pom.xml", &format!("<project><modules>{}</modules></project>", (0..40).map(|i| format!("<module>m{i}</module>")).collect::<String>()));
        put(d.path(), "api/m39/src/test/java/shop/CartTest.java", "");
        put(d.path(), "jobs/settings.gradle", "include 'worker'\n");
        put(d.path(), "jobs/worker/build.gradle", "");
        put(d.path(), "jobs/worker/src/test/java/JobTest.java", "");
        files.push("jobs/worker/build.gradle".into());
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        assert_eq!(found(d.path(), &files), [("api: JUnit".into(), Some("api".into()), "all tests".into()), ("jobs: JUnit".into(), Some("jobs".into()), "all tests".into())]);
        assert_eq!(found(&d.path().join("jobs"), &["worker/build.gradle"]), [("JUnit".into(), None, "all tests".into())]);
        assert_eq!(found(&d.path().join("jobs/worker"), &[]), [("JUnit".into(), None, "all tests".into())], "a module opened alone is a build of its own");
    }

    #[test]
    fn a_spring_boot_application_is_found_by_its_class() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "pom.xml", "<project><artifactId>spring-boot-starter-web</artifactId></project>");
        put(d.path(), "src/main/java/shop/Config.java", "package shop;\n// @SpringBootApplication starts it\n/**\n * @SpringBootApplication\n */\nclass Config {}\n");
        assert_eq!(found(d.path(), &[]), []);
        put(d.path(), "src/main/java/shop/web/Web.java", "/* Ours. */\npackage shop.web;\n\nimport x;\n\n@SpringBootApplication(exclude = X.class)\npublic class Web {}\n");
        put(d.path(), "src/main/java/shop/web/inner/Other.java", "package shop.web.inner;\n@SpringBootApplication\nclass Other {}\n");
        assert_eq!(found(d.path(), &[]), [("Spring Boot: Web".into(), None, "java shop.web.Web".into())]);
        // A name in a build file, however it is written.
        for (file, text, offered) in [("build.gradle", "plugins { id 'org.springframework.boot' version '3.5.0' }", 1), ("build.gradle.kts", "plugins { alias(libs.plugins.spring.boot) }", 1), ("build.gradle", "plugins { id 'java' }", 0)] {
            for f in ["pom.xml", "build.gradle", "build.gradle.kts"] { let _ = std::fs::remove_file(d.path().join(f)); }
            put(d.path(), file, text);
            assert_eq!(found(d.path(), &[]).len(), offered, "{text}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn java_commands_are_as_written() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let bin = root.join("bin");
        for tool in ["java", "mvn", "gradle"] { stand_in(&bin.join(tool), "") }
        put(root, "m/pom.xml", "<project><modules><module>lib/app</module></modules></project>");
        put(root, "m/lib/app/pom.xml", "<project/>");
        put(root, "g/settings.gradle", "include 'app'");
        put(root, "g/app/build.gradle", "");
        put(root, "g/app/data/x", "");
        put(root, "lone/Hello.java", "");
        let at = |kind: &str, cwd: &str, fields: &str| parse(&format!("[[configuration]]\nname = \"x\"\nkind = \"{kind}\"\ncwd = \"{cwd}\"\nenv = {{ PATH = \"{}\", JAVA_HOME = \"\" }}\n{fields}", bin.display())).unwrap().configurations.remove(0);
        let cache = root.join("cache");
        // The command, with this test's folder as `R` and Lenz's script as `S`.
        let run = |c: &Configuration| {
            let p = plan(c, root, &Env::default(), &cache).unwrap();
            assert_eq!(p.cwd, c.folder(root));
            let short = |w: &str| { let w = w.replace(&*root.to_string_lossy(), "R"); if w.ends_with("/lenz.gradle") { "S".to_owned() } else { w } };
            (std::iter::once(short(&p.program.to_string_lossy())).chain(strings(&p.args).iter().map(|a| short(a))).collect::<Vec<_>>().join(" "), p.own, p.jvm)
        };
        let cached = "--console=plain -Dorg.gradle.configuration-cache=false -Dorg.gradle.unsafe.configuration-cache=false";
        let all = "args = [\"--size\", \"2 0\"]\nvm_args = [\"-Xmx1g\", \"-Da=b c\"]\nmain_class = ";
        assert_eq!(run(&at("java", "lone", &format!("{all}\"Hello.java\""))), ("R/bin/java -Xmx1g -Da=b c Hello.java --size 2 0".into(), 0, Some(Jvm::Own)));
        let script = |maven: &str, module: &str| format!("f=$(mktemp) || exit; trap 'rm -f \"$f\"' EXIT; trap 'exit 129' HUP INT TERM\n{maven} -q -B compile dependency:build-classpath -DincludeScope=runtime -Dmdep.outputFile=\"$f\" || exit\ncp=$(cat \"$f\"); rm -f \"$f\"; exec \"$0\" -cp '{module}/target/classes':\"$cp\" \"$@\"");
        assert_eq!(run(&at("java", "m/lib/app", &format!("{all}\"shop.Main\""))), (format!("sh -c {} R/bin/java -Xmx1g -Da=b c shop.Main --size 2 0", script("'R/bin/mvn' '-f' 'R/m/pom.xml' '-pl' 'lib/app' '-am'", "R/m/lib/app")), 3, Some(Jvm::Own)));
        assert_eq!(run(&at("java", "m", "main_class = \"Main\"")), (format!("sh -c {} R/bin/java Main", script("'R/bin/mvn'", "R/m")), 3, Some(Jvm::Own)));
        assert_eq!(run(&at("java", "g/app", &format!("{all}\"shop.Main\""))), (format!("R/bin/gradle {cached} -q -I S -Dlenz.main=shop.Main -Dlenz.dir=R/g/app -Dlenz.args=[\"--size\",\"2 0\"] -Dlenz.jvm=[\"-Xmx1g\",\"-Da=b c\"] lenzRun"), 0, Some(Jvm::Gradle)));
        assert_eq!(run(&at("java", "g/app/data", "main_class = \"Main\"")).0, format!("R/bin/gradle -p R/g/app {cached} -q -I S -Dlenz.main=Main -Dlenz.dir=R/g/app/data lenzRun"));
        assert_eq!(run(&at("maven", "m", "goals = [\"clean\", \"package\"]\nargs = [\"-Pdev\"]")), ("R/bin/mvn clean package -Pdev".into(), 0, Some(Jvm::Maven)));
        assert_eq!(run(&at("maven", "m/lib/app", "goals = [\"package\"]")).0, "R/bin/mvn -f R/m/pom.xml -pl lib/app -am package");
        assert_eq!(run(&at("maven", "m/lib/app", "goals = [\"spring-boot:run\"]")).0, "R/bin/mvn -f R/m/pom.xml -pl lib/app spring-boot:run");
        assert_eq!(run(&at("gradle", "g/app", "tasks = [\"bootRun\"]\nargs = [\"--info\"]")), (format!("R/bin/gradle {cached} -I S bootRun --info"), 0, Some(Jvm::Gradle)));
        assert_eq!(std::fs::read_to_string(cache.join(plan(&at("gradle", "g/app", "tasks = [\"x\"]"), root, &Env::default(), &cache).unwrap().args[4].clone())).unwrap(), include_str!("java/lenz.gradle"));
        // Under the debugger, a program connects to it by itself, whoever starts it.
        let under = |c: &Configuration| {
            let mut p = plan(c, root, &Env::default(), &cache).unwrap();
            let before = strings(&p.args);
            let Way::LanguageServer { under } = JAVA_DEBUG.way else { panic!("in the language server") };
            under(&mut p, 40001);
            let after = strings(&p.args);
            assert_eq!(p.label, format!("Debug {}", c.name));
            let at = before.iter().zip(&after).take_while(|(a, b)| a == b).count();
            let new = after.len() - before.len();
            assert_eq!(before[at..], after[at + new..]);
            (at, after[at..at + new].join(" "))
        };
        let agent = "-agentlib:jdwp=transport=dt_socket,server=n,suspend=y,address=127.0.0.1:40001";
        assert_eq!(under(&at("java", "lone", &format!("{all}\"Hello.java\""))), (0, agent.into()));
        assert_eq!(under(&at("java", "m/lib/app", &format!("{all}\"shop.Main\""))), (3, agent.into()), "after java, before its other options");
        assert_eq!(under(&at("maven", "m", "goals = [\"package\"]")).1, format!("-Dmaven.surefire.debug={agent} -DforkCount=1 -DreuseForks=true -Dspring-boot.run.jvmArguments={agent}"));
        assert_eq!(under(&at("java", "g/app", "main_class = \"Main\"")).1, "-Dlenz.debug=40001");
        assert_eq!(under(&at("gradle", "g/app", "tasks = [\"bootRun\"]")).1, "-Dlenz.debug=40001");
        // The build's own wrapper comes first, also one that may not be run by itself.
        put(root, "m/mvnw", "");
        assert_eq!(run(&at("maven", "m/lib/app", "goals = [\"x\"]")).0, "sh R/m/mvnw -f R/m/pom.xml -pl lib/app -am x");
        stand_in(&root.join("g/gradlew"), "");
        assert_eq!(run(&at("gradle", "g/app", "tasks = [\"x\"]")).0, format!("R/g/gradlew {cached} -I S x"));
        assert_eq!(at("java", "m", &format!("{all}\"shop.Main\"")).detail(), "java -Xmx1g '-Da=b c' shop.Main --size '2 0'");
        assert_eq!((at("maven", "m", "goals = [\"clean\", \"a b\"]").detail(), at("gradle", "g", "tasks = [\"bootRun\"]\nargs = [\"-i\"]").detail()), ("mvn clean 'a b'".into(), "gradle bootRun -i".into()));
        // What is missing is said.
        let refused = |c: Configuration| plan(&c, root, &Env::default(), &cache).unwrap_err();
        std::fs::remove_file(root.join("m/mvnw")).unwrap();
        std::fs::remove_file(bin.join("mvn")).unwrap();
        assert_eq!(refused(at("maven", "m", "goals = [\"x\"]")), "mvn is not on PATH. Install Maven, or add its wrapper (mvnw) to the project");
        std::fs::remove_file(bin.join("gradle")).unwrap();
        put(root, "h/build.gradle", "");
        assert_eq!(refused(at("gradle", "h", "tasks = [\"x\"]")), "gradle is not on PATH. Install Gradle, or add its wrapper (gradlew) to the project");
        assert_eq!(refused(at("gradle", "lone", "tasks = [\"x\"]")), "“x” needs a build.gradle in its folder");
        assert_eq!(refused(at("java", "lone", "main_class = \"Hello\"")), "There is no pom.xml or build.gradle here: name a .java file instead");
        assert_eq!(refused(at("java", "lone", "main_class = \"Gone.java\"")), "“x”: Gone.java does not exist");
        assert_eq!(refused(at("maven", "lone", "goals = [\"x\"]")), "“x” needs a pom.xml in its folder");
        assert_eq!(refused(at("maven", "h", "goals = [\"x\"]")), "“x” needs a pom.xml in its folder", "Gradle's file is not Maven's");
        std::fs::remove_file(bin.join("java")).unwrap();
        assert_eq!(refused(at("java", "lone", "main_class = \"Hello.java\"")), "java is not on PATH. Install a JDK, or set JAVA_HOME or PATH in the configuration");
    }

    #[cfg(unix)]
    #[test]
    fn the_maven_script_ends_as_maven_does() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("it's a $HOME \"shop\"");
        put(&root, "pom.xml", "<project/>");
        let temp = d.path().join("tmp");
        std::fs::create_dir(&temp).unwrap();
        // It writes the class path where it is told, as the plugin does.
        stand_in(&d.path().join("bin/mvn"), "for a; do case $a in -Dmdep.outputFile=*) printf '/lib/a b.jar' > \"${a#*=}\";; esac; done; exit $FAILS");
        stand_in(&d.path().join("bin/java"), "printf '%s\\n' \"$@\"; exit 7");
        let c = |fails: &str| {
            let path = format!("{}:/usr/bin:/bin", d.path().join("bin").display());
            Configuration { args: ["two words", "it's", "$HOME", "\"q\" \\"].map(str::to_owned).into(), env: [("PATH", &*path), ("JAVA_HOME", ""), ("FAILS", fails), ("TMPDIR", temp.to_str().unwrap())].map(|(k, v)| (k.to_owned(), v.to_owned())).into(), ..Configuration::new("x", &JAVA).with("main_class", Value::Text("shop.Main".into())) }
        };
        let run = |fails| {
            let p = plan(&c(fails), &root, &Env::default(), d.path()).unwrap();
            let out = std::process::Command::new(&p.program).args(&p.args).envs(p.env.clone()).current_dir(&p.cwd).output().unwrap();
            assert_eq!(std::fs::read_dir(&temp).unwrap().count(), 0, "no file is left");
            (String::from_utf8(out.stdout).unwrap(), out.status.code())
        };
        assert_eq!(run("0"), (format!("-cp\n{}/target/classes:/lib/a b.jar\nshop.Main\ntwo words\nit's\n$HOME\n\"q\" \\\n", root.display()), Some(7)));
        assert_eq!(run("3"), (String::new(), Some(3)), "a failed build runs nothing");
    }

    #[cfg(unix)]
    #[test]
    fn java_runs_with_the_users_own_java() {
        use crate::semantics::provider::{ProviderSettings, Settings};
        let d = tempfile::tempdir().unwrap();
        for java in ["jdk/bin/java", "path/java", "server/java"] { stand_in(&d.path().join(java), "") }
        put(d.path(), "Hello.java", "");
        let at = |p: &str| d.path().join(p).to_string_lossy().into_owned();
        let settings = Settings { providers: [("jdtls".to_owned(), ProviderSettings { env: [("PATH".to_owned(), at("server"))].into(), ..Default::default() })].into(), ..Default::default() };
        let run = |vars: &[(&str, &str)]| {
            let c = Configuration { env: vars.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(), ..Configuration::new("x", &JAVA).with("main_class", Value::Text("Hello.java".into())) };
            let env = super::super::env(c.kind, &find(d.path(), ["Hello.java"], &Settings::default()), &settings, d.path(), d.path(), &c.env).unwrap();
            assert_eq!(env, Env::default(), "the language server's settings are not the program's");
            let p = plan(&c, d.path(), &env, d.path()).unwrap();
            assert_eq!(p.from, Some(format!("Java: {}", p.program.to_string_lossy())));
            p.program.to_string_lossy().into_owned()
        };
        assert_eq!(run(&[("JAVA_HOME", &at("jdk")), ("PATH", &at("path"))]), at("jdk/bin/java"));
        assert_eq!(run(&[("JAVA_HOME", ""), ("PATH", &at("path"))]), at("path/java"));
        assert_eq!(run(&[("JAVA_HOME", &at("gone")), ("PATH", &at("path"))]), at("path/java"));
    }

    #[test]
    fn java_maven_and_gradle_run_on_the_chosen_jdk() {
        let d = tempfile::tempdir().unwrap();
        for program in ["jdk/bin/java", "tools/mvn"] { stand_in(&d.path().join(program), "") }
        put(d.path(), "Hello.java", "");
        put(d.path(), "pom.xml", "<project/>");
        let at = |p: &str| d.path().join(p).to_string_lossy().into_owned();
        let env = Env { vars: vec![("JAVA_HOME".into(), at("jdk")), ("PATH".into(), at("tools"))], said: Some("JDK: 21 (mise)".into()), ..Env::default() };
        let java = Configuration::new("x", &JAVA).with("main_class", Value::Text("Hello.java".into()));
        let p = plan(&java, d.path(), &env, d.path()).unwrap();
        assert_eq!((p.program.to_string_lossy().into_owned(), p.from), (at("jdk/bin/java"), Some("JDK: 21 (mise)".into())));
        let p = plan(&Configuration::new("x", &MAVEN).with("goals", Value::Text("verify".into())), d.path(), &env, d.path()).unwrap();
        assert_eq!(p.program.to_string_lossy(), at("tools/mvn"));
        assert!(p.env.contains(&("JAVA_HOME".into(), at("jdk").into())), "{:?}", p.env);
    }

    #[test]
    fn run_current_file_runs_a_java_file() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "api/app/pom.xml", "<project/>");
        let run = |file: &str, text: &str| open_file(d.path(), &d.path().join(file), text).map(|c| (c.name.clone(), c.cwd.clone(), c.text("main_class").unwrap().to_owned()));
        let class = "package shop;\n\npublic class Main {\n    public static void main(String[] args) {\n    }\n}\n";
        assert_eq!(run("api/app/src/main/java/shop/Main.java", class), Ok(("Java: api/app/src/main/java/shop/Main.java".into(), Some("api/app".into()), "shop.Main".into())));
        assert_eq!(run("api/app/code/shop/Main.java", class).unwrap().2, "shop.Main", "a source folder the build names itself");
        assert_eq!(run("api/app/src/main/java/Main.java", "void main() {\n}\n").unwrap().2, "Main");
        assert_eq!(run("api/app/tools/Seed.java", "class Seed { static void main(String... a) {} }").unwrap().2, "tools/Seed.java");
        assert_eq!(run("Hello.java", class).unwrap(), ("Java: Hello.java".into(), None, "Hello.java".into()), "in no build");
        for text in ["package shop;\nclass Cart { void mainly() {} }", "class Cart {\n    // static void main(String[] args)\n    /*\n     * void main()\n     */\n}", ""] {
            assert_eq!(run("api/app/src/main/java/shop/Cart.java", text), Err("This class has no main method"), "{text}");
        }
        for test in ["api/app/src/test/java/shop/Shop.java", "api/app/src/integrationTest/java/A.java", "CartTest.java", "TestCart.java"] {
            assert_eq!(run(test, class), Err("This file holds tests: Run Tests in File runs them"), "{test}");
        }
        assert!(run("api/app/src/main/java/shop/Testimonial.java", class).is_ok(), "the source set says what it is");
    }

    #[test]
    fn java_configurations_are_kept_as_they_are() {
        let every = "args = [\"a b\"]\nenv = { A = \"b\" }\ncwd = \"api\"\n";
        for own in ["kind = \"java\"\nmain_class = \"shop.Main\"\nvm_args = [\"-Xmx1g\"]\n", "kind = \"maven\"\ngoals = [\"clean\", \"verify\"]\n", "kind = \"gradle\"\ntasks = [\"bootRun\"]\n", "kind = \"junit\"\ntest = \"shop.CartTest#adds\"\n"] {
            let c = parse(&format!("[[configuration]]\nname = \"x\"\n{own}{every}")).unwrap().configurations;
            assert_eq!(c.len(), 1, "{own}");
            assert_eq!(parse(&c[0].entry()).unwrap().configurations, c);
        }
        for (kind, why) in [("java", "A Java application needs its main class"), ("maven", "Maven needs its goals"), ("gradle", "Gradle needs its tasks")] {
            assert_eq!(parse(&format!("[[configuration]]\nname = \"x\"\nkind = \"{kind}\"\n")).unwrap().broken[0].why, why);
        }
    }

    /// A build of each tool with a module that another needs, and what it prints; the program says what it is given.
    pub(crate) fn shop(root: &Path) {
        const MAIN: &str = "package shop;\n\npublic class Main {\n    public static void main(String[] args) {\n        System.out.println(\"total \" + new Cart().total() + \" \" + String.join(\"|\", args) + \" \" + System.getProperty(\"kind\") + \" \" + System.getenv(\"SHOP\") + \" \" + new java.io.File(\"\").getAbsoluteFile().getName());\n        if (args.length > 2) System.exit(3);\n    }\n}\n";
        for tool in ["m", "g"] {
            put(root, &format!("{tool}/core/src/main/java/shop/Cart.java"), "package shop;\n\npublic class Cart {\n    public int total() {\n        return 42;\n    }\n}\n");
            put(root, &format!("{tool}/app/src/main/java/shop/Main.java"), MAIN);
        }
        let pom = |rest: &str| format!("<project xmlns=\"http://maven.apache.org/POM/4.0.0\"><modelVersion>4.0.0</modelVersion>{rest}</project>");
        let parent = "<parent><groupId>shop</groupId><artifactId>shop</artifactId><version>1</version></parent>";
        put(root, "m/pom.xml", &pom("<groupId>shop</groupId><artifactId>shop</artifactId><version>1</version><packaging>pom</packaging><properties><maven.compiler.release>21</maven.compiler.release><project.build.sourceEncoding>UTF-8</project.build.sourceEncoding></properties><modules><module>core</module><module>app</module></modules><dependencies><dependency><groupId>org.junit.jupiter</groupId><artifactId>junit-jupiter</artifactId><version>5.11.4</version><scope>test</scope></dependency></dependencies>"));
        put(root, "m/core/pom.xml", &pom(&format!("{parent}<artifactId>core</artifactId>")));
        put(root, "m/app/pom.xml", &pom(&format!("{parent}<artifactId>app</artifactId><dependencies><dependency><groupId>shop</groupId><artifactId>core</artifactId><version>1</version></dependency></dependencies>")));
        put(root, "g/settings.gradle", "rootProject.name = 'shop'\ninclude 'core', 'app'\n");
        put(root, "g/build.gradle", "subprojects {\n    apply plugin: 'java'\n    repositories { mavenCentral() }\n    dependencies {\n        testImplementation 'org.junit.jupiter:junit-jupiter:5.11.4'\n        testRuntimeOnly 'org.junit.platform:junit-platform-launcher'\n    }\n    test { useJUnitPlatform() }\n}\n");
        put(root, "g/gradle.properties", "org.gradle.configuration-cache=true\n");
        put(root, "g/core/build.gradle", "");
        put(root, "g/app/build.gradle", "dependencies { implementation project(':core') }\n");
    }

    #[test]
    fn a_java_lines_names_are_found() {
        let names = |line: &str| (JAVA_DEBUG.names)(line).into_iter().map(|(_, n)| n.to_owned()).collect::<Vec<_>>();
        assert_eq!(names("total += price(item.name(), \"total\"); // sum"), ["total", "price", "item"]);
    }

    /// `LENZ_JAVA_TESTS=1` with `java`, `mvn` and `gradle` on `PATH`.
    #[test]
    fn the_installed_tools_build_and_run_a_program() {
        if std::env::var_os("LENZ_JAVA_TESTS").is_none() { return }
        let d = tempfile::tempdir().unwrap();
        let root = &d.path().canonicalize().unwrap();
        shop(root);
        put(root, "Hello.java", "void main(String[] args) {}\nclass Hello { public static void main(String[] args) { System.out.println(\"hello \" + args[0] + \" \" + System.getProperty(\"kind\")); } }\n".split_once('\n').unwrap().1);
        std::fs::create_dir(root.join("g/app/data")).unwrap();
        let run = |cwd: Option<&str>, main: &str, args: &[&str]| {
            let c = Configuration { args: args.iter().map(|a| (*a).to_owned()).collect(), env: vec![("SHOP".into(), "öl".into())], cwd: cwd.map(str::to_owned), ..Configuration::new("x", &JAVA).with("main_class", Value::Text(main.into())).with("vm_args", Value::List(vec!["-Dkind=a b".into()])) };
            let p = plan(&c, root, &Env::default(), &root.join("cache")).unwrap();
            let out = std::process::Command::new(&p.program).args(&p.args).envs(p.env.clone()).current_dir(&p.cwd).output().unwrap();
            (String::from_utf8_lossy(&out.stdout).trim().to_owned(), out.status.code(), String::from_utf8_lossy(&out.stderr).into_owned())
        };
        for (cwd, folder) in [("m/app", "app"), ("g/app", "app"), ("g/app/data", "data")] {
            let (out, code, err) = run(Some(cwd), "shop.Main", &["it's", "$HOME \"x\""]);
            assert_eq!((&*out, code), (&*format!("total 42 it's|$HOME \"x\" a b öl {folder}"), Some(0)), "{cwd}: {err}");
            assert_ne!(run(Some(cwd), "shop.Main", &["1", "2", "3"]).1, Some(0));
        }
        assert_eq!(run(None, "Hello.java", &["you"]).0, "hello you a b");
    }

    #[test]
    fn java_tests_are_named_as_their_tool_takes_them() {
        let d = tempfile::tempdir().unwrap();
        for tool in ["m/pom.xml", "g/build.gradle"] { put(d.path(), tool, "<project/>") }
        let wrappers = ["m/mvnw", "g/gradlew"];
        for w in wrappers { put(d.path(), w, "") }
        let file = |tool: &str| { let f = format!("{tool}/src/test/java/shop/CartTest.java"); put(d.path(), &f, "// ours\npackage shop;\n\nclass CartTest {}\n"); d.path().join(f) };
        let target = |tool: &str, selector| Target { file: file(tool), line: Some(1), framework: &JUNIT, selector, lines: Vec::new() };
        let last = |tool: &str, names: &[&str]| {
            let targets: Vec<Target> = names.iter().map(|n| target(tool, (TESTS.named)(n))).collect();
            let p = test_plan(&targets, &d.path().join(tool), &Env::default()).unwrap();
            let from = p.args.iter().position(|a| a.to_str().is_some_and(|a| a.starts_with("-Dtest=") || a == "test")).unwrap();
            strings(&p.args[from..]).into_iter().filter(|a| !["test", "--tests", "-Dsurefire.failIfNoSpecifiedTests=false", "-DfailIfNoTests=false", "-DtrimStackTrace=false"].contains(&a.as_str())).collect::<Vec<_>>()
        };
        // What Rerun Failed has: results by their names, cases too.
        let failed = ["CartTest.prices[2]", "CartTest.prices[3]", "CartTest.total", "CartTest.Empty.costsNothing", "CartTest.Broken"];
        assert_eq!(last("m", &failed), ["-Dtest=shop.CartTest#prices+total,shop.CartTest$Empty#costsNothing,shop.CartTest$Broken,shop.CartTest$Broken$*"]);
        assert_eq!(last("g", &failed), ["shop.CartTest.prices", "shop.CartTest.total", "shop.CartTest$Empty.costsNothing", "shop.CartTest$Broken", "shop.CartTest$Broken$*"]);
        assert_eq!(class_name(&file("m"), "CartTest.Empty.Deep"), "shop.CartTest$Empty$Deep");
        for (path, holds) in [("src/test/java/shop/Helper.java", true), ("core/src/intTest/java/A.java", true), ("src/it/java/A.java", true), ("src/main/java/shop/TestData.java", false), ("src/testFixtures/java/A.java", false),
            ("test/CartTests.java", true), ("CartIT.java", true), ("CartTestCase.java", true), ("shop/Cart.java", false), ("shop/Contest.java", false), ("src/test/kotlin/Cart.kt", true), ("src/test/kotlin/CartTest.groovy", false)] {
            assert_eq!(test_file(path), holds, "{path}");
        }
    }

    fn proposed(root: &Path, rel: &str, text: &str) -> Option<(String, String)> {
        let new = (GROUP.new_test?.file()?.propose)(&Source { root, rel, text, files: &[], settings: &Settings::default() })?;
        assert_eq!(&new.text[new.caret..], "\n    }\n}\n");
        Some((new.path, new.text[..new.caret].to_owned()))
    }

    #[test]
    fn create_test_makes_a_java_test_for_the_builds_junit() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, "m/pom.xml", "<project><modules><module>core</module></modules><dependency><artifactId>junit</artifactId></dependency></project>");
        put(root, "m/core/pom.xml", "<project/>");
        put(root, "g/build.gradle.kts", "dependencies { testImplementation(\"org.testng:testng:7\") }");
        put(root, "s/build.gradle", "dependencies { testImplementation 'org.springframework.boot:spring-boot-starter-test' }");
        let source = "// ours\npackage shop;\n\nclass Cart {}\n";
        let five = "import static org.junit.jupiter.api.Assertions.*;\n\nimport org.junit.jupiter.api.Test;\n\nclass CartTest {\n    @Test\n    void test() {\n        ";
        let four = "import static org.junit.Assert.*;\n\nimport org.junit.Test;\n\npublic class CartTest {\n    @Test\n    public void test() {\n        ";
        let ng = "import static org.testng.Assert.*;\n\nimport org.testng.annotations.Test;\n\npublic class CartTest {\n    @Test\n    public void test() {\n        ";
        for (rel, text, path, made) in [
            // A version that the module's parent names.
            ("m/core/src/main/java/shop/Cart.java", source, "m/core/src/test/java/shop/CartTest.java", format!("package shop;\n\n{four}")),
            ("g/src/main/java/shop/Cart.java", source, "g/src/test/java/shop/CartTest.java", format!("package shop;\n\n{ng}")),
            ("s/src/main/java/Cart.java", "class Cart {}\n", "s/src/test/java/CartTest.java", five.to_owned()),
            ("lone/Cart.java", source, "lone/CartTest.java", format!("package shop;\n\n{five}")),
        ] {
            assert_eq!(proposed(root, rel, text), Some((path.to_owned(), made)), "{rel}");
        }
        for rel in ["m/core/src/main/java/shop/package-info.java", "m/core/src/main/java/module-info.java", "m/core/src/test/java/shop/Helper.java", "x/CartTest.java", "x/cart.groovy"] { assert_eq!(proposed(root, rel, source), None, "{rel}") }
        let named = GROUP.new_test.unwrap().file().unwrap().named;
        for (path, ok) in [("a/CartTest.java", true), ("CartTests.java", true), ("CartTestCase.java", true), ("TestCart.java", true), ("CartIT.java", false), ("Cart.java", false), ("a/CartTest.kt", true), ("a/CartTest.groovy", false)] { assert_eq!(named(path), ok, "{path}") }
    }

    /// `LENZ_JAVA_TESTS=1` with `java`, `mvn` and `gradle` on `PATH`.
    #[test]
    fn a_test_made_for_a_java_file_runs() {
        if std::env::var_os("LENZ_JAVA_TESTS").is_none() { return }
        let d = tempfile::tempdir().unwrap();
        let root = &d.path().canonicalize().unwrap();
        shop(root);
        for tool in ["m", "g"] {
            let rel = format!("{tool}/core/src/main/java/shop/Cart.java");
            let text = std::fs::read_to_string(root.join(&rel)).unwrap();
            let new = (GROUP.new_test.unwrap().file().unwrap().propose)(&Source { root, rel: &rel, text: &text, files: &[], settings: &Settings::default() }).unwrap();
            put(root, &new.path, &new.text);
            let p = test_plan(&[Target::whole(root.join(&new.path), &JUNIT)], &root.join(tool), &Env::default()).unwrap();
            let out = std::process::Command::new(&p.program).args(&p.args).current_dir(&p.cwd).output().unwrap();
            assert!(out.status.success(), "{tool}: {}", String::from_utf8_lossy(&out.stdout));
        }
    }
}
