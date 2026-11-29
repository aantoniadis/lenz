//! Existing language-server runtimes. Probing and discovery run only on request, on session workers.
use std::path::{Path, PathBuf};
use super::{java, provider};

/// Starts `command`, again a few times while its program is "Text file busy" (ETXTBSY): a file Lenz Code or an
/// installer has just written stays open for writing in any child another thread forked meanwhile, until that child
/// execs. Every other error is returned at once.
pub fn spawn(command: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    retry_busy(|| command.spawn(), std::thread::sleep)
}

/// `attempt` up to five times while it fails with ETXTBSY, waiting 15, 30, 60 then 120 ms (225 ms in all) between.
fn retry_busy<T>(mut attempt: impl FnMut() -> std::io::Result<T>, mut wait: impl FnMut(std::time::Duration)) -> std::io::Result<T> {
    let mut delay = std::time::Duration::from_millis(15);
    for _ in 1..5 {
        match attempt() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => wait(delay),
            done => return done,
        }
        delay *= 2;
    }
    attempt()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Java,
    PyrightNode,
    /// An existing Node runtime, including before its managed server has been installed.
    Node(&'static str),
}

impl Kind {
    pub fn label(self) -> &'static str { match self { Self::Java => "Java", Self::PyrightNode | Self::Node(_) => "Node.js" } }
    pub fn input_label(self) -> &'static str { match self { Self::Java => "Java executable / JDK folder", Self::PyrightNode | Self::Node(_) => "Node.js executable / install folder" } }
    pub fn provider(self) -> &'static str { match self { Self::Java => "jdtls", Self::PyrightNode => "pyright", Self::Node(provider) => provider } }
}

#[derive(Default)]
pub struct Runtime {
    pub kind: Kind,
    pub configured: Option<PathBuf>,
    pub candidates: Vec<PathBuf>,
    pub message: String,
}

impl Runtime {
    /// What the chooser is for: "Java runtime for Eclipse JDT LS".
    pub fn title(&self) -> String {
        let server = provider::PROVIDERS.iter().find(|p| p.id == self.kind.provider()).map_or("the language server", |p| p.name);
        format!("{} runtime for {server}", self.kind.label())
    }

    /// Each choice's name, where it lives (shown beside it, dimmer) and what it saves (`None`: automatic).
    /// Choosing one saves it and restarts the server. The entered path leads once something is typed; the runtime in
    /// use says so.
    pub fn choices(&self, input: &str) -> Vec<(String, Option<String>, Option<PathBuf>)> {
        let in_use = |path: Option<&PathBuf>| if path == self.configured.as_ref() { " · in use" } else { "" };
        let entered = input.trim();
        let mut choices = Vec::new();
        if !entered.is_empty() {
            choices.push(("Use the entered path".to_owned(), None, Some(PathBuf::from(entered))));
        }
        choices.push((format!("Automatic{}", in_use(None)), Some(format!("the first {} on PATH", self.kind.label())), None));
        choices.extend(self.candidates.iter().map(|p| (format!("{}{}", runtime_name(p), in_use(Some(p))), runtime_location(p), Some(p.clone()))));
        choices
    }
}

/// The folder a runtime's install folder is in (`/usr/lib/jvm`), the home folder shown as `~`.
fn runtime_location(path: &Path) -> Option<String> {
    let name = runtime_name(path);
    Some(shown_path(path.ancestors().find(|a| a.file_name().is_some_and(|n| n.to_string_lossy() == name))?.parent()?))
}

/// `path` with the home folder shown as `~`.
pub fn shown_path(path: &Path) -> String {
    let home = lenz_content::dirs::home().map(PathBuf::from).filter(|h| h.components().count() > 1);
    match home.and_then(|h| path.strip_prefix(&h).ok().map(Path::to_owned)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// A runtime's short name: its install folder (`java-21-openjdk` for `/usr/lib/jvm/java-21-openjdk/bin/java`, and
/// `temurin-21.jdk` for macOS's `…/temurin-21.jdk/Contents/Home/bin/java`).
fn runtime_name(path: &Path) -> String {
    let mut folder = path.parent().filter(|p| p.file_name().is_some_and(|n| n == "bin")).and_then(Path::parent).or(path.parent());
    if let Some(home) = folder.filter(|f| f.ends_with("Contents/Home")) { folder = home.parent().and_then(Path::parent); }
    folder.and_then(Path::file_name).map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

pub fn configured(kind: Kind, settings: &provider::Settings) -> Option<PathBuf> {
    let settings = settings.providers.get(kind.provider())?;
    match kind {
        Kind::Java => settings.args.as_deref().and_then(java::configured),
        Kind::PyrightNode | Kind::Node(_) => settings.node.clone(),
    }
}

pub fn discover(kind: Kind, current: Option<PathBuf>) -> Vec<PathBuf> {
    match kind {
        Kind::Java => java::discover(current),
        Kind::PyrightNode | Kind::Node(_) => {
            let mut homes = Vec::new();
            if let Some(home) = std::env::var_os("MISE_DATA_DIR") {
                homes.push(PathBuf::from(home).join("installs/node"));
            }
            if let Some(home) = std::env::var_os("XDG_DATA_HOME") {
                homes.push(PathBuf::from(home).join("mise/installs/node"));
            }
            if let Some(home) = lenz_content::dirs::home() {
                let home = PathBuf::from(home);
                homes.extend([home.join(".local/share/mise/installs/node"), home.join(".nvm/versions/node")]);
            }
            if let Some(home) = std::env::var_os("NVM_DIR") {
                homes.push(PathBuf::from(home).join("versions/node"));
            }
            discover_node(current, std::env::var_os("PATH").as_deref(), &homes, kind == Kind::PyrightNode)
        },
    }
}

pub fn save(kind: Kind, file: &Path, path: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    match kind {
        Kind::Java => java::save(file, path),
        Kind::PyrightNode | Kind::Node(_) => {
            if kind != Kind::PyrightNode && super::installer::node_package(kind.provider()).is_none() { return Err("This provider does not use Node.js".into()); }
            let path = path.as_deref().map(node_path).transpose()?;
            if let Some(path) = &path {
                let version = version(path, "--version")?;
                let components: Vec<_> = version.strip_prefix('v').unwrap_or("").split('.').collect();
                if components.len() != 3 || !components.iter().all(|part| part.parse::<u32>().is_ok()) {
                    return Err(format!("{} did not report a Node.js version (expected vMAJOR.MINOR.PATCH): {version}", path.display()));
                }
            }
            provider::update_settings(file, kind.provider(), "Node.js", |provider| {
                if let Some(path) = &path {
                    let custom = provider.get("executable").and_then(serde_json::Value::as_str)
                        .is_some_and(|name| name != "pyright-langserver");
                    if kind == Kind::PyrightNode && !custom && !path.parent().is_some_and(|bin| bin.join(server_name()).is_file()) {
                        return Err(format!("Pyright is not installed beside this Node.js executable ({}). Choose an existing Node.js installation containing Pyright, or use Install Language Server to install a managed Pyright, then choose its Node.js runtime.", path.display()));
                    }
                    provider.insert("node".into(), serde_json::json!(path));
                } else {
                    provider.remove("node");
                }
                serde_json::from_value::<provider::ProviderSettings>(serde_json::Value::Object(provider.clone()))
                    .map_err(|e| format!("Invalid Pyright provider settings: {e}"))?;
                Ok(())
            })?;
            Ok(path)
        },
    }
}

fn node_name() -> &'static str { if cfg!(windows) { "node.exe" } else { "node" } }
fn server_name() -> &'static str { if cfg!(windows) { "pyright-langserver.cmd" } else { "pyright-langserver" } }

fn node_path(path: &Path) -> Result<PathBuf, String> {
    let path = if path.is_dir() { path.join("bin").join(node_name()) } else { path.to_owned() };
    if !path.is_file() || path.file_name() != Some(std::ffi::OsStr::new(node_name())) {
        return Err(format!("Choose an existing Node.js executable ({}) or install folder: {}", node_name(), path.display()));
    }
    // Keep the bin folder of a symlinked node: this is where its matching server is installed.
    let parent = path.parent().unwrap_or(Path::new(".")).canonicalize()
        .map_err(|e| format!("Cannot open Node.js folder: {e}"))?;
    parent.to_str().ok_or("Node.js path must be valid UTF-8")?;
    std::env::join_paths([&parent]).map_err(|_| "Node.js folder cannot be represented in PATH")?;
    Ok(parent.join(node_name()))
}

fn discover_node(current: Option<PathBuf>, path: Option<&std::ffi::OsStr>, homes: &[PathBuf], require_server: bool) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut identities = Vec::new();
    let mut add = |path: PathBuf| {
        if paths.len() < 64
            && let Ok(path) = node_path(&path)
            && (!require_server || path.parent().is_some_and(|bin| bin.join(server_name()).is_file()))
            && let Ok(identity) = path.canonicalize()
            && !identities.contains(&identity)
        {
            identities.push(identity);
            paths.push(path);
        }
    };
    if let Some(current) = current { add(current); }
    if let Some(path) = path {
        for bin in std::env::split_paths(path).filter(|p| p.is_absolute()).take(256) { add(bin.join(node_name())); }
    }
    for home in homes {
        if let Ok(entries) = std::fs::read_dir(home) {
            let mut entries: Vec<_> = entries.take(256).filter_map(Result::ok).map(|e| e.path()).collect();
            entries.sort();
            for entry in entries { add(entry.join("bin").join(node_name())); }
        }
    }
    paths
}

/// Where a version is asked outside any project: the filesystem root, which only its administrator can write to, so
/// that a version manager's shim (rustup, mise, pyenv) does not read a project's toolchain files to choose what runs.
pub const NEUTRAL: &str = "/";

/// Bounded stdout and stderr, without shell startup files or a long-lived version process; asked outside any project.
pub fn version(path: &Path, flag: &str) -> Result<String, String> {
    version_in(path, flag, &[], Some(Path::new(NEUTRAL)))
}

pub fn version_in(path: &Path, flag: &str, env: &[(String, String)], cwd: Option<&Path>) -> Result<String, String> {
    version_args_in(path, &[flag], env, cwd)
}

pub fn version_args_in(path: &Path, args: &[&str], env: &[(String, String)], cwd: Option<&Path>) -> Result<String, String> {
    run_args_in(path, args, env, cwd, std::time::Duration::from_secs(3))
}

/// `path args` with bounded output, given at most `timeout`: its output, or why it failed with that output.
pub fn run_args_in(path: &Path, args: &[&str], env: &[(String, String)], cwd: Option<&Path>, timeout: std::time::Duration) -> Result<String, String> {
    let flags = args.join(" ");
    use std::{io::Read, process::{Command, Stdio}, time::{Duration, Instant}};
    let mut command = Command::new(path);
    command.args(args).envs(env.iter().map(|(key, value)| (key, value))).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(cwd) = cwd { command.current_dir(cwd); }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = spawn(&mut command).map_err(|e| format!("Cannot run {} {flags}: {e}", path.display()))?;
    fn capture(mut pipe: impl Read + Send + 'static) -> std::sync::mpsc::Receiver<Vec<u8>> {
        let (send, recv) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let mut output = Vec::new();
            let mut truncated = false;
            let mut buffer = [0; 4096];
            while let Ok(count) = pipe.read(&mut buffer) {
                if count == 0 { break; }
                let kept = count.min(8192 - output.len());
                output.extend_from_slice(&buffer[..kept]);
                truncated |= kept < count;
            }
            if truncated { output.extend_from_slice(b"\n[output truncated]\n"); }
            let _ = send.send(output);
        });
        recv
    }
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        super::kill_group(&mut child);
        let _ = child.wait();
        return Err("Cannot capture runtime version output".into());
    };
    let stdout = capture(stdout);
    let stderr = capture(stderr);
    let deadline = Instant::now() + timeout;
    let result = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Err(e) => break Err(e.to_string()),
            _ if Instant::now() >= deadline => break Err(format!("{} {flags} did not finish within {} seconds", path.display(), timeout.as_secs())),
            _ => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    super::kill_group(&mut child);
    let _ = child.wait();
    let output: Vec<_> = [stdout, stderr].into_iter().flat_map(|pipe| pipe.recv_timeout(Duration::from_millis(100)).unwrap_or_default()).collect();
    let text = String::from_utf8_lossy(&output);
    let mut text = text.lines().map(|line| lenz_content::display::display_line(line).0).collect::<Vec<_>>().join("\n");
    let mut end = text.len().min(16384);
    while !text.is_char_boundary(end) { end -= 1; }
    text.truncate(end);
    let text = text.trim().to_owned();
    match result? {
        status if status.success() => Ok(text),
        status => Err(format!("{} {flags} failed: {status}\n{text}", path.display())),
    }
}

/// `path args` in `cwd` given `input` on stdin, within `timeout`: what it printed, or why it failed with the start of
/// its error output. Its own process group, killed afterwards (a formatter's helpers too).
pub fn run_with_input(path: &Path, args: &[String], input: &str, cwd: &Path, timeout: std::time::Duration) -> Result<String, String> {
    run_accepting(path, args, input, cwd, timeout, &[0])
}

/// As [`run_with_input`], with the exit codes that mean it worked (a linter exits 1 when it reports problems).
pub fn run_accepting(path: &Path, args: &[String], input: &str, cwd: &Path, timeout: std::time::Duration, success: &[i32]) -> Result<String, String> {
    run_with_input_env(path, args, input, cwd, timeout, success, &[])
}

/// As [`run_accepting`], with variables `env` added to the reader's environment.
pub fn run_with_input_env(path: &Path, args: &[String], input: &str, cwd: &Path, timeout: std::time::Duration, success: &[i32], env: &[(String, String)]) -> Result<String, String> {
    use std::{io::{Read, Write}, process::{Command, Stdio}, time::{Duration, Instant}};
    let mut command = Command::new(path);
    command.args(args).envs(env.iter().map(|(k, v)| (k, v))).current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = spawn(&mut command).map_err(|e| format!("cannot run {}: {e}", path.display()))?;
    let (Some(mut stdin), Some(mut stdout), Some(mut stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        super::kill_group(&mut child);
        let _ = child.wait();
        return Err("cannot connect to its input and output".into());
    };
    // Written and read on threads of their own, so a large text cannot block both ends.
    let input = input.to_owned();
    let writer = std::thread::spawn(move || { let _ = stdin.write_all(input.as_bytes()); });
    let (out_tx, out_rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || { let mut bytes = Vec::new(); let _ = stdout.read_to_end(&mut bytes); let _ = out_tx.send(bytes); });
    let (err_tx, err_rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || { let mut bytes = Vec::new(); let _ = (&mut stderr).take(16384).read_to_end(&mut bytes); let _ = err_tx.send(bytes); });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Err(e) => break Err(e.to_string()),
            _ if Instant::now() >= deadline => break Err(format!("it did not finish within {} seconds", timeout.as_secs())),
            _ => std::thread::sleep(Duration::from_millis(5)),
        }
    };
    super::kill_group(&mut child);
    let _ = child.wait();
    let _ = writer.join();
    let status = status?;
    let errors = String::from_utf8_lossy(&err_rx.recv_timeout(Duration::from_millis(500)).unwrap_or_default()).lines()
        .map(str::trim).filter(|l| !l.is_empty()).take(4).map(|l| lenz_content::display::display_line(l).0).collect::<Vec<_>>().join(" | ");
    if !status.code().is_some_and(|c| success.contains(&c)) {
        return Err(if errors.is_empty() { status.to_string() } else { errors });
    }
    let output = out_rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "its output did not end".to_owned())?;
    String::from_utf8(output).map_err(|_| "it printed text that is not UTF-8".into())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::os::unix::fs::PermissionsExt;

    fn node(dir: &Path, body: &str) -> PathBuf {
        let bin = dir.join("Node with spaces/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let node = bin.join("node");
        publish(&node, &format!("#!/bin/sh\n{body}\n"));
        std::fs::write(bin.join("pyright-langserver"), "#!/usr/bin/env node\n").unwrap();
        node
    }

    fn publish(path: &Path, script: &str) {
        let temporary = path.with_extension("new");
        // Keep writable script descriptors out of children spawned by parallel tests.
        assert!(std::process::Command::new("/bin/sh")
            .args(["-c", "printf '%s' \"$1\" > \"$2\"", "fixture", script])
            .arg(&temporary).status().unwrap().success());
        std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(temporary, path).unwrap();
    }

    fn busy<T>() -> std::io::Result<T> { Err(std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy)) }

    #[test]
    fn busy_starts_are_retried_with_backoff_and_other_errors_are_not() {
        let (mut tries, mut waited) = (0, Vec::new());
        let started = retry_busy(|| { tries += 1; if tries < 3 { busy() } else { Ok(tries) } }, |d| waited.push(d.as_millis()));
        assert_eq!((started.unwrap(), waited), (3, vec![15, 30]));
        let (mut tries, mut waited) = (0, Vec::new());
        let error = retry_busy(|| { tries += 1; busy::<()>() }, |d| waited.push(d.as_millis())).unwrap_err();
        assert_eq!((error.kind(), tries, waited), (std::io::ErrorKind::ExecutableFileBusy, 5, vec![15, 30, 60, 120]));
        let mut tries = 0;
        let error = retry_busy(|| { tries += 1; Err::<(), _>(std::io::Error::from(std::io::ErrorKind::NotFound)) }, |_| panic!("no wait")).unwrap_err();
        assert_eq!((error.kind(), tries), (std::io::ErrorKind::NotFound, 1));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_script_still_open_for_writing_starts_once_it_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("server");
        let mut file = std::fs::File::create(&script).unwrap();
        std::io::Write::write_all(&mut file, b"#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut command = std::process::Command::new(&script);
        command.stdin(std::process::Stdio::null());
        assert_eq!(command.spawn().unwrap_err().kind(), std::io::ErrorKind::ExecutableFileBusy, "busy while open for writing");
        let closer = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(40)); drop(file); });
        assert!(spawn(&mut command).unwrap().wait().unwrap().success());
        closer.join().unwrap();
    }

    #[test]
    fn node_save_and_reset_preserve_original_launch_and_unknown_settings() {
        let dir = tempfile::tempdir().unwrap();
        let node = node(dir.path(), "test \"$1\" = --version && echo v26.8.1");
        let file = dir.path().join("providers.json");
        let mut expected = json!({"extra":true,"providers":{"pyright":{"args":["--stdio","--keep"],"env":{"PATH":"/old/bin","KEEP":"yes"},"settings":{"future":42}},"other":{"unknown":true}}});
        std::fs::write(&file, expected.to_string()).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert_eq!(save(Kind::PyrightNode, &file, Some(node.parent().unwrap().parent().unwrap().into())).unwrap(), Some(node.clone()));
        expected["providers"]["pyright"]["node"] = json!(node);
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap(), expected);
        assert_eq!(configured(Kind::PyrightNode, &provider::Settings::read(&file)), Some(node));
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o640);
        save(Kind::PyrightNode, &file, None).unwrap();
        expected["providers"]["pyright"].as_object_mut().unwrap().remove("node");
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap(), expected);
    }

    #[test]
    fn node_validation_and_malformed_settings_do_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let node = node(dir.path(), "echo v26.8.1");
        let file = dir.path().join("providers.json");
        for text in ["{", "[]", r#"{"providers":[]}"#, r#"{"providers":{"pyright":[]}}"#, r#"{"providers":{"pyright":{"args":[1]}}}"#] {
            std::fs::write(&file, text).unwrap();
            assert!(save(Kind::PyrightNode, &file, Some(node.clone())).is_err());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        }
        std::fs::write(&file, "{}").unwrap();
        assert!(save(Kind::PyrightNode, &file, Some(dir.path().join("missing"))).is_err());
        std::fs::remove_file(node.parent().unwrap().join("pyright-langserver")).unwrap();
        let error = save(Kind::PyrightNode, &file, Some(node)).unwrap_err();
        assert!(error.contains("Pyright") && error.contains("install"), "{error}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}");
    }
    #[test]
    fn runtime_versions_capture_stdout_and_stderr_with_bounded_output() {
        let dir = tempfile::tempdir().unwrap();
        let node = node(dir.path(), "printf 'v26.8.1\n'; printf 'runtime detail\n' >&2");
        let output = version(&node, "--version").unwrap();
        assert!(output.contains("v26.8.1") && output.contains("runtime detail"), "{output}");
        publish(&node, "#!/bin/sh\nyes x | head -c 100000\n");
        assert!(version(&node, "--version").unwrap().len() <= 16384);
    }

    #[test]
    fn node_timeout_and_failed_version_leave_settings_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let node = node(dir.path(), "sleep 30");
        let file = dir.path().join("providers.json");
        std::fs::write(&file, "{}").unwrap();
        let start = std::time::Instant::now();
        let error = save(Kind::PyrightNode, &file, Some(node.clone())).unwrap_err();
        assert!(error.contains("3 seconds"), "{error}");
        assert!(start.elapsed() < std::time::Duration::from_secs(6));
        publish(&node, "#!/bin/sh\necho incompatible >&2; exit 13\n");
        let error = save(Kind::PyrightNode, &file, Some(node)).unwrap_err();
        assert!(error.contains("failed") && error.contains("incompatible"), "{error}");
        assert_eq!(std::fs::read_to_string(file).unwrap(), "{}");
    }

    #[test]
    fn node_discovery_finds_existing_installs_and_deduplicates_paths() {
        let dir = tempfile::tempdir().unwrap();
        let first = node(&dir.path().join("mise/26.8.1"), "echo v26.8.1");
        let second = node(&dir.path().join("nvm/v24.0.0"), "echo v24.0.0");
        let missing = node(&dir.path().join("mise/26.10.0"), "echo v26.10.0");
        std::fs::remove_file(missing.parent().unwrap().join("pyright-langserver")).unwrap();
        // A manager's version directories contain bin/node directly.
        let homes = [dir.path().join("mise"), dir.path().join("nvm")];
        for executable in [&first, &second, &missing] {
            let home = executable.parent().unwrap().parent().unwrap();
            let install = home.parent().unwrap();
            std::os::unix::fs::symlink(home.join("bin"), install.join("bin")).unwrap();
        }
        let path = std::env::join_paths([first.parent().unwrap(), first.parent().unwrap(), missing.parent().unwrap()]).unwrap();
        let discovered = discover_node(Some(first.clone()), Some(&path), &homes, true);
        assert_eq!(discovered, [first.clone(), second.clone()]);
        let candidates = discover_node(Some(first.clone()), Some(&path), &homes, false);
        assert_eq!(candidates.len(), 3, "setup can discover Node before a language server is installed");
        assert!(candidates.contains(&first) && candidates.contains(&second) && candidates.contains(&missing));
    }

    #[cfg(unix)]
    #[test]
    fn managed_setup_can_choose_node_before_installing_its_server() {
        let dir = tempfile::tempdir().unwrap(); let runtime = node(dir.path(), "echo v24.0.0");
        std::fs::remove_file(runtime.parent().unwrap().join("pyright-langserver")).unwrap();
        let file = dir.path().join("providers.json");
        std::fs::write(&file, r#"{"providers":{"yaml-language-server":{"env":{"KEEP":"yes"}}}}"#).unwrap();
        let kind = Kind::Node("yaml-language-server");
        assert_eq!(save(kind, &file, Some(runtime.clone())).unwrap(), Some(runtime.clone()));
        let settings = provider::Settings::read(&file);
        assert_eq!(configured(kind, &settings), Some(runtime.clone()));
        let yaml = provider::PROVIDERS.iter().find(|p| p.id == kind.provider()).unwrap();
        let launch = settings.launch(yaml);
        assert_eq!(std::env::split_paths(launch.path().unwrap()).next().as_deref(), runtime.parent());
        assert!(launch.env.contains(&("KEEP".into(), "yes".into())));
        save(kind, &file, None).unwrap();
        assert!(configured(kind, &provider::Settings::read(&file)).is_none());
    }

    #[test]
    fn custom_pyright_executable_needs_only_existing_node_and_resets_without_losing_it() {
        let dir = tempfile::tempdir().unwrap();
        let node = node(dir.path(), "echo v26.8.1");
        std::fs::remove_file(node.parent().unwrap().join("pyright-langserver")).unwrap();
        let file = dir.path().join("providers.json");
        let original = json!({"providers":{"pyright":{"executable":"/custom/server","env":{"PATH":"/custom/bin"}}}});
        std::fs::write(&file, original.to_string()).unwrap();
        save(Kind::PyrightNode, &file, Some(node)).unwrap();
        save(Kind::PyrightNode, &file, None).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(file).unwrap()).unwrap(), original);
    }

    #[test]
    fn runtime_versions_use_the_provider_environment_and_working_directory() {
        let dir = tempfile::tempdir().unwrap();
        let node = node(dir.path(), "printf '%s\\n' \"$LENZ_RUNTIME_FIXTURE\"; pwd");
        let output = version_in(&node, "--version", &[("LENZ_RUNTIME_FIXTURE".into(), "selected-provider".into())], Some(dir.path())).unwrap();
        assert_eq!(output.lines().next(), Some("selected-provider"));
        assert_eq!(PathBuf::from(output.lines().nth(1).unwrap()), dir.path().canonicalize().unwrap());
    }

    #[test]
    fn node_rejects_a_different_executable_reporting_success() {
        let dir = tempfile::tempdir().unwrap();
        let node = node(dir.path(), "echo not-node");
        let file = dir.path().join("providers.json");
        std::fs::write(&file, "{}").unwrap();
        assert!(save(Kind::PyrightNode, &file, Some(node)).is_err());
        assert_eq!(std::fs::read_to_string(file).unwrap(), "{}");
    }

    #[test]
    fn node_rejects_unrepresentable_paths_without_writing_settings() {
        use std::os::unix::ffi::OsStringExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("providers.json");
        std::fs::write(&file, "{}").unwrap();
        for folder in [std::ffi::OsString::from_vec(b"invalid-\xff".to_vec()), "path:separator".into()] {
            let node = node(&dir.path().join(folder), "echo v26.8.1");
            assert!(save(Kind::PyrightNode, &file, Some(node)).is_err());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}");
        }
    }



}

#[cfg(test)]
mod chooser_tests {
    use super::*;

    #[test]
    fn choices_name_each_runtime_mark_the_one_in_use_and_offer_a_typed_path_first() {
        let (j27, j21) = (PathBuf::from("/usr/lib/jvm/java-27-openjdk/bin/java"), PathBuf::from("/usr/lib/jvm/java-21-openjdk/bin/java"));
        let model = Runtime { kind: Kind::Java, configured: Some(j21.clone()), candidates: vec![j27.clone(), j21.clone()], message: String::new() };
        assert_eq!(model.title(), "Java runtime for Eclipse JDT LS");
        assert_eq!(model.choices("")[1].1.as_deref(), Some("/usr/lib/jvm"), "where it lives, beside its name");
        let names = |input: &str| model.choices(input).into_iter().map(|(name, _, path)| (name, path)).collect::<Vec<_>>();
        assert_eq!(names(""), [("Automatic".into(), None), ("java-27-openjdk".into(), Some(j27.clone())), ("java-21-openjdk · in use".into(), Some(j21.clone()))]);
        assert_eq!(names(" /opt/jdk/bin/java ")[0], ("Use the entered path".into(), Some(PathBuf::from("/opt/jdk/bin/java"))));
        let automatic = Runtime { configured: None, ..model };
        assert_eq!(automatic.choices("")[0].0, "Automatic · in use");
        assert_eq!(runtime_name(Path::new("/opt/node")), "opt", "no bin folder: the parent");
        assert_eq!(runtime_name(Path::new("/Library/Java/JavaVirtualMachines/temurin-21.jdk/Contents/Home/bin/java")), "temurin-21.jdk");
        assert_eq!(runtime_location(Path::new("/Library/Java/JavaVirtualMachines/temurin-21.jdk/Contents/Home/bin/java")).as_deref(), Some("/Library/Java/JavaVirtualMachines"));
    }
}
