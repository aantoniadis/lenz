//! The Language Tools page, with a stand-in for curl: nothing is fetched from the network.
#![cfg(unix)]
use super::*;
use crate::tools::{ToolButton, ToolState};
use lenz_archive::{Compression, testing::tar};
use test_runs::{provider, provider_env};

const DELVE: &str = "delve";
const JS: &str = "js-debug";

/// A session in `d/shop`, a Go and TypeScript project, whose `curl` brings what Lenz expects once `d/go` is there.
fn shop(d: &Path) -> Session {
    let root = d.join("shop");
    std::fs::create_dir_all(&root).unwrap();
    write(&root, "main.go", b"package main\n");
    write(&root, "cart.ts", b"export {};\n");
    let packed = tar(Compression::Gzip, &[("dlv", b"#!/bin/sh\n"), ("js-debug/src/dapDebugServer.js", b"// js\n")]);
    std::fs::create_dir_all(d.join("bin")).unwrap();
    std::fs::write(d.join("download"), &packed).unwrap();
    std::fs::write(d.join("bin/curl.sha256"), crate::index_cache::digest(&packed)).unwrap();
    std::fs::write(d.join("bin/go"), "").unwrap();
    curl(d, "while [ ! -e \"$D/go\" ]; do /bin/sleep 0.02; done\n/bin/cp \"$D/download\" \"$OUT\"");
    std::fs::write(d.join("go"), "").unwrap();
    let mut s = session(d);
    for id in ["gopls", "typescript-language-server"] { provider_env(&mut s, d, id, serde_json::json!({ "PATH": d.join("bin"), "GOPATH": d.join("none"), "GOBIN": d.join("none"), "HOME": d })); }
    open_root(&mut s, &root);
    s
}
fn open_root(s: &mut Session, root: &Path) {
    s.dispatch(Command::OpenRoot(root.to_owned()));
    let root = root.to_owned();
    settle(s, |s| s.state().project().is_some_and(|p| p.root() == root && matches!(p.coverage(), crate::project::Coverage::Complete(_))));
}
/// `script` runs with the file to write as `$OUT`, and `d` as `$D`.
fn curl(d: &Path, script: &str) {
    let file = d.join("bin/curl");
    std::fs::write(&file, format!("#!/bin/sh\nD='{}'\necho $$ >> \"$D/log\"\nwhile [ \"$1\" != --output ]; do shift; done\nOUT=\"$2\"\n{script}\n", d.display())).unwrap();
    std::fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
}
fn fetched(d: &Path) -> Vec<String> { std::fs::read_to_string(d.join("log")).unwrap_or_default().lines().map(str::to_owned).collect() }
/// `curl` waits from now on, until `d/go` is there again.
fn hold(d: &Path) { std::fs::remove_file(d.join("go")).unwrap() }
fn release(d: &Path) { std::fs::write(d.join("go"), "").unwrap() }

fn tools(s: &mut Session, c: ToolsCommand) { s.dispatch(Command::Tools(c)); }
fn show(s: &mut Session, id: &'static str) {
    tools(s, ToolsCommand::Open(Some(id)));
    settle(s, |s| s.state().tools().is_some_and(|page| !page.looking));
    assert_eq!(chosen(s).tool.id, id);
}
fn chosen(s: &Session) -> &crate::tools::Row { let page = s.state().tools().unwrap(); &page.rows[page.at] }
fn row<'a>(s: &'a Session, id: &str) -> &'a crate::tools::Row { s.state().tools().unwrap().rows.iter().find(|r| r.tool.id == id).unwrap() }
fn is(s: &Session, id: &str, state: &ToolState) -> bool { s.state().tools().is_some_and(|page| page.rows.iter().any(|r| r.tool.id == id && r.state == *state)) }
fn press(s: &mut Session, id: &'static str) { show(s, id); tools(s, ToolsCommand::Press); }
fn settings(d: &Path) -> serde_json::Value { serde_json::from_slice(&std::fs::read(d.join("config/lenz-code/providers.json")).unwrap()).unwrap() }
fn said(s: &Session) -> Vec<String> { s.state.messages.to_vec() }

#[test]
fn nothing_is_fetched_before_a_press() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    open(&mut s, Command::OpenRetained(d.path().join("shop/main.go")), "main.go");
    show(&mut s, DELVE);
    let shown: Vec<_> = s.state().tools().unwrap().rows.iter().map(|r| r.tool.id).collect();
    assert_eq!(shown, ["typescript-language-server", JS, "gopls", DELVE]);
    assert_eq!((&chosen(&s).state, chosen(&s).button()), (&ToolState::Missing, Some(ToolButton::Install)));
    assert!(s.state().tools().unwrap().detail.starts_with("Delve 1.28.0: debugs Go programs and tests."));
    tools(&mut s, ToolsCommand::Select(0));
    assert_eq!(chosen(&s).tool.id, "typescript-language-server");
    assert!(s.state().tools().unwrap().detail.starts_with("typescript-language-server"));
    tools(&mut s, ToolsCommand::Select(99));
    assert_eq!(chosen(&s).tool.id, DELVE, "no further than the last");
    tools(&mut s, ToolsCommand::All(true));
    settle(&mut s, |s| !s.state().tools().unwrap().looking);
    assert!(s.state().tools().unwrap().rows.len() > 15);
    assert_eq!(chosen(&s).tool.id, DELVE, "the same row");
    tools(&mut s, ToolsCommand::All(false));
    settle(&mut s, |s| !s.state().tools().unwrap().looking);
    // A row that this project has not is shown among all of them.
    for (key, value) in [("executable", serde_json::Value::Null), ("env", serde_json::json!({ "PATH": d.path().join("bin") }))] { provider(&mut s, d.path(), "kotlin-lsp", key, value); }
    let before = settings(d.path());
    show(&mut s, "kotlin-lsp");
    assert!(s.state().tools().unwrap().all);
    assert_eq!(chosen(&s).button(), Some(ToolButton::HowTo));
    tools(&mut s, ToolsCommand::Press);
    assert!(s.state().tools().unwrap().reading);
    tools(&mut s, ToolsCommand::Read(false));
    tools(&mut s, ToolsCommand::Close);
    assert!(s.state().tools().is_none() && s.installing().is_none());
    assert_eq!((fetched(d.path()), settings(d.path())), (Vec::new(), before));
    assert_eq!(std::fs::read(d.path().join("shop/main.go")).unwrap(), b"package main\n");
}

#[test]
fn installs_wait_in_line() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    hold(d.path());
    press(&mut s, DELVE);
    press(&mut s, JS);
    // Once more changes nothing: its button is Cancel now, so that is not pressed here.
    assert_eq!((&row(&s, DELVE).state, &row(&s, JS).state), (&ToolState::Installing(0), &ToolState::Waiting));
    assert_eq!((row(&s, JS).button(), s.installing()), (Some(ToolButton::Cancel), Some("Delve")));
    settle_until(&mut s, || fetched(d.path()).len() == 1);
    release(d.path());
    settle(&mut s, |s| is(s, DELVE, &ToolState::Installed) && is(s, JS, &ToolState::Installed));
    assert_eq!((fetched(d.path()).len(), s.installing()), (2, None));
    let saved = settings(d.path());
    assert!(saved["providers"]["gopls"]["debugger"].as_str().unwrap().ends_with("servers/delve/1.28.0/dlv"));
    assert!(saved["providers"]["typescript-language-server"]["debugger"].as_str().unwrap().ends_with("js-debug/src/dapDebugServer.js"));
    assert_eq!(s.state.semantics.settings().providers["gopls"].debugger.as_deref().and_then(Path::to_str), saved["providers"]["gopls"]["debugger"].as_str(), "Debug uses it at once");
    assert!(said(&s).is_empty(), "the rows say it: {:?}", said(&s));
}

/// As [`settle`], for something outside the session.
fn settle_until(s: &mut Session, done: impl Fn() -> bool) { settle(s, |_| done()) }

#[test]
fn an_install_goes_on_when_the_page_closes() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    hold(d.path());
    press(&mut s, DELVE);
    tools(&mut s, ToolsCommand::Close);
    assert_eq!((s.state().tools().is_none(), s.installing()), (true, Some("Delve")));
    release(d.path());
    settle(&mut s, |s| s.installing().is_none());
    assert_eq!(said(&s), ["Delve 1.28.0 is installed"]);
    show(&mut s, DELVE);
    assert_eq!(chosen(&s).state, ToolState::Installed);
}

#[test]
fn only_cancel_and_quitting_stop_an_install() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    let running = |pid: &str| std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.contains(") Z"));
    hold(d.path());
    press(&mut s, DELVE);
    press(&mut s, JS);
    settle_until(&mut s, || fetched(d.path()).len() == 1);
    tools(&mut s, ToolsCommand::Press);
    assert_eq!(row(&s, JS).state, ToolState::Missing, "it had not begun");
    show(&mut s, DELVE);
    tools(&mut s, ToolsCommand::Cancel);
    settle(&mut s, |s| s.installing().is_none() && is(s, DELVE, &ToolState::Missing));
    assert_eq!((chosen(&s).button(), &chosen(&s).failed), (Some(ToolButton::Install), &None));
    let pid = fetched(d.path());
    assert!(pid.len() == 1 && !running(&pid[0]), "{pid:?}");

    tools(&mut s, ToolsCommand::Press);
    tools(&mut s, ToolsCommand::Close);
    settle_until(&mut s, || fetched(d.path()).len() == 2);
    // What the cancelled one still had to say is not taken for the one that runs now.
    s.dispatch(Completion::ToolOutput { job: 1, text: "obsolete".into() });
    s.dispatch(Completion::ToolDone { job: 1, result: Err("obsolete".into()) });
    show(&mut s, DELVE);
    assert!(matches!(chosen(&s).state, ToolState::Installing(_)) && !s.state().tools().unwrap().detail.contains("obsolete"));
    drop(s);
    let pid = fetched(d.path());
    assert!(!running(&pid[1]), "{pid:?}");
    assert!(settings(d.path())["providers"]["gopls"]["debugger"].is_null());
}

#[test]
fn another_file_or_folder_does_not_disturb_an_install() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    let other = d.path().join("other");
    std::fs::create_dir(&other).unwrap();
    write(&other, "notes.txt", b"notes\n");
    hold(d.path());
    press(&mut s, DELVE);
    tools(&mut s, ToolsCommand::Close);
    open(&mut s, Command::OpenRetained(d.path().join("shop/cart.ts")), "cart.ts");
    open_root(&mut s, &other);
    release(d.path());
    settle(&mut s, |s| s.installing().is_none());
    assert_eq!(said(&s), ["Delve 1.28.0 is installed"]);
    show(&mut s, DELVE);
    assert_eq!((s.state().tools().unwrap().all, &chosen(&s).state), (true, &ToolState::Installed));
}

#[test]
fn settings_changed_meanwhile_stay() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    hold(d.path());
    press(&mut s, DELVE);
    settle_until(&mut s, || fetched(d.path()).len() == 1);
    provider(&mut s, d.path(), "gopls", "settings", serde_json::json!({ "staticcheck": true }));
    provider(&mut s, d.path(), "gopls", "disabled", serde_json::json!(["/elsewhere"]));
    release(d.path());
    settle(&mut s, |s| is(s, DELVE, &ToolState::Installed));
    let gopls = &settings(d.path())["providers"]["gopls"];
    assert_eq!((&gopls["settings"]["staticcheck"], &gopls["disabled"]), (&serde_json::json!(true), &serde_json::json!(["/elsewhere"])));
    assert!(gopls["debugger"].is_string());

    hold(d.path());
    press(&mut s, JS);
    settle_until(&mut s, || fetched(d.path()).len() == 2);
    provider(&mut s, d.path(), "typescript-language-server", "debugger", serde_json::json!("/own/dapDebugServer.js"));
    release(d.path());
    settle(&mut s, |s| s.installing().is_none() && !s.state().tools().unwrap().looking);
    assert_eq!(settings(d.path())["providers"]["typescript-language-server"]["debugger"], "/own/dapDebugServer.js");
    let why = "The settings of typescript-language-server changed during the installation; its files were kept, the settings were not replaced";
    assert_eq!(row(&s, JS).failed.as_deref(), Some(why));
}

#[test]
fn a_failure_keeps_its_reason_and_can_be_retried() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    curl(d.path(), "echo a proxy is in the way\necho other > \"$OUT\"");
    press(&mut s, DELVE);
    settle(&mut s, |s| s.installing().is_none() && !s.state().tools().unwrap().looking);
    assert!(chosen(&s).failed.as_ref().is_some_and(|why| why.contains("SHA-256 differs")), "{:?}", chosen(&s));
    assert_eq!(chosen(&s).button(), Some(ToolButton::Retry));
    let detail = &s.state().tools().unwrap().detail;
    assert!(detail.contains("SHA-256 differs") && detail.contains("a proxy is in the way"), "{detail}");
    curl(d.path(), "/bin/cp \"$D/download\" \"$OUT\"");
    tools(&mut s, ToolsCommand::Press);
    assert_eq!((&chosen(&s).state, &chosen(&s).failed), (&ToolState::Installing(0), &None));
    settle(&mut s, |s| is(s, DELVE, &ToolState::Installed));
    assert_eq!(chosen(&s).failed, None);
    // With the page closed, a failure is said.
    curl(d.path(), "echo other > \"$OUT\"");
    press(&mut s, JS);
    tools(&mut s, ToolsCommand::Close);
    settle(&mut s, |s| s.installing().is_none());
    assert_eq!(said(&s), ["js-debug was not installed: What came is not the file Lenz expects (its SHA-256 differs)"]);
}

#[test]
fn the_same_tool_in_two_windows() {
    let d = tempfile::tempdir().unwrap();
    let mut one = shop(d.path());
    let kept = std::fs::read(d.path().join("config/lenz-code/providers.json")).unwrap();
    let mut two = session(d.path());
    std::fs::write(d.path().join("config/lenz-code/providers.json"), kept).unwrap();
    open_root(&mut two, &d.path().join("shop"));
    hold(d.path());
    press(&mut one, DELVE);
    settle_until(&mut one, || fetched(d.path()).len() == 1);
    press(&mut two, DELVE);
    settle(&mut two, |s| s.installing().is_none() && !s.state().tools().unwrap().looking);
    assert!(chosen(&two).failed.as_ref().is_some_and(|why| why.contains("already running")), "{:?}", chosen(&two));
    release(d.path());
    settle(&mut one, |s| is(s, DELVE, &ToolState::Installed));
}

#[test]
fn rows_of_a_folder_that_was_left_are_dropped() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    let other = d.path().join("other");
    std::fs::create_dir(&other).unwrap();
    write(&other, "run.sh", b"echo hi\n");
    tools(&mut s, ToolsCommand::Open(None));
    assert!(s.state().tools().unwrap().looking);
    open_root(&mut s, &other);
    settle(&mut s, |s| !s.state().tools().unwrap().looking && !s.state().tools().unwrap().rows.is_empty());
    assert_eq!(s.state().tools().unwrap().rows.iter().map(|r| r.tool.id).collect::<Vec<_>>(), ["bash-language-server"]);
}

#[test]
fn many_lines_of_output_stay_within_their_limit() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    curl(d.path(), "/bin/head -c 5242880 /dev/zero | /usr/bin/tr '\\0' 'x'\nexit 1");
    press(&mut s, DELVE);
    settle(&mut s, |s| s.installing().is_none() && !s.state().tools().unwrap().looking);
    let detail = &s.state().tools().unwrap().detail;
    assert!(detail.contains("xxxx") && detail.len() < semantics::installer::OUTPUT_LIMIT + 1024, "{}", detail.len());
}

/// Which languages: the project's, else the open file's, else all.
#[test]
fn without_a_folder_it_is_about_the_open_file() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    tools(&mut s, ToolsCommand::Open(None));
    settle(&mut s, |s| !s.state().tools().unwrap().looking);
    assert!(s.state().tools().unwrap().all);
    tools(&mut s, ToolsCommand::Close);
    let file = write(d.path(), "a.yaml", b"a: 1\n");
    open(&mut s, Command::OpenRetained(file), "a.yaml");
    tools(&mut s, ToolsCommand::Open(None));
    settle(&mut s, |s| !s.state().tools().unwrap().looking);
    assert_eq!(s.state().tools().unwrap().rows.iter().map(|r| r.tool.id).collect::<Vec<_>>(), ["yaml-language-server"]);
}

/// The versions that a page offers are those of its row, not of the open file.
#[test]
fn a_runtime_is_chosen_for_the_row() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    provider(&mut s, d.path(), "typescript-language-server", "executable", serde_json::Value::Null);
    provider(&mut s, d.path(), "typescript-language-server", "debugger", serde_json::Value::Null);
    open(&mut s, Command::OpenRetained(d.path().join("shop/main.go")), "main.go");
    show(&mut s, "typescript-language-server");
    assert_eq!((chosen(&s).says().as_str(), chosen(&s).button()), ("Needs Node.js and npm", Some(ToolButton::Runtime)));
    tools(&mut s, ToolsCommand::Press);
    assert_eq!(s.state().server_runtime().map(|m| m.kind), Some(semantics::runtime::Kind::Node("typescript-language-server")));
    s.dispatch(Command::CloseServerRuntime);
    tools(&mut s, ToolsCommand::Close);
    assert_eq!(s.disabled(CommandId::ServerRuntime), Some("Open a Java or Node-based language source file to choose its server runtime"));
}

#[test]
fn a_chosen_runtime_reaches_the_row() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    let node = d.path().join("node/bin/node");
    std::fs::create_dir_all(node.parent().unwrap()).unwrap();
    for (name, script) in [("node", "echo v24.0.0"), ("npm", "exit 0")] {
        std::fs::write(node.with_file_name(name), format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(node.with_file_name(name), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
    write(&d.path().join("shop"), "app.py", b"print()\n");
    let root = d.path().join("shop");
    open_root(&mut s, &root);
    provider(&mut s, d.path(), "pyright", "executable", serde_json::Value::Null);
    provider_env(&mut s, d.path(), "pyright", serde_json::json!({ "PATH": d.path().join("none") }));
    for file in ["app.py", "main.go"] {
        open(&mut s, Command::OpenRetained(root.join(file)), file);
        show(&mut s, "pyright");
        assert_eq!((chosen(&s).says().as_str(), chosen(&s).button()), ("Needs Node.js and npm", Some(ToolButton::Runtime)), "{file}");
        tools(&mut s, ToolsCommand::Runtime);
        s.dispatch(Command::SetServerRuntime(Some(node.clone())));
        settle(&mut s, |s| is(s, "pyright", &ToolState::Missing));
        assert_eq!(chosen(&s).button(), Some(ToolButton::Install), "{file}");
        s.dispatch(Command::SetServerRuntime(None));
        settle(&mut s, |s| !is(s, "pyright", &ToolState::Missing));
        s.dispatch(Command::CloseServerRuntime);
        tools(&mut s, ToolsCommand::Close);
    }
}

#[test]
fn install_language_server_and_install_debugger_open_their_row() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    let root = d.path().join("shop");
    for (file, text) in [("main.rs", "fn main() {}\n"), ("Main.kt", "fun main() {}\n"), ("style.css", "a {}\n"), ("notes.txt", "notes\n")] { write(&root, file, text.as_bytes()); }
    open_root(&mut s, &root);
    let menu = |s: &Session| s.language_server_rows().into_iter().filter_map(|(_, id)| id).take_while(|id| *id != CommandId::LanguageTools).collect::<Vec<_>>();
    let (server, debugger) = (CommandId::InstallServer, CommandId::InstallDebugger);
    for (file, rows) in [("main.go", [Some("gopls"), Some(DELVE)]), ("cart.ts", [Some("typescript-language-server"), Some(JS)]), ("main.rs", [Some("rust-analyzer"), Some("lldb")]), ("Main.kt", [Some("kotlin-lsp"), Some("java-debug")]), ("style.css", [Some("vscode-css"), None]), ("notes.txt", [None, None])] {
        open(&mut s, Command::OpenRetained(root.join(file)), file);
        assert_eq!(menu(&s), if rows[1].is_some() { vec![CommandId::ServerDetails, server, debugger] } else { vec![CommandId::ServerDetails, server] }, "{file}");
        for (command, row, why) in [(server, rows[0], "No language server for this file"), (debugger, rows[1], "Lenz has no debugger for this file")] {
            assert_eq!(s.disabled(command), row.is_none().then_some(why), "{file}");
            let Some(row) = row else { continue };
            let crate::actions::CatalogAction::Command(command) = s.action(command) else { panic!("{command:?} in {file}") };
            s.dispatch(command);
            settle(&mut s, |s| s.state().tools().is_some_and(|page| !page.looking));
            assert_eq!(chosen(&s).tool.id, row, "{file}");
            tools(&mut s, ToolsCommand::Close);
        }
    }
    assert!(fetched(d.path()).is_empty());
}

#[test]
fn an_install_shows_in_the_status_bar() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    assert!(s.state().current().is_none());
    let idle = s.language_server_control();
    hold(d.path());
    press(&mut s, DELVE);
    let control = |s: &Session| { let c = s.language_server_control(); (c.label, c.action, c.attention) };
    let installing = ("Installing Delve…".to_owned(), CommandId::LanguageTools, false);
    assert_eq!(control(&s), installing);
    tools(&mut s, ToolsCommand::Close);
    open(&mut s, Command::OpenRetained(d.path().join("shop/main.go")), "main.go");
    assert_eq!(control(&s), installing);
    assert_eq!(s.language_server_rows()[s.language_server_initial_action()].1, Some(CommandId::LanguageTools));
    release(d.path());
    settle(&mut s, |s| s.installing().is_none());
    assert_ne!(control(&s), installing);
    assert_eq!(idle.action, CommandId::LanguageServer);
}

#[test]
fn a_choice_that_is_written_after_an_install_keeps_it() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    let root = std::fs::canonicalize(d.path().join("shop")).unwrap();
    // The folder is trusted, and what writes that down comes to it only when Delve is installed.
    let choice = s.state.semantics.set_trust(root.clone(), true, false, None);
    press(&mut s, DELVE);
    settle(&mut s, |s| is(s, DELVE, &ToolState::Installed));
    s.save_provider_settings(choice);
    settle(&mut s, |s| s.state().provider_saves == 0);
    let file = settings(d.path());
    assert!(file["providers"]["gopls"]["debugger"].is_string(), "{file}");
    assert_eq!(file["trusted"], serde_json::json!([root]));
}

#[test]
fn a_choice_that_is_not_written_yet_stays() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    let root = std::fs::canonicalize(d.path().join("shop")).unwrap();
    let trusted = |s: &Session| s.state().semantics.settings().trusted.contains(&root);
    let choice = s.state.semantics.set_trust(root.clone(), true, false, None);
    show(&mut s, DELVE);
    assert!(trusted(&s), "the page opened");
    tools(&mut s, ToolsCommand::Press);
    settle(&mut s, |s| is(s, DELVE, &ToolState::Installed));
    assert!(trusted(&s), "an install ended");
    s.save_provider_settings(choice);
    settle(&mut s, |s| s.state().provider_saves == 0);
    // Written, it is as good as any other: what the file says next counts.
    std::fs::write(d.path().join("config/lenz-code/providers.json"), "{}").unwrap();
    show(&mut s, DELVE);
    assert!(!trusted(&s));
}

#[test]
fn settings_that_cannot_be_read_are_not_replaced() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    let file = d.path().join("config/lenz-code/providers.json");
    std::fs::write(&file, "{ \"providers\": ").unwrap();
    s.dispatch(Command::SetProjectToolsTrusted(true));
    settle(&mut s, |s| s.state().provider_saves == 0);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ \"providers\": ");
    assert!(said(&s).last().is_some_and(|said| said.starts_with("Language server settings were not saved: Provider settings contain invalid JSON")), "{:?}", said(&s));
}

/// A folder whose toolchain has no rust-analyzer can take the copy that Lenz installs; one whose toolchain has it cannot.
#[test]
fn an_install_shows_on_the_folders_row() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    let root = std::fs::canonicalize(d.path().join("shop")).unwrap();
    let toolchain = |name: &str| d.path().join(".rustup/toolchains").join(name);
    for file in [root.join("core/main.rs"), root.join("cli/main.rs"), toolchain("1.90.0/bin/cargo"), toolchain("1.91.0/bin/cargo"), toolchain("1.91.0/bin/rust-analyzer")] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "").unwrap();
    }
    let file = d.path().join("config/lenz-code/providers.json");
    let mut all = settings(d.path());
    all["providers"]["rust-analyzer"] = serde_json::json!({ "env": { "PATH": d.path().join("bin"), "HOME": d.path(), "RUSTUP_HOME": d.path().join(".rustup") } });
    for (folder, version) in [("core", "1.90.0"), ("cli", "1.91.0")] { all["tools"][root.join(folder).to_str().unwrap()]["rust"]["environment"] = serde_json::json!(toolchain(version)); }
    std::fs::write(file, all.to_string()).unwrap();
    open_root(&mut s, &root);
    curl(d.path(), "while [ ! -e \"$D/go\" ]; do /bin/sleep 0.02; done\necho a proxy is in the way\necho other > \"$OUT\"");
    hold(d.path());
    show(&mut s, "rust-analyzer");
    let at = |s: &Session, folder: &str| s.state().tools().unwrap().rows.iter().position(|r| r.folder.as_deref() == Some(folder)).unwrap();
    let of = |s: &Session, folder: &str| s.state().tools().unwrap().rows[at(s, folder)].clone();
    let core = at(&s, "core");
    tools(&mut s, ToolsCommand::Select(core));
    assert_eq!(chosen(&s).button(), Some(ToolButton::Install));
    tools(&mut s, ToolsCommand::Press);
    assert_eq!((of(&s, "core").state, of(&s, "cli").state), (ToolState::Installing(0), ToolState::Chosen(toolchain("1.91.0"))));
    release(d.path());
    settle(&mut s, |s| s.installing().is_none() && !s.state().tools().unwrap().looking);
    assert_eq!((chosen(&s).folder.as_deref(), chosen(&s).button()), (Some("core"), Some(ToolButton::Retry)));
    let detail = &s.state().tools().unwrap().detail;
    assert!(detail.contains("SHA-256 differs") && detail.contains("a proxy is in the way"), "{detail}");
    assert_eq!(of(&s, "cli").failed, None);
}

/// `gopls` is on the PATH and ends with an error: its row says so, and offers the copy that Lenz installs.
#[test]
fn a_server_that_does_not_run_says_why_in_its_row() {
    let d = tempfile::tempdir().unwrap();
    let mut s = shop(d.path());
    let file = d.path().join("bin/gopls");
    std::fs::write(&file, "#!/bin/sh\necho no toolchain has it >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    provider(&mut s, d.path(), "gopls", "executable", serde_json::json!("gopls"));
    s.dispatch(Command::SetProjectToolsTrusted(true));
    let root = d.path().join("shop");
    write(&root, "go.mod", b"module shop\n");
    open(&mut s, Command::OpenRetained(root.join("main.go")), "main.go");
    settle(&mut s, |s| s.state().provider().is_some_and(|v| v.root.is_some() && matches!(v.status, semantics::Status::Missing(_))));
    let control = s.language_server_control();
    assert_eq!((control.label.as_str(), control.action), ("Install gopls…", CommandId::InstallServer));
    show(&mut s, "gopls");
    let row = chosen(&s);
    assert_eq!((&row.state, row.button()), (&ToolState::Found(file), Some(ToolButton::Install)));
    assert!(row.says().ends_with(". It does not run"), "{}", row.says());
    let detail = &s.state().tools().unwrap().detail;
    assert!(detail.contains("no toolchain has it"), "{detail}");
    // Another language's row has nothing to do with it.
    assert_eq!(self::row(&s, "typescript-language-server").failed, None);
}
