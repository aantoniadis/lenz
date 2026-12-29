//! Tools installed with an existing Ruby or Go toolchain, and those that Lenz downloads.
use super::*;
use super::recipes::{Download, Form};
use crate::run_config::environment::{Takes, of_server};
use crate::semantics::provider::Launch;

/// Whether an Eclipse JDT LS is where the settings and `PATH` say.
pub(super) fn jdtls(settings: &Settings) -> bool {
    let Some(provider) = crate::semantics::provider::PROVIDERS.iter().find(|p| p.id == "jdtls") else { return false };
    let launch = settings.launch(provider);
    find_executable(&launch.executable, launch.path().or(std::env::var_os("PATH").as_deref())).is_some()
}

/// The `java` that Eclipse JDT LS runs on: the one that its settings name, else `JAVA_HOME`'s, else the one on `PATH`.
pub(crate) fn java(launch: &Launch) -> Option<PathBuf> {
    if let Some(own) = crate::semantics::java::configured(&launch.args) { return Some(own).filter(|java| java.is_file()); }
    let home = launch.env.iter().rev().find(|(name, _)| name == "JAVA_HOME").map(|(_, home)| home.into()).or_else(|| std::env::var_os("JAVA_HOME")).filter(|home| !home.is_empty());
    home.map(|home| Path::new(&home).join("bin").join(format!("java{}", std::env::consts::EXE_SUFFIX))).filter(|java| java.is_file())
        .or_else(|| find_executable(Path::new("java"), launch.path().or(std::env::var_os("PATH").as_deref())))
}

fn download(tool: &'static str, provider: &'static Provider, recipe: &'static Recipe, download: &Download, settings: &Settings, home: &Path) -> Preview {
    let Some(release) = recipe.release() else {
        return Preview { name: tool, command: provider.setup.into(), disabled: Some(format!("There is no {tool} {} for this computer's system and processor.", download.version)), needs: None, plan: None };
    };
    let debugger = settings_of(tool).1;
    let launch = settings.launch(provider);
    let inherited = std::env::var_os("PATH");
    let directory = home.join(tool);
    let (destination, executable) = match download.form {
        Form::File => (directory.clone(), directory.join(file_name(release))),
        Form::Gzip { program } | Form::Tar { program } => (directory.join(download.version), directory.join(download.version).join(program)),
    };
    let curl = find_executable(Path::new("curl"), launch.path().or(inherited.as_deref()));
    // Another version that Lenz downloaded is Lenz's to replace, and so is one that is gone.
    let set = settings.providers.get(provider.id).and_then(|p| if debugger { p.debugger.as_ref() } else { p.executable.as_ref().filter(|p| *p != Path::new(provider.executable)) });
    let custom = set.is_some_and(|p| !p.starts_with(&directory));
    let disabled = match (debugger, provider.id) {
        (true, id) if !cfg!(unix) => Some(format!("Managed installation currently requires Unix. Download the file yourself and name it as `debugger` for {id} in providers.json.")),
        (false, _) if !cfg!(unix) => Some("Managed installation currently requires Unix. Follow Server Details setup instructions.".into()),
        (true, id) if custom => Some(format!("A debugger of your own is configured. Remove `debugger` for {id} from providers.json before using managed installation.")),
        (false, _) if custom => Some("A custom executable is configured. Repair it or remove its override in providers.json before using managed installation.".into()),
        _ if curl.is_none() => Some("Install curl first, then reopen this dialog.".into()),
        _ => None,
    };
    let args: Vec<String> = ["--fail", "--silent", "--show-error", "--location", "--proto", "=https", "--max-filesize"].map(str::to_owned).into_iter()
        .chain([release.bytes.to_string(), "--output".into(), part(&directory, release).display().to_string(), release.url.into()]).collect();
    let command = std::iter::once(curl.as_ref().map_or_else(|| "curl".into(), |p| quote(&p.display().to_string()))).chain(args.iter().map(|a| quote(a))).collect::<Vec<_>>().join(" ");
    let command = format!("{command}\nDestination: {}\nSHA-256: {}\n\nNo sudo or project manifest changes.", destination.display(), release.sha256);
    let runtime = if tool == "jdtls" { java(&launch) } else { None }.unwrap_or_default();
    let needs = curl.is_none().then_some("curl");
    let plan = curl.map(|curl| Plan { tool, provider: provider.id, debugger, runtime, manager: curl, args, env: launch.env, directory, executable, recipe, release: Some(release) });
    Preview { name: tool, command, disabled, needs, plan }
}

fn file_name(release: &Release) -> &'static str { release.url.rsplit('/').next().unwrap_or(release.url) }

/// Where a download is until it is checked.
fn part(directory: &Path, release: &Release) -> PathBuf { directory.join(file_name(release)).with_extension("part") }

/// The SHA-256 that a download must have. The stand-in for curl of a test has that of its file beside it.
fn expected(_plan: &Plan, release: &Release) -> String {
    #[cfg(test)]
    if let Ok(own) = std::fs::read_to_string(_plan.manager.with_extension("sha256")) { return own; }
    release.sha256.to_owned()
}

fn fetch(download: &Download, plan: &Plan, cancel: &AtomicBool, progress: &mut Progress) -> Result<(), String> {
    let release = plan.release.ok_or("There is no download for this computer")?;
    let part = part(&plan.directory, release);
    let Progress { text, bytes } = progress;
    text("Downloading…\n");
    let mut told = Instant::now();
    let come = process_watched(&plan.manager, &plan.args, &plan.env, &plan.directory, cancel, Duration::from_secs(15 * 60), *text, &mut || {
        if told.elapsed() < Duration::from_millis(250) { return; }
        told = Instant::now();
        if let Ok(file) = std::fs::metadata(&part) { bytes(file.len()); }
    });
    let kept = come.and_then(|()| {
        text("Checking the file…\n");
        let why = |e| format!("Cannot read the download: {e}");
        if std::fs::metadata(&part).map_err(why)?.len() > release.bytes { return Err("What came is not the file Lenz expects (it is longer)".into()); }
        let packed = std::fs::read(&part).map_err(why)?;
        if crate::index_cache::digest(&packed) != expected(plan, release) { return Err("What came is not the file Lenz expects (its SHA-256 differs)".into()); }
        if download.form == Form::File { return std::fs::rename(&part, &plan.executable).map_err(|e| format!("Cannot keep the download: {e}")); }
        text("Unpacking it…\n");
        unpack(packed, &plan.directory.join(download.version), &download.form, download.runs, cancel)
    });
    // Unpacked or not, it is of no more use.
    if kept.is_err() || download.form != Form::File { let _ = std::fs::remove_file(&part); }
    kept
}

/// Unpacks `bytes` as `folder`, whole or not at all: the program that `form` names must be in it, and what `folder` held
/// before goes only when the new one is complete. Only that program can be executed, and only when it `runs`.
fn unpack(bytes: Vec<u8>, folder: &Path, form: &Form, runs: bool, cancel: &AtomicBool) -> Result<(), String> {
    use lenz_archive::{Compression, Index, Kind, Limits, MemberKind};
    let (new, old) = (folder.with_extension("new"), folder.with_extension("old"));
    let gone = |folder: &Path| match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Cannot remove {}: {e}", folder.display())),
        _ => Ok(()),
    };
    let cancelled = || cancel.load(Ordering::Relaxed);
    let limits = Limits { max_archive: bytes.len() as u64, max_unpacked: 256 << 20, max_member: 128 << 20, max_members: 10_000 };
    let why = |e: &dyn std::fmt::Display| format!("Cannot unpack the download: {e}");
    let tar = |bytes: Vec<u8>| -> Result<(), String> {
        let index = Index::open(Kind::Tar(Compression::Gzip), bytes.into(), limits, &cancelled).map_err(|e| why(&e))?;
        for member in index.members().iter().filter(|m| m.kind != MemberKind::Metadata) {
            let path = member.path.as_ref().map(Path::new).filter(|p| p.components().all(|c| matches!(c, std::path::Component::Normal(_))));
            let Some(path) = path.filter(|_| matches!(member.kind, MemberKind::File | MemberKind::Directory)) else {
                return Err(format!("The download holds something other than plain files: {}", String::from_utf8_lossy(&member.stored_path)));
            };
            let path = new.join(path);
            let above = if member.kind == MemberKind::Directory { Some(path.as_path()) } else { path.parent() };
            if let Some(above) = above { std::fs::create_dir_all(above).map_err(|e| why(&e))?; }
            if member.kind == MemberKind::File { std::fs::write(&path, index.read_member(member.id, &cancelled).map_err(|e| why(&e))?).map_err(|e| why(&e))?; }
        }
        Ok(())
    };
    let write = || -> Result<(), String> {
        let program = match form {
            Form::File => return Err("The download is not packed".into()),
            Form::Tar { program } => { tar(bytes)?; program }
            Form::Gzip { program } => {
                let file = lenz_archive::gunzip(&bytes, limits, &cancelled).map_err(|e| why(&e))?;
                std::fs::create_dir_all(&new).and_then(|()| std::fs::write(new.join(program), file)).map_err(|e| why(&e))?;
                program
            }
        };
        let file = new.join(program);
        if !file.is_file() { return Err(format!("The download does not hold {program}")); }
        #[cfg(unix)]
        if runs { std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(|e| why(&e))?; }
        #[cfg(not(unix))]
        let _ = runs;
        Ok(())
    };
    gone(&new)?;
    let kept = write().and_then(|()| {
        gone(&old)?;
        let keep = |e| format!("Cannot keep the download: {e}");
        if folder.exists() { std::fs::rename(folder, &old).map_err(keep)?; }
        std::fs::rename(&new, folder).map_err(|e| { let _ = std::fs::rename(&old, folder); keep(e) })
    });
    let _ = gone(&new);
    if kept.is_ok() { let _ = gone(&old); }
    kept
}

/// Removes the other versions of a downloaded tool, once the new one is saved. One that cannot go does no harm.
pub(super) fn tidy(plan: &Plan) {
    if !matches!(plan.recipe, Recipe::Download(_)) { return; }
    let current = plan.executable.strip_prefix(&plan.directory).ok().and_then(|rest| rest.components().next());
    let (Some(current), Ok(all)) = (current, std::fs::read_dir(&plan.directory)) else { return };
    for entry in all.flatten().filter(|e| e.file_name() != current.as_os_str() && e.file_name() != LOCK) {
        let _ = if entry.file_type().is_ok_and(|kind| kind.is_dir()) { std::fs::remove_dir_all(entry.path()) } else { std::fs::remove_file(entry.path()) };
    }
}

/// What Eclipse JDT LS lacks to run: it starts on Java 21 or newer, which it is not installed with.
fn java_note(plan: &Plan) -> Option<String> {
    let needs = "Eclipse JDT LS needs Java 21 or newer";
    if plan.runtime.as_os_str().is_empty() { return Some(needs.into()); }
    let said = crate::semantics::runtime::version_in(&plan.runtime, "-version", &plan.env, Some(Path::new(crate::semantics::runtime::NEUTRAL))).unwrap_or_default();
    // `openjdk version "21.0.5" 2024-10-15`, and `java version "1.8.0_392"` up to Java 8.
    let mut parts = said.split('"').nth(1).unwrap_or_default().split(['.', '_', '-', '+']).map(|part| part.parse::<u32>().ok());
    let major = match parts.next().flatten() { Some(1) => parts.next().flatten(), major => major };
    match major { Some(major) if major >= 21 => None, Some(major) => Some(format!("{needs}; Lenz found {major}")), None => Some(needs.into()) }
}

/// Why nothing is installed for the workspace `root`: the version that the user chose for it brings the server itself.
fn chosen(provider: &Provider, settings: &Settings, root: &Path) -> Option<String> {
    let (environment, Takes::Program(_)) = of_server(provider.id)? else { return None };
    let launch = settings.launch_in(provider, root, None);
    let own = || settings.chosen(environment, root).ok().flatten().map(|_| format!("The {} chosen for this project has a {} of its own, which Lenz uses.", environment.row, provider.executable));
    launch.lacks.or_else(own)
}

/// How a tool is installed that npm does not bring.
pub(super) fn offer(tool: &'static str, provider: &'static Provider, recipe: &'static Recipe, settings: &Settings, home: &Path, root: Option<&Path>) -> Preview {
    let ruby = match recipe {
        Recipe::Download(from) => return download(tool, provider, recipe, from, settings, home),
        recipe => matches!(recipe, Recipe::Gem { .. }),
    };
    let (runtime_name, manager_name, version) = if ruby { ("ruby", "gem", recipe.version()) } else { ("go", "go", recipe.version()) };
    let directory = home.join(provider.id);
    let executable = directory.join("bin").join(provider.executable);
    let launch = settings.launch(provider);
    let inherited = std::env::var_os("PATH");
    let path = launch.path().or(inherited.as_deref());
    let runtime = find_executable(Path::new(runtime_name), path);
    let manager = find_executable(Path::new(manager_name), path);
    let custom = settings.providers.get(provider.id).and_then(|p| p.executable.as_ref())
        .is_some_and(|p| p != Path::new(provider.executable) && *p != executable);
    let disabled = if !cfg!(unix) { Some("Managed installation currently requires Unix. Follow Server Details setup instructions.".into()) }
        else if let Some(why) = root.and_then(|root| chosen(provider, settings, root)) { Some(why) }
        else if custom { Some("A custom executable is configured. Repair it or remove its override in providers.json before using managed installation.".into()) }
        else if runtime.is_none() || manager.is_none() { Some(format!("Install {runtime_name} and {manager_name} first, then reopen Install Language Server. Use the same runtime as your project; Lenz does not install system toolchains.")) }
        else { None };
    let args: Vec<String> = if ruby {
        vec!["install".into(), "ruby-lsp".into(), "--norc".into(), "--version".into(), version.into(), "--install-dir".into(), directory.join("gems").display().to_string(), "--bindir".into(), directory.join("bin").display().to_string(), "--no-document".into(), "--env-shebang".into()]
    } else { vec!["install".into(), format!("golang.org/x/tools/gopls@v{version}")] };
    let mut command = std::iter::once(manager.as_ref().map_or_else(|| manager_name.into(), |p| quote(&p.display().to_string())))
        .chain(args.iter().map(|a| quote(a))).collect::<Vec<_>>().join(" ");
    command.push_str(&format!("\nDestination: {}\nRequires existing {runtime_name}. Downloads dependencies and may compile native code. No sudo or project manifest changes.\n\n{}", directory.display(), provider.setup));
    let needs = (runtime.is_none() || manager.is_none()).then_some(if ruby { "Ruby" } else { "Go" });
    let plan = runtime.zip(manager).map(|(runtime, manager)| {
        let mut env = launch.env;
        if let Some(bin) = runtime.parent() {
            let inherited = env.iter().find(|(k,_)| k == "PATH").map(|(_,v)| std::ffi::OsString::from(v)).or(inherited);
            if let Ok(path) = std::env::join_paths(std::iter::once(bin.to_owned()).chain(inherited.as_deref().into_iter().flat_map(std::env::split_paths))) {
                env.retain(|(k,_)| k != "PATH"); env.push(("PATH".into(), path.to_string_lossy().into_owned()));
            }
        }
        let mut set = |key: &str, value: String| { env.retain(|(k,_)| k != key); env.push((key.into(), value)); };
        if ruby {
            let gems = directory.join("gems");
            set("GEM_HOME", gems.display().to_string());
            set("GEM_SPEC_CACHE", directory.join("spec-cache").display().to_string());
            let inherited = settings.providers.get(provider.id).and_then(|p| p.env.get("GEM_PATH")).cloned().or_else(|| std::env::var("GEM_PATH").ok());
            if let Some(inherited) = inherited
                && let Ok(path) = std::env::join_paths(std::iter::once(gems).chain(std::env::split_paths(&inherited))) {
                set("GEM_PATH", path.to_string_lossy().into_owned());
            }
        } else {
            for (key, value) in [("GOBIN", directory.join("bin")), ("GOMODCACHE", directory.join("modules")), ("GOCACHE", directory.join("cache"))] { set(key, value.display().to_string()); }
            set("GOWORK", "off".into()); set("GOTOOLCHAIN", "local".into()); set("GOFLAGS", String::new());
        }
        Plan { tool, provider: provider.id, debugger: false, manager, args, env, directory, executable, runtime, recipe, release: None }
    });
    Preview { name: tool, command, disabled, needs, plan }
}

/// Installs what `plan` says; the note is what it still lacks to run.
pub(super) fn run(plan: &Plan, cancel: &AtomicBool, progress: &mut Progress) -> Result<Option<String>, String> {
    let (ruby, pinned) = match plan.recipe {
        Recipe::Download(download) => { fetch(download, plan, cancel, progress)?; return Ok(if plan.tool == "jdtls" { java_note(plan) } else { None }); }
        Recipe::Gem { version } => (true, *version),
        Recipe::Go { version } => (false, *version),
        Recipe::Npm { .. } => return Err("Incorrect installer toolchain".into()),
    };
    let output = &mut *progress.text;
    output("Checking the selected runtime…\n");
    let version_arg = if ruby { "--version" } else { "version" };
    let mut version = String::new();
    process(&plan.runtime, &[version_arg.into()], &plan.env, &plan.directory, cancel, Duration::from_secs(10), &mut |chunk| { version.push_str(chunk); output(chunk); })?;
    let expected = if ruby { "ruby " } else { "go version go" };
    if !version.trim_start().starts_with(expected) { return Err("Selected runtime did not report the expected toolchain version".into()); }
    output("Downloading and installing the selected server…\n");
    process(&plan.manager, &plan.args, &plan.env, &plan.directory, cancel, Duration::from_secs(15 * 60), output)?;
    let executable = std::fs::canonicalize(&plan.executable).map_err(|_| "Installed server executable was not created")?;
    let root = std::fs::canonicalize(&plan.directory).map_err(|_| "Managed directory disappeared")?;
    if !executable.starts_with(&root) { return Err("Installed executable points outside its managed directory".into()); }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(&executable).map_err(|_| "Cannot inspect installed server")?.permissions().mode() & 0o111 == 0 { return Err("Installed server is not executable".into()); }
    }
    output("Validating the installed server…\n");
    let mut found = String::new();
    if ruby {
        process(&plan.runtime, &["--disable=gems".into(), "-c".into(), executable.display().to_string()], &plan.env, &plan.directory, cancel, Duration::from_secs(10), output)?;
        // Resolve the pinned gem through the exact environment saved for the server.
        let code = format!("spec = Gem::Specification.find_by_name('ruby-lsp', '= {pinned}'); abort('Gem is outside its managed directory') unless File.realpath(spec.full_gem_path).start_with?(ARGV.fetch(0) + File::SEPARATOR); puts spec.version");
        let gems = std::fs::canonicalize(plan.directory.join("gems")).map_err(|_| "Installed gem directory is missing")?;
        process(&plan.runtime, &["-rrubygems".into(), "-e".into(), code, gems.display().to_string()], &plan.env, &plan.directory, cancel, Duration::from_secs(10), &mut |chunk| found.push_str(chunk))?;
        if found.trim() != pinned { return Err("Installed Ruby LSP version failed validation".into()); }
    } else {
        process(&executable, &["version".into()], &plan.env, &plan.directory, cancel, Duration::from_secs(10), &mut |chunk| found.push_str(chunk))?;
        if !found.lines().any(|line| line.split_whitespace().collect::<Vec<_>>() == ["golang.org/x/tools/gopls", &format!("v{pinned}")]) { return Err("Installed gopls version failed validation".into()); }
        // The program is not asked for it again.
        std::fs::write(plan.directory.join("version"), pinned).map_err(|e| format!("Cannot note the installed version: {e}"))?;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lenz_archive::{Compression, testing::{gzip, tar}};

    fn provider(id: &str) -> &'static Provider { crate::semantics::provider::PROVIDERS.iter().find(|p| p.id == id).unwrap() }
    /// A `curl` that brings `file`, whatever it is asked for, and a JDT LS.
    fn stand_in(dir: &Path, file: &Path) -> Settings {
        use std::os::unix::fs::PermissionsExt;
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for (name, script) in [("curl", format!("while [ \"$1\" != --output ]; do shift; done\n/bin/cp '{}' \"$2\"", file.display())), ("jdtls", String::new())] {
            std::fs::write(bin.join(name), format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let env = std::collections::BTreeMap::from([("PATH".to_owned(), bin.display().to_string())]);
        let set = crate::semantics::provider::ProviderSettings { env, ..Default::default() };
        let mut settings = Settings::default();
        for id in ["jdtls", "typescript-language-server"] { settings.providers.insert(id.into(), set.clone()); }
        settings
    }
    fn files(dir: &Path) -> Vec<String> {
        let mut all: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        all
    }

    #[test]
    fn js_debug_is_offered_for_javascript() {
        let d = tempfile::tempdir().unwrap();
        let (ts, home) = (provider("typescript-language-server"), d.path().join("servers"));
        let mut settings = stand_in(d.path(), Path::new("/none"));
        let preview = super::super::offer("js-debug", &settings, &home, None);
        assert_eq!((preview.name, &preview.disabled), ("js-debug", &None));
        let lines: Vec<&str> = preview.command.lines().collect();
        assert_eq!(lines[0], format!("'{}/bin/curl' '--fail' '--silent' '--show-error' '--location' '--proto' '=https' '--max-filesize' '1265567' '--output' '{}/js-debug/js-debug-dap-v1.151.0.tar.part' 'https://github.com/microsoft/vscode-js-debug/releases/download/v1.151.0/js-debug-dap-v1.151.0.tar.gz'", d.path().display(), home.display()));
        assert_eq!(lines[1], format!("Destination: {}/js-debug/1.151.0", home.display()));
        assert_eq!(lines[2], "SHA-256: e106f4b93e28240a6d02587709c9b243b866f0fa4a2db3fc44d6e7f69bef27d4");
        assert_eq!(preview.plan.unwrap().executable, home.join("js-debug/1.151.0/js-debug/src/dapDebugServer.js"));
        // The user's own is not replaced; an older one of Lenz's is.
        let mut set = |path: PathBuf| { settings.providers.get_mut(ts.id).unwrap().debugger = Some(path); super::super::offer("js-debug", &settings, &home, None).disabled };
        assert_eq!(set("/own/dapDebugServer.js".into()).unwrap(), "A debugger of your own is configured. Remove `debugger` for typescript-language-server from providers.json before using managed installation.");
        assert_eq!(set(home.join("js-debug/1.140.0/js-debug/src/dapDebugServer.js")), None);
        // The server has a dialog of its own, and a language without a debugger to download has none for it.
        assert_eq!(super::super::preview(ts, &settings, &home, None).name, ts.id);
        assert!(!super::super::has_debugger("gopls"));
    }

    #[test]
    fn java_debug_installs_as_before() {
        let d = tempfile::tempdir().unwrap();
        let (java, home) = (provider("jdtls"), d.path().join("servers"));
        let settings = stand_in(d.path(), Path::new("/none"));
        let preview = super::super::preview(java, &settings, &home, None);
        assert_eq!((preview.name, &preview.disabled), ("java-debug", &None));
        assert!(preview.command.contains(&format!("'{}/java-debug/com.microsoft.java.debug.plugin-0.53.1.part' 'https://repo1.maven.org/", home.display())), "{}", preview.command);
        assert!(preview.command.contains(&format!("\nDestination: {}/java-debug\nSHA-256: 4f4778d452a6", home.display())), "{}", preview.command);
        assert_eq!(preview.plan.unwrap().executable, home.join("java-debug/com.microsoft.java.debug.plugin-0.53.1.jar"));
        // Without a JDT LS, that comes first.
        std::fs::remove_file(d.path().join("bin/jdtls")).unwrap();
        assert_eq!(super::super::preview(java, &settings, &home, None).name, "jdtls");
    }

    #[test]
    fn installing_ruby_lsp_is_refused_where_a_ruby_is_chosen() {
        let s = crate::run_config::environment::tests::Scratch::new();
        s.programs(&["bin/ruby", "bin/gem", "home/.rubies/ruby-3.3.1/bin/ruby", "home/.rubies/ruby-3.4.1/bin/ruby", "home/.rubies/ruby-3.4.1/bin/ruby-lsp", "shop/new/Gemfile"]);
        let mut settings: Settings = serde_json::from_value(serde_json::json!({ "providers": { "ruby-lsp": { "env": { "PATH": s.path("bin") } } } })).unwrap();
        for (folder, ruby) in [("shop", "ruby-3.3.1"), ("shop/new", "ruby-3.4.1")] {
            settings.tools[s.path(folder).to_str().unwrap()]["ruby"]["environment"] = s.path("home/.rubies").join(ruby).to_str().into();
        }
        let disabled = |root: Option<&Path>| super::super::preview(provider("ruby-lsp"), &settings, &s.path("servers"), root).disabled;
        assert_eq!(disabled(None), None);
        assert_eq!(disabled(Some(&s.path("home"))), None, "another project");
        assert_eq!(disabled(Some(&s.path("shop"))), Some(format!("Ruby 3.3.1 has no ruby-lsp: run {} install ruby-lsp", s.path("home/.rubies/ruby-3.3.1/bin/gem").display())));
        assert_eq!(disabled(Some(&s.path("shop/new"))).as_deref(), Some("The Ruby chosen for this project has a ruby-lsp of its own, which Lenz uses."));
    }

    #[test]
    fn a_download_with_another_checksum_is_not_unpacked() {
        let d = tempfile::tempdir().unwrap();
        let archive = d.path().join("other.tar.gz");
        std::fs::write(&archive, tar(Compression::Gzip, &[("js-debug/src/dapDebugServer.js", b"other")])).unwrap();
        let settings = stand_in(d.path(), &archive);
        let plan = super::super::offer("js-debug", &settings, &d.path().join("servers"), None).plan.unwrap();
        let mut said = String::new();
        let why = super::super::run(&plan, &AtomicBool::new(false), &mut Progress { text: &mut |s| said.push_str(s), bytes: &mut |_| {} }).unwrap_err();
        assert_eq!(why, "What came is not the file Lenz expects (its SHA-256 differs)");
        assert_eq!((said.as_str(), files(&plan.directory)), ("Downloading…\nChecking the file…\n", vec![".lenz-install.lock".to_owned()]));
    }

    #[test]
    fn js_debug_is_unpacked_whole_or_not_at_all() {
        let d = tempfile::tempdir().unwrap();
        let (folder, server) = (d.path().join("1.151.0"), "js-debug/src/dapDebugServer.js");
        let go = |bytes: Vec<u8>| unpack(bytes, &folder, &Form::Tar { program: server }, false, &AtomicBool::new(false));
        let first: &[(&str, &[u8])] = &[("js-debug/README.md", b"read"), (server, b"first"), ("js-debug/src/gone.js", b"old")];
        go(tar(Compression::Gzip, first)).unwrap();
        assert_eq!((std::fs::read(folder.join(server)).unwrap(), files(d.path())), (b"first".to_vec(), vec!["1.151.0".to_owned()]));
        // Each of these leaves the first as it was, and nothing beside it.
        let whole = tar(Compression::Gzip, &[(server, &[7; 4000])]);
        let refused: [(Vec<u8>, &str); 4] = [
            (tar(Compression::Gzip, &[(server, b"bad"), ("js-debug/../../out.js", b"bad")]), "The download holds something other than plain files: js-debug/../../out.js"),
            (whole[..whole.len() / 2].to_vec(), "Cannot unpack the download: "),
            (tar(Compression::Gzip, &[("js-debug/README.md", b"bad")]), "The download does not hold js-debug/src/dapDebugServer.js"),
            (b"<html>".to_vec(), "Cannot unpack the download: "),
        ];
        for (bytes, why) in refused {
            let said = go(bytes).unwrap_err();
            assert!(said.starts_with(why), "{said}");
            assert_eq!((std::fs::read(folder.join(server)).unwrap(), files(d.path())), (b"first".to_vec(), vec!["1.151.0".to_owned()]));
        }
        // A new one takes its place, with nothing of the old.
        go(tar(Compression::Gzip, &[(server, b"second")])).unwrap();
        assert_eq!((files(&folder.join("js-debug")), files(&folder.join("js-debug/src")), files(d.path())), (vec!["src".to_owned()], vec!["dapDebugServer.js".to_owned()], vec!["1.151.0".to_owned()]));
        assert_eq!(std::fs::read(folder.join(server)).unwrap(), b"second");
    }

    /// The real archive (`LENZ_JS_DEBUG_ARCHIVE`), from the check to the settings.
    #[test]
    fn the_real_js_debug_is_installed() {
        let Some(archive) = std::env::var_os("LENZ_JS_DEBUG_ARCHIVE") else { return };
        let d = tempfile::tempdir().unwrap();
        let settings = stand_in(d.path(), Path::new(&archive));
        let plan = super::super::offer("js-debug", &settings, &d.path().join("servers"), None).plan.unwrap();
        let cancel = AtomicBool::new(false);
        let done = super::super::run(&plan, &cancel, &mut Progress { text: &mut |_| {}, bytes: &mut |_| {} }).unwrap();
        assert_eq!(files(&plan.directory), [".lenz-install.lock", "1.151.0"]);
        let file = d.path().join("providers.json");
        std::fs::write(&file, serde_json::json!({ "providers": settings.providers }).to_string()).unwrap();
        super::super::persist(&plan, &file, &settings, &cancel).unwrap();
        drop(done);
        let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved["providers"]["typescript-language-server"]["debugger"], serde_json::json!(plan.executable));
        assert!(plan.executable.is_file());
    }

    /// A `curl` that brings `bytes`, which are taken for the file that Lenz expects, and nothing else on `PATH`.
    fn brings(dir: &Path, bytes: &[u8]) -> Settings {
        std::fs::write(dir.join("download"), bytes).unwrap();
        let mut settings = stand_in(dir, &dir.join("download"));
        std::fs::write(dir.join("bin/curl.sha256"), crate::index_cache::digest(bytes)).unwrap();
        std::fs::remove_file(dir.join("bin/jdtls")).unwrap();
        let set = settings.providers["jdtls"].clone();
        for id in ["gopls", "rust-analyzer"] { settings.providers.insert(id.into(), set.clone()); }
        settings
    }
    fn script(file: &Path, text: &str) {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, format!("#!/bin/sh\n{text}\n")).unwrap();
        std::fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    }
    fn runs(file: &Path) -> bool { std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(file).unwrap().permissions()) & 0o111 != 0 }
    /// Installs `tool` as a user would: from its offer to the saved settings. What it said, and the note.
    fn install(tool: &'static str, dir: &Path, settings: &Settings) -> (Plan, Result<Option<String>, String>, String, Vec<u64>) {
        let offer = super::super::offer(tool, settings, &dir.join("servers"), None);
        assert_eq!(offer.disabled, None);
        let (plan, file, cancel) = (offer.plan.unwrap(), dir.join("providers.json"), AtomicBool::new(false));
        assert!(settings.save(&file));
        let (mut said, mut sizes) = (String::new(), Vec::new());
        let done = super::super::run(&plan, &cancel, &mut Progress { text: &mut |s| said.push_str(s), bytes: &mut |n| sizes.push(n) })
            .and_then(|done| super::super::persist(&plan, &file, settings, &cancel).map(|()| done.note));
        (plan, done, said, sizes)
    }

    #[test]
    fn a_packed_program_is_kept_by_its_version_and_can_run() {
        let d = tempfile::tempdir().unwrap();
        let settings = brings(d.path(), &gzip(b"#!/bin/sh\necho rust-analyzer\n"));
        let (plan, done, said, _) = install("rust-analyzer", d.path(), &settings);
        assert_eq!(done, Ok(None), "{said}");
        let program = d.path().join("servers/rust-analyzer/2026-12-28/rust-analyzer");
        assert_eq!((std::fs::read(&program).unwrap(), runs(&program)), (b"#!/bin/sh\necho rust-analyzer\n".to_vec(), true));
        assert_eq!(files(&plan.directory), [".lenz-install.lock", "2026-12-28"]);
        let saved = &Settings::read(&d.path().join("providers.json")).providers["rust-analyzer"];
        assert_eq!((saved.executable.as_ref(), saved.debugger.as_ref(), &saved.env), (Some(&program), None, &settings.providers["rust-analyzer"].env));
        // Something else than a packed file, with the right checksum: nothing is kept.
        let d = tempfile::tempdir().unwrap();
        let (plan, done, ..) = install("rust-analyzer", d.path(), &brings(d.path(), b"<html>"));
        assert!(done.as_ref().is_err_and(|why| why.starts_with("Cannot unpack the download: ")), "{done:?}");
        assert_eq!(files(&plan.directory), [".lenz-install.lock"]);
    }

    #[test]
    fn only_the_named_program_of_an_archive_can_run() {
        let d = tempfile::tempdir().unwrap();
        let mut packed = tar(Compression::None, &[("bin/jdtls", b"#!/usr/bin/env python3\n"), ("bin/jdtls.py", b"import sys\n"), ("plugins/a.jar", b"jar")]);
        // Every file of it says that it can run.
        for at in (0..packed.len()).step_by(512).filter(|at| &packed[at + 257..(at + 262).min(packed.len())] == b"ustar").collect::<Vec<_>>() {
            packed[at + 100..at + 107].copy_from_slice(b"0000755");
            packed[at + 148..at + 156].copy_from_slice(b"        ");
            let sum: u32 = packed[at..at + 512].iter().map(|b| *b as u32).sum();
            packed[at + 148..at + 156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        }
        let settings = brings(d.path(), &gzip(&packed));
        let (_, done, said, _) = install("jdtls", d.path(), &settings);
        assert!(done.is_ok(), "{done:?} {said}");
        let folder = d.path().join("servers/jdtls/1.61.0");
        assert_eq!(["bin/jdtls", "bin/jdtls.py", "plugins/a.jar"].map(|f| runs(&folder.join(f))), [true, false, false]);
        assert_eq!(Settings::read(&d.path().join("providers.json")).providers["jdtls"].executable, Some(folder.join("bin/jdtls")));
    }

    #[test]
    fn a_new_version_leaves_no_old_one_behind() {
        let d = tempfile::tempdir().unwrap();
        let old = d.path().join("servers/delve/1.27.0/dlv");
        script(&old, "");
        let mut settings = brings(d.path(), &tar(Compression::Gzip, &[("dlv", b"new"), ("LICENSE", b"MIT")]));
        settings.providers.get_mut("gopls").unwrap().debugger = Some(old.clone());
        let (plan, done, said, _) = install("delve", d.path(), &settings);
        assert_eq!((done, files(&plan.directory)), (Ok(None), vec![".lenz-install.lock".to_owned(), "1.28.0".to_owned()]), "{said}");
        let saved = &Settings::read(&d.path().join("providers.json")).providers["gopls"];
        assert_eq!((saved.debugger.clone(), &saved.executable), (Some(d.path().join("servers/delve/1.28.0/dlv")), &None));
    }

    #[test]
    fn an_install_that_fails_leaves_the_old_version() {
        let d = tempfile::tempdir().unwrap();
        let old = d.path().join("servers/delve/1.27.0/dlv");
        script(&old, "");
        let settings = brings(d.path(), &tar(Compression::Gzip, &[("dlv", b"new")]));
        std::fs::write(d.path().join("bin/curl.sha256"), "0".repeat(64)).unwrap();
        let (plan, done, ..) = install("delve", d.path(), &settings);
        assert_eq!(done.unwrap_err(), "What came is not the file Lenz expects (its SHA-256 differs)");
        assert_eq!((files(&plan.directory), old.is_file()), (vec![".lenz-install.lock".to_owned(), "1.27.0".to_owned()], true));
        // A file longer than the one expected is not read.
        std::fs::File::create(d.path().join("download")).unwrap().set_len(20 << 20).unwrap();
        let (plan, done, ..) = install("delve", d.path(), &settings);
        assert_eq!(done.unwrap_err(), "What came is not the file Lenz expects (it is longer)");
        assert_eq!(files(&plan.directory), [".lenz-install.lock", "1.27.0"]);
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_said() {
        let d = tempfile::tempdir().unwrap();
        let settings = brings(d.path(), b"any");
        let servers = d.path().join("servers");
        std::fs::create_dir(&servers).unwrap();
        std::fs::set_permissions(&servers, std::os::unix::fs::PermissionsExt::from_mode(0o500)).unwrap();
        let (_, done, ..) = install("delve", d.path(), &settings);
        assert!(done.as_ref().is_err_and(|why| why.starts_with("Cannot create managed server directory: ")), "{done:?}");
    }

    #[test]
    fn a_download_that_curl_cannot_finish_is_said() {
        let d = tempfile::tempdir().unwrap();
        let settings = brings(d.path(), b"any");
        script(&d.path().join("bin/curl"), "while [ \"$1\" != --output ]; do shift; done\necho half > \"$2\"\necho 'curl: (23) Failure writing output to destination' >&2\nexit 23");
        let (plan, done, said, _) = install("delve", d.path(), &settings);
        assert_eq!(done.unwrap_err(), "Installer exited with exit status: 23");
        assert!(said.contains("curl: (23) Failure writing output to destination"), "{said}");
        assert_eq!(files(&plan.directory), [".lenz-install.lock"]);
    }

    #[test]
    fn the_bytes_of_a_download_are_told() {
        let d = tempfile::tempdir().unwrap();
        let archive = tar(Compression::Gzip, &[("dlv", b"new")]);
        let settings = brings(d.path(), &archive);
        script(&d.path().join("bin/curl"), &format!("while [ \"$1\" != --output ]; do shift; done\nprintf half > \"$2\"\n/bin/sleep 0.8\n/bin/cp '{}' \"$2\"", d.path().join("download").display()));
        let (_, done, said, sizes) = install("delve", d.path(), &settings);
        assert_eq!((done, sizes.first()), (Ok(None), Some(&4)), "{said} {sizes:?}");
    }

    #[test]
    fn a_java_that_is_too_old_is_a_note() {
        let d = tempfile::tempdir().unwrap();
        let mut settings = brings(d.path(), &tar(Compression::Gzip, &[("bin/jdtls", b"#!/usr/bin/env python3\n")]));
        // `JAVA_HOME` of the test's own computer is not asked.
        settings.providers.get_mut("jdtls").unwrap().env.insert("JAVA_HOME".into(), d.path().join("jdk").display().to_string());
        let note = |settings: &Settings| install("jdtls", d.path(), settings).1.unwrap();
        assert_eq!(note(&settings).as_deref(), Some("Eclipse JDT LS needs Java 21 or newer"));
        for (version, says) in [("17.0.9", Some("Eclipse JDT LS needs Java 21 or newer; Lenz found 17")), ("1.8.0_392", Some("Eclipse JDT LS needs Java 21 or newer; Lenz found 8")), ("21.0.5", None), ("25", None)] {
            script(&d.path().join("jdk/bin/java"), &format!("echo 'openjdk version \"{version}\" 2025-01-01' >&2"));
            assert_eq!(note(&settings).as_deref(), says, "{version}");
        }
        // The Java that the settings name goes first.
        script(&d.path().join("old/bin/java"), "echo 'openjdk version \"11.0.2\"' >&2");
        settings.providers.get_mut("jdtls").unwrap().args = Some(vec![format!("--java-executable={}", d.path().join("old/bin/java").display())]);
        assert_eq!(note(&settings).as_deref(), Some("Eclipse JDT LS needs Java 21 or newer; Lenz found 11"));
    }

    #[test]
    fn the_version_of_an_install_is_known() {
        let d = tempfile::tempdir().unwrap();
        let servers = d.path().join("servers");
        let write = |file: &str, text: &str| { let file = servers.join(file); std::fs::create_dir_all(file.parent().unwrap()).unwrap(); std::fs::write(file, text).unwrap(); };
        write("pyright/node_modules/pyright/package.json", r#"{"name":"pyright","version":"1.1.400"}"#);
        write("pyright/node_modules/pyright/langserver.index.js", "");
        std::fs::create_dir_all(servers.join("ruby-lsp/gems/gems/ruby-lsp-0.26.9")).unwrap();
        std::fs::create_dir_all(servers.join("ruby-lsp/gems/gems/ruby-lsp-0.26.11")).unwrap();
        std::fs::create_dir_all(servers.join("ruby-lsp/gems/gems/ruby-lsp-rails-0.4.8")).unwrap();
        let version = |tool: &str, program: &str| super::super::installed_version(tool, &servers.join(program));
        let some = |version: &str| Some(version.to_owned());
        assert_eq!(version("pyright", "pyright/node_modules/pyright/langserver.index.js"), some("1.1.400"));
        assert_eq!(version("ruby-lsp", "ruby-lsp/bin/ruby-lsp"), some("0.26.11"));
        assert_eq!(version("gopls", "gopls/bin/gopls"), some("0.24.0"), "an install of an earlier Lenz");
        write("gopls/version", "0.25.1\n");
        assert_eq!(version("gopls", "gopls/bin/gopls"), some("0.25.1"));
        assert_eq!(version("delve", "delve/1.27.0/dlv"), some("1.27.0"));
        assert_eq!(version("jdtls", "jdtls/1.61.0/bin/jdtls"), some("1.61.0"));
        assert_eq!(version("js-debug", "js-debug/1.151.0/js-debug/src/dapDebugServer.js"), some("1.151.0"));
        assert_eq!(version("java-debug", "java-debug/com.microsoft.java.debug.plugin-0.53.1.jar"), some("0.53.1"));
        assert_eq!(version("delve", "delve/dlv"), None);

        // Lenz's own: below the folder of that tool, in the `servers` beside a providers.json.
        let kept = |tool: &str, program: &Path| super::super::kept(tool, program);
        assert!(!kept("delve", &servers.join("delve/1.27.0/dlv")), "no providers.json beside it");
        std::fs::write(d.path().join("providers.json"), "{}").unwrap();
        assert!(kept("delve", &servers.join("delve/1.27.0/dlv")) && !kept("gopls", &servers.join("delve/1.27.0/dlv")));
        assert!(!kept("delve", Path::new("/usr/bin/dlv")) && !kept("delve", &d.path().join("delve/1.27.0/dlv")));
    }
}
