//! Managed server recipes using an existing Ruby or Go toolchain, and the debuggers that Lenz downloads.
use super::*;
use crate::run_config::environment::{Takes, of_server};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Toolchain { Node, Ruby, Go, Download(&'static Download) }

const RUBY_VERSION: &str = "0.26.11";
const GOPLS_VERSION: &str = "v0.24.0";
/// A debugger that Lenz downloads: where it is, and the SHA-256 of that very file.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Download {
    name: &'static str,
    url: &'static str,
    sha256: &'static str,
    /// An archive (`.tar.gz`): the folder it is unpacked to, and the file in it that is started.
    unpacked: Option<(&'static str, &'static str)>,
    /// What it is for, as the dialog says it.
    about: &'static str,
}

static JAVA_DEBUG: Download = Download {
    name: "java-debug",
    url: "https://repo1.maven.org/maven2/com/microsoft/java/com.microsoft.java.debug.plugin/0.53.1/com.microsoft.java.debug.plugin-0.53.1.jar",
    sha256: "4f4778d452a6a0665536f43ce4e32403a24be6593336b80dc85a322912859e24",
    unpacked: None,
    about: "Microsoft's java-debug (3 MB) debugs Java programs and tests inside Eclipse JDT LS. Running and testing do not need it.",
};

static JS_DEBUG: Download = Download {
    name: "js-debug",
    url: "https://github.com/microsoft/vscode-js-debug/releases/download/v1.151.0/js-debug-dap-v1.151.0.tar.gz",
    sha256: "e106f4b93e28240a6d02587709c9b243b866f0fa4a2db3fc44d6e7f69bef27d4",
    unpacked: Some(("1.151.0", "js-debug/src/dapDebugServer.js")),
    about: "Microsoft's js-debug (1.3 MB) debugs JavaScript and TypeScript programs and tests in Node 20 or newer. Running and testing do not need it, nor does debugging in Bun.",
};

/// Whether `provider`'s languages have a debugger that Lenz downloads.
pub(super) fn has_debugger(provider: &str) -> bool { matches!(provider, "jdtls" | "typescript-language-server") }

/// The debugger of `provider`'s languages. `None` for Java without a JDT LS: how to install that comes first.
pub(super) fn debugger(provider: &'static Provider, settings: &Settings, home: &Path) -> Option<Preview> {
    match provider.id {
        "jdtls" => {
            let launch = settings.launch(provider);
            find_executable(&launch.executable, launch.path().or(std::env::var_os("PATH").as_deref()))?;
            Some(offer(&JAVA_DEBUG, provider, settings, home))
        }
        "typescript-language-server" => Some(offer(&JS_DEBUG, provider, settings, home)),
        _ => None,
    }
}

fn offer(download: &'static Download, provider: &'static Provider, settings: &Settings, home: &Path) -> Preview {
    let launch = settings.launch(provider);
    let inherited = std::env::var_os("PATH");
    let directory = home.join(download.name);
    let (destination, executable) = match download.unpacked {
        Some((folder, file)) => (directory.join(folder), directory.join(folder).join(file)),
        None => (directory.clone(), directory.join(file_name(download))),
    };
    let curl = find_executable(Path::new("curl"), launch.path().or(inherited.as_deref()));
    // Another version that Lenz downloaded is Lenz's to replace.
    let custom = settings.providers.get(provider.id).and_then(|p| p.debugger.as_ref()).is_some_and(|p| !p.starts_with(&directory));
    let disabled = if !cfg!(unix) { Some(format!("Managed installation currently requires Unix. Download the file yourself and name it as `debugger` for {} in providers.json.", provider.id)) }
        else if custom { Some(format!("A debugger of your own is configured. Remove `debugger` for {} from providers.json before using managed installation.", provider.id)) }
        else if curl.is_none() { Some("Install curl first, then reopen this dialog.".into()) }
        else { None };
    let args: Vec<String> = ["--fail", "--silent", "--show-error", "--location", "--proto", "=https", "--output"].map(str::to_owned).into_iter()
        .chain([part(&directory, download).display().to_string(), download.url.into()]).collect();
    let command = std::iter::once(curl.as_ref().map_or_else(|| "curl".into(), |p| quote(&p.display().to_string()))).chain(args.iter().map(|a| quote(a))).collect::<Vec<_>>().join(" ");
    let command = format!("{command}\nDestination: {}\nSHA-256: {}\n\n{} No sudo or project manifest changes.", destination.display(), download.sha256, download.about);
    let plan = curl.map(|curl| Plan { provider: provider.id, runtime: curl.clone(), manager: curl, args, env: launch.env, directory, executable, package: download.name, toolchain: Toolchain::Download(download) });
    Preview { name: download.name, command, disabled, plan }
}

fn file_name(download: &Download) -> &'static str { download.url.rsplit('/').next().unwrap_or(download.name) }

/// Where a download is until it is checked.
fn part(directory: &Path, download: &Download) -> PathBuf { directory.join(file_name(download)).with_extension("part") }

fn fetch(download: &Download, plan: &Plan, cancel: &AtomicBool, output: &mut dyn FnMut(&str)) -> Result<(), String> {
    let part = part(&plan.directory, download);
    output("Downloading…\n");
    let kept = process(&plan.manager, &plan.args, &plan.env, &plan.directory, cancel, Duration::from_secs(15 * 60), output).and_then(|()| {
        output("Checking the file…\n");
        let bytes = std::fs::read(&part).map_err(|e| format!("Cannot read the download: {e}"))?;
        if crate::index_cache::digest(&bytes) != download.sha256 { return Err("What came is not the file Lenz expects (its SHA-256 differs)".into()); }
        let Some((folder, file)) = download.unpacked else {
            return std::fs::rename(&part, &plan.executable).map_err(|e| format!("Cannot keep the download: {e}"));
        };
        output("Unpacking it…\n");
        unpack(bytes, &plan.directory.join(folder), file, cancel)
    });
    // Unpacked or not, it is of no more use.
    if kept.is_err() || download.unpacked.is_some() { let _ = std::fs::remove_file(&part); }
    kept
}

/// Unpacks `bytes` (a `.tar.gz`) as `folder`, whole or not at all: `file` must be in it, and what `folder` held before
/// goes only when the new one is complete.
fn unpack(bytes: Vec<u8>, folder: &Path, file: &str, cancel: &AtomicBool) -> Result<(), String> {
    use lenz_archive::{Compression, Index, Kind, Limits, MemberKind};
    let (new, old) = (folder.with_extension("new"), folder.with_extension("old"));
    let gone = |folder: &Path| match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Cannot remove {}: {e}", folder.display())),
        _ => Ok(()),
    };
    let cancelled = || cancel.load(Ordering::Relaxed);
    let limits = Limits { max_archive: 32 << 20, max_unpacked: 128 << 20, max_member: 64 << 20, max_members: 10_000 };
    let write = || -> Result<(), String> {
        let why = |e: &dyn std::fmt::Display| format!("Cannot unpack the download: {e}");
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
        if !new.join(file).is_file() { return Err(format!("The download does not hold {file}")); }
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

/// Why nothing is installed for the workspace `root`: the version that the user chose for it brings the server itself.
fn chosen(provider: &Provider, settings: &Settings, root: &Path) -> Option<String> {
    let (environment, Takes::Program(_)) = of_server(provider.id)? else { return None };
    let launch = settings.launch_in(provider, root, None);
    let own = || settings.chosen(environment, root).ok().flatten().map(|_| format!("The {} chosen for this project has a {} of its own, which Lenz uses.", environment.row, provider.executable));
    launch.lacks.or_else(own)
}

pub(super) fn preview(provider: &'static Provider, settings: &Settings, home: &Path, root: Option<&Path>) -> Option<Preview> {
    let (toolchain, runtime_name, manager_name, package) = match provider.id {
        "jdtls" => return debugger(provider, settings, home),
        "ruby-lsp" => (Toolchain::Ruby, "ruby", "gem", "ruby-lsp@0.26.11"),
        "gopls" => (Toolchain::Go, "go", "go", "gopls@v0.24.0"),
        _ => return None,
    };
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
    let args = match toolchain {
        Toolchain::Ruby => vec!["install".into(), "ruby-lsp".into(), "--norc".into(), "--version".into(), RUBY_VERSION.into(), "--install-dir".into(), directory.join("gems").display().to_string(), "--bindir".into(), directory.join("bin").display().to_string(), "--no-document".into(), "--env-shebang".into()],
        Toolchain::Go => vec!["install".into(), format!("golang.org/x/tools/gopls@{GOPLS_VERSION}")],
        Toolchain::Node | Toolchain::Download(_) => return None,
    };
    let mut command = std::iter::once(manager.as_ref().map_or_else(|| manager_name.into(), |p| quote(&p.display().to_string())))
        .chain(args.iter().map(|a| quote(a))).collect::<Vec<_>>().join(" ");
    command.push_str(&format!("\nDestination: {}\nRequires existing {runtime_name}. Downloads dependencies and may compile native code. No sudo or project manifest changes.\n\n{}", directory.display(), provider.setup));
    let plan = runtime.zip(manager).map(|(runtime, manager)| {
        let mut env = launch.env;
        if let Some(bin) = runtime.parent() {
            let inherited = env.iter().find(|(k,_)| k == "PATH").map(|(_,v)| std::ffi::OsString::from(v)).or(inherited);
            if let Ok(path) = std::env::join_paths(std::iter::once(bin.to_owned()).chain(inherited.as_deref().into_iter().flat_map(std::env::split_paths))) {
                env.retain(|(k,_)| k != "PATH"); env.push(("PATH".into(), path.to_string_lossy().into_owned()));
            }
        }
        let mut set = |key: &str, value: String| { env.retain(|(k,_)| k != key); env.push((key.into(), value)); };
        match toolchain {
            Toolchain::Ruby => {
                let gems = directory.join("gems");
                set("GEM_HOME", gems.display().to_string());
                set("GEM_SPEC_CACHE", directory.join("spec-cache").display().to_string());
                let inherited = settings.providers.get(provider.id).and_then(|p| p.env.get("GEM_PATH")).cloned().or_else(|| std::env::var("GEM_PATH").ok());
                if let Some(inherited) = inherited
                    && let Ok(path) = std::env::join_paths(std::iter::once(gems).chain(std::env::split_paths(&inherited))) {
                    set("GEM_PATH", path.to_string_lossy().into_owned());
                }
            }
            Toolchain::Go => {
                for (key, value) in [("GOBIN", directory.join("bin")), ("GOMODCACHE", directory.join("modules")), ("GOCACHE", directory.join("cache"))] { set(key, value.display().to_string()); }
                set("GOWORK", "off".into()); set("GOTOOLCHAIN", "local".into()); set("GOFLAGS", String::new());
            }
            Toolchain::Node | Toolchain::Download(_) => {}
        }
        Plan { provider: provider.id, manager, args, env, directory, executable, runtime, package, toolchain }
    });
    Some(Preview { name: provider.id, command, disabled, plan })
}

pub(super) fn run(plan: &Plan, cancel: &AtomicBool, output: &mut dyn FnMut(&str)) -> Result<(), String> {
    if let Toolchain::Download(download) = plan.toolchain { return fetch(download, plan, cancel, output); }
    output("Checking the selected runtime…\n");
    let version_arg = if plan.toolchain == Toolchain::Go { "version" } else { "--version" };
    let mut version = String::new();
    process(&plan.runtime, &[version_arg.into()], &plan.env, &plan.directory, cancel, Duration::from_secs(10), &mut |chunk| { version.push_str(chunk); output(chunk); })?;
    let expected = if plan.toolchain == Toolchain::Go { "go version go" } else { "ruby " };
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
    match plan.toolchain {
        Toolchain::Ruby => {
            process(&plan.runtime, &["--disable=gems".into(), "-c".into(), executable.display().to_string()], &plan.env, &plan.directory, cancel, Duration::from_secs(10), output)?;
            // Resolve the pinned gem through the exact environment saved for the server.
            let code = format!("spec = Gem::Specification.find_by_name('ruby-lsp', '= {RUBY_VERSION}'); abort('Gem is outside its managed directory') unless File.realpath(spec.full_gem_path).start_with?(ARGV.fetch(0) + File::SEPARATOR); puts spec.version");
            let gems = std::fs::canonicalize(plan.directory.join("gems")).map_err(|_| "Installed gem directory is missing")?;
            process(&plan.runtime, &["-rrubygems".into(), "-e".into(), code, gems.display().to_string()], &plan.env, &plan.directory, cancel, Duration::from_secs(10), &mut |chunk| found.push_str(chunk))?;
            if found.trim() != RUBY_VERSION { return Err("Installed Ruby LSP version failed validation".into()); }
        }
        Toolchain::Go => {
            process(&executable, &["version".into()], &plan.env, &plan.directory, cancel, Duration::from_secs(10), &mut |chunk| found.push_str(chunk))?;
            if !found.lines().any(|line| line.split_whitespace().collect::<Vec<_>>() == ["golang.org/x/tools/gopls", GOPLS_VERSION]) { return Err("Installed gopls version failed validation".into()); }
        }
        Toolchain::Node | Toolchain::Download(_) => return Err("Incorrect installer toolchain".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lenz_archive::{Compression, testing::tar};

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
        let preview = debugger(ts, &settings, &home).unwrap();
        assert_eq!((preview.name, &preview.disabled), ("js-debug", &None));
        let lines: Vec<&str> = preview.command.lines().collect();
        assert_eq!(lines[0], format!("'{}/bin/curl' '--fail' '--silent' '--show-error' '--location' '--proto' '=https' '--output' '{}/js-debug/js-debug-dap-v1.151.0.tar.part' '{}'", d.path().display(), home.display(), JS_DEBUG.url));
        assert_eq!(lines[1], format!("Destination: {}/js-debug/1.151.0", home.display()));
        assert_eq!(lines[2], "SHA-256: e106f4b93e28240a6d02587709c9b243b866f0fa4a2db3fc44d6e7f69bef27d4");
        assert!(lines[4].starts_with("Microsoft's js-debug (1.3 MB) debugs JavaScript and TypeScript programs"), "{lines:?}");
        assert_eq!(preview.plan.unwrap().executable, home.join("js-debug/1.151.0/js-debug/src/dapDebugServer.js"));
        // The user's own is not replaced; an older one of Lenz's is.
        let mut set = |path: PathBuf| { settings.providers.get_mut(ts.id).unwrap().debugger = Some(path); debugger(ts, &settings, &home).unwrap().disabled };
        assert_eq!(set("/own/dapDebugServer.js".into()).unwrap(), "A debugger of your own is configured. Remove `debugger` for typescript-language-server from providers.json before using managed installation.");
        assert_eq!(set(home.join("js-debug/1.140.0/js-debug/src/dapDebugServer.js")), None);
        // The server has a dialog of its own, and a language without a debugger to download has none for it.
        assert_eq!(super::super::preview(ts, &settings, &home, None).name, ts.id);
        assert!(debugger(provider("gopls"), &settings, &home).is_none() && !has_debugger("gopls"));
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
        assert_eq!((debugger(java, &settings, &home).is_none(), super::super::preview(java, &settings, &home, None).name), (true, "jdtls"));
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
        let plan = debugger(provider("typescript-language-server"), &settings, &d.path().join("servers")).unwrap().plan.unwrap();
        let mut said = String::new();
        let why = super::super::run(&plan, &AtomicBool::new(false), &mut |s| said.push_str(s)).unwrap_err();
        assert_eq!(why, "What came is not the file Lenz expects (its SHA-256 differs)");
        assert_eq!((said.as_str(), files(&plan.directory)), ("Downloading…\nChecking the file…\n", vec![".lenz-install.lock".to_owned()]));
    }

    #[test]
    fn js_debug_is_unpacked_whole_or_not_at_all() {
        let d = tempfile::tempdir().unwrap();
        let (folder, server) = (d.path().join("1.151.0"), "js-debug/src/dapDebugServer.js");
        let go = |bytes: Vec<u8>| unpack(bytes, &folder, server, &AtomicBool::new(false));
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
        let plan = debugger(provider("typescript-language-server"), &settings, &d.path().join("servers")).unwrap().plan.unwrap();
        let cancel = AtomicBool::new(false);
        let lock = super::super::run(&plan, &cancel, &mut |_| {}).unwrap();
        assert_eq!(files(&plan.directory), [".lenz-install.lock", "1.151.0"]);
        let file = d.path().join("providers.json");
        std::fs::write(&file, serde_json::json!({ "providers": settings.providers }).to_string()).unwrap();
        super::super::persist(&plan, &file, &settings, &cancel).unwrap();
        drop(lock);
        let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved["providers"]["typescript-language-server"]["debugger"], serde_json::json!(plan.executable));
        assert!(plan.executable.is_file());
    }
}
