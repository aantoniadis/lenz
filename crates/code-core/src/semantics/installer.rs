//! Explicit, curated language-server installs. Diagnostic text never becomes an executable command.
use std::{io::Read, path::{Path, PathBuf}, process::{Command, Stdio}, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};
use super::provider::{Provider, Settings, find_executable};

pub mod recipes;
mod toolchains;
pub(crate) use toolchains::java;
use recipes::{Recipe, Release, recipe};

pub const OUTPUT_LIMIT: usize = 32 * 1024;
const LOCK: &str = ".lenz-install.lock";

/// Held from before the first subprocess through provider persistence, including across independent windows.
#[must_use = "Keep this lock alive until provider settings have been persisted"]
#[derive(Debug)]
pub struct InstallLock { _file: std::fs::File }

/// What a running install tells: its output, and how much of a download has come.
pub struct Progress<'a> { pub text: &'a mut dyn FnMut(&str), pub bytes: &'a mut dyn FnMut(u64) }

/// An install that is complete but not saved yet, and what the tool still lacks to run.
#[derive(Debug)]
pub struct Done { pub lock: InstallLock, pub note: Option<String> }

#[derive(Clone, Debug)]
pub struct Plan {
    pub tool: &'static str,
    /// Whose settings name it, and whether as `debugger`.
    pub provider: &'static str,
    pub debugger: bool,
    pub manager: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub directory: PathBuf,
    pub executable: PathBuf,
    /// What it is installed with or runs on: Node.js, Ruby, Go or Java (empty when there is none).
    runtime: PathBuf,
    recipe: &'static Recipe,
    release: Option<&'static Release>,
}

pub struct Preview {
    /// What is installed, as the dialog names it.
    pub name: &'static str,
    pub command: String,
    pub disabled: Option<String>,
    /// What the install itself cannot run without and Lenz does not find.
    pub needs: Option<&'static str>,
    pub plan: Option<Plan>,
}

/// Current install dialog; only the core changes it. Dropping it cancels its owned worker.
pub struct Install {
    pub request: u64,
    pub provider: &'static str,
    /// For the debugger of the provider's languages, not its server.
    pub debugger: bool,
    pub preview: Preview,
    pub source: PathBuf,
    pub expected: Settings,
    pub running: bool,
    pub finished: bool,
    pub message: String,
    pub output: String,
    pub cancel: Arc<AtomicBool>,
}
impl Drop for Install {
    fn drop(&mut self) { self.cancel.store(true, Ordering::Relaxed); }
}
impl Install {
    /// The command that opens this dialog.
    pub fn opener(&self) -> crate::session::CommandId {
        if self.debugger { crate::session::CommandId::InstallDebugger } else { crate::session::CommandId::InstallServer }
    }

    /// What the dialog is called.
    pub fn title(&self) -> &'static str { if self.debugger { "Install debugger" } else { "Install language server" } }

    pub fn text(&self) -> String {
        let mut text = format!("Install {}\n\n{}\n\n{}", self.preview.name, self.message, self.preview.command);
        if let Some(reason) = &self.preview.disabled { text.push_str(&format!("\n\n{reason}")); }
        if !self.output.is_empty() { text.push_str(&format!("\n\nInstaller output (up to 32 KiB; busy output may be omitted)\n{}", self.output)); }
        text
    }
}

/// Whose settings name `tool`, and whether as `debugger`: a debugger stands beside the server of its language.
pub(crate) fn settings_of(tool: &'static str) -> (&'static str, bool) {
    match tool { "delve" => ("gopls", true), "java-debug" => ("jdtls", true), "js-debug" => ("typescript-language-server", true), server => (server, false) }
}

/// How `tool` would be installed in its folder of `home`, for the workspace `root`. Its words come from the recipes
/// alone. No global install, project manifests or shell evaluation.
pub fn offer(tool: &'static str, settings: &Settings, home: &Path, root: Option<&Path>) -> Preview {
    let id = settings_of(tool).0;
    let Some(provider) = super::provider::PROVIDERS.iter().find(|p| p.id == id) else { return Preview { name: tool, command: String::new(), disabled: Some(format!("Lenz knows no {tool}")), needs: None, plan: None } };
    match recipe(tool) {
        Some(recipe @ Recipe::Npm { packages }) => npm_offer(provider, recipe, packages, settings, home),
        Some(recipe) => toolchains::offer(tool, provider, recipe, settings, home, root),
        None => Preview { name: tool, command: provider.setup.into(), disabled: Some("No managed installer is available for this server. Follow the setup instructions above, then Restart Language Server.".into()), needs: None, plan: None },
    }
}

/// The server of `provider`; for Java, once there is one, its debugger.
pub fn preview(provider: &'static Provider, settings: &Settings, home: &Path, root: Option<&Path>) -> Preview {
    offer(if provider.id == "jdtls" && toolchains::jdtls(settings) { "java-debug" } else { provider.id }, settings, home, root)
}

/// The folder of `tool` that `program` is in, in a folder of installs.
fn folder<'a>(tool: &str, program: &'a Path) -> Option<&'a Path> {
    program.ancestors().skip(1).find(|dir| dir.file_name().is_some_and(|name| name == tool) && dir.parent().and_then(Path::file_name).is_some_and(|name| name == "servers"))
}

/// Whether `program` is one that Lenz installed as `tool`, not the user's own: it is in the `servers` beside a
/// providers.json. It may be gone.
pub fn kept(tool: &str, program: &Path) -> bool {
    folder(tool, program).and_then(Path::parent).is_some_and(|servers| servers.with_file_name("providers.json").is_file())
}

/// The version of `tool` that Lenz installed as `program`, also by an earlier Lenz.
pub fn installed_version(tool: &str, program: &Path) -> Option<String> {
    let folder = folder(tool, program)?;
    match recipe(tool)? {
        Recipe::Npm { packages } => super::provider::package_version(program, packages.first()?.rsplit_once('@')?.0),
        Recipe::Gem { .. } => {
            let gems = std::fs::read_dir(folder.join("gems/gems")).ok()?;
            let versions = gems.flatten().filter_map(|gem| Some(gem.file_name().to_str()?.strip_prefix(tool)?.strip_prefix('-')?.to_owned()));
            versions.filter_map(|version| Some((version.split('.').map(|part| part.parse().ok()).collect::<Option<Vec<u32>>>()?, version))).max().map(|(_, version)| version)
        }
        // Lenz installed no other before it began to write the version down.
        Recipe::Go { .. } => Some(std::fs::read_to_string(folder.join("version")).map_or_else(|_| "0.24.0".to_owned(), |version| version.trim().to_owned())),
        Recipe::Download(recipes::Download { form: recipes::Form::File, .. }) => Some(program.file_stem()?.to_str()?.rsplit_once('-')?.1.to_owned()),
        Recipe::Download(_) => {
            let mut rest = program.strip_prefix(folder).ok()?.components();
            let version = rest.next()?.as_os_str().to_str()?.to_owned();
            rest.next().map(|_| version)
        }
    }
}

fn npm_offer(provider: &'static Provider, recipe: &'static Recipe, packages: &[&str], settings: &Settings, home: &Path) -> Preview {
    let directory = home.join(provider.id);
    let args: Vec<String> = ["install".to_owned(), "--prefix".into(), directory.display().to_string(), "--no-audit".into(), "--no-fund".into(), "--package-lock=false".into(), "--ignore-scripts".into()].into_iter()
        .chain(packages.iter().map(|&package| package.to_owned())).collect();
    let mut command = std::iter::once("npm".to_owned()).chain(args.iter().map(|s| quote(s))).collect::<Vec<_>>().join(" ");
    let launch = settings.launch(provider);
    let inherited = std::env::var_os("PATH");
    let path = launch.path().or(inherited.as_deref());
    let manager = find_executable(Path::new("npm"), path);
    let runtime = settings.providers.get(provider.id).and_then(|p| p.node.clone()).or_else(|| find_executable(Path::new("node"), path));
    let custom = settings.providers.get(provider.id).and_then(|s| s.executable.as_ref()).is_some_and(|p| *p != Path::new(provider.executable) && *p != directory.join("node_modules/.bin").join(provider.executable));
    let disabled = if !cfg!(unix) { Some("Managed installation currently requires Unix. Follow Server Details setup instructions.".into()) }
        else if custom { Some("A custom executable is configured. Repair that executable or remove its override in providers.json before using the managed installer.".into()) }
        else if manager.is_none() || runtime.as_ref().is_none_or(|p| !p.is_file()) { Some("Install Node.js and npm using your system's setup instructions, then reopen Install. Lenz does not install system package managers.".into()) }
        else if runtime.as_ref().is_some_and(|node| node.file_name() != Some(std::ffi::OsStr::new("node"))) { Some("The configured Node.js executable must be named node so the installed server can use the same runtime. Correct node or env.PATH in providers.json.".into()) }
        else { None };
    let needs = (manager.is_none() || runtime.as_ref().is_none_or(|p| !p.is_file())).then_some("Node.js and npm");
    let plan = manager.zip(runtime).map(|(manager, runtime)| {
        let (program, words) = npm(&manager, &runtime, &args);
        command = std::iter::once(program.display().to_string()).chain(words).map(|s| quote(&s)).collect::<Vec<_>>().join(" ");
        command.push_str(&format!("\nWorking directory: {}\nNode runtime: {}\nPackage scripts: disabled", directory.display(), runtime.display()));
        let mut env = launch.env;
        if let Some(bin) = runtime.parent() {
            let path = env.iter().find(|(k,_)| k == "PATH").map(|(_,v)| std::ffi::OsString::from(v)).or(inherited);
            if let Ok(path) = std::env::join_paths(std::iter::once(bin.to_owned()).chain(path.as_deref().into_iter().flat_map(std::env::split_paths))) {
                env.retain(|(key,_)| key != "PATH"); env.push(("PATH".into(), path.to_string_lossy().into_owned()));
            }
        }
        // Keep npm's cache and any package metadata in Lenz's own directory as well.
        env.push(("npm_config_cache".into(), directory.join("cache").display().to_string()));
        env.push(("npm_config_engine_strict".into(), "true".into()));
        Plan { tool: provider.id, provider: provider.id, debugger: false, manager, args, executable: directory.join("node_modules/.bin").join(provider.executable), directory, env, runtime, recipe, release: None }
    });
    Preview { name: provider.id, command, disabled, needs, plan }
}

/// The program that runs npm with `args`, and its words. npm is JavaScript, which the selected Node reads without
/// looking a shebang up. mise, asdf and Volta have a script or a program of theirs in its place: that runs as it is, and
/// finds the selected Node first on the plan's `PATH`.
fn npm<'a>(manager: &'a Path, runtime: &'a Path, args: &[String]) -> (&'a Path, Vec<String>) {
    let mut head = [0; 128];
    let read = std::fs::File::open(manager).and_then(|mut file| file.read(&mut head)).unwrap_or(0);
    let shebang = head[..read].split(|b| *b == b'\n').next().filter(|line| line.starts_with(b"#!")).unwrap_or_default();
    if shebang.windows(4).any(|word| word == b"node") { return (runtime, std::iter::once(manager.display().to_string()).chain(args.iter().cloned()).collect()); }
    (manager, args.to_vec())
}

/// Whether `provider`'s languages have a debugger that Lenz downloads.
pub fn has_debugger(provider: &str) -> bool { matches!(provider, "jdtls" | "typescript-language-server") }

/// The same for that debugger. Java's runs in its server, so without one this says how to install the server.
pub fn debugger_preview(provider: &'static Provider, settings: &Settings, home: &Path, root: Option<&Path>) -> Preview {
    if provider.id == "typescript-language-server" { offer("js-debug", settings, home, root) } else { preview(provider, settings, home, root) }
}

/// js-debug's `dapDebugServer.js`, as the settings name it: the installed one, or the user's own.
pub(crate) fn js_debug(settings: &Settings) -> Option<PathBuf> {
    settings.providers.get("typescript-language-server")?.debugger.clone().filter(|file| file.is_file())
}

/// The npm package of `provider`, for a server that Lenz installs with npm.
pub fn node_package(provider: &str) -> Option<&'static str> {
    match recipe(provider)? { Recipe::Npm { packages } => packages.first().copied(), _ => None }
}

/// The preview names each word so it pastes into the user's shell as one word, fish included (it is shown, never run:
/// the installer runs its argv directly).
fn quote(value: &str) -> String { lenz_content::open::shell_word(value) }

/// Stream a bounded amount of output while draining both pipes. Cancellation kills the complete owned group.
fn process(program: &Path, args: &[String], env: &[(String,String)], dir: &Path, cancel: &AtomicBool, timeout: Duration, output: &mut dyn FnMut(&str)) -> Result<(), String> {
    process_watched(program, args, env, dir, cancel, timeout, output, &mut || {})
}

/// The same, calling `tick` every 20 ms while it runs.
#[allow(clippy::too_many_arguments)]
fn process_watched(program: &Path, args: &[String], env: &[(String,String)], dir: &Path, cancel: &AtomicBool, timeout: Duration, output: &mut dyn FnMut(&str), tick: &mut dyn FnMut()) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) { return Err("Installation cancelled".into()); }
    let mut command = Command::new(program);
    command.args(args).envs(env.iter().map(|(k,v)| (k,v))).current_dir(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = super::runtime::spawn(&mut command).map_err(|why| format!("Cannot start {}: {why}", program.display()))?;
    let (tx, rx) = std::sync::mpsc::sync_channel(8);
    let mut readers = Vec::new();
    for pipe in [child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>), child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)].into_iter().flatten() {
        let tx = tx.clone();
        readers.push(std::thread::spawn(move || {
            let mut pipe = pipe;
            let mut buffer = [0; 2048];
            while let Ok(n) = pipe.read(&mut buffer) { if n == 0 || tx.send(buffer[..n].to_vec()).is_err() { break; } }
        }));
    }
    drop(tx);
    let (start, mut kept) = (Instant::now(), 0usize);
    let result = loop {
        for chunk in rx.try_iter().take(16) {
            let n = chunk.len().min(OUTPUT_LIMIT.saturating_sub(kept));
            if n > 0 { output(&String::from_utf8_lossy(&chunk[..n]).chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).collect::<String>()); kept += n; }
        }
        if cancel.load(Ordering::Relaxed) { break Err("Installation cancelled".into()); }
        if start.elapsed() > timeout { break Err("Installer timed out".into()); }
        match child.try_wait() {
            Ok(Some(status)) => break if status.success() { Ok(()) } else { Err(format!("Installer exited with {status}")) },
            Err(why) => break Err(format!("Cannot wait for installer: {why}")),
            Ok(None) => { tick(); std::thread::sleep(Duration::from_millis(20)); }
        }
    };
    super::kill_group(&mut child); let _ = child.wait();
    // A child may leave descendants holding pipes; killing its group closes those too.
    for chunk in rx.iter() {
        let n = chunk.len().min(OUTPUT_LIMIT.saturating_sub(kept));
        if n > 0 { output(&String::from_utf8_lossy(&chunk[..n]).chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).collect::<String>()); kept += n; }
    }
    for reader in readers { let _ = reader.join(); }
    result
}

/// Execute only a previously previewed recipe. Keep the returned lock until the validated launch is persisted.
pub fn run(plan: &Plan, cancel: &AtomicBool, progress: &mut Progress) -> Result<Done, String> {
    std::fs::create_dir_all(&plan.directory).map_err(|e| format!("Cannot create managed server directory: {e}"))?;
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(plan.directory.join(LOCK)).map_err(|e|format!("Cannot open installer lock: {e}"))?;
    // A program that another thread starts holds every open file until it runs, a lock let go meanwhile too.
    let mut tries = 0;
    let locked = loop {
        match file.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) if tries < 10 => { tries += 1; std::thread::sleep(Duration::from_millis(20)); }
            locked => break locked,
        }
    };
    locked.map_err(|e| match e {
        std::fs::TryLockError::WouldBlock => "An installation is already running for this provider in another Lenz window or process".to_owned(),
        std::fs::TryLockError::Error(e) => format!("Cannot lock managed server directory: {e}"),
    })?;
    let lock = InstallLock { _file: file };
    let Recipe::Npm { packages } = plan.recipe else { return Ok(Done { note: toolchains::run(plan, cancel, progress)?, lock }) };
    let output = &mut *progress.text;
    output("Checking Node.js runtime…\n");
    let mut version = String::new();
    process(&plan.runtime, &["--version".into()], &plan.env, &plan.directory, cancel, Duration::from_secs(10), &mut |chunk| { version.push_str(chunk); output(chunk); })?;
    let version = version.trim().strip_prefix('v').ok_or("Selected runtime did not report a Node.js version")?;
    if version.split('.').count() != 3 || !version.split('.').all(|part| part.parse::<u32>().is_ok()) { return Err("Selected runtime did not report a Node.js version".into()); }
    output("Downloading and installing the selected npm package…\n");
    let (program, args) = npm(&plan.manager, &plan.runtime, &plan.args);
    process(program, &args, &plan.env, &plan.directory, cancel, Duration::from_secs(15 * 60), output)
        .map_err(|why| format!("{why}. npm must work with the selected Node.js runtime"))?;
    let canonical = std::fs::canonicalize(&plan.executable).map_err(|_| "Installed server executable was not created")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(&canonical).map_err(|_| "Cannot inspect installed executable")?.permissions().mode() & 0o111 == 0 { return Err("Installed server is not executable".into()); }
    }
    let root = std::fs::canonicalize(&plan.directory).map_err(|_| "Managed server directory disappeared")?;
    if !canonical.starts_with(root) { return Err("Installed executable points outside its managed directory".into()); }
    let (package, expected) = packages.first().and_then(|package| package.rsplit_once('@')).ok_or("Invalid curated package version")?;
    if super::provider::package_version(&plan.executable, package).as_deref() != Some(expected) { return Err("Installed server package identity/version failed validation".into()); }
    // Validate with Node's syntax checker: no protocol session and no workspace/project code is run.
    output("Validating installed server…\n");
    process(&plan.runtime, &["--check".into(), canonical.display().to_string()], &plan.env, &plan.directory, cancel, Duration::from_secs(10), output)?;
    Ok(Done { lock, note: None })
}

/// Merge only the validated executable/runtime into the latest file. Refuse a changed target provider.
pub fn persist(plan: &Plan, file: &Path, expected: &Settings, cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) { return Err("Installation cancelled; provider settings were not changed".into()); }
    super::provider::update_settings(file, plan.provider, "installed language server", |provider| {
        let current: super::provider::ProviderSettings = serde_json::from_value(serde_json::Value::Object(provider.clone()))
            .map_err(|e| format!("Invalid provider settings: {e}"))?;
        // Only what is written below: the rest may change meanwhile, and stays as it is.
        let written = |p: &super::provider::ProviderSettings| {
            if plan.debugger { return (p.debugger.clone(), None, Vec::new()) }
            let env = if matches!(plan.recipe, Recipe::Download(_)) { Vec::new() } else { ["PATH", "GEM_HOME", "GEM_PATH"].map(|key| p.env.get(key).cloned()).into() };
            (p.executable.clone(), p.node.clone(), env)
        };
        if written(&current) != written(&expected.providers.get(plan.provider).cloned().unwrap_or_default()) {
            return Err(format!("The settings of {} changed during the installation; its files were kept, the settings were not replaced", plan.provider));
        }
        if cancel.load(Ordering::Relaxed) { return Err("Installation cancelled; provider settings were not changed".into()); }
        provider.insert(if plan.debugger { "debugger" } else { "executable" }.into(), serde_json::json!(plan.executable));
        // A download runs as it is, in the user's own environment.
        if matches!(plan.recipe, Recipe::Download(_)) { return Ok(()); }
        let env = provider.entry("env").or_insert_with(|| serde_json::json!({})).as_object_mut().ok_or("Provider env must be an object")?;
        if let Some((_, path)) = plan.env.iter().find(|(key,_)| key == "PATH") { env.insert("PATH".into(), serde_json::json!(path)); }
        if matches!(plan.recipe, Recipe::Gem { .. }) {
            for key in ["GEM_HOME", "GEM_PATH"] {
                if let Some((_, value)) = plan.env.iter().find(|(k,_)| k == key) { env.insert(key.into(), serde_json::json!(value)); }
            }
        }
        if plan.provider == "pyright" && !provider.contains_key("node") { provider.insert("node".into(), serde_json::json!(plan.runtime)); }
        Ok(())
    })?;
    toolchains::tidy(plan);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn preview_words_paste_as_one_word_in_posix_shells_and_fish() {
        // fish reads `\\` inside single quotes as one backslash: a path ending in one would join the next word
        assert_eq!(super::quote(r"C:\tools\"), r"'C:'\\'tools'\\''");
        assert_eq!(super::quote("it's"), r"'it'\''s'");
        assert_eq!(super::quote("plain"), "'plain'");
    }
}
