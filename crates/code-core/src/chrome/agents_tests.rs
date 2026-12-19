use super::*;
use lenz_agent::setup::{Command as C, FieldId, Paths};
use lenz_agent::config::Agent;
use std::path::PathBuf;

struct NoMachine;

impl setup::Host for NoMachine {
    fn program(&self, _: &str) -> Option<PathBuf> { None }
    fn env(&self, _: &str) -> Option<String> { None }
    fn read_key(&self, _: &Agent) -> Result<Option<String>, String> { Ok(None) }
    fn write_key(&self, _: &Agent, _: &str) -> Result<(), String> { Ok(()) }
    fn forget_key(&self, _: &Agent) -> Result<(), String> { Ok(()) }
}

fn opened(dir: &tempfile::TempDir) -> Setup {
    Setup::open(Paths { agents: dir.path().join("agents.toml"), secrets: dir.path().join("secrets.toml") }, lenz_agent::policy::Place::default(), &NoMachine)
}

fn choose(setup: &mut Setup, id: FieldId, value: &str) {
    let Page::Form(form) = setup.page() else { panic!("{:?}", setup.page()) };
    let at = form.fields.iter().position(|f| f.id == id).unwrap_or_else(|| panic!("no {id:?}"));
    setup.command(C::Focus(at), &NoMachine);
    for _ in 0..12 {
        if matches!(setup.page(), Page::Form(f) if f.value(id) == value) { return; }
        setup.command(C::Cycle(1), &NoMachine);
    }
    panic!("{id:?} never reads {value}");
}

fn setup_focus(setup: &Setup) -> Option<FieldId> { match setup.page() { Page::Form(f) => f.focused().map(|f| f.id), _ => None } }

fn named(name: &str) -> field_edit::Key<'_> { field_edit::Key { name, ..Default::default() } }

#[test]
fn each_page_maps_the_same_keys_and_typing_goes_to_text_fields_only() {
    let dir = tempfile::tempdir().unwrap();
    let mut setup = opened(&dir);
    assert_eq!(setup.title(), "Choose an Agent");
    assert_eq!(key(&setup, &named("enter")), Some(KeyAction::Dialog(C::Pick)));
    assert_eq!(key(&setup, &named("l")), Some(KeyAction::Dialog(C::LookLocal)));
    assert_eq!(key(&setup, &field_edit::Key { name: "l", control: true, ..Default::default() }), None);
    assert_eq!(key(&setup, &named("escape")), Some(KeyAction::Dialog(C::Back)));

    setup.command(C::Back, &NoMachine);
    assert_eq!(setup.title(), "AI Agents");
    assert_eq!(key(&setup, &named("enter")), Some(KeyAction::Dialog(C::Add)), "Enter adds when the list is empty");
    assert_eq!(key(&setup, &named("delete")), Some(KeyAction::Dialog(C::Delete)));
    let list = sheet(&setup);
    assert_eq!(list.lines[0].value, "No Agent is set up yet: Add… chooses one.");
    assert_eq!(list.buttons.iter().map(|b| b.label).collect::<Vec<_>>(), ["Add…", "Edit…", "Test", "Set Default", "Delete…", "Local Agents Only", "Forget Consent", "Reload Agents", "Close"]);
    assert_eq!(list.buttons[5].enabled, Err("Open a project folder first".into()), "no project, no project rules");
    assert_eq!(list.buttons[1].enabled, Err("Select an Agent first".into()));

    setup.command(C::Add, &NoMachine);
    setup.command(C::Manually, &NoMachine);
    setup.command(C::Focus(0), &NoMachine);
    let Page::Form(form) = setup.page() else { panic!("{:?}", setup.page()) };
    assert_eq!(form.focused().map(|f| f.id), Some(FieldId::Kind));
    assert_eq!(key(&setup, &named("right")), Some(KeyAction::Dialog(C::Cycle(1))), "a choice steps");
    assert_eq!(key(&setup, &named("x")), None, "a choice takes no typing");
    assert_eq!(key(&setup, &named("tab")), Some(KeyAction::Dialog(C::FocusNext)));
    assert_eq!(key(&setup, &field_edit::Key { name: "tab", shift: true, ..Default::default() }), Some(KeyAction::Dialog(C::FocusPrev)));
    assert_eq!(key(&setup, &field_edit::Key { name: "t", control: true, ..Default::default() }), Some(KeyAction::Dialog(C::Test)));
    setup.command(C::FocusNext, &NoMachine);
    assert_eq!(setup_focus(&setup), Some(FieldId::Name));
    assert_eq!(key(&setup, &named("x")), Some(KeyAction::Edit(field_edit::Command::Insert("x".into()))), "a text field types");
    assert_eq!(key(&setup, &named("enter")), Some(KeyAction::Dialog(C::Save)));
}

#[test]
fn a_key_is_masked_and_the_focused_field_is_the_sheets_focus() {
    let dir = tempfile::tempdir().unwrap();
    let mut setup = opened(&dir);
    setup.command(C::Manually, &NoMachine);
    // OpenAI-compatible has a key field once its key is stored somewhere.
    choose(&mut setup, FieldId::Kind, "OpenAI-compatible endpoint");
    choose(&mut setup, FieldId::KeyStore, "OS keyring");
    let Page::Form(form) = setup.page() else { panic!() };
    let at = form.fields.iter().position(|f| f.id == FieldId::Key).unwrap();
    setup.command(C::Focus(at), &NoMachine);
    setup.command(C::SetText("sk-secret".into()), &NoMachine);
    let shown = sheet(&setup);
    let line = &shown.lines[shown.focus.unwrap()];
    assert_eq!((line.label.as_str(), line.entry, line.value.as_str()), ("Key", Entry::Secret, "•••••••••"));
    assert!(shown.lines.iter().all(|l| !l.value.contains("sk-secret") && !l.label.contains("sk-secret")));
}
