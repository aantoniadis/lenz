//! The *Tools* of the Run/Debug Configurations dialog: what each language of each project runs on.

use super::*;
use super::run_debug::{choose_tool, dialog, fake_node, field};
use crate::session::{DialogButton, DialogCommand, DEBUGGER, ENVIRONMENT, FieldInput, Picker, RUNNER};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;

const JS: &str = "shop · JavaScript, TypeScript";

/// A project `shop` in a home folder of its own, where nvm installed two versions of Node and the `PATH` has a third one,
/// which notes in the file `asked` that it was run.
struct Shop { _dir: tempfile::TempDir, home: PathBuf, root: PathBuf }

impl Shop {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        for version in ["v24.2.0", "v22.9.0"] { fake_node(&home, version); }
        program(&home.join("bin/node"), &format!("echo \"$*\" >> '{}'\necho v20.1.0", home.join("asked").display()));
        Self { root: home.join("shop"), home, _dir: dir }
    }

    fn open(&self, files: &[(&str, &str)], open: &str) -> Session { self.open_in(&self.root, files, open) }

    fn open_in(&self, root: &Path, files: &[(&str, &str)], open: &str) -> Session {
        std::fs::create_dir_all(root).unwrap();
        let mut s = project_with(root, files, open);
        s.set_home_for_test(self.home.clone());
        let env = json!({ "env": { "PATH": self.home.join("bin") } });
        let file = s.state.semantics.settings_file().to_owned();
        let mut settings: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        for provider in ["typescript-language-server", "gopls", "pyright", "ruby-lsp"] { settings["providers"][provider] = env.clone(); }
        std::fs::write(&file, settings.to_string()).unwrap();
        s.state.semantics.tools_changed();
        settle(&mut s, |s| !s.state.found.projects().is_empty());
        s
    }

    fn node(&self, version: &str) -> PathBuf { self.home.join(".nvm/versions/node").join(version) }

    /// How the Node on the `PATH` is shown.
    fn found(&self) -> String { self.home.join("bin/node").display().to_string() }
}

fn program(path: &Path, script: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Opens `path`, whatever is in it.
fn show(s: &mut Session, path: &Path) {
    s.dispatch(Command::Open(path.to_owned()));
    settle(s, |s| s.state().current_source().is_some_and(|d| d.source() == path));
}

fn press(s: &mut Session, command: DialogCommand) { s.dispatch(Command::RunDialog(command)); }

fn open_tools(s: &mut Session) {
    let crate::actions::CatalogAction::Command(open) = s.action(CommandId::ChooseTools) else { panic!("a command") };
    s.dispatch(open);
}

/// The *Tools* row in use, by its label.
fn chosen(s: &Session) -> Option<String> {
    let tool = dialog(s).tool()?;
    dialog(s).tree().into_iter().find(|r| r.tool == Some(tool)).map(|r| r.label)
}

fn select(s: &mut Session, label: &str) {
    let tool = dialog(s).tree().into_iter().find(|r| r.label == label).and_then(|r| r.tool).unwrap_or_else(|| panic!("no {label}: {:?}", dialog(s).tree()));
    press(s, DialogCommand::SelectTool(tool));
}

fn picker(s: &Session) -> &Picker { dialog(s).picker.as_ref().expect("the list is open") }

/// The open list's rows: what each says, and where it comes from.
fn rows(s: &Session) -> Vec<(String, String)> { picker(s).shown().into_iter().map(|o| (o.label, o.note)).collect() }

fn row(label: &str, note: &str) -> (String, String) { (label.into(), note.into()) }

fn look(s: &mut Session) {
    press(s, DialogCommand::OpenPicker(ENVIRONMENT));
    settle(s, |s| !picker(s).waiting);
}

fn choose(s: &mut Session, label: &str) {
    look(s);
    let at = rows(s).iter().position(|(l, _)| l == label).unwrap_or_else(|| panic!("no {label}: {:?}", rows(s)));
    press(s, DialogCommand::PickerChoose(Some(at)));
    assert!(dialog(s).picker.is_none());
}

fn value(s: &Session) -> String { field(s, ENVIRONMENT).value }

fn note(s: &Session) -> Option<String> { field(s, ENVIRONMENT).note }

fn saved(s: &Session) -> Value {
    let settings: Value = serde_json::from_slice(&std::fs::read(s.state.semantics.settings_file()).unwrap()).unwrap();
    settings["tools"].clone()
}

fn marked(s: &Session) -> Vec<String> { dialog(s).tree().into_iter().filter(|r| r.changed).map(|r| r.label).collect() }

const WEB: &str = "[[configuration]]\nname = \"Web\"\nkind = \"node\"\nfile = \"web.js\"\n";

#[test]
fn the_tools_stand_last_with_inner_projects_folded() {
    let shop = Shop::new();
    let files = [(crate::run_config::FILE, WEB), ("Gemfile", ""), ("api/go.mod", "module api"), ("package.json", "{}"), ("web.js", ""), ("web/package.json", "{}"), ("web/packages/a/package.json", "{}")];
    let mut s = shop.open(&files, "web.js");
    settle(&mut s, |s| s.state.found.projects().len() == 5);
    press(&mut s, DialogCommand::Open(Some("Web".into())));
    let tools = |s: &Session| {
        let all = dialog(s).tree();
        let at = all.iter().position(|r| r.label == "Tools").expect("the heading");
        assert!(all[..at].iter().all(|r| r.tool.is_none()) && all[at + 1..].iter().all(|r| r.tool.is_some() && r.entry.is_none()));
        all[at..].iter().map(|r| (r.depth, r.label.clone(), r.open)).collect::<Vec<_>>()
    };
    let shown = [(0, "Tools".to_owned(), None), (1, "shop · Ruby".into(), None), (1, "api · Go".into(), None), (1, JS.into(), Some(false))];
    assert_eq!(tools(&s), shown);
    let (js, all) = (dialog(&s).tree().last().unwrap().tool.unwrap(), dialog(&s).tree());
    // From the last configuration on, and back.
    press(&mut s, DialogCommand::Select(all.iter().filter_map(|r| r.entry).next_back().unwrap()));
    press(&mut s, DialogCommand::Step(true));
    assert_eq!((chosen(&s).as_deref(), dialog(&s).selected()), (Some("shop · Ruby"), None));
    press(&mut s, DialogCommand::Step(false));
    assert_eq!((chosen(&s), dialog(&s).selected().is_some()), (None, true));
    press(&mut s, DialogCommand::Fold(js, true));
    assert_eq!(tools(&s)[3..], [(1, JS.to_owned(), Some(true)), (2, "web".into(), None), (3, "packages/a".into(), None)]);
    select(&mut s, "packages/a");
    press(&mut s, DialogCommand::Step(true));
    assert_eq!(chosen(&s).as_deref(), Some("packages/a"), "the last row");
    // What is folded away is not in use, and a step goes past it.
    press(&mut s, DialogCommand::Fold(js, false));
    assert_eq!((chosen(&s).as_deref(), tools(&s).len()), (Some(JS), 4));
    for button in [DialogButton::Run, DialogButton::Debug] { assert_eq!(dialog(&s).disabled(button).as_deref(), Some("Choose a configuration")); }
    let before = dialog(&s).tree();
    for command in [DialogCommand::Remove, DialogCommand::Copy, DialogCommand::SetField(ENVIRONMENT, "x".into()), DialogCommand::Cycle(ENVIRONMENT, true)] { press(&mut s, command); }
    assert_eq!(dialog(&s).tree(), before);
    // A choice of its own is not folded away.
    press(&mut s, DialogCommand::Press(DialogButton::Cancel));
    choose_tool(&mut s, &shop.root.join("web"), "javascript", &shop.node("v24.2.0"));
    press(&mut s, DialogCommand::Open(None));
    assert_eq!(tools(&s)[3], (1, JS.to_owned(), Some(true)));
}

#[test]
fn choosing_a_version_marks_the_row_and_apply_writes_it() {
    let shop = Shop::new();
    let mut s = shop.open(&[("package.json", "{}"), ("web.js", "")], "web.js");
    open_tools(&mut s);
    assert_eq!((chosen(&s).as_deref(), value(&s)), (Some(JS), format!("Automatic · {}", shop.found())));
    look(&mut s);
    assert_eq!(rows(&s), [row("Automatic", &format!("{} · 20.1.0", shop.found())), row("24.2.0", "nvm"), row("22.9.0", "nvm"), row("Choose a program…", "")]);
    assert_eq!(picker(&s).at, 0);
    press(&mut s, DialogCommand::ClosePicker);
    choose(&mut s, "24.2.0");
    assert_eq!((value(&s).as_str(), marked(&s)), ("24.2.0 · nvm", vec![JS.to_owned()]));
    assert_eq!(saved(&s), Value::Null, "not before Apply");
    look(&mut s);
    assert_eq!(picker(&s).at, 1, "the one in use");
    press(&mut s, DialogCommand::Press(DialogButton::Apply));
    let node = shop.node("v24.2.0");
    assert_eq!(saved(&s), json!({ shop.root.to_str().unwrap(): { "javascript": { "environment": node } } }));
    assert!(!shop.root.join(crate::run_config::FILE).exists());
    assert_eq!((marked(&s).len(), dialog(&s).notice.as_deref()), (0, Some("Saved the tools of shop")));
    assert_eq!(s.state.semantics.settings().environment("javascript", &shop.root).map(|(_, c)| c), Some(crate::semantics::provider::Chosen::At(node)), "in use from now on");
    assert_eq!(dialog(&s).disabled(DialogButton::Apply).as_deref(), Some("Nothing changed"));
    // Automatic again: nothing is left of it.
    choose(&mut s, "Automatic");
    press(&mut s, DialogCommand::Press(DialogButton::Ok));
    assert_eq!((saved(&s), s.state().run_dialog().is_none()), (Value::Null, true));
}

const INNER: [(&str, &str); 4] = [("package.json", "{}"), ("web.js", ""), ("web/package.json", "{}"), ("web/a.js", "")];

#[test]
fn an_inner_project_follows_the_outer_one_until_it_is_told() {
    let shop = Shop::new();
    let mut s = shop.open(&INNER, "web/a.js");
    settle(&mut s, |s| s.state.found.projects().len() == 2);
    open_tools(&mut s);
    assert_eq!((chosen(&s).as_deref(), value(&s)), (Some("web"), format!("As in shop · Automatic · {}", shop.found())));
    select(&mut s, JS);
    choose(&mut s, "24.2.0");
    select(&mut s, "web");
    assert_eq!((value(&s).as_str(), marked(&s)), ("As in shop · 24.2.0", vec![JS.to_owned()]), "also before it is saved");
    look(&mut s);
    assert_eq!(rows(&s)[..2], [row("As in shop", "24.2.0"), row("Automatic", &format!("{} · 20.1.0", shop.found()))]);
    press(&mut s, DialogCommand::PickerChoose(Some(1)));
    assert_eq!(value(&s), format!("Automatic · {}", shop.found()));
    press(&mut s, DialogCommand::Press(DialogButton::Apply));
    let (outer, web) = (shop.root.to_str().unwrap().to_owned(), shop.root.join("web").to_str().unwrap().to_owned());
    let node = shop.node("v24.2.0");
    assert_eq!(saved(&s), json!({ &outer: { "javascript": { "environment": node } }, &web: { "javascript": { "environment": "automatic" } } }));
    assert_eq!(dialog(&s).notice.as_deref(), Some("Saved the tools of shop, web"));
    choose(&mut s, "As in shop");
    assert_eq!((value(&s).as_str(), marked(&s)), ("As in shop · 24.2.0", vec!["web".to_owned()]));
    press(&mut s, DialogCommand::Press(DialogButton::Apply));
    assert_eq!(saved(&s), json!({ &outer: { "javascript": { "environment": node } } }));
}

#[test]
fn an_inner_folder_opened_alone_names_the_outer_choice() {
    let shop = Shop::new();
    let web = shop.root.join("web");
    let mut s = shop.open_in(&web, &[("package.json", "{}"), ("a.js", "")], "a.js");
    choose_tool(&mut s, &shop.root, "javascript", &shop.node("v24.2.0"));
    open_tools(&mut s);
    assert_eq!((chosen(&s).as_deref(), value(&s).as_str()), (Some("web · JavaScript, TypeScript"), "As in shop · 24.2.0"));
    choose(&mut s, "Automatic");
    press(&mut s, DialogCommand::Press(DialogButton::Apply));
    assert_eq!(saved(&s)[web.to_str().unwrap()], json!({ "javascript": { "environment": "automatic" } }));
}

#[test]
fn cancel_writes_nothing_and_the_next_opening_shows_what_is_saved() {
    let shop = Shop::new();
    let mut s = shop.open(&INNER, "web.js");
    open_tools(&mut s);
    choose(&mut s, "24.2.0");
    press(&mut s, DialogCommand::Press(DialogButton::Cancel));
    assert_eq!(saved(&s), Value::Null);
    choose_tool(&mut s, &shop.root, "javascript", &shop.node("v22.9.0"));
    open_tools(&mut s);
    assert_eq!((value(&s).as_str(), marked(&s).len()), ("22.9.0 · nvm", 0));
    // One that was removed since says so.
    std::fs::remove_dir_all(shop.node("v22.9.0")).unwrap();
    open_tools(&mut s);
    assert_eq!((value(&s).as_str(), note(&s).as_deref()), ("22.9.0 · nvm", Some("Node 22.9.0 (nvm) is gone")));
}

#[test]
fn apply_with_two_files_keeps_what_could_not_be_saved() {
    let shop = Shop::new();
    let mut s = shop.open(&[(crate::run_config::FILE, WEB), ("package.json", "{}"), ("web.js", ""), ("b.js", "")], "web.js");
    let (run, providers) = (shop.root.join(crate::run_config::FILE), s.state.semantics.settings_file().to_owned());
    let settings = std::fs::read(&providers).unwrap();
    press(&mut s, DialogCommand::Open(Some("Web".into())));
    press(&mut s, DialogCommand::SetField("file", "b.js".into()));
    select(&mut s, JS);
    choose(&mut s, "24.2.0");
    assert_eq!(marked(&s), ["Web", JS]);
    // Neither, while the settings cannot be read.
    std::fs::write(&providers, "{").unwrap();
    press(&mut s, DialogCommand::Press(DialogButton::Ok));
    assert!(dialog(&s).error.as_deref().is_some_and(|e| e.contains("invalid JSON")), "{:?}", dialog(&s).error);
    assert_eq!((marked(&s), std::fs::read_to_string(&run).unwrap()), (vec!["Web".to_owned(), JS.into()], WEB.to_owned()));
    // The tools, while the configurations cannot.
    std::fs::write(&providers, &settings).unwrap();
    std::fs::write(&run, "[[configuration").unwrap();
    press(&mut s, DialogCommand::Press(DialogButton::Ok));
    assert!(dialog(&s).error.is_some());
    assert_eq!((marked(&s), saved(&s).is_null()), (vec!["Web".to_owned()], false));
    std::fs::write(&run, WEB).unwrap();
    press(&mut s, DialogCommand::Press(DialogButton::Apply));
    assert!(marked(&s).is_empty() && dialog(&s).error.is_none(), "{:?}", dialog(&s).error);
    assert!(std::fs::read_to_string(&run).unwrap().contains("b.js"));
    // A tab with changes to the file of configurations does not hold back the tools.
    press(&mut s, DialogCommand::Press(DialogButton::Cancel));
    show(&mut s, &run);
    s.dispatch(Command::InsertText { text: "# mine\n".into(), kind: crate::text::EditKind::Typing });
    open_tools(&mut s);
    select(&mut s, JS);
    choose(&mut s, "22.9.0");
    press(&mut s, DialogCommand::Press(DialogButton::Apply));
    assert_eq!((marked(&s).len(), dialog(&s).error.as_deref()), (0, None));
}

#[test]
fn a_late_answer_does_not_fill_another_rows_list() {
    let shop = Shop::new();
    let mut s = shop.open(&[("go.mod", "module shop"), ("package.json", "{}"), ("web.js", "")], "web.js");
    settle(&mut s, |s| s.state.found.projects().len() == 2);
    program(&shop.home.join("bin/go"), "echo go version go1.25.0 linux/amd64");
    // The answer for Node's list, held back.
    let late = |s: &mut Session| {
        open_tools(s);
        press(s, DialogCommand::OpenPicker(ENVIRONMENT));
        let rx = s.completions();
        loop {
            match rx.recv_blocking().unwrap() { seen @ Completion::ToolsSeen { .. } => break seen, other => { s.dispatch(other); } }
        }
    };
    let answer = late(&mut s);
    select(&mut s, "shop · Go");
    s.dispatch(answer);
    assert!(dialog(&s).picker.is_none(), "the list was closed");
    let answer = late(&mut s);
    select(&mut s, "shop · Go");
    press(&mut s, DialogCommand::OpenPicker(ENVIRONMENT));
    s.dispatch(answer);
    assert!(picker(&s).waiting && !rows(&s).iter().any(|(label, _)| label == "24.2.0"), "{:?}", rows(&s));
    settle(&mut s, |s| !picker(s).waiting);
    assert_eq!(rows(&s), [row("Automatic", &format!("{} · 1.25.0", shop.home.join("bin/go").display())), row("Choose a program…", "")]);
    // The dialog was closed and opened again.
    let answer = late(&mut s);
    press(&mut s, DialogCommand::Press(DialogButton::Cancel));
    open_tools(&mut s);
    s.dispatch(answer);
    assert!(dialog(&s).picker.is_none());
}

#[test]
fn a_filter_typed_while_lenz_looks_is_kept() {
    let shop = Shop::new();
    let mut s = shop.open(&INNER, "web/a.js");
    settle(&mut s, |s| s.state.found.projects().len() == 2);
    open_tools(&mut s);
    press(&mut s, DialogCommand::OpenPicker(ENVIRONMENT));
    assert!(picker(&s).waiting);
    assert_eq!(rows(&s), [row("As in shop", "Automatic"), row("Automatic", &shop.found())]);
    press(&mut s, DialogCommand::PickerFilter("24".into()));
    press(&mut s, DialogCommand::PickerChoose(None));
    assert!(picker(&s).waiting && rows(&s).is_empty(), "there is nothing to take yet");
    settle(&mut s, |s| !picker(s).waiting);
    assert_eq!((picker(&s).filter.as_str(), rows(&s)), ("24", vec![row("24.2.0", "nvm")]));
    press(&mut s, DialogCommand::PickerFilter("NVM".into()));
    assert_eq!(rows(&s).len(), 2, "where it comes from is found too");
    press(&mut s, DialogCommand::PickerChoose(None));
    assert_eq!(value(&s), "24.2.0 · nvm");
    // A row highlighted meanwhile stays so.
    press(&mut s, DialogCommand::OpenPicker(ENVIRONMENT));
    press(&mut s, DialogCommand::PickerSelect(0));
    settle(&mut s, |s| !picker(s).waiting);
    assert_eq!((picker(&s).at, rows(&s)[2].0.as_str()), (0, "24.2.0"));
}

#[test]
fn a_typed_path_is_used_or_says_why_not() {
    let shop = Shop::new();
    let mut s = shop.open(&INNER, "web.js");
    let node = shop.home.join("opt/node24");
    program(&node.join("bin/node"), "echo v24.9.0");
    open_tools(&mut s);
    look(&mut s);
    let last = rows(&s).len() - 1;
    press(&mut s, DialogCommand::PickerChoose(Some(last)));
    assert_eq!((picker(&s).filter.as_str(), rows(&s)), ("/", vec![row("Type the path of node or of its folder", "")]));
    press(&mut s, DialogCommand::PickerChoose(None));
    let nowhere = shop.home.join("opt");
    press(&mut s, DialogCommand::PickerFilter(nowhere.display().to_string()));
    assert_eq!(rows(&s), [row(&format!("There is no node in {}", nowhere.display()), "")]);
    press(&mut s, DialogCommand::PickerChoose(None));
    assert!(dialog(&s).picker.is_some() && marked(&s).is_empty(), "it cannot be taken");
    for typed in [format!("/{}/", node.display()), "~/opt/node24".into(), node.join("bin/node").display().to_string()] {
        press(&mut s, DialogCommand::PickerFilter(typed.clone()));
        let path = if typed.ends_with("bin/node") { node.join("bin/node") } else { node.clone() };
        assert_eq!(rows(&s), [row(&format!("Use {}", path.display()), "")], "{typed}");
    }
    press(&mut s, DialogCommand::PickerFilter("~/opt/node24".into()));
    press(&mut s, DialogCommand::PickerChoose(None));
    assert_eq!((value(&s), dialog(&s).picker.is_none()), (node.display().to_string(), true));
    // It is in the list from now on.
    look(&mut s);
    assert_eq!((picker(&s).at, &rows(&s)[1]), (1, &row(&node.display().to_string(), "")));
    press(&mut s, DialogCommand::Press(DialogButton::Apply));
    assert_eq!(saved(&s)[shop.root.to_str().unwrap()]["javascript"]["environment"], json!(node));
}

#[test]
fn the_command_opens_the_open_files_project_and_language() {
    let shop = Shop::new();
    let far = |i: usize| (format!("packages/deep/p{i:02}/package.json"), "{}".to_owned());
    let mut files: Vec<(String, String)> = (0..25).map(far).collect();
    for name in ["Gemfile", "README.md", "web/src/a.ts", "tools/x.py", "packages/deep/p24/src/b.ts"] { files.push((name.into(), String::new())) }
    files.push(("web/package.json".into(), "{}".into()));
    let files: Vec<(&str, &str)> = files.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
    let mut s = shop.open(&files, "web/src/a.ts");
    settle(&mut s, |s| s.state.found.projects().len() > 20);
    let row = |s: &mut Session, open: &str| {
        show(s, &shop.root.join(open));
        open_tools(s);
        let label = chosen(s).unwrap();
        press(s, DialogCommand::Press(DialogButton::Cancel));
        label
    };
    assert_eq!(row(&mut s, "web/src/a.ts"), "web · JavaScript, TypeScript");
    assert_eq!(row(&mut s, "web/package.json"), "web · JavaScript, TypeScript");
    assert_eq!(row(&mut s, "README.md"), "shop · Ruby", "the first one");
    assert_eq!(row(&mut s, "packages/deep/p24/src/b.ts"), "packages/deep/p24 · JavaScript, TypeScript", "one more than are listed");
    assert_eq!(row(&mut s, "tools/x.py"), "shop · Python");
    // It is said why there are none.
    let empty = tempfile::tempdir().unwrap();
    let mut s = session(empty.path());
    assert_eq!(s.disabled(CommandId::ChooseTools), Some("Open a project folder first"));
    std::fs::write(empty.path().join("a.txt"), "").unwrap();
    s.dispatch(Command::OpenRoot(empty.path().to_owned()));
    settle(&mut s, scanned);
    assert_eq!(s.disabled(CommandId::ChooseTools), Some("There is no project here of a language that Lenz runs"));
}

#[test]
fn opening_the_dialog_looks_for_nothing() {
    let shop = Shop::new();
    let mut s = shop.open(&INNER, "web.js");
    let asked = || std::fs::read_to_string(shop.home.join("asked")).unwrap_or_default();
    open_tools(&mut s);
    press(&mut s, DialogCommand::Step(false));
    press(&mut s, DialogCommand::Step(true));
    let until = std::time::Instant::now() + Duration::from_millis(300);
    while std::time::Instant::now() < until {
        if let Ok(c) = s.completions().recv_blocking_timeout() { assert!(!matches!(c, Completion::ToolsSeen { .. })); s.dispatch(c); }
    }
    assert_eq!(asked(), "");
    look(&mut s);
    assert_eq!(asked(), "--version\n", "once, for the one that Automatic takes");
}

#[test]
fn the_row_says_when_the_server_goes_another_way() {
    let shop = Shop::new();
    let sdk = |v: &str| { let go = shop.home.join("sdk").join(v); program(&go.join("bin/go"), ""); go };
    let (go, ruby) = (sdk("go1.26.0"), shop.home.join(".rbenv/versions/3.4.1"));
    program(&ruby.join("bin/ruby"), "");
    let python = shop.home.join("envs/data");
    program(&python.join("bin/python3"), "");
    std::fs::create_dir_all(python.join("conda-meta")).unwrap();
    let files = [("go.work", "use ./api"), ("api/go.mod", "module api"), ("ml/pyproject.toml", ""), ("ml/a.py", ""), ("ml/pyrightconfig.json", "{ \"venvPath\": \".\", \"venv\": \"env\" }"), ("Gemfile", ""), ("web.js", "")];
    let mut s = shop.open(&files, "web.js");
    settle(&mut s, |s| s.state.found.projects().len() == 4);
    open_tools(&mut s);
    // The folder that the server runs for has a row too, to choose for all of it.
    select(&mut s, "shop · Go");
    let tool = dialog(&s).tool().unwrap();
    press(&mut s, DialogCommand::Fold(tool, true));
    select(&mut s, "api");
    assert_eq!(note(&s), None, "both take the same");
    let typed = |s: &mut Session, path: &Path| {
        press(s, DialogCommand::OpenPicker(ENVIRONMENT));
        press(s, DialogCommand::PickerFilter(path.display().to_string()));
        press(s, DialogCommand::PickerChoose(None));
    };
    typed(&mut s, &go);
    assert_eq!(note(&s).as_deref(), Some("gopls runs once for shop and takes that project's Go"));
    select(&mut s, "shop · Go");
    typed(&mut s, &go);
    select(&mut s, "api");
    assert_eq!(note(&s), None);
    select(&mut s, "ml · Python");
    assert!(note(&s).is_some_and(|n| n.contains("ml/env does not exist")), "{:?}", note(&s));
    typed(&mut s, &python);
    assert_eq!(note(&s).as_deref(), Some("Pyright keeps the environment that pyrightconfig.json names"));
    select(&mut s, "shop · Ruby");
    typed(&mut s, &ruby);
    assert_eq!(note(&s), Some(format!("Ruby 3.4.1 has no ruby-lsp: run {} install ruby-lsp", ruby.join("bin/gem").display())));
}

#[test]
fn the_row_says_that_the_server_waits_until_the_folder_is_trusted() {
    let shop = Shop::new();
    let python = shop.root.join(".venv");
    program(&python.join("bin/python3"), "");
    std::fs::write(python.join("pyvenv.cfg"), "version = 3.12.1\n").unwrap();
    let mut s = shop.open(&[("pyproject.toml", ""), ("a.py", "")], "a.py");
    let shows = |s: &mut Session, trusted: bool| {
        let file = s.state.semantics.settings_file().to_owned();
        let mut settings: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        settings["trusted"] = if trusted { json!([shop.root]) } else { json!([]) };
        std::fs::write(&file, settings.to_string()).unwrap();
        s.state.semantics.tools_changed();
        s.state.semantics.settings_changed();
        open_tools(s);
        press(s, DialogCommand::OpenPicker(ENVIRONMENT));
        press(s, DialogCommand::PickerFilter(python.display().to_string()));
        press(s, DialogCommand::PickerChoose(None));
        let note = note(s);
        press(s, DialogCommand::Press(DialogButton::Cancel));
        note
    };
    assert_eq!(shows(&mut s, false).as_deref(), Some("Pyright gets it only in a folder you trust: Trust Project Tools in This Folder"));
    assert_eq!(shows(&mut s, true), None);
}

#[test]
fn an_environment_that_the_project_names_and_does_not_have_is_said_below() {
    let shop = Shop::new();
    let mut s = shop.open(&[("pyrightconfig.json", "{ \"venvPath\": \".\", \"venv\": \"gone\" }"), ("requirements.txt", ""), ("jobs/requirements.txt", ""), ("jobs/a.py", "")], "jobs/a.py");
    settle(&mut s, |s| s.state.found.projects().len() == 2);
    open_tools(&mut s);
    assert_eq!((chosen(&s).as_deref(), value(&s).as_str()), (Some("jobs"), "As in shop · Automatic"));
    let why = format!("The configured Python environment {} does not exist", shop.root.join("gone").display());
    assert!(note(&s).is_some_and(|n| n.starts_with(&why)), "{:?}", note(&s));
    look(&mut s);
    assert_eq!(rows(&s)[..2], [row("As in shop", "Automatic"), row("Automatic", "")]);
}

/// Has the tests of the framework `id` in `folder` begin with `text`.
pub(super) fn begins(s: &mut Session, folder: &Path, key: &str, id: &str, text: &str) {
    super::run_debug::choose_tools(s, folder, key, |tools| { tools.starts_with.insert(id.into(), text.into()); });
}

/// The Python project of `python_tests`, with a stand-in for `uv` on the `PATH` that notes its folder, its name and its
/// arguments.
fn uv_project(root: &Path, run: &str) -> Session {
    super::js_tests::tool(root, "tools/uv");
    let mut s = super::python_tests::python_project(root, &[(crate::run_config::FILE, run)]);
    super::test_runs::provider_env(&mut s, root, "pyright", json!({"PATH": format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default())}));
    s
}

const TAX: &str = "[[configuration]]\nname = \"tax\"\nkind = \"pytest\"\npath = \"tests/test_tax.py\"\ncwd = \"api\"\npython_args = [\"-X\", \"dev\"]\n";

fn said(s: &Session) -> Vec<String> { s.state().messages.iter().map(|m| m.to_string()).collect() }

#[test]
fn every_run_of_tests_begins_as_the_user_says() {
    use super::python_tests::{explorer, ran};
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = uv_project(&root, TAX);
    begins(&mut s, &root, "python", "pytest", "uv run pytest");
    let uv = |args: &[&str]| ["api", "uv", "run", "pytest"].iter().chain(args).map(|a| (*a).to_owned()).collect::<Vec<_>>();
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Line(6))), uv(&["tests/shop/test_cart.py::TestCart"]));
    assert!(said(&s).contains(&"Running pytest: TestCart (uv run pytest)".to_owned()), "{:?}", said(&s));
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::File)), uv(&["tests/shop/test_cart.py"]));
    explorer(&mut s, "api/tests");
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Explorer)), uv(&["tests/test_tax.py", "tests/shop/test_cart.py"]));
    assert_eq!(ran(&mut s, &root, Command::Launch { name: "tax".into(), debug: false }), uv(&["tests/test_tax.py"]));
    assert_eq!(ran(&mut s, &root, Command::RerunTests { failed: false }), uv(&["tests/test_tax.py"]));
    assert!(said(&s).contains(&"Running tax (uv run pytest)".to_owned()), "{:?}", said(&s));
    // Another runner begins as ever.
    begins(&mut s, &root, "python", "pytest", "");
    begins(&mut s, &root, "python", "unittest", "uv run python -m unittest");
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Explorer))[..3], ["api", "-m", "pytest"]);
}

#[test]
fn python_arguments_are_left_out_with_a_word() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = uv_project(&root, TAX);
    const LEFT_OUT: &str = "“uv run pytest” takes the place of Python and its arguments: -X dev is left out";
    let ran = super::python_tests::ran;
    assert_eq!(ran(&mut s, &root, Command::Launch { name: "tax".into(), debug: false }), ["api", "-X", "dev", "-m", "pytest", "tests/test_tax.py"]);
    begins(&mut s, &root, "python", "pytest", "uv run pytest");
    assert_eq!(ran(&mut s, &root, Command::Launch { name: "tax".into(), debug: false }), ["api", "uv", "run", "pytest", "tests/test_tax.py"]);
    assert_eq!(said(&s).iter().filter(|m| *m == LEFT_OUT).count(), 1, "{:?}", said(&s));
    // A button gives none.
    ran(&mut s, &root, Command::RunTests(RunScope::File));
    assert_eq!(said(&s).iter().filter(|m| *m == LEFT_OUT).count(), 1);
}

#[test]
fn a_beginning_that_cannot_run_opens_no_tab() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = uv_project(&root, TAX);
    std::fs::write(root.join("out"), "{\"event\":\"example\",\"file\":\"tests/shop/test_cart.py\",\"line\":8,\"name\":\"TestCart::test_total\",\"status\":\"passed\"}\n").unwrap();
    super::python_tests::ran(&mut s, &root, Command::RunTests(RunScope::File));
    let marks = super::python_tests::marks(&s);
    assert!(marks.contains(&(7, '✓')), "{marks:?}");
    begins(&mut s, &root, "python", "pytest", "no-such-uv pytest");
    for command in [Command::RunTests(RunScope::File), Command::Launch { name: "tax".into(), debug: false }] {
        s.dispatch(command);
        assert_eq!(s.state().messages.last().unwrap(), "Run Tests: Starts with: there is no no-such-uv on the PATH");
        assert!(!s.state().test_results().running());
        assert_eq!(super::python_tests::marks(&s), marks);
    }
    assert_eq!(s.state().terminal().view(crate::terminal::Panel::Run).tabs().count(), 1);
}

#[test]
fn an_inner_project_runs_the_outer_ones_bin_test() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    super::js_tests::tool(&root, "bin/test");
    let mut s = uv_project(&root, TAX);
    begins(&mut s, &root, "python", "pytest", "bin/test --fast");
    assert_eq!(super::python_tests::ran(&mut s, &root, Command::RunTests(RunScope::File)), ["api", "test", "--fast", "tests/shop/test_cart.py"]);
}

fn labels(s: &mut Session, row: &str) -> Vec<&'static str> {
    select(s, row);
    dialog(s).fields().iter().map(|f| f.label).collect()
}

/// The runner in the row in use, and the grey text of the field for what `id`'s command begins with.
fn runner(s: &Session) -> String { field(s, RUNNER).value }

fn grey(s: &Session, id: &'static str) -> String { field(s, id).placeholder.into_owned() }

fn begin(s: &mut Session, id: &'static str, text: &str) { press(s, DialogCommand::SetField(id, text.into())); }

fn list_runners(s: &mut Session) -> Vec<(String, String)> {
    press(s, DialogCommand::OpenPicker(RUNNER));
    rows(s)
}

fn choose_runner(s: &mut Session, label: &str) {
    let at = list_runners(s).iter().position(|(l, _)| l == label).unwrap_or_else(|| panic!("no {label}: {:?}", rows(s)));
    press(s, DialogCommand::PickerChoose(Some(at)));
    assert!(dialog(s).picker.is_none());
}

const VITEST: &str = "{\"devDependencies\": {\"vitest\": \"5\"}}";
const WEB_ROW: &str = "web · JavaScript, TypeScript";

#[test]
fn a_row_shows_its_runner_and_how_it_starts() {
    let shop = Shop::new();
    program(&shop.root.join("bin/rails"), "");
    let files = [("Gemfile", ""), ("spec/a_spec.rb", ""), ("test/a_test.rb", ""), ("web/package.json", VITEST), ("web/a.js", ""), ("empty/package.json", "{}"), ("backend/pyproject.toml", ""), ("backend/a.py", ""),
        ("tool/go.mod", "module tool\n"), ("app/pom.xml", "<project/>"), ("crate/Cargo.toml", "[package]\nname = \"crate\"\n"), ("gem/Gemfile", "")];
    let mut s = shop.open(&files, "web/a.js");
    settle(&mut s, |s| s.state.found.projects().len() == 8);
    open_tools(&mut s);
    assert_eq!(labels(&mut s, WEB_ROW), ["Node", "Test runner", "Vitest starts with"]);
    assert_eq!((runner(&s).as_str(), grey(&s, "vitest").as_str(), field(&s, "vitest").value.as_str()), ("Automatic · Vitest", "vitest", ""));
    assert_eq!((field(&s, RUNNER).input, field(&s, "vitest").input), (FieldInput::Listed, FieldInput::Text));
    assert_eq!(labels(&mut s, "empty · JavaScript, TypeScript"), ["Node", "Test runner"]);
    assert_eq!(runner(&s), "Automatic · none found");
    assert_eq!(labels(&mut s, "backend · Python"), ["Python", "Test runner", "pytest starts with"]);
    assert_eq!(labels(&mut s, "shop · Ruby"), ["Ruby", "RSpec starts with", "Rails tests start with"]);
    assert_eq!((grey(&s, "rspec"), grey(&s, "minitest")), ("bundle exec rspec".into(), "bin/rails test".into()));
    unfolded(&mut s, "shop · Ruby");
    assert_eq!(labels(&mut s, "gem"), ["Ruby"]);
    assert_eq!(labels(&mut s, "tool · Go"), ["Go", "go test starts with"]);
    assert_eq!(labels(&mut s, "app · Java, Kotlin"), ["JDK"]);
    let two = if cfg!(target_os = "linux") { &["cargo test starts with", "Debugger"][..] } else { &["cargo test starts with"] };
    assert_eq!(&labels(&mut s, "crate · Rust")[1..], two);
}

fn unfolded(s: &mut Session, label: &str) {
    let row = dialog(s).tree().into_iter().find(|r| r.label == label).and_then(|r| r.tool).unwrap();
    press(s, DialogCommand::Fold(row, true));
}

#[test]
fn the_runners_list_has_those_that_run_here() {
    let shop = Shop::new();
    let mut s = shop.open(&[("pyproject.toml", ""), ("a.py", ""), ("web/manage.py", "import django\n"), ("web/b.py", "")], "a.py");
    settle(&mut s, |s| s.state.found.projects().len() == 2);
    open_tools(&mut s);
    assert_eq!(list_runners(&mut s), [row("Automatic", "pytest"), row("pytest", ""), row("unittest", "")]);
    assert_eq!((picker(&s).at, picker(&s).waiting), (0, false));
    // A path is no runner.
    press(&mut s, DialogCommand::PickerFilter("/usr".into()));
    assert_eq!(rows(&s), []);
    press(&mut s, DialogCommand::PickerFilter("unit".into()));
    press(&mut s, DialogCommand::PickerChoose(None));
    assert_eq!((runner(&s).as_str(), labels(&mut s, "shop · Python")[2]), ("unittest", "unittest starts with"));
    unfolded(&mut s, "shop · Python");
    select(&mut s, "web");
    assert_eq!(runner(&s), "As in shop · unittest");
    assert_eq!(list_runners(&mut s), [row("As in shop", "unittest"), row("Automatic", "pytest"), row("pytest", ""), row("unittest", ""), row("Django tests", "")]);
    press(&mut s, DialogCommand::PickerChoose(Some(1)));
    assert_eq!(runner(&s), "Automatic · pytest");
    choose_runner(&mut s, "Django tests");
    assert_eq!((runner(&s).as_str(), grey(&s, "django-test").as_str()), ("Django tests", "python manage.py test"));
    list_runners(&mut s);
    assert_eq!(picker(&s).at, 4, "the one in use");
    // The version's list is still the version's.
    look(&mut s);
    assert_eq!(rows(&s)[0].0, "As in shop");
    assert!(rows(&s).iter().any(|r| r.0 == "Choose a program…"));
}

#[test]
fn another_runner_brings_its_own_beginning() {
    let shop = Shop::new();
    let mut s = shop.open(&[("package.json", VITEST), ("a.js", "")], "a.js");
    open_tools(&mut s);
    begin(&mut s, "vitest", "pnpm vitest ");
    assert_eq!((field(&s, "vitest").value.as_str(), marked(&s)), ("pnpm vitest ", vec![JS.to_owned()]), "as it is typed");
    assert_eq!((dialog(&s).value("vitest"), dialog(&s).value(RUNNER)), ("pnpm vitest ", ""), "what the keys edit");
    choose_runner(&mut s, "Jest");
    assert_eq!((labels(&mut s, JS)[2], field(&s, "jest").value.as_str()), ("Jest starts with", ""));
    // The field that is not there takes nothing.
    begin(&mut s, "vitest", "x");
    choose_runner(&mut s, "Automatic");
    assert_eq!((runner(&s).as_str(), field(&s, "vitest").value.as_str()), ("Automatic · Vitest", "pnpm vitest "));
    begin(&mut s, "vitest", "");
    assert_eq!(marked(&s), Vec::<String>::new());
}

#[test]
fn an_inner_project_shows_the_outer_beginning_greyed() {
    let shop = Shop::new();
    let mut s = shop.open(&[("package.json", VITEST), ("web/package.json", VITEST), ("web/a.js", "")], "web/a.js");
    settle(&mut s, |s| s.state.found.projects().len() == 2);
    open_tools(&mut s);
    select(&mut s, JS);
    begin(&mut s, "vitest", "pnpm vitest");
    select(&mut s, "web");
    assert_eq!((grey(&s, "vitest").as_str(), field(&s, "vitest").value.as_str()), ("pnpm vitest", ""));
    press(&mut s, DialogCommand::Press(DialogButton::Apply));
    assert_eq!(saved(&s), json!({ shop.root.to_str().unwrap(): { "javascript": { "starts_with": { "vitest": "pnpm vitest" } } } }));
    // The inner folder opened by itself.
    let mut s = shop.open_in(&shop.root.join("web"), &[("package.json", VITEST), ("a.js", "")], "a.js");
    super::run_debug::choose_tools(&mut s, &shop.root, "javascript", |tools| { tools.runner = Some("jest".into()); tools.starts_with.insert("jest".into(), "pnpm jest".into()); });
    open_tools(&mut s);
    assert_eq!((runner(&s).as_str(), grey(&s, "jest").as_str()), ("As in shop · Jest", "pnpm jest"));
}

#[test]
fn apply_writes_runner_and_beginning_and_the_offers_follow() {
    let shop = Shop::new();
    let mut s = shop.open(&[("package.json", "{\"devDependencies\": {\"vitest\": \"5\", \"jest\": \"30\"}}"), ("a.js", "")], "a.js");
    let offered = |s: &Session| s.state.found.configurations.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
    settle(&mut s, |s| offered(s) == ["Vitest", "Jest"]);
    open_tools(&mut s);
    choose_runner(&mut s, "Jest");
    begin(&mut s, "jest", "  pnpm jest ");
    press(&mut s, DialogCommand::Press(DialogButton::Apply));
    let root = shop.root.to_str().unwrap();
    assert_eq!(saved(&s), json!({ root: { "javascript": { "runner": "jest", "starts_with": { "jest": "pnpm jest" } } } }));
    assert_eq!((field(&s, "jest").value.as_str(), marked(&s).len(), dialog(&s).notice.as_deref()), ("pnpm jest", 0, Some("Saved the tools of shop")));
    settle(&mut s, |s| offered(s) == ["Jest"]);
    // Emptied again, the entry is gone; blanks are nothing.
    choose_runner(&mut s, "Automatic");
    begin(&mut s, "jest", "x");
    choose_runner(&mut s, "Jest");
    begin(&mut s, "jest", "  ");
    choose_runner(&mut s, "Automatic");
    press(&mut s, DialogCommand::Press(DialogButton::Apply));
    assert_eq!(saved(&s), Value::Null);
    begin(&mut s, "vitest", " ");
    press(&mut s, DialogCommand::Press(DialogButton::Apply));
    assert_eq!((saved(&s), marked(&s).len(), dialog(&s).error.as_deref()), (Value::Null, 0, None));
}

#[test]
fn an_open_quote_keeps_apply_from_saving() {
    let shop = Shop::new();
    let mut s = shop.open(&[("package.json", VITEST), ("a.js", "")], "a.js");
    open_tools(&mut s);
    begin(&mut s, "vitest", "pnpm 'vitest");
    assert_eq!(field(&s, "vitest").error, Some("A quote is not closed"));
    press(&mut s, DialogCommand::Press(DialogButton::Ok));
    assert_eq!((dialog(&s).error.as_deref(), saved(&s)), (Some("“shop · JavaScript, TypeScript”: A quote is not closed"), Value::Null));
    begin(&mut s, "vitest", "pnpm 'vitest'");
    press(&mut s, DialogCommand::Press(DialogButton::Ok));
    assert!(s.state().run_dialog().is_none() && !saved(&s).is_null());
}

#[test]
fn a_runner_of_a_newer_lenz_is_shown_and_kept() {
    let shop = Shop::new();
    let mut s = shop.open(&[("package.json", VITEST), ("a.js", "")], "a.js");
    super::run_debug::choose_tools(&mut s, &shop.root, "javascript", |tools| tools.runner = Some("nextest".into()));
    open_tools(&mut s);
    assert_eq!((runner(&s).as_str(), labels(&mut s, JS)[2]), ("nextest · unknown to this Lenz", "Vitest starts with"));
    assert_eq!(list_runners(&mut s)[..2], [row("Automatic", "Vitest"), row("nextest", "unknown to this Lenz")]);
    assert_eq!(picker(&s).at, 1);
    begin(&mut s, "vitest", "pnpm vitest");
    press(&mut s, DialogCommand::Press(DialogButton::Apply));
    assert_eq!(saved(&s)[shop.root.to_str().unwrap()]["javascript"]["runner"], "nextest");
}

fn debuggers(s: &mut Session) -> Vec<(String, String)> {
    press(s, DialogCommand::OpenPicker(DEBUGGER));
    rows(s)
}

fn choose_debugger(s: &mut Session, label: &str) {
    let at = debuggers(s).iter().position(|(l, _)| l == label).unwrap();
    press(s, DialogCommand::PickerChoose(Some(at)));
}

fn rust_settings(s: &Session) -> Value {
    let all: Value = serde_json::from_slice(&std::fs::read(s.state.semantics.settings_file()).unwrap()).unwrap();
    all["providers"]["rust-analyzer"].clone()
}

#[cfg(target_os = "linux")]
#[test]
fn rust_and_c_have_two_debuggers_for_all_projects() {
    let shop = Shop::new();
    let mut s = shop.open(&[("a/Cargo.toml", "[package]\nname = \"a\"\n"), ("b/Cargo.toml", "[package]\nname = \"b\"\n"), ("c/CMakeLists.txt", "project(c)\n"), ("c/main.c", ""), ("go/go.mod", "module x\n"), ("a/x.rs", "")], "a/x.rs");
    super::test_runs::provider(&mut s, &shop.root, "rust-analyzer", "debugger", json!("/opt/lldb-dap"));
    settle(&mut s, |s| s.state.found.projects().len() == 4);
    open_tools(&mut s);
    assert_eq!(labels(&mut s, "c · C, C++"), ["Debugger"]);
    assert_eq!(field(&s, DEBUGGER).value, "Automatic · LLDB");
    assert_eq!(field(&s, DEBUGGER).note.as_deref(), Some("For all C, C++ projects on this computer"));
    assert_eq!(labels(&mut s, "go · Go"), ["Go", "go test starts with"], "one debugger is no choice");
    assert_eq!(labels(&mut s, "a · Rust").last(), Some(&"Debugger"));
    assert_eq!(field(&s, DEBUGGER).value, "Automatic · LLDB · /opt/lldb-dap");
    assert_eq!(debuggers(&mut s), [row("Automatic", "LLDB"), row("LLDB", ""), row("GDB", "")]);
    assert_eq!(picker(&s).at, 0);
    choose_debugger(&mut s, "GDB");
    assert_eq!((field(&s, DEBUGGER).value.as_str(), marked(&s)), ("GDB", vec!["a · Rust".to_owned(), "b · Rust".to_owned()]));
    press(&mut s, DialogCommand::Press(DialogButton::Apply));
    assert_eq!((rust_settings(&s), marked(&s).len()), (json!({ "debugger_name": "gdb", "executable": "/nonexistent/rust-analyzer" }), 0), "LLDB's path is not GDB's");
    assert_eq!(saved(&s), Value::Null, "nothing is written for a project");
    assert_eq!(s.state.semantics.settings().providers["rust-analyzer"].debugger_name.as_deref(), Some("gdb"), "in use from now on");
    select(&mut s, "b · Rust");
    assert_eq!(field(&s, DEBUGGER).value, "GDB");
    debuggers(&mut s);
    assert_eq!(picker(&s).at, 2);
    press(&mut s, DialogCommand::ClosePicker);
    choose_debugger(&mut s, "Automatic");
    press(&mut s, DialogCommand::Press(DialogButton::Apply));
    assert_eq!(rust_settings(&s), json!({ "executable": "/nonexistent/rust-analyzer" }));
}
