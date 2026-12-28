use super::*;

#[test]
fn server_install_requires_explicit_start_and_is_fenced_to_previewed_provider() {
    let d = tempfile::tempdir().unwrap();
    let bash = write(d.path(), "script.sh", b"echo hello\n");
    let text = write(d.path(), "notes.txt", b"unchanged\n");
    let mut s = session(d.path());
    open(&mut s, Command::OpenRetained(bash.clone()), "script.sh");
    s.dispatch(Command::OpenServerInstall);
    let install = s.state().server_install().unwrap();
    assert_eq!(install.provider, "bash-language-server");
    assert!(!install.running);
    assert!(install.text().contains("Start Installation"));
    assert!(install.preview.command.contains("bash-language-server@5.8.1"));
    open(&mut s, Command::OpenRetained(text.clone()), "notes.txt");
    s.dispatch(Command::StartServerInstall);
    assert!(!s.state().server_install().unwrap().running);
    assert!(s.state().server_install().unwrap().message.contains("changed"));
    s.dispatch(Command::CloseServerInstall);
    assert!(s.state().server_install().is_none());
    assert_eq!(std::fs::read(bash).unwrap(), b"echo hello\n");
    assert_eq!(std::fs::read(text).unwrap(), b"unchanged\n");
}

#[test]
fn server_install_close_keeps_cancellation_ownership_and_rejects_stale_progress() {
    let d=tempfile::tempdir().unwrap();let file=write(d.path(),"script.sh",b"echo unchanged\n");let mut s=session(d.path());
    open(&mut s,Command::OpenRetained(file),"script.sh");s.dispatch(Command::OpenServerInstall);
    let request=s.state.server_install.as_ref().unwrap().request;
    let cancel=s.state.server_install.as_ref().unwrap().cancel.clone();
    // Model the owned worker after Start, without any network package manager.
    s.state.server_install.as_mut().unwrap().running=true;s.install_running=Some((request,"bash-language-server",cancel.clone()));
    s.dispatch(Command::CloseServerInstall);
    assert!(cancel.load(Ordering::Relaxed));
    assert!(s.disabled(CommandId::InstallServer).is_some(),"a replacement install must wait for the old process to stop");
    s.dispatch(Completion::ServerInstallOutput {request,text:"obsolete".into()});
    assert!(s.state.server_install.is_none());
    s.dispatch(Completion::ServerInstalled {request,result:Err("cancelled".into())});
    assert!(s.install_running.is_none());
    s.dispatch(Command::OpenServerInstall);
    s.dispatch(Completion::ServerInstallOutput {request,text:"obsolete".into()});
    assert!(s.state.server_install.as_ref().unwrap().output.is_empty());
}

/// Debugging JavaScript needs no language server, so its debugger has a command of its own.
#[cfg(unix)]
#[test]
fn a_debugger_is_installed_apart_from_the_server() {
    let d = tempfile::tempdir().unwrap();
    let bin = d.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(bin.join("curl"), "#!/bin/sh\nwhile [ \"$1\" != --output ]; do shift; done\necho other > \"$2\"\n").unwrap();
    std::fs::set_permissions(bin.join("curl"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let (ts, text) = (write(d.path(), "cart.ts", b"export {};\n"), write(d.path(), "notes.txt", b"notes\n"));
    let mut s = session(d.path());
    super::test_runs::provider_env(&mut s, d.path(), "typescript-language-server", serde_json::json!({ "PATH": bin }));
    let rows = |s: &Session| s.language_server_rows().into_iter().filter_map(|(_, id)| id).take(3).collect::<Vec<_>>();
    open(&mut s, Command::OpenRetained(text), "notes.txt");
    assert_eq!(s.disabled(CommandId::InstallDebugger), Some("Open a JavaScript, TypeScript or Java file: other debuggers come with their language's tools"));
    assert!(!rows(&s).contains(&CommandId::InstallDebugger));

    open(&mut s, Command::OpenRetained(ts), "cart.ts");
    assert_eq!((s.disabled(CommandId::InstallDebugger), rows(&s)), (None, vec![CommandId::ServerDetails, CommandId::InstallServer, CommandId::InstallDebugger]));
    s.dispatch(Command::OpenServerInstall);
    assert_eq!(s.state().server_install().unwrap().preview.name, "typescript-language-server");
    s.dispatch(Command::OpenDebuggerInstall);
    let model = s.state().server_install().unwrap();
    assert_eq!((model.preview.name, model.provider), ("js-debug", "typescript-language-server"));
    assert!(model.text().contains("to download and set up js-debug for Lenz"), "{}", model.text());
    s.dispatch(Command::StartServerInstall);
    assert!(s.state().server_install().unwrap().running);
    settle(&mut s, |s| s.state().server_install().unwrap().finished);
    let message = &s.state().server_install().unwrap().message;
    assert!(message.starts_with("Installation did not finish: What came is not the file Lenz expects (its SHA-256 differs). Choose Install Debugger (S or Enter) to retry."), "{message}");
    assert_eq!((s.server_install_start_action(), s.server_install_actions()), (CommandId::InstallDebugger, vec![CommandId::InstallDebugger, CommandId::ServerDetails]));
}
