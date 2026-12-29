use code_core::semantics::{installer, provider::{PROVIDERS, Settings}};

// Tests here start processes and run in parallel threads: a child forked by one test holds every open file of the
// test process until it execs, which keeps another test's install lock held or its fresh script busy ("Text file
// busy"). They take this lock so no two start processes at once.
#[cfg(unix)]
static SPAWNING: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[cfg(unix)]
fn spawning() -> std::sync::MutexGuard<'static, ()> { SPAWNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }

fn run(plan: &installer::Plan, cancel: &std::sync::atomic::AtomicBool, text: &mut dyn FnMut(&str)) -> Result<installer::Done, String> {
    installer::run(plan, cancel, &mut installer::Progress { text, bytes: &mut |_| {} })
}

#[test]
#[ignore = "explicit live registry install into LENZ_INSTALL_PROBE_ROOT using an existing toolchain"]
fn managed_server_live_install_probe() {
    let id = std::env::var("LENZ_INSTALL_PROBE_PROVIDER").expect("choose a curated provider");
    let root = std::path::PathBuf::from(std::env::var_os("LENZ_INSTALL_PROBE_ROOT").expect("choose a disposable absolute output folder"));
    assert!(root.is_absolute()); std::fs::create_dir_all(&root).unwrap();
    let provider = PROVIDERS.iter().find(|p| p.id == id).unwrap();
    let settings = Settings::default(); let file = root.join("providers.json"); assert!(settings.save(&file));
    let preview = installer::offer(provider.id, &settings, &root.join("servers"), None);
    assert!(preview.disabled.is_none(), "{:?}", preview.disabled);
    eprintln!("LIVE_INSTALL_COMMAND {}", preview.command);
    let mut plan = preview.plan.unwrap(); let cancel = std::sync::atomic::AtomicBool::new(false);
    if let Some(cache) = std::env::var_os("LENZ_INSTALL_PROBE_GEM_CACHE") {
        assert_eq!(id, "ruby-lsp"); std::fs::create_dir_all(&plan.directory).unwrap();
        for entry in std::fs::read_dir(cache).unwrap() {
            let entry = entry.unwrap(); if entry.path().extension().is_some_and(|s| s == "gem") { std::fs::copy(entry.path(), plan.directory.join(entry.file_name())).unwrap(); }
        }
        plan.args.push("--local".into());
        eprintln!("LIVE_INSTALL_OFFLINE_GEM_CACHE (registry access is not exercised)");
    }
    let lock = run(&plan, &cancel, &mut |chunk| eprint!("{chunk}")).unwrap();
    installer::persist(&plan, &file, &settings, &cancel).unwrap(); drop(lock);
    assert_eq!(Settings::read(&file).providers[&id].executable.as_ref(), Some(&plan.executable));
    eprintln!("LIVE_INSTALL_PASSED {} {}", id, plan.executable.display());
}

#[cfg(unix)]
#[test]
fn managed_ruby_and_go_install_validate_and_persist_only_the_selected_provider() {
    let _spawning = spawning();
    use std::{os::unix::fs::PermissionsExt, sync::atomic::AtomicBool};
    let d = tempfile::tempdir().unwrap(); let bin = d.path().join("toolchain"); std::fs::create_dir(&bin).unwrap();
    for (name, script) in [
        ("ruby", "#!/bin/sh\ncase \"$1\" in --version) echo 'ruby 3.3.6';; --disable=gems) [ \"$2\" = -c ];; -rrubygems) echo 0.26.11;; *) exit 19;; esac\n"),
        ("gem", "#!/bin/sh\nwhile [ \"$#\" -gt 0 ]; do case \"$1\" in --install-dir) shift; gems=$1;; --bindir) shift; bin=$1;; esac; shift; done\nmkdir -p \"$gems\" \"$bin\"\nprintf '#!/usr/bin/env ruby\\n' > \"$bin/ruby-lsp\"\nchmod 700 \"$bin/ruby-lsp\"\n"),
        ("go", "#!/bin/sh\nif [ \"$1\" = version ]; then echo 'go version go1.26.0 linux/amd64'; exit; fi\n[ \"$1\" = install ] && [ \"$2\" = golang.org/x/tools/gopls@v0.24.0 ] || exit 18\n[ \"$GOWORK\" = off ] && [ \"$GOTOOLCHAIN\" = local ] || exit 17\nmkdir -p \"$GOBIN\" \"$GOCACHE/c\" \"$GOMODCACHE/m/n\"\n[ \"$GOFLAGS\" = -modcacherw ] || chmod 500 \"$GOMODCACHE/m\"\nprintf '#!/bin/sh\\necho \"golang.org/x/tools/gopls v0.24.0\"\\n' > \"$GOBIN/gopls\"\nchmod 700 \"$GOBIN/gopls\"\n"),
    ] { let path = bin.join(name); std::fs::write(&path, script).unwrap(); std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap(); }
    for id in ["ruby-lsp", "gopls"] {
        let provider = PROVIDERS.iter().find(|p| p.id == id).unwrap();
        let mut settings = Settings::default();
        let entry = settings.providers.entry(id.into()).or_default();
        entry.env.insert("PATH".into(), format!("{}:/usr/bin:/bin", bin.display()));
        entry.settings = Some(serde_json::json!({"keep":true}));
        let file = d.path().join(format!("{id}.json")); assert!(settings.save(&file));
        let preview = installer::offer(provider.id, &settings, &d.path().join("servers"), None);
        assert!(preview.disabled.is_none(), "{:?}", preview.disabled);
        assert!(preview.command.contains("No sudo or project manifest changes"));
        let plan = preview.plan.unwrap(); let cancel = AtomicBool::new(false);
        let lock = run(&plan, &cancel, &mut |_| {}).unwrap();
        installer::persist(&plan, &file, &settings, &cancel).unwrap(); drop(lock);
        let saved = Settings::read(&file);
        assert_eq!(saved.providers[id].executable.as_ref(), Some(&plan.executable));
        assert_eq!(saved.providers[id].settings, settings.providers[id].settings);
        if id == "ruby-lsp" { assert_eq!(saved.providers[id].env["GEM_HOME"], plan.directory.join("gems").display().to_string()); }
        else {
            assert!(!saved.providers[id].env.contains_key("GOBIN"), "build-only environment is not persisted");
            let left = |name: &str| plan.directory.join(name).exists();
            assert!(!left("cache") && !left("modules"), "what it was built from takes ten times its room");
            let script = std::fs::read_to_string(bin.join("go")).unwrap().replace("echo \"golang.org/x/tools/gopls v0.24.0\"", "echo wrong-package");
            std::fs::write(bin.join("go"), script).unwrap();
            assert!(run(&plan, &cancel, &mut |_| {}).unwrap_err().contains("version failed validation"));
            assert!(left("cache") && left("modules"), "a retry need not fetch them again");
        }
        let mut custom = settings.clone(); custom.providers.get_mut(id).unwrap().executable = Some("/custom/server".into());
        assert!(installer::offer(provider.id, &custom, &d.path().join("servers"), None).disabled.unwrap().contains("custom"));
    }
}

#[test]
fn install_recipes_are_curated_and_preserve_custom_configuration() {
    let temp = tempfile::tempdir().unwrap();
    let bash = PROVIDERS.iter().find(|p| p.id == "bash-language-server").unwrap();
    let settings = Settings::default();
    let preview = installer::offer(bash.id, &settings, temp.path(), None);
    assert!(preview.command.contains("bash-language-server@5.8.1"));
    assert!(preview.command.contains("--prefix"));
    assert!(!preview.command.contains("install -g"));
    let mut custom = settings.clone();
    custom.providers.entry(bash.id.into()).or_default().executable = Some("/custom/bash-lsp".into());
    assert!(installer::offer(bash.id, &custom, temp.path(), None).disabled.unwrap().contains("custom"));
    let java = PROVIDERS.iter().find(|p| p.id == "jdtls").unwrap();
    let mut without = settings.clone();
    without.providers.entry(java.id.into()).or_default().env.insert("PATH".into(), temp.path().display().to_string());
    assert!(installer::offer("java-debug", &without, temp.path(), None).disabled.is_some());
}

/// A folder with a stand-in `jdtls` and a `curl` that saves what `script` prints; the settings that find both.
#[cfg(unix)]
fn java_tools(dir: &std::path::Path, script: &str) -> Settings {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("tools"); std::fs::create_dir_all(&bin).unwrap();
    let curl = format!("#!/bin/sh\nwhile [ \"$1\" != --output ]; do shift; done\n{script} > \"$2\"\n");
    for (name, text) in [("jdtls", "#!/bin/sh\nexit 9\n"), ("curl", curl.as_str())] {
        std::fs::write(bin.join(name), text).unwrap(); std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let mut settings = Settings::default();
    settings.providers.entry("jdtls".into()).or_default().env.insert("PATH".into(), format!("{}:/usr/bin:/bin", bin.display()));
    settings
}

/// Of java-debug only the exact file of the known version is kept,
/// and only `debugger` is saved.
#[cfg(unix)]
#[test]
fn installing_java_debug_checks_what_came() {
    let _spawning = spawning();
    use std::sync::atomic::AtomicBool;
    let d = tempfile::tempdir().unwrap();
    let settings = java_tools(d.path(), "echo not a jar");
    let home = d.path().join("servers");
    let preview = installer::offer("java-debug", &settings, &home, None);
    assert_eq!(preview.disabled, None);
    for part in ["curl", "--fail", "--location", "--proto", "=https", "https://repo1.maven.org/maven2/com/microsoft/java/com.microsoft.java.debug.plugin/0.53.1/com.microsoft.java.debug.plugin-0.53.1.jar", "java-debug", "4f4778d452a6a0665536f43ce4e32403a24be6593336b80dc85a322912859e24"] {
        assert!(preview.command.contains(part), "{part}: {}", preview.command);
    }
    let plan = preview.plan.unwrap(); let cancel = AtomicBool::new(false);
    let why = run(&plan, &cancel, &mut |_| {}).unwrap_err();
    assert!(why.contains("not the file Lenz expects"), "{why}");
    let kept: Vec<_> = std::fs::read_dir(&plan.directory).unwrap().map(|e| e.unwrap().file_name()).filter(|n| n != ".lenz-install.lock").collect();
    assert!(kept.is_empty(), "{kept:?}");
    let file = d.path().join("providers.json"); assert!(settings.save(&file));
    installer::persist(&plan, &file, &settings, &cancel).unwrap();
    let saved = Settings::read(&file).providers["jdtls"].clone();
    assert_eq!(saved.debugger.as_deref(), Some(&*home.join("java-debug/com.microsoft.java.debug.plugin-0.53.1.jar")));
    assert_eq!((saved.executable, saved.env), (None, settings.providers["jdtls"].env.clone()), "JDT LS itself stays as it was");
    // A copy the user chose stays.
    let mut own = settings.clone(); own.providers.get_mut("jdtls").unwrap().debugger = Some("/mine.jar".into());
    assert!(installer::offer("java-debug", &own, &home, None).disabled.unwrap().contains("debugger"));
    std::fs::remove_file(d.path().join("tools/curl")).unwrap();
    let mut without = settings.clone(); without.providers.get_mut("jdtls").unwrap().env.insert("PATH".into(), d.path().join("tools").display().to_string());
    assert!(installer::offer("java-debug", &without, &home, None).disabled.unwrap().contains("curl"));
}

/// The real file passes the check. LENZ_JAVA_DEBUG names a copy of it.
#[cfg(unix)]
#[test]
#[ignore = "needs LENZ_JAVA_DEBUG, a copy of com.microsoft.java.debug.plugin-0.53.1.jar"]
fn the_known_java_debug_is_kept() {
    let _spawning = spawning();
    let jar = std::env::var("LENZ_JAVA_DEBUG").unwrap();
    let d = tempfile::tempdir().unwrap();
    let plan = installer::offer("java-debug", &java_tools(d.path(), &format!("cat '{jar}'")), d.path(), None).plan.unwrap();
    let _lock = run(&plan, &std::sync::atomic::AtomicBool::new(false), &mut |_| {}).unwrap();
    assert_eq!(std::fs::read(&plan.executable).unwrap(), std::fs::read(jar).unwrap());
}

#[cfg(unix)]
#[test]
fn install_streams_bounded_output_cancels_and_preserves_settings() {
    let _spawning = spawning();
    use std::{os::unix::fs::PermissionsExt, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};
    let temp = tempfile::tempdir().unwrap();
    let bin = temp.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    for (name, script) in [("node", "#!/bin/sh\nif [ \"$1\" = --version ]; then echo v24.0.0; else exec \"$@\"; fi\n"), ("npm", "#!/bin/sh\n(/bin/sleep 0.4; echo escaped > \"$3/escaped\") &\necho installing\nwait\n")] {
        let path = bin.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let bash = PROVIDERS.iter().find(|p| p.id == "bash-language-server").unwrap();
    let mut settings = Settings::default();
    settings.providers.entry(bash.id.into()).or_default().env.insert("PATH".into(), format!("{}:/usr/bin:/bin", bin.display()));
    let preview = installer::offer(bash.id, &settings, temp.path(), None);
    assert!(preview.disabled.is_none(), "{:?}", preview.disabled);
    let cancel = Arc::new(AtomicBool::new(false));
    let start = Instant::now();
    let mut output = String::new();
    let result = run(preview.plan.as_ref().unwrap(), &cancel, &mut |chunk| {
        output.push_str(chunk);
        if output.contains("\ninstalling\n") { cancel.store(true, Ordering::Relaxed); }
    });
    assert!(result.unwrap_err().contains("cancelled"));
    assert!(output.contains("\ninstalling\n"));
    assert!(start.elapsed() < Duration::from_secs(3));
    std::thread::sleep(Duration::from_millis(450));
    assert!(!preview.plan.as_ref().unwrap().directory.join("escaped").exists(), "the installer descendant survived cancellation");
}

/// mise, asdf and Volta put a script or a program of theirs where npm is; Node cannot read it as JavaScript.
#[cfg(unix)]
#[test]
fn an_npm_that_is_a_version_managers_script_runs_as_it_is_with_the_selected_node() {
    let _spawning = spawning();
    use std::{os::unix::fs::PermissionsExt, sync::atomic::AtomicBool};
    let temp = tempfile::tempdir().unwrap();
    let put = |dir: &str, name: &str, script: &str| {
        let file = temp.path().join(dir).join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, script).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
        file
    };
    let node = put("chosen", "node", "#!/bin/sh\ncase \"$1\" in --version) echo v24.0.0;; --check) exit 0;; *) echo 'SyntaxError: Unexpected identifier' >&2; exit 1;; esac\n");
    put("shims", "node", "#!/bin/sh\nexit 7\n");
    let npm = put("shims", "npm", "#!/usr/bin/env bash\nset -e\n[ \"$1\" = install ]\ncommand -v node\nmkdir -p \"$npm_config_cache/c\" \"$3/node_modules/pyright\" \"$3/node_modules/.bin\"\nprintf '%s' '{\"name\":\"pyright\",\"version\":\"1.1.414\"}' > \"$3/node_modules/pyright/package.json\"\ntouch \"$3/node_modules/pyright/server.js\"\nchmod +x \"$3/node_modules/pyright/server.js\"\nln -s ../pyright/server.js \"$3/node_modules/.bin/pyright-langserver\"\n");
    let pyright = PROVIDERS.iter().find(|p| p.id == "pyright").unwrap();
    let mut settings = Settings::default();
    let entry = settings.providers.entry(pyright.id.into()).or_default();
    entry.node = Some(node.clone());
    entry.env.insert("PATH".into(), format!("{}:/usr/bin:/bin", temp.path().join("shims").display()));
    let preview = installer::offer(pyright.id, &settings, &temp.path().join("servers"), None);
    assert!(preview.command.starts_with(&format!("'{}' 'install'", npm.display())), "the dialog names what runs: {}", preview.command);
    let mut output = String::new();
    let plan = preview.plan.unwrap();
    let _lock = run(&plan, &AtomicBool::new(false), &mut |chunk| output.push_str(chunk)).unwrap_or_else(|why| panic!("{why}\n{output}"));
    assert!(output.contains(&node.display().to_string()), "it finds the selected Node first: {output}");
    assert!(!plan.directory.join("cache").exists(), "npm's downloads are of no more use");
}

#[cfg(unix)]
#[test]
fn install_uses_the_selected_node_for_npm_and_validates_before_persisting() {
    let _spawning = spawning();
    use std::{os::unix::fs::PermissionsExt, sync::atomic::AtomicBool};
    let temp = tempfile::tempdir().unwrap();
    let bin = temp.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let node = bin.join("node");
    std::fs::write(&node, "#!/bin/sh\ncase \"$1\" in --version) echo v24.0.0;; --check) exit 0;; *) echo selected-runtime; exec /bin/sh \"$@\";; esac\n").unwrap();
    std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o700)).unwrap();
    let npm = bin.join("npm");
    std::fs::write(&npm, "#!/usr/bin/env node\n[ \"$1\" = install ] || exit 9\nmkdir -p \"$3/node_modules/pyright/dist\" \"$3/node_modules/.bin\"\nprintf '%s' '{\"name\":\"pyright\",\"version\":\"1.1.414\"}' > \"$3/node_modules/pyright/package.json\"\nprintf '%s' 'console.log(1)' > \"$3/node_modules/pyright/dist/server.js\"\nln -s ../pyright/dist/server.js \"$3/node_modules/.bin/pyright-langserver\"\nchmod +x \"$3/node_modules/pyright/dist/server.js\"\necho installed\n").unwrap();
    std::fs::set_permissions(&npm, std::fs::Permissions::from_mode(0o700)).unwrap();
    let pyright = PROVIDERS.iter().find(|p| p.id == "pyright").unwrap();
    let file = temp.path().join("providers.json");
    let mut settings = Settings::default();
    let entry = settings.providers.entry(pyright.id.into()).or_default();
    entry.node = Some(node.clone());
    entry.env.insert("PATH".into(), format!("{}:/usr/bin:/bin",bin.display()));
    entry.settings = Some(serde_json::json!({"pythonPath":"/custom/python"}));
    assert!(settings.save(&file));
    let preview = installer::offer(pyright.id, &settings, &temp.path().join("servers"), None);
    let plan = preview.plan.unwrap();
    let mut output = String::new();
    let lock = run(&plan, &AtomicBool::new(false), &mut |chunk| output.push_str(chunk)).unwrap();
    assert!(output.contains("selected-runtime"), "{output}");
    let mut raw: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    raw["future-setting"] = serde_json::json!({"keep":true});
    raw["providers"]["pyright"]["future"] = serde_json::json!(["keep"]);
    raw["providers"]["yaml-language-server"] = serde_json::json!({"settings":{"format":{"enable":false}}});
    std::fs::write(&file,serde_json::to_vec(&raw).unwrap()).unwrap();
    let contender=run(&plan,&AtomicBool::new(false),&mut |_|{});
    assert!(contender.unwrap_err().contains("already running"),"validation must keep the lock until persistence");
    installer::persist(&plan, &file, &settings, &AtomicBool::new(false)).unwrap();
    drop(lock);
    let raw_saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(raw_saved["future-setting"],raw["future-setting"]);
    assert_eq!(raw_saved["providers"]["pyright"]["future"],raw["providers"]["pyright"]["future"]);
    assert_eq!(raw_saved["providers"]["yaml-language-server"],raw["providers"]["yaml-language-server"]);
    let saved = Settings::read(&file);
    assert_eq!(saved.providers[pyright.id].executable.as_ref(), Some(&plan.executable));
    assert_eq!(saved.providers[pyright.id].node.as_ref(),Some(&node));
    assert_eq!(saved.providers[pyright.id].settings, settings.providers[pyright.id].settings);
    let mut changed = saved.clone();
    changed.providers.get_mut(pyright.id).unwrap().args = Some(vec!["custom".into()]);
    assert!(changed.save(&file));
    assert!(installer::persist(&plan,&file,&settings,&AtomicBool::new(false)).unwrap_err().contains("changed"));
    assert_eq!(Settings::read(&file),changed);
    let mut script=std::fs::read_to_string(&npm).unwrap();
    script.push_str("\nchmod 600 \"$3/node_modules/pyright/dist/server.js\"\n");
    std::fs::write(&npm,script).unwrap();
    let why=run(&plan,&AtomicBool::new(false),&mut |_|{}).unwrap_err();
    assert!(why.contains("executable"),"{why}");
    let script=std::fs::read_to_string(&npm).unwrap().replace("chmod 600","chmod 700").replace("1.1.414","0.0.0");
    std::fs::write(&npm,script).unwrap();
    let mut validation_output = String::new();
    let why = run(&plan,&AtomicBool::new(false),&mut |chunk| validation_output.push_str(chunk)).unwrap_err();
    assert!(why.contains("version"), "expected the wrong package version to be rejected, got: {why}\nInstaller output:\n{validation_output}");
}

#[cfg(unix)]
#[test]
fn install_bounds_and_sanitizes_subprocess_output() {
    let _spawning = spawning();
    use std::{os::unix::fs::PermissionsExt,sync::atomic::AtomicBool};
    let dir=tempfile::tempdir().unwrap();let bin=dir.path().join("bin");std::fs::create_dir(&bin).unwrap();
    for (name,script) in [("node","#!/bin/sh\nif [ \"$1\" = --version ]; then echo v24.0.0; else exec \"$@\"; fi\n"),("npm","#!/bin/sh\nprintf '\\033[31m'\n/usr/bin/head -c 131072 /dev/zero\nexit 1\n")] {
        let path=bin.join(name);std::fs::write(&path,script).unwrap();std::fs::set_permissions(path,std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let provider=PROVIDERS.iter().find(|p|p.id=="bash-language-server").unwrap();let mut settings=Settings::default();
    settings.providers.entry(provider.id.into()).or_default().env.insert("PATH".into(),bin.display().to_string());
    let preview=installer::offer(provider.id, &settings,dir.path(), None);let mut output=String::new();
    let result=run(preview.plan.as_ref().unwrap(),&AtomicBool::new(false),&mut |chunk|output.push_str(chunk));
    assert!(result.is_err());assert!(output.len()<=installer::OUTPUT_LIMIT+512,"{}",output.len());
    assert!(!output.chars().any(|c|c.is_control()&&c!='\n'));
}

#[cfg(unix)]
fn lock_preview(root: &std::path::Path) -> installer::Preview {
    let provider=PROVIDERS.iter().find(|p|p.id=="bash-language-server").unwrap();
    let mut settings=Settings::default();
    settings.providers.entry(provider.id.into()).or_default().env.insert("PATH".into(),format!("{}:/usr/bin:/bin",root.join("bin").display()));
    installer::offer(provider.id, &settings,&root.join("servers"), None)
}

#[cfg(unix)]
#[test]
fn install_lock_child() {
    use std::{sync::{Arc,atomic::{AtomicBool,Ordering}},time::{Duration,Instant}};
    let Some(root)=std::env::var_os("LENZ_INSTALL_LOCK_TEST_DIR") else {return};let root=std::path::PathBuf::from(root);
    let cancel=Arc::new(AtomicBool::new(false));let signal=cancel.clone();let stop=root.join("cancel");
    let monitor=std::thread::spawn(move||{let start=Instant::now();while !stop.exists()&&start.elapsed()<Duration::from_secs(5){std::thread::sleep(Duration::from_millis(10));}signal.store(true,Ordering::Relaxed);});
    let result=run(lock_preview(&root).plan.as_ref().unwrap(),&cancel,&mut |_|{});
    monitor.join().unwrap();assert!(result.unwrap_err().contains("cancelled"));
}

#[cfg(unix)]
#[test]
fn install_lock_excludes_an_independent_process_and_cancel_allows_retry() {
    let _spawning = spawning();
    use std::{os::unix::fs::PermissionsExt,sync::atomic::{AtomicBool,Ordering},time::{Duration,Instant}};
    let dir=tempfile::tempdir().unwrap();let bin=dir.path().join("bin");std::fs::create_dir(&bin).unwrap();
    for (name,script) in [("node","#!/bin/sh\nif [ \"$1\" = --version ]; then echo v24.0.0; else exec \"$@\"; fi\n"),("npm","#!/bin/sh\necho started >> \"$3/starts\"\necho LOCK_READY\nexec /bin/sleep 30\n")] {
        let path=bin.join(name);std::fs::write(&path,script).unwrap();std::fs::set_permissions(path,std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let preview=lock_preview(dir.path());let plan=preview.plan.unwrap();
    let mut child=std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact","install_lock_child","--nocapture"]).env("LENZ_INSTALL_LOCK_TEST_DIR",dir.path()).stdout(std::process::Stdio::null()).spawn().unwrap();
    let start=Instant::now();while !plan.directory.join("starts").exists()&&start.elapsed()<Duration::from_secs(3){std::thread::sleep(Duration::from_millis(10));}
    assert!(plan.directory.join("starts").exists(),"independent installer never started");
    let cancel=AtomicBool::new(false);
    let contender=run(&plan,&cancel,&mut |chunk|{if chunk.contains("LOCK_READY"){cancel.store(true,Ordering::Relaxed);}});
    let starts=std::fs::read_to_string(plan.directory.join("starts")).unwrap().lines().count();
    std::fs::write(dir.path().join("cancel"),b"cancel").unwrap();assert!(child.wait().unwrap().success());
    assert!(contender.unwrap_err().contains("already running"));assert_eq!(starts,1,"the competing installer ran npm");
    let cancel=AtomicBool::new(false);
    let retry=run(&plan,&cancel,&mut |chunk|{if chunk.contains("LOCK_READY"){cancel.store(true,Ordering::Relaxed);}});
    assert!(retry.unwrap_err().contains("cancelled"));
    assert_eq!(std::fs::read_to_string(plan.directory.join("starts")).unwrap().lines().count(),2);
}
