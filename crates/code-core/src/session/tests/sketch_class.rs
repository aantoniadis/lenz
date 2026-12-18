//! Sketch Class for State… through the session with a scripted Agent, in the eight first languages: the class (a
//! Rust impl, a Bash file) at the caret, states proposed from its fields and what its code assigns them, the class
//! question, proven fades across its methods, and Compare of two states. Every test uses temporary folders and an
//! in-memory keyring.
use super::*;
use crate::agent::sketch::{Pick, Scope, SketchView, Status, Picker};
use crate::session::sketch_demo::{order_new, order_paid, LOCAL, ORDER};
use crate::session::{AgentsPaths, PickerCommand, ScriptedAgent, SketchCommand, TestAgentsHost};

/// The classes: file, text, a 1-based caret line inside the class, the class's name.
const CLASSES: &[(&str, &str, u32, &str)] = &[
    ("order.rb", ORDER, 7, "Order"),
    ("order.py", "class Order:\n    status: Status = Status.NEW\n\n    def pay(self):\n        if self.status == Status.NEW:\n            self.status = Status.PAID\n\n    def ship(self):\n        if self.status != Status.PAID:\n            raise ValueError()\n        self.status = Status.SHIPPED\n", 5, "Order"),
    ("Order.java", "class Order {\n    private Status status = Status.NEW;\n\n    void pay() {\n        if (status == Status.NEW) {\n            this.status = Status.PAID;\n        }\n    }\n\n    void ship() {\n        switch (status) {\n            case PAID: status = Status.SHIPPED; break;\n            default: throw new IllegalStateException();\n        }\n    }\n}\n", 5, "Order"),
    ("Order.kt", "class Order(var status: Status = Status.NEW) {\n    fun pay() {\n        if (status == Status.NEW) {\n            status = Status.PAID\n        }\n    }\n\n    fun ship() {\n        when (status) {\n            Status.PAID -> status = Status.SHIPPED\n            else -> throw IllegalStateException()\n        }\n    }\n}\n", 3, "Order"),
    ("order.ts", "class Order {\n  status: 'new' | 'paid' | 'shipped' = 'new';\n\n  pay() {\n    if (this.status === 'new') {\n      this.status = 'paid';\n    }\n  }\n\n  ship() {\n    switch (this.status) {\n      case 'paid': this.status = 'shipped'; break;\n      default: throw new Error();\n    }\n  }\n}\n", 5, "Order"),
    ("order.js", "class Order {\n  status = 'new';\n\n  pay() {\n    if (this.status === 'new') {\n      this.status = 'paid';\n    }\n  }\n}\n", 5, "Order"),
    ("order.rs", "enum Status { New, Paid, Shipped }\n\nstruct Order {\n    status: Status,\n}\n\nimpl Order {\n    fn new() -> Self {\n        Order { status: Status::New }\n    }\n\n    fn pay(&mut self) {\n        if self.status == Status::New {\n            self.status = Status::Paid;\n        }\n    }\n\n    fn ship(&mut self) {\n        match self.status {\n            Status::Paid => self.status = Status::Shipped,\n            _ => panic!(),\n        }\n    }\n}\n", 4, "Order"),
    ("order.sh", "#!/bin/bash\nSTATE=new\n\npay() {\n  if [ \"$STATE\" = new ]; then\n    STATE=paid\n  fi\n}\n\nship() {\n  case \"$STATE\" in\n    paid)\n      STATE=shipped\n      ;;\n    *)\n      exit 1\n      ;;\n  esac\n}\n", 5, "order.sh"),
];

struct Fixture {
    s: Session,
    agent: Arc<ScriptedAgent>,
}

/// A project holding every class, with `file` open and the caret on line `line`; a local Agent answering `answers`.
fn fixture(d: &Path, file: &str, line: u32, answers: Vec<String>) -> Fixture {
    let mut s = session(&d.join("session"));
    let paths = AgentsPaths { agents: d.join("config/lenz/agents.toml"), secrets: d.join("config/lenz/secrets.toml") };
    s.set_agents_env(paths.clone(), Arc::new(TestAgentsHost::default()));
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    let root = d.join("project");
    std::fs::create_dir_all(&root).unwrap();
    for (name, text, _, _) in CLASSES { std::fs::write(root.join(name), text).unwrap(); }
    s.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut s, |s| s.state().project.is_some());
    let agent = Arc::new(ScriptedAgent { answers, ..Default::default() });
    s.set_sketch_env(agent.clone(), None);
    open(&mut s, Command::Open(root.join(file)), file);
    s.dispatch(Command::GoToLine(LineColumn { line, column: Some(3) }));
    settle(&mut s, |s| s.disabled(CommandId::SketchClass).is_none());
    Fixture { s, agent }
}

fn view(s: &Session) -> &SketchView { s.state().sketch().expect("a Sketch is open") }

fn picker(s: &Session) -> &Picker { s.state().case_picker().expect("the picker is open") }

fn sketch(s: &mut Session, command: SketchCommand) { s.dispatch(Command::Sketch(command)); }

/// A one-line class Sketch whose line retells the class's first line.
fn answer(subject: &str, value: &str, line: u32) -> String {
    serde_json::json!({
        "case": {"subject": subject, "value": value},
        "lines": [{"text": "the class", "origins": [{"start": line, "end": line}]}],
        "faded": []
    }).to_string()
}

/// Each class's state to ask, from its proposals.
const STATES: [&str; 8] = [":paid", "Status.SHIPPED", "Status.PAID", "Status.PAID", "'paid'", "'paid'", "Status::Paid", "new"];

/// A class's expectation: the lines read, the proposals, the lines proven not to run.
type Expected = ((u32, u32), &'static [&'static str], (u32, u32));

/// The panel's proposed states, as the picker writes them.
fn rows_of(s: &Session) -> Vec<String> { view(s).cases.proposals.iter().map(|p| p.label_in(Scope::Class)).collect() }

/// Presses the chip of the state `value`.
fn choose(s: &mut Session, value: &str) {
    let at = view(s).cases.proposals.iter().position(|p| p.case.value == value).unwrap_or_else(|| panic!("{value} is proposed: {:?}", rows_of(s)));
    sketch(s, SketchCommand::Pick(Pick::Case(at)));
}

#[test]
fn every_language_proposes_states_from_writes_and_sketches_its_class_with_proven_fades() {
    // Per class: the lines read (a Rust type's struct and impl, a whole Bash file), the proposals, the lines Lenz
    // proves cannot run in the chosen state.
    let expected: [Expected; 8] = [
        ((1, 17), &["status = :paid · 1 write", "status = :new · 1 write", "status = :shipped · 1 write"], (14, 14)),
        ((1, 11), &["status = Status.NEW · 1 write", "status = Status.PAID · 1 write", "status = Status.SHIPPED · 1 write"], (6, 6)),
        ((1, 16), &["status = Status.NEW · 1 write", "status = Status.PAID · 1 write", "status = Status.SHIPPED · 1 write"], (6, 6)),
        ((1, 14), &["status = Status.NEW · 1 write", "status = Status.PAID · 1 write", "status = Status.SHIPPED · 1 write"], (4, 4)),
        ((1, 16), &["status = 'new' · 1 write", "status = 'paid' · 1 write", "status = 'shipped' · 1 write"], (6, 6)),
        ((1, 9), &["status = 'new' · 1 write", "status = 'paid' · 1 write"], (6, 6)),
        ((3, 24), &["status = Status::New · 1 write", "status = Status::Paid · 1 write", "status = Status::Shipped · 1 write"], (14, 14)),
        ((1, 19), &["STATE = new · 1 write", "STATE = paid · 1 write", "STATE = shipped · 1 write"], (13, 13)),
    ];
    for (((file, text, line, name), state), (lines, rows, proven)) in CLASSES.iter().zip(STATES).zip(expected) {
        let d = tempfile::tempdir().unwrap();
        let subject = rows[0].split(' ').next().unwrap_or_default();
        let mut f = fixture(d.path(), file, *line, vec![answer(subject, state, lines.0)]);
        let s = &mut f.s;
        sketch(s, SketchCommand::OpenClass);
        assert_eq!(view(s).scope, Scope::Class, "{file}");
        assert_eq!(view(s).strip().lead, "Reading the fields and where they are set…", "{file}");
        settle(s, |s| !view(s).cases.loading);
        assert_eq!((view(s).unit.start, view(s).unit.end), lines, "{file}");
        assert_eq!(view(s).title(), format!("Sketch of {name}"), "{file}");
        assert_eq!(rows_of(s), rows, "{file}");
        // The command again keeps the panel, though the read placed its class more exactly than the caret does.
        let id = view(s).id;
        sketch(s, SketchCommand::OpenClass);
        assert_eq!(view(s).id, id, "{file}");
        choose(s, state);
        settle(s, |s| !view(s).running());
        let v = view(s);
        assert_eq!(v.runs[0].status, Status::Done, "{file}");
        assert_eq!(v.scope, Scope::Class, "{file}");
        assert_eq!(v.runs[0].proven.iter().map(|l| (l.start, l.end)).collect::<Vec<_>>(), [proven], "{file}");
        let asked = f.agent.asked.lock().unwrap().clone();
        let question = format!("Sketch the class `{name}`, lines {}–{} of {file}, for the state `{subject} = {state}`", lines.0, lines.1);
        assert!(asked[0].starts_with(&question), "{file}: {}", asked[0]);
        let last = text.lines().nth(lines.1 as usize - 1).unwrap_or_default();
        assert!(s.sketch_packs_for_test()[0].contains(last.trim()), "{file}: the pack holds the class to its last line");
    }
}

#[test]
fn a_class_sketch_compares_two_states_and_its_controls_ask_states() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), "order.rb", 7, vec![order_paid()]);
    let s = &mut f.s;
    assert!(CommandId::SketchClass.is_ai());
    assert_eq!(CommandId::SketchClass.label(), "Sketch Class for State…");
    assert_eq!(s.action(CommandId::SketchClass), crate::actions::CatalogAction::Command(Command::Sketch(SketchCommand::OpenClass)));
    assert_eq!(s.disabled(CommandId::SketchCase), None, "the caret is in `pay` as well");

    sketch(s, SketchCommand::OpenClass);
    settle(s, |s| !view(s).cases.loading);
    sketch(s, SketchCommand::Pick(Pick::Other));
    assert_eq!((picker(s).typed_label(), picker(s).title().as_str()), ("Other State: ", "Sketch Order for State…"));
    sketch(s, SketchCommand::Picker(PickerCommand::Dismiss));
    choose(s, ":paid");
    settle(s, |s| !view(s).running());
    assert_eq!(view(s).title(), "Order for status = :paid");
    assert_eq!(view(s).runs[0].status_text(), "4 lines · 4 of 17 faded");
    let tab = s.state().tabs.iter().find(|t| t.source.ends_with("order.rb")).map(|t| t.id).unwrap();
    assert_eq!(s.state().sketch_fades(tab).len(), 4, "initialize faded by the model, the raise proven");
    let controls: Vec<_> = view(s).controls().into_iter().map(|(_, label)| label).collect();
    assert_eq!(controls, ["Close"]);

    // Compare asks a second state of the same class; a typed one is prefilled with its field.
    let second = Arc::new(ScriptedAgent { answers: vec![order_new()], ..Default::default() });
    s.set_sketch_env(second.clone(), None);
    sketch(s, SketchCommand::Open { compare: true });
    let chips = |s: &Session| view(s).strip().chips.iter().map(|c| c.label.clone()).collect::<Vec<_>>();
    assert_eq!(chips(s), [":new", ":shipped", "Other…", "One State"], "the first state is not proposed again");
    sketch(s, SketchCommand::Pick(Pick::Other));
    assert_eq!((picker(s).scope, picker(s).title().as_str(), picker(s).typed.as_str()), (Scope::Class, "Compare Order with State…", "status = "));
    sketch(s, SketchCommand::Picker(PickerCommand::Dismiss));
    choose(s, ":new");
    settle(s, |s| !view(s).running());
    assert_eq!(view(s).title(), "Order: status = :paid vs status = :new");
    assert!(view(s).comparison.is_some());
    let asked = second.asked.lock().unwrap().clone();
    assert!(asked[0].starts_with("Sketch the class `Order`, lines 1–17 of order.rb, for the state `status = :new`"), "{}", asked[0]);
    let rows = view(s).list();
    let shared: Vec<_> = rows.iter().filter(|r| r.left.is_some() && r.right.is_some()).filter_map(|r| r.left.as_ref().map(|c| c.text.clone())).collect();
    assert_eq!(shared, ["def pay", "def ship"], "the methods both states run line up; their bodies differ");
    assert_eq!(rows.len(), 6, "each state's two other lines are its own");
    sketch(s, SketchCommand::Close);
    assert!(s.state().sketch().is_none());
}

#[test]
fn outside_a_class_sketch_class_is_disabled_with_a_reason() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(&d.path().join("session"));
    s.dispatch(Command::SetAiFeatures(true));
    let root = d.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("tool.py"), "def run(mode):\n    if mode == 'a':\n        return 1\n    return 2\n").unwrap();
    s.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut s, |s| s.state().project.is_some());
    open(&mut s, Command::Open(root.join("tool.py")), "tool.py");
    s.dispatch(Command::GoToLine(LineColumn { line: 2, column: Some(5) }));
    settle(&mut s, |s| s.disabled(CommandId::SketchCase).is_none());
    assert_eq!(s.disabled(CommandId::SketchClass), Some(crate::session::SKETCH_NO_CLASS));
    sketch(&mut s, SketchCommand::OpenClass);
    assert!(s.state().sketch().is_none(), "a disabled command opens nothing");
}
