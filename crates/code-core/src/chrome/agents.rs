//! The AI Agents dialog as both adapters show it: its lines, the focused line, its buttons and its keys. Adapters lay
//! the sheet out in pixels or cells and send what the user does back as [`crate::session::Command`]s; the dialog's
//! behavior stays in [`lenz_agent::setup`] and the session.
use lenz_agent::setup::{self, Input, Page, Setup};
use lenz_content::field_edit;

pub use lenz_agent::setup::{Action, Command};

/// A secret's characters, as Lenz SQL masks a password.
pub const DOT: char = '•';

/// What clicking a line selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    None,
    /// An Agent of the list.
    Row(usize),
    /// An option of Choose an Agent.
    Option(usize),
    /// A field of the form (its line, and its hint or error under it).
    Field(usize),
}

impl Target {
    /// The dialog command a click on the line gives: select or focus it. A second click on a selected row or option
    /// opens it ([`Target::open`]).
    pub fn command(self) -> Option<setup::Command> {
        match self {
            Target::None => None,
            Target::Row(i) | Target::Option(i) => Some(setup::Command::Select(i)),
            Target::Field(i) => Some(setup::Command::Focus(i)),
        }
    }

    /// A double click: Edit… an Agent, Set Up… an option.
    pub fn open(self) -> Option<setup::Command> {
        match self {
            Target::Row(_) => Some(setup::Command::Edit),
            Target::Option(_) => Some(setup::Command::Pick),
            Target::None | Target::Field(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    /// Hints and details.
    Dim,
    Error,
    /// A heading over a group of lines.
    Heading,
}

/// How a field line takes input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// Not a field.
    None,
    /// Typed: the adapter paints the value with the dialog's cursor while focused.
    Text,
    /// Typed and shown masked.
    Secret,
    /// One of several values: Left and Right step through them.
    Choice,
    /// Shown, not changed.
    Fixed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub target: Target,
    /// The left column: a field's label or an Agent's name; empty for a line of text.
    pub label: String,
    pub value: String,
    pub tone: Tone,
    pub entry: Entry,
    /// The selected row or option, or the focused field.
    pub selected: bool,
}

impl Line {
    fn text(text: impl Into<String>, tone: Tone) -> Line {
        Line { target: Target::None, label: String::new(), value: text.into(), tone, entry: Entry::None, selected: false }
    }
}

/// The dialog's page as lines and buttons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sheet {
    pub title: &'static str,
    /// What happened, or why it did not (an error).
    pub notice: Option<(String, bool)>,
    pub lines: Vec<Line>,
    /// The selected or focused line: keep it scrolled into view.
    pub focus: Option<usize>,
    pub buttons: Vec<setup::Action>,
    /// The keys the page answers to, for the footer.
    pub keys: &'static str,
}

/// The open dialog as both adapters present it.
pub fn sheet(setup: &Setup) -> Sheet {
    let mut lines = Vec::new();
    let keys = match setup.page() {
        Page::List => {
            if setup.rows().is_empty() {
                lines.push(Line::text("No Agent is set up yet: Add… chooses one.", Tone::Dim));
            }
            for (i, row) in setup.rows().iter().enumerate() {
                let mut value = row.kind.label().to_owned();
                if let Some(model) = &row.model { value += " · "; value += model; }
                if let Some(locality) = row.locality { value += " · "; value += locality; }
                value += " · ";
                value += row.status.label();
                let label = if row.default { format!("{} (default)", row.id) } else { row.id.clone() };
                let tone = if row.status == lenz_agent::status::Status::Ready { Tone::Normal } else { Tone::Error };
                lines.push(Line { target: Target::Row(i), label, value, tone, entry: Entry::None, selected: i == setup.selected() });
                if let Some(why) = row.status.reason() { lines.push(Line { target: Target::Row(i), ..Line::text(why, Tone::Dim) }); }
            }
            if let Some(agent) = setup.testing() { lines.push(Line::text(format!("Testing {agent}…"), Tone::Dim)); }
            if let Some((agent, card)) = setup.tested() { card_lines(&mut lines, &format!("Test of {agent}"), card); }
            if let Some(project) = setup.project_line() { lines.push(Line::text(project, Tone::Dim)); }
            "Enter Edit · A Add · T Test · D Set Default · Delete · O Local Only · F Forget Consent · R Reload · Esc Close"
        }
        Page::Choose(choose) => {
            if choose.options.is_empty() {
                lines.push(Line::text("Lenz found no Agent on this computer: Another Kind… sets one up by hand.", Tone::Dim));
            }
            for (i, option) in choose.options.iter().enumerate() {
                lines.push(Line { target: Target::Option(i), label: option.label.clone(), value: option.detail.clone(), tone: Tone::Normal, entry: Entry::None,
                    selected: i == choose.selected });
            }
            if choose.looking { lines.push(Line::text("Looking for servers on this computer's usual ports…", Tone::Dim)); }
            lines.push(Line::text("A key found in the environment is offered here, never used without your choice.", Tone::Dim));
            "Enter Set Up · L Look for Local Servers · M Another Kind · Esc Cancel"
        }
        Page::Form(form) => {
            for (i, field) in form.fields.iter().enumerate() {
                let (entry, value) = match &field.input {
                    Input::Text | Input::Number => (Entry::Text, field.value.clone()),
                    Input::Secret => (Entry::Secret, DOT.to_string().repeat(field.value.chars().count())),
                    Input::Choice(_) => (Entry::Choice, format!("‹ {} ›", field.value)),
                    Input::Fixed => (Entry::Fixed, field.value.clone()),
                };
                lines.push(Line { target: Target::Field(i), label: field.label.to_owned(), value, tone: Tone::Normal, entry, selected: i == form.focus });
                match (&field.error, &field.hint) {
                    (Some(error), _) => lines.push(Line { target: Target::Field(i), ..Line::text(error.clone(), Tone::Error) }),
                    (None, Some(hint)) => lines.push(Line { target: Target::Field(i), ..Line::text(hint.clone(), Tone::Dim) }),
                    (None, None) => {}
                }
            }
            if !form.models.is_empty() {
                lines.push(Line::text(format!("Listed models (Page Up/Down on Model): {}", form.models.join(", ")), Tone::Dim));
            }
            if let Some(error) = &form.error { lines.push(Line::text(error.clone(), Tone::Error)); }
            match form.busy {
                Some(setup::Busy::Testing) => lines.push(Line::text("Testing…", Tone::Dim)),
                Some(setup::Busy::Listing) => lines.push(Line::text("Listing the server's models…", Tone::Dim)),
                None => {}
            }
            if let Some(card) = &form.card { card_lines(&mut lines, "Test", card); }
            "Tab Next · Enter Save · Ctrl+T Test · F4 List Models · Esc Cancel"
        }
        Page::Delete(id) => {
            lines.push(Line::text(format!("Delete {id} from agents.toml? Its stored key is removed too."), Tone::Normal));
            lines.push(Line::text("Projects that chose it go back to the default Agent.", Tone::Dim));
            "Enter Delete · Esc Cancel"
        }
    };
    let focus = lines.iter().position(|l| l.selected);
    Sheet { title: setup.title(), notice: setup.notice().map(|n| (n.text.clone(), n.error)), lines, focus, buttons: setup.actions(), keys }
}

fn card_lines(lines: &mut Vec<Line>, heading: &str, card: &Result<lenz_agent::trial::Card, String>) {
    match card {
        Ok(card) => {
            let verdict = if card.ok { "can be asked" } else { "cannot be asked" };
            lines.push(Line::text(format!("{heading}: {verdict}"), Tone::Heading));
            for (what, found) in &card.lines {
                lines.push(Line { target: Target::None, label: what.clone(), value: found.clone(), tone: Tone::Normal, entry: Entry::None, selected: false });
            }
            if let Some(note) = &card.note { lines.push(Line::text(note.clone(), Tone::Dim)); }
        }
        Err(why) => {
            lines.push(Line::text(format!("{heading}: failed"), Tone::Heading));
            lines.push(Line::text(why.clone(), Tone::Error));
        }
    }
}

/// The focused typed field's text as painted, with its caret: a key's characters become dots and the caret moves
/// with them. `None` when the focus is not a typed field.
pub fn field_view(setup: &Setup, cursor: field_edit::Cursor) -> Option<(String, field_edit::Cursor)> {
    let Page::Form(form) = setup.page() else { return None };
    let field = form.focused()?;
    match field.input {
        Input::Text | Input::Number => Some((field.value.clone(), cursor)),
        Input::Secret => {
            let at = |byte: Option<usize>| byte.map(|b| field.value.get(..b).map_or(0, |s| s.chars().count()) * DOT.len_utf8());
            Some((DOT.to_string().repeat(field.value.chars().count()), field_edit::Cursor { caret: at(cursor.caret), anchor: at(cursor.anchor) }))
        }
        Input::Choice(_) | Input::Fixed => None,
    }
}

/// What a key does in the dialog: one of its commands, or an edit of the focused field's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyAction {
    Dialog(setup::Command),
    Edit(field_edit::Command),
}

/// The dialog's keys, the same in both adapters. `None`: the dialog ignores the key (it still keeps it from the
/// windows behind).
pub fn key(setup: &Setup, key: &field_edit::Key) -> Option<KeyAction> {
    use setup::Command as C;
    let plain = !key.control && !key.command && !key.alt;
    let dialog = |c: C| Some(KeyAction::Dialog(c));
    if key.name == "escape" { return dialog(C::Back); }
    match setup.page() {
        Page::List => match key.name {
            "up" => dialog(C::Up),
            "down" => dialog(C::Down),
            "enter" if setup.rows().is_empty() => dialog(C::Add),
            "enter" => dialog(C::Edit),
            "delete" | "backspace" => dialog(C::Delete),
            "a" if plain => dialog(C::Add),
            "e" if plain => dialog(C::Edit),
            "t" if plain => dialog(C::Test),
            "d" if plain => dialog(C::SetDefault),
            "r" if plain => dialog(C::Reload),
            "o" if plain => dialog(C::LocalOnly),
            "f" if plain => dialog(C::ForgetConsent),
            _ => None,
        },
        Page::Choose(_) => match key.name {
            "up" => dialog(C::Up),
            "down" => dialog(C::Down),
            "enter" => dialog(C::Pick),
            "l" if plain => dialog(C::LookLocal),
            "m" if plain => dialog(C::Manually),
            _ => None,
        },
        Page::Delete(_) => match key.name {
            "enter" => dialog(C::ConfirmDelete),
            _ => None,
        },
        Page::Form(form) => {
            let input = form.focused().map(|f| &f.input);
            match key.name {
                "tab" if key.shift => dialog(C::FocusPrev),
                "tab" | "down" => dialog(C::FocusNext),
                "up" => dialog(C::FocusPrev),
                "enter" => dialog(C::Save),
                "f4" => dialog(C::ListModels),
                "t" if (key.control || key.command) && !key.alt => dialog(C::Test),
                "pagedown" if form.focused().is_some_and(|f| f.id == setup::FieldId::Model) => dialog(C::Cycle(1)),
                "pageup" if form.focused().is_some_and(|f| f.id == setup::FieldId::Model) => dialog(C::Cycle(-1)),
                "left" if matches!(input, Some(Input::Choice(_))) => dialog(C::Cycle(-1)),
                "right" | "space" if matches!(input, Some(Input::Choice(_))) => dialog(C::Cycle(1)),
                _ if matches!(input, Some(Input::Text | Input::Number | Input::Secret)) => key.command().map(KeyAction::Edit),
                _ => None,
            }
        }
    }
}

#[cfg(test)]
#[path = "agents_tests.rs"]
mod tests;
