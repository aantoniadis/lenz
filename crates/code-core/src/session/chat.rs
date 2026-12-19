//! The chat's orchestration, the same for both adapters: a question typed in the composer goes to the Agent the
//! project's rules choose for Chat, with what is attached (the active editor's file or selected lines while the chat
//! follows it, and the files, folders and lines the user added), the conversation's earlier turns and a Context Pack
//! gathered on a worker. The first send to a destination is confirmed; the Agent reads more with Lenz's read-only
//! tools, may propose changes, and submits an answer whose citations Lenz checks; [`super::chat_changes`] applies and
//! undoes the changes. The pane
//! shows one conversation; the others go on beside it, each with its own Agent process and at most one running
//! question. A worker's report finds its conversation by the request's number, which no two questions share; one for a
//! cancelled or older question is dropped. A question that ends without an answer returns to an empty composer.
use super::*;
use super::lineage_work::{NO_PROJECT, NO_PROJECT_FILE};
use crate::agent::canvas::{CanvasId, Drawn, TRACE};
use crate::agent::chat::{changes::{self, Change}, list::{self, ChatList, Entry, Target}, mention::{self, Mention}, rows, store::{Disk, DiskEvent, Job, Loaded, Past, Saved, SavedTurn}, Attached, Card, CardKind, ChatView, Kept, Reference, Turn, MAX_MESSAGE_BYTES, MAX_REFERENCES};
use crate::agent::lineage::Status;
use crate::agent::chat::select::Selection;
use crate::agent::wait::Wait;
use lenz_agent::ask::{self, Place, Runner, Said};
use lenz_agent::config::{Agent, Feature};
use lenz_agent::live::Given;
use lenz_agent::result::answer::{self, Answer};
use lenz_agent::run::{Ending, Outcome, Progress};
use lenz_agent::tools::{Cancel, Submitted, Task, Toolbox};
use lenz_content::field_edit;

const BUSY: &str = "Wait for the answer, or cancel it";
const NOT_RUNNING: &str = "No chat answer is running";
const NO_ANSWER: &str = "The chat has no answer yet";
const NO_SELECTION: &str = "Select text of the chat with the mouse first";
const HIDDEN: &str = "The chat is not shown";
const EMPTY: &str = "The chat has no conversation yet";
const NO_CHATS: &str = "This project has no chats";
const NO_MESSAGE: &str = "Type a question first";
const NO_ENTRY: &str = "Highlight a file or folder in the explorer";
/// What an adapter says of dropped paths that are not the project's.
const NOT_PROJECT: &str = "the chat attaches files and folders of the open project";
/// What the card of a view closed (or replaced) while its Agent still worked says.
const CLOSED_EARLY: &str = "Closed before it answered";
/// Why a card does not open its closed view yet.
const PANEL_BUSY: &str = "Cancel the running Lineage or Sketch first, or let it finish";
/// One first-send confirmation waits at a time; the chat does not replace another feature's.
const WAITING: &str = "Another question waits for your answer: answer it, then ask again";

/// A chat command, the same from both adapters' menus, keys and clicks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatCommand {
    /// Show the pane; the conversation it had is still there.
    Open,
    /// Hide the pane. A running answer goes on.
    Close,
    /// Edit the composer's text.
    Edit(field_edit::Command),
    /// Ask the composer's text.
    Send,
    /// Stop the running answer; its question returns to the composer.
    Cancel,
    /// Attach the active editor's selected lines, or its file when nothing is selected.
    AddSelection,
    /// Attach the file or folder highlighted in the explorer.
    AddExplorerEntry,
    /// Attach files and folders of the project by their absolute paths: what was dragged onto the pane.
    AddPaths(Vec<PathBuf>),
    /// Highlight the next or the previous of what the `@word` at the caret offers ([`ChatView::mention`]).
    MoveMention { down: bool },
    /// Attach one of them, the highlighted one unless given, and put its name in the word's place.
    PickMention(Option<usize>),
    /// Close that list until another `@word` is typed.
    CloseMention,
    /// Detach reference `0` of [`State::chat_attached`]; detaching the one that follows the editor stops following.
    Remove(usize),
    /// Show a new conversation: no turns, nothing attached, following the editor again. The composer's text goes along;
    /// the conversation before it goes on.
    New,
    /// Show the conversation of that number ([`ChatView::id`]).
    Show(u64),
    /// Show the list of the conversations in the transcript's place, or go back from it.
    List,
    /// Move the list's highlight by rows: one past an end goes round, a longer move stops there.
    ListMove(isize),
    /// Go back a step: keep what the list asks to delete, else clear its filter, else show the conversation.
    ListBack,
    /// Ask in the list whether to delete a conversation, or all of them; None: the highlighted one, or the shown one
    /// while the list is closed.
    Delete(Option<Target>),
    /// Delete what the list asks about.
    DeleteNow,
    /// Show the closed Lineage or Sketch of a card again.
    Reopen { kind: CardKind, view: u64 },
    /// Open the lines an answer cites.
    OpenCite { turn: usize, cite: usize },
    /// Open a canvas a turn drew.
    OpenCanvas { turn: usize, drawn: usize },
    /// Apply a change an answer proposed, or undo it; None: all of them.
    Change { turn: usize, change: Option<usize>, undo: bool },
    /// Open the lines a change is at.
    OpenChange { turn: usize, change: usize },
    /// Show or hide a change's lines.
    FoldChange { turn: usize, change: usize },
    /// Apply the conversation's changes as its answers come, or go back to leaving that to the user.
    AtOnce,
    /// Copy a turn's answer as the Agent wrote it; `None` copies the newest answer.
    Copy(Option<usize>),
    /// Select text of the transcript, or nothing.
    Select(Option<Selection>),
    /// Copy the selected text.
    CopySelection,
}

/// A control of the chat pane, the same in both adapters: each places and draws its own, and runs what a press does
/// from here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatHit {
    New,
    /// The list of conversations, and back.
    Chats,
    /// A conversation in the list.
    Show(u64),
    /// What asks to delete one, or all of them; then the answers.
    Delete(Target),
    DeleteNow,
    Keep,
    Close,
    Cancel,
    /// Copy a turn's answer.
    Copy(usize),
    Cite { turn: usize, cite: usize },
    /// Open one of a turn's canvases.
    Canvas { turn: usize, drawn: usize },
    /// Apply a change, or undo it; None: all of the turn's.
    Change { turn: usize, change: Option<usize>, undo: bool },
    /// A change's place in the code.
    Place { turn: usize, change: usize },
    /// Show or hide a change's lines.
    Fold { turn: usize, change: usize },
    /// Who applies the changes, as it is now.
    Edits { at_once: bool },
    /// Stop attaching the reference at this index.
    Remove(usize),
    /// Keep what the editor shows attached: the chip that follows it, or the one that offers it.
    Pin,
    /// One of what the `@word` at the caret offers.
    Mention(usize),
    /// One of [`ChatHit::ASKS`]: a Lineage or a Sketch about the caret in the file, as the menu's command asks it.
    Ask(CommandId),
    /// Go to a card's Lineage or Sketch, opening it again when it was closed or replaced.
    Open { kind: CardKind, view: u64 },
}

/// What a press on a control of the pane does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatAct {
    Do(ChatCommand),
    /// The adapter runs the command as its key or the menu would: the view it opens takes the keys, and a command
    /// that cannot run says why.
    Run(CommandId),
    /// The adapter opens that view again ([`ChatCommand::Reopen`]) unless it is open, and gives its panel the keys. In
    /// a window with no room for the panel it does nothing, so no key reaches a panel that is not on screen.
    Go { kind: CardKind, view: u64 },
}

impl ChatHit {
    /// The row under the composer, in order: what the pane asks about the name or the method at the caret.
    pub const ASKS: [ChatHit; 3] = [ChatHit::Ask(CommandId::LineageCameFrom), ChatHit::Ask(CommandId::LineageGoesTo), ChatHit::Ask(CommandId::SketchCase)];

    /// What a press on a marked part of the transcript's (or the list's) row of turn `turn` does, if anything.
    pub fn of(mark: rows::Mark, turn: usize) -> Option<ChatHit> {
        use rows::Mark;
        Some(match mark {
            Mark::Cite(cite) => ChatHit::Cite { turn, cite },
            Mark::Open { kind, view } => ChatHit::Open { kind, view },
            Mark::Canvas(drawn) => ChatHit::Canvas { turn, drawn },
            Mark::Change { change, undo } => ChatHit::Change { turn, change, undo },
            Mark::Place(change) => ChatHit::Place { turn, change },
            Mark::Fold(change) => ChatHit::Fold { turn, change },
            Mark::Chat(id) => ChatHit::Show(id),
            Mark::Forget(target) => ChatHit::Delete(target),
            Mark::DeleteNow => ChatHit::DeleteNow,
            Mark::Keep => ChatHit::Keep,
            Mark::Strong | Mark::Emphasis | Mark::Code | Mark::Link | Mark::Live | Mark::Dim | Mark::Stands(_) => return None,
        })
    }

    /// What the control shows. A chip's parts and a cited line show their own text.
    pub fn label(self) -> &'static str {
        match self {
            ChatHit::New => "New",
            ChatHit::Chats => list::TITLE,
            ChatHit::Close => "×",
            ChatHit::Cancel => "Cancel",
            ChatHit::Copy(_) => "Copy",
            ChatHit::Ask(CommandId::LineageCameFrom) => "← Trace back",
            ChatHit::Ask(CommandId::LineageGoesTo) => "Trace forward →",
            ChatHit::Ask(CommandId::SketchCase) => "Sketch",
            ChatHit::Ask(id) => id.label(),
            ChatHit::Open { kind, .. } => kind.open_label(),
            ChatHit::Edits { at_once: false } => "Edits: ask me",
            ChatHit::Edits { at_once: true } => "Edits: at once",
            ChatHit::Canvas { .. } | ChatHit::Change { .. } | ChatHit::Place { .. } | ChatHit::Fold { .. } | ChatHit::Cite { .. } | ChatHit::Remove(_) | ChatHit::Pin | ChatHit::Mention(_) | ChatHit::Show(_) | ChatHit::Delete(_) | ChatHit::DeleteNow | ChatHit::Keep => "",
        }
    }

    /// What an ask finds or a mode means, shown while the pointer is on it.
    pub fn tip(self) -> Option<&'static str> {
        match self {
            ChatHit::Ask(CommandId::LineageCameFrom) => Some("Finds where this value came from"),
            ChatHit::Ask(CommandId::LineageGoesTo) => Some("Finds where this value ends up"),
            ChatHit::Ask(CommandId::SketchCase) => Some("Shows what this method does in a case"),
            ChatHit::Edits { at_once: false } => Some("You apply each change"),
            ChatHit::Edits { at_once: true } => Some("Applied as they come"),
            _ => None,
        }
    }

    /// What a press does.
    pub fn act(self) -> ChatAct {
        ChatAct::Do(match self {
            ChatHit::New => ChatCommand::New,
            ChatHit::Chats => ChatCommand::List,
            ChatHit::Show(id) => ChatCommand::Show(id),
            ChatHit::Delete(target) => ChatCommand::Delete(Some(target)),
            ChatHit::DeleteNow => ChatCommand::DeleteNow,
            ChatHit::Keep => ChatCommand::ListBack,
            ChatHit::Close => ChatCommand::Close,
            ChatHit::Cancel => ChatCommand::Cancel,
            ChatHit::Copy(turn) => ChatCommand::Copy(Some(turn)),
            ChatHit::Cite { turn, cite } => ChatCommand::OpenCite { turn, cite },
            ChatHit::Canvas { turn, drawn } => ChatCommand::OpenCanvas { turn, drawn },
            ChatHit::Change { turn, change, undo } => ChatCommand::Change { turn, change, undo },
            ChatHit::Place { turn, change } => ChatCommand::OpenChange { turn, change },
            ChatHit::Fold { turn, change } => ChatCommand::FoldChange { turn, change },
            ChatHit::Edits { .. } => ChatCommand::AtOnce,
            ChatHit::Remove(index) => ChatCommand::Remove(index),
            ChatHit::Pin => ChatCommand::AddSelection,
            ChatHit::Mention(index) => ChatCommand::PickMention(Some(index)),
            ChatHit::Ask(id) => return ChatAct::Run(id),
            ChatHit::Open { kind, view } => return ChatAct::Go { kind, view },
        })
    }

    /// Whether a press gives the keys back to the text: the pane closes, or the cited lines open to be read. An ask
    /// and a card's control give them to a view's panel, and only when that panel shows.
    pub fn leaves(self) -> bool { matches!(self, ChatHit::Close | ChatHit::Cite { .. } | ChatHit::Place { .. } | ChatHit::Canvas { .. }) }
}

/// A reference's chip: one the user added, the one that follows the editor, or the editor's file offered again once
/// the chat stopped following it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipKind { Pinned, Follows, Offered }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatChip {
    /// The reference's name, safe to draw.
    pub name: String,
    pub kind: ChipKind,
    /// Its place among the attached references; an offered chip has none.
    pub index: Option<usize>,
}

impl ChatChip {
    /// The columns the whole chip takes: its name, its mark, and a column either side.
    pub fn width(&self) -> usize { lenz_content::wrap::width(&self.name) + 4 }

    /// Its text in a chip `cols` columns wide: a name cut to it keeps its mark (`×` takes it off, `+` attaches it).
    pub fn label(&self, cols: usize) -> String {
        let name = crate::chrome::ellipsize(&self.name, cols.saturating_sub(4));
        if self.kind == ChipKind::Offered { format!("+ {name}") } else { format!("{name} ×") }
    }

    /// What a press on its `×` does.
    pub fn remove(&self) -> Option<ChatHit> {
        match self.kind {
            ChipKind::Pinned | ChipKind::Follows => self.index.map(ChatHit::Remove),
            ChipKind::Offered => None,
        }
    }

    /// What a press elsewhere on it does.
    pub fn press(&self) -> Option<ChatHit> {
        match self.kind {
            ChipKind::Pinned => None,
            ChipKind::Follows | ChipKind::Offered => Some(ChatHit::Pin),
        }
    }
}

/// What a key does while the chat pane has the keys, the same in both adapters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatKey {
    /// It opens a menu (Find Action, the application menu). The adapter passes it on, and gives the pane the keys
    /// back when that menu is dismissed with Escape or one of the pane's own commands is chosen from it
    /// ([`ChatKey::own`]); any other command chosen there takes the keys with it.
    Menu,
    /// One of the chat's own commands, by its binding.
    Run(CommandId),
    /// The keys go back to the text.
    Leave,
    /// The transcript scrolls a row or a page, towards its older rows or its newest.
    Scroll { older: bool, page: bool },
    /// The composer is edited, its text is sent, or the last reference is taken off.
    Do(Command),
    /// Nothing: the key reaches neither the composer nor the document.
    Ignored,
}

impl ChatKey {
    /// Whether `id` is one of the pane's own commands: its binding runs it from the composer, and chosen from a menu
    /// the composer opened it leaves the keys in the composer (AI Chat hides the pane instead).
    pub fn own(id: CommandId) -> bool {
        matches!(id, CommandId::AiChat | CommandId::ChatNew | CommandId::ChatList | CommandId::ChatDelete | CommandId::ChatDeleteAll | CommandId::CancelChat | CommandId::ChatCopyAnswer | CommandId::ChatCopySelection | CommandId::ChatApplyChanges | CommandId::ChatUndoChanges | CommandId::ChatAtOnce | CommandId::WidenChat | CommandId::NarrowChat)
    }
}

/// The text the pane edits: the composer's, or the list's filter.
#[derive(Clone, Copy, Debug)]
pub struct ChatField<'a> {
    pub text: &'a str,
    pub cursor: field_edit::Cursor,
    /// What it shows while it is empty.
    pub placeholder: &'static str,
}

/// What a chat worker reports.
pub enum ChatEvent {
    /// The Context Pack with the earlier turns, what the pack holds in a phrase for the confirmation, what of the
    /// attached code did not go whole, and the question's text.
    Packed { given: Given, summary: String, trimmed: Vec<String>, question: String, explores: bool },
    Progress(Progress),
    /// The Agent drew a canvas, or drew it again.
    Drew(Box<Drawn>),
    /// The run ended; `kept` is the last refused answer, without the citations Lenz could not check; `changes` is what
    /// the Agent proposed.
    Finished { outcome: Box<Outcome>, limit: u64, kept: Option<Answer>, changes: Vec<Change> },
    Failed(String),
}

/// How the chat asks: the Agents in `agents.toml` unless a test gives a script.
pub(super) struct ChatEnv {
    runner: Arc<dyn Runner>,
    /// The last number given to a question or a conversation.
    last: u64,
    /// The newest ranking for the composer's `@word`: an older one stops and its answer is dropped.
    mention: Arc<AtomicU64>,
    /// Keeps the conversations on disk; none before there is something to read or write.
    disk: Option<Disk>,
    /// It was said that one could not be kept: the next failure likely has the same cause.
    unsaved: bool,
    /// Each question as sent: its Context Pack and its text.
    #[cfg(any(test, feature = "test-support"))]
    sent: Vec<(String, String)>,
}

impl ChatEnv {
    pub(super) fn user(runner: Arc<dyn Runner>) -> ChatEnv {
        ChatEnv { runner, last: 0, mention: Arc::default(), disk: None, unsaved: false,
            #[cfg(any(test, feature = "test-support"))]
            sent: Vec::new() }
    }

    /// The number of the next question or conversation.
    fn number(&mut self) -> u64 { self.last += 1; self.last }
}

fn command_of(id: CommandId) -> Option<ChatCommand> {
    Some(match id {
        CommandId::ChatAddSelection => ChatCommand::AddSelection,
        CommandId::ChatAddExplorerEntry => ChatCommand::AddExplorerEntry,
        CommandId::ChatNew => ChatCommand::New,
        CommandId::ChatList => ChatCommand::List,
        CommandId::ChatDelete => ChatCommand::Delete(None),
        CommandId::ChatDeleteAll => ChatCommand::Delete(Some(Target::All)),
        CommandId::CancelChat => ChatCommand::Cancel,
        CommandId::ChatCopyAnswer => ChatCommand::Copy(None),
        CommandId::ChatCopySelection => ChatCommand::CopySelection,
        _ => return None,
    })
}

impl State {
    /// The command a chat menu item runs.
    pub fn chat_command_of(&self, id: CommandId) -> Option<ChatCommand> { command_of(id).or_else(|| self.chat_changes_command(id)) }

    /// The chat, once it was opened: its turns, the composer and whether the pane shows.
    pub fn chat(&self) -> Option<&ChatView> { self.chat.as_ref() }

    /// The number of the shown conversation, which a Lineage or a Sketch asked now belongs to.
    pub(super) fn conversation(&self) -> u64 { self.chat.as_ref().map_or(0, |v| v.id) }

    /// Every conversation open in this run, the shown one first, then the one shown before it.
    pub fn chat_conversations(&self) -> impl Iterator<Item = &ChatView> { self.chat.iter().chain(self.chats.iter().rev()) }

    pub(super) fn chats_mut(&mut self) -> impl Iterator<Item = &mut ChatView> { self.chat.iter_mut().chain(&mut self.chats) }

    /// The question `request`, in whichever conversation asked it.
    pub(super) fn chat_turn(&mut self, request: u64) -> Option<&mut Turn> { self.chats_mut().find_map(|v| v.turn_mut(request)) }

    /// Whether the pane shows the list of conversations in the transcript's place.
    pub fn chat_listed(&self) -> bool { self.chat_list.is_some() }

    /// Whether the open list has read the conversations on disk.
    #[cfg(any(test, feature = "test-support"))]
    pub fn chats_read_for_test(&self) -> bool { self.chat_list.as_ref().is_some_and(|l| l.reading.is_none()) }

    /// What the list shows: the conversations that hold something and match its filter, the one used last first, then
    /// the row that deletes them all.
    fn chat_entries(&self) -> Vec<Entry> {
        let Some(list) = &self.chat_list else { return Vec::new() };
        let mut entries: Vec<Entry> = self.chat_conversations().filter(|v| !v.blank())
            .map(|v| Entry { target: Target::Chat(v.id), title: v.title(), used: v.used, going: v.going() })
            .chain(list.past.iter().map(|p| Entry { target: Target::Chat(p.id), title: p.title.clone(), used: p.used, going: list::Going::Rests }))
            .filter(|e| list.shows(&e.title)).collect();
        entries.sort_by_key(|e| std::cmp::Reverse((e.used, match e.target { Target::Chat(id) => id, Target::All => 0 })));
        if !entries.is_empty() && list.filter.trim().is_empty() { entries.push(Entry { target: Target::All, title: "Delete all chats of this project…".into(), used: 0, going: list::Going::Rests }); }
        entries
    }

    /// The pane's title: what the conversation is called.
    pub fn chat_title(&self) -> String {
        if self.chat_listed() { return list::TITLE.into(); }
        self.chat.as_ref().filter(|v| !v.turns.is_empty()).map_or_else(|| rows::TITLE.into(), |v| rows::visible(&v.title()).into_owned())
    }

    /// What a control of the pane's title row shows: Chats with how many answers nobody has seen, Back in the list.
    pub fn chat_label(&self, hit: ChatHit) -> std::borrow::Cow<'static, str> {
        if hit == ChatHit::Chats && self.chat_listed() { return "Back".into(); }
        match self.chats_news() { news if news > 0 && hit == ChatHit::Chats => format!("{} ({news})", hit.label()).into(), _ => hit.label().into() }
    }

    /// The text the pane edits, its caret and what it shows while empty.
    pub fn chat_field(&self) -> Option<ChatField<'_>> {
        let view = self.chat.as_ref()?;
        Some(match &self.chat_list {
            Some(list) => ChatField { text: &list.filter, cursor: list.cursor, placeholder: list::PLACEHOLDER },
            None => ChatField { text: &view.draft, cursor: view.cursor, placeholder: rows::PLACEHOLDER },
        })
    }

    /// What the pane asks about the caret, under the composer: nothing under the list.
    pub fn chat_asks(&self) -> &'static [ChatHit] { if self.chat_listed() { &[] } else { &ChatHit::ASKS } }

    /// What the pane's keys do, under the composer while it has them, in `cols` columns where a shorter form fits them.
    pub fn chat_hint(&self, has_keys: bool, cols: usize) -> &'static str {
        match &self.chat_list {
            Some(list) if has_keys => list.hint(),
            Some(_) => "",
            None => match self.chat.as_ref().map_or("", |v| v.hint(has_keys)) {
                rows::HINT => [rows::HINT, rows::HINT_SHORT, rows::HINT_SEND].into_iter().find(|hint| lenz_content::wrap::width(hint) <= cols).unwrap_or(""),
                hint => hint,
            },
        }
    }

    /// The control at the end of that row: it stops the running answer, else it says who applies the changes.
    pub fn chat_row_end(&self) -> Option<ChatHit> {
        let view = self.chat.as_ref().filter(|_| !self.chat_listed())?;
        Some(if view.running().is_some() { ChatHit::Cancel } else { ChatHit::Edits { at_once: view.at_once } })
    }

    /// The first of the list's rows that a pane with `visible` of them shows; None while the transcript shows, whose
    /// scroll is the adapter's.
    pub fn chat_list_first(&self, rows: &[rows::Row], visible: usize) -> Option<usize> { self.chat_listed().then(|| list::first(rows, visible)) }

    /// How many other conversations have an answer (or a failure) nobody has seen.
    pub fn chats_news(&self) -> usize { self.chats.iter().filter(|v| v.news).count() }

    /// The open Lineage or Sketch as its card says it now, and whether it still runs.
    pub(super) fn chat_live(&self) -> Option<(Card, bool)> {
        if let Some(v) = &self.lineage { return Some((Card::lineage(v), v.status.running())); }
        // One card for a Sketch panel, whichever Case it shows; none before a Case is picked.
        let v = self.sketch.as_ref().filter(|v| !v.runs.is_empty())?;
        Some((Card::sketch(v), v.runs.iter().any(|r| r.status.running())))
    }

    /// The card of the open Lineage or Sketch as it stays when that goes, and what the card opens again.
    fn chat_leaving(&self) -> Option<(Card, Option<Kept>)> {
        let (live, running) = self.chat_live()?;
        if !self.chat_conversations().any(|v| v.has_card(live.kind, live.view)) { return None; }
        let kept = match (&self.lineage, &self.sketch) {
            (Some(v), _) => Kept::lineage(v),
            (None, v) => v.as_ref().and_then(Kept::sketch),
        };
        let mut card = kept.as_ref().map_or(live, Kept::card);
        if running {
            if kept.is_none() { card.notes.clear(); }
            card.notes.push((CLOSED_EARLY.into(), false));
        }
        Some((card, kept))
    }

    /// Whether the Lineage or Sketch of that card is the open one.
    pub fn chat_card_open(&self, kind: CardKind, view: u64) -> bool {
        match kind {
            CardKind::Lineage => self.lineage.as_ref().is_some_and(|v| v.request == view),
            CardKind::Sketch => self.sketch.as_ref().is_some_and(|v| v.id == view),
        }
    }

    /// The canvas of a trace's card from before a restart.
    fn card_canvas(&self, kind: CardKind, view: u64) -> Option<CanvasId> {
        let chat = self.chat.as_ref()?;
        let turn = chat.turns.iter().find(|t| t.card.as_ref().is_some_and(|c| (c.kind, c.view) == (kind, view)))?;
        Some(CanvasId { chat: chat.id, name: turn.drawn.first()?.clone() })
    }

    /// Whether what that card opens is in front.
    pub fn chat_card_shown(&self, kind: CardKind, view: u64) -> bool {
        let canvas = || self.card_canvas(kind, view).is_some_and(|id| self.active().and_then(Tab::result_of) == Some(&crate::tabs::ResultOf::Canvas(id)));
        self.chat_card_open(kind, view) || canvas()
    }

    /// What the Lineage or Sketch of a card shows, in words and checked against `code`: the open view, else what the
    /// chat kept of it. None without an answer. `recorded`: with the values of a Recording.
    fn chat_shown(&self, kind: CardKind, view: u64, code: &dyn lenz_agent::result::Snapshot, recorded: bool) -> Option<String> {
        let kept = || self.chat.as_ref()?.kept.iter().find(|k| k.key() == (kind, view));
        let open = self.chat_card_open(kind, view);
        let (mut text, on) = match kind {
            CardKind::Lineage => {
                let mut v = match self.lineage.as_ref().filter(|_| open) { Some(v) => v.clone(), None => match kept()? { Kept::Lineage(v) => (**v).clone(), Kept::Sketch(_) => return None } };
                v.fresh = v.graph.as_ref().map(|g| g.freshness(code));
                (v.told(recorded)?, v.selected().and_then(|node| v.number(node)).map(|number| format!("step {number}")))
            }
            CardKind::Sketch => {
                let mut v = match self.sketch.as_ref().filter(|_| open) { Some(v) => v.clone(), None => match kept()? { Kept::Sketch(v) => (**v).clone(), Kept::Lineage(_) => return None } };
                for run in &mut v.runs { run.fresh = run.sketch.as_ref().map(|s| s.freshness(code)); }
                (v.told()?, v.selected.and_then(|(run, line)| Some(format!("line {} for {}", line + 1, v.runs.get(run)?.case.value))))
            }
        };
        if let Some(on) = on.filter(|_| open) { text.push_str(&format!("\nIt is open, with {on} selected.")); }
        Some(text)
    }

    /// The Lineage or Sketch closed last that a card opens again.
    pub fn chat_closed(&self) -> Option<(CardKind, u64)> {
        self.chat.as_ref()?.kept.last().map(Kept::key)
    }

    /// The control on the newest card of `kind`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn card_control_for_test(&self, kind: CardKind) -> ChatHit {
        let card = self.chat.as_ref().and_then(|v| v.turns.iter().rev().filter_map(|t| t.card.as_ref()).find(|c| c.kind == kind));
        ChatHit::Open { kind, view: card.map_or(u64::MAX, |c| c.view) }
    }

    /// The conversation as rows at most `cols` columns wide ([`rows::transcript`]); the card of the open Lineage or
    /// Sketch says what that view says now.
    pub fn chat_rows(&self, cols: usize) -> Vec<rows::Row> {
        let Some(view) = &self.chat else { return Vec::new() };
        if let Some(list) = &self.chat_list { return list::rows(&self.chat_entries(), list, crate::recovery::now(), cols); }
        let live = view.has_cards().then(|| self.chat_live()).flatten();
        rows::transcript(view, live.as_ref().map(|(card, _)| card), cols)
    }

    /// A value that changes whenever [`Self::chat_rows`] might: an adapter keeps its rows until it does.
    pub fn chat_stamp(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let Some(view) = &self.chat else { return 0 };
        if let Some(list) = &self.chat_list {
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            (self.chat_entries(), &list.filter, list.at, list.asks, list.reading.is_some(), crate::recovery::now() / 60).hash(&mut hash);
            return hash.finish();
        }
        // Only a chat that keeps a card reads a view.
        if !view.has_cards() { return view.stamp(); }
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        (view.stamp(), self.chat_live().map(|(card, _)| card)).hash(&mut hash);
        hash.finish()
    }

    /// The waits of the questions the pane shows at work: the conversation's (in the list, every one's), the Lineage's,
    /// the Sketch's Cases.
    fn agent_waits(&self) -> impl Iterator<Item = &Wait> {
        let shown = if self.chat_listed() { usize::MAX } else { 1 };
        let chat = self.chat_conversations().take(shown).filter_map(ChatView::running).filter(|t| t.status.works()).map(|t| &t.wait);
        let lineage = self.lineage.as_ref().filter(|v| v.status.works()).map(|v| &v.wait);
        let sketch = self.sketch.iter().flat_map(|v| &v.runs).filter(|r| r.status.works()).map(|r| &r.wait);
        chat.chain(lineage).chain(sketch)
    }

    /// The selected text of the transcript, while the pane shows it and its rows still say it.
    pub fn chat_selected_text(&self) -> Option<String> {
        let selection = self.chat.as_ref().filter(|v| v.shown && !self.chat_listed())?.selection?;
        selection.text(&self.chat_rows(selection.cols()))
    }

    /// Whether a line on screen has a light that moves: an adapter then draws again every [`crate::agent::wait::TICK`].
    /// `chat`: the adapter shows the chat, whose cards have the result's light too.
    pub fn agent_works(&self, chat: bool) -> bool {
        let result = || self.lineage.as_ref().is_some_and(|v| v.status.works()) || self.sketch.as_ref().is_some_and(|v| v.working().is_some());
        chat && self.agent_waits().next().is_some() || self.result_pane().is_some() && result()
    }

    /// The wait a transcript row marked [`rows::Mark::Live`] shows: its question's, or its card's view's.
    pub fn chat_wait(&self, turn: usize) -> Option<&Wait> {
        if self.chat_listed() {
            let Target::Chat(id) = self.chat_entries().get(turn)?.target else { return None };
            return self.chat_conversations().find(|v| v.id == id)?.running().map(|t| &t.wait);
        }
        let turn = self.chat.as_ref()?.turns.get(turn)?;
        match turn.card.as_ref().map(|c| c.kind) {
            None => Some(&turn.wait),
            Some(CardKind::Lineage) => self.lineage.as_ref().map(|v| &v.wait),
            Some(CardKind::Sketch) => self.sketch.as_ref()?.working().map(|r| &r.wait),
        }
    }

    /// The active editor's file in the project, or the lines its selection holds, and the caret's line (from 1): the
    /// first line shown while the file has no caret yet. None for a tab without text (an image, a binary file) or
    /// outside the project: the Agent's reading tools could not read it, and the question would fail.
    fn chat_follow(&self) -> Option<(Reference, u32)> {
        let project = self.project.as_ref()?;
        let tab = self.active()?;
        let file = crate::agent::lineage::project_file(project.root(), &tab.source)?;
        let view = self.view(tab.id)?;
        let snapshot = view.snapshot();
        if snapshot.source_meta().is_binary() { return None; }
        let Some(selection) = tab.selection() else { return Some((Reference::File(file), tab.top_line() as u32 + 1)) };
        let caret = snapshot.line_of(selection.head) as u32 + 1;
        let range = selection.range();
        if range.is_empty() { return Some((Reference::File(file), caret)); }
        let (first, mut last) = (snapshot.line_of(range.start), snapshot.line_of(range.end));
        // A selection that ends at a line's start does not hold that line.
        if last > first && snapshot.line_range(last).is_some_and(|r| r.start == range.end) { last -= 1; }
        Some((Reference::Lines { file, start: first as u32 + 1, end: last as u32 + 1 }, caret))
    }

    /// The editor's file or selected lines once the chat stopped following it, unless it is attached already: what
    /// the pane offers to attach again.
    pub fn chat_offered(&self) -> Option<Reference> {
        let view = self.chat.as_ref().filter(|v| !v.follow)?;
        self.chat_follow().map(|(reference, _)| reference).filter(|r| !view.pinned.contains(r))
    }

    /// The pane's chips, in order: what is attached, then the editor's file once the chat stopped following it.
    pub fn chat_chips(&self) -> Vec<ChatChip> {
        if self.chat_listed() { return Vec::new(); }
        let name = |reference: &Reference| lenz_content::display::field_text(&reference.label()).into_owned();
        let mut chips: Vec<ChatChip> = self.chat_attached().iter().enumerate()
            .map(|(index, a)| ChatChip { name: name(&a.reference), kind: if a.follows { ChipKind::Follows } else { ChipKind::Pinned }, index: Some(index) }).collect();
        if let Some(offered) = self.chat_offered() { chips.push(ChatChip { name: name(&offered), kind: ChipKind::Offered, index: None }); }
        chips
    }

    /// What the next question attaches, in the composer's order: the active editor's file or selected lines while the
    /// chat follows it, then what the user attached.
    pub fn chat_attached(&self) -> Vec<Attached> {
        let Some(view) = self.chat.as_ref() else { return Vec::new() };
        let follows = view.follow.then(|| self.chat_follow()).flatten().map(|(reference, _)| reference).filter(|r| !view.pinned.contains(r));
        follows.into_iter().map(|reference| Attached { reference, follows: true })
            .chain(view.pinned.iter().cloned().map(|reference| Attached { reference, follows: false })).collect()
    }
}

impl Session {
    /// The pane lays its transcript out in `cols` columns: a selection made in others is no longer shown, so it goes,
    /// and Copy cannot take text that does not look selected.
    pub fn chat_laid_out(&mut self, cols: usize) {
        if let Some(view) = self.state.chat.as_mut() { view.selection = view.selection.filter(|s| s.cols() == cols); }
    }

    /// Ask the chat's questions through this runner instead of the Agents in `agents.toml`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_chat_env(&mut self, runner: Arc<dyn Runner>) { self.chat_env.runner = runner; }

    /// Each chat question as sent, in order: its Context Pack and its text.
    #[cfg(any(test, feature = "test-support"))]
    pub fn chat_sent_for_test(&self) -> &[(String, String)] { &self.chat_env.sent }

    /// What a key does in the composer, the same in both adapters; `None` when the composer ignores it.
    pub fn chat_key(&self, key: &field_edit::Key) -> Option<Command> {
        let view = self.state.chat.as_ref().filter(|v| v.shown)?;
        match key.name {
            "enter" => Some(Command::Chat(ChatCommand::Send)),
            // Copy takes the transcript's selection unless the composer has one of its own.
            _ if key.command() == Some(field_edit::Command::Copy) && view.cursor.selection(&view.draft).is_none() && view.selection.is_some() => Some(Command::Chat(ChatCommand::CopySelection)),
            // With nothing typed, Backspace takes the last reference off.
            "backspace" if view.draft.is_empty() => self.state.chat_attached().len().checked_sub(1).map(|last| Command::Chat(ChatCommand::Remove(last))),
            _ => key.command().map(|c| Command::Chat(ChatCommand::Edit(c))),
        }
    }

    /// What a key does while the pane has the keys: `bound` is the command the keymap gives it, if any.
    pub fn chat_pane_key(&self, key: &field_edit::Key, bound: Option<CommandId>) -> ChatKey {
        match bound {
            Some(CommandId::FindAction) => return ChatKey::Menu,
            Some(id) if ChatKey::own(id) => return ChatKey::Run(id),
            _ => {}
        }
        if let Some(list) = self.state.chat_list.as_ref().filter(|_| self.state.chat.as_ref().is_some_and(|v| v.shown)) { return Self::chat_list_key(list, key); }
        // While the composer's `@word` offers files, these keys are the list's. Enter waits for a list still being
        // ranked: it neither sends the half-typed name nor attaches what another name offered.
        if let Some(mention) = self.state.chat.as_ref().filter(|v| v.shown).and_then(|v| v.mention()) {
            let offers = !mention.hits.is_empty();
            match key.name {
                "escape" => return ChatKey::Do(Command::Chat(ChatCommand::CloseMention)),
                "enter" | "tab" if !mention.ready => return ChatKey::Ignored,
                "enter" | "tab" if offers => return ChatKey::Do(Command::Chat(ChatCommand::PickMention(None))),
                "up" | "down" if offers => return ChatKey::Do(Command::Chat(ChatCommand::MoveMention { down: key.name == "down" })),
                _ => {}
            }
        }
        match key.name {
            "escape" => ChatKey::Leave,
            "f10" => ChatKey::Menu,
            // Tab neither leaves the composer nor reaches the document, where it would indent.
            "tab" => ChatKey::Ignored,
            "up" => ChatKey::Scroll { older: true, page: false },
            "down" => ChatKey::Scroll { older: false, page: false },
            "pageup" => ChatKey::Scroll { older: true, page: true },
            "pagedown" => ChatKey::Scroll { older: false, page: true },
            _ => self.chat_key(key).map_or(ChatKey::Ignored, ChatKey::Do),
        }
    }

    /// What a key does while the list is open: it moves in it, opens or deletes a conversation, or filters.
    fn chat_list_key(list: &ChatList, key: &field_edit::Key) -> ChatKey {
        let run = |command| ChatKey::Do(Command::Chat(command));
        match key.name {
            "escape" => run(ChatCommand::ListBack),
            "f10" => ChatKey::Menu,
            "tab" => ChatKey::Ignored,
            "up" => run(ChatCommand::ListMove(-1)),
            "down" => run(ChatCommand::ListMove(1)),
            "pageup" => run(ChatCommand::ListMove(-list::PAGE)),
            "pagedown" => run(ChatCommand::ListMove(list::PAGE)),
            "enter" => run(ChatCommand::Send),
            // With nothing after the caret to take, Delete is the list's.
            "delete" if list.cursor.selection(&list.filter).is_none() && list.cursor.caret(&list.filter) == list.filter.len() => run(ChatCommand::Delete(None)),
            _ => key.command().map_or(ChatKey::Ignored, |c| run(ChatCommand::Edit(c))),
        }
    }

    /// What AI Chat does: it shows the pane, which then takes the keys, or from the pane it hides it.
    pub fn chat_toggle(&self, has_keys: bool) -> ChatCommand {
        if has_keys && self.state.chat.as_ref().is_some_and(|v| v.shown) { ChatCommand::Close } else { ChatCommand::Open }
    }

    /// What Chats… and the commands that delete dispatch before the pane takes the keys. Chats… goes back from an open
    /// list only where the pane has them already.
    pub fn chat_list_command(&self, id: CommandId, has_keys: bool) -> Option<ChatCommand> {
        command_of(id).filter(|command| *command != ChatCommand::List || has_keys || !self.state.chat_listed())
    }

    pub(super) fn chat_disabled(&self, id: CommandId) -> Option<&'static str> {
        let view = self.state.chat.as_ref();
        match id {
            CommandId::ChatApplyChanges | CommandId::ChatUndoChanges | CommandId::ChatAtOnce => self.chat_changes_disabled(id),
            CommandId::ChatAddSelection => self.state.chat_follow().is_none().then_some(NO_PROJECT_FILE),
            CommandId::ChatAddExplorerEntry => self.explorer_path().is_none().then_some(NO_ENTRY),
            CommandId::ChatNew => (!self.state.chat_listed() && view.is_none_or(|v| v.turns.is_empty() && v.pinned.is_empty())).then_some(EMPTY),
            CommandId::ChatDelete => self.chat_doomed().is_none().then_some(EMPTY),
            // Those on disk are known once the list has read them.
            CommandId::ChatDeleteAll => (!self.chat_deletable(Target::All)).then_some(NO_CHATS),
            CommandId::CancelChat => view.is_none_or(|v| v.running().is_none()).then_some(NOT_RUNNING),
            CommandId::ChatCopyAnswer => view.is_none_or(|v| v.turns.iter().all(|t| t.answer.is_none())).then_some(NO_ANSWER),
            CommandId::ChatCopySelection => self.state.chat_selected_text().is_none().then_some(NO_SELECTION),
            CommandId::WidenChat | CommandId::NarrowChat => view.is_none_or(|v| !v.shown).then_some(HIDDEN),
            _ => None,
        }
    }

    pub(super) fn chat(&mut self, command: ChatCommand) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        match command {
            ChatCommand::Open => {
                self.state.chat.get_or_insert_with(ChatView::new).shown = true;
                repaint
            }
            ChatCommand::Close => {
                let Some(view) = self.state.chat.as_mut().filter(|v| v.shown) else { return Effect::default() };
                view.shown = false;
                self.state.chat_list = None;
                repaint
            }
            ChatCommand::Edit(edit) => {
                if let Some(list) = self.state.chat_list.as_mut() {
                    let outcome = list.cursor.execute_limited(&mut list.filter, edit, MAX_MESSAGE_BYTES);
                    (list.at, list.asks) = (None, false);
                    return Effect { repaint: true, copy: outcome.copy, ..Effect::default() };
                }
                let Some(view) = self.state.chat.as_mut() else { return Effect::default() };
                // A paste keeps its line breaks as spaces: the composer is one line, wrapped.
                let mut text = std::mem::take(&mut view.draft);
                let outcome = view.cursor.execute_limited(&mut text, edit, MAX_MESSAGE_BYTES);
                view.draft = text;
                self.chat_mention(false);
                Effect { repaint: true, copy: outcome.copy, ..Effect::default() }
            }
            ChatCommand::Send if self.state.chat_listed() => self.chat_list_enter(),
            ChatCommand::Send => self.chat_send(),
            ChatCommand::Cancel => {
                let Some((turn, view)) = self.state.chat.as_ref().and_then(|v| Some((v.running()?, v))) else { return Effect::default() };
                let (request, confirming) = (turn.request, turn.status == Status::Confirming);
                view.cancel.cancel();
                if confirming { self.drop_consent(); }
                self.chat_stopped(request, Status::Cancelled);
                repaint
            }
            ChatCommand::AddSelection => {
                let Some((reference, _)) = self.state.chat_follow() else { return Effect::default() };
                self.chat_add(reference)
            }
            ChatCommand::AddExplorerEntry => {
                if self.explorer_path().is_none() { return Effect::default(); }
                let Some(project) = self.state.project.as_ref() else { return Effect::default() };
                let selected = self.state.explorer.selected.clone().unwrap_or_default();
                let folder = selected.is_empty() || project.has_dir(&selected);
                self.chat_add(if folder { Reference::Folder(selected) } else { Reference::File(selected) })
            }
            ChatCommand::AddPaths(paths) => self.chat_add_paths(paths),
            ChatCommand::MoveMention { down } => {
                let Some(view) = self.state.chat.as_mut().filter(|v| v.mention().is_some_and(|m| !m.hits.is_empty())) else { return Effect::default() };
                let Some(mention) = view.mention.as_mut() else { return Effect::default() };
                let count = mention.hits.len();
                mention.at = (mention.at + if down { 1 } else { count - 1 }) % count;
                mention.moved = true;
                repaint
            }
            ChatCommand::PickMention(index) => self.chat_pick(index),
            ChatCommand::CloseMention => {
                let Some(mention) = self.state.chat.as_mut().and_then(|v| v.mention.as_mut()) else { return Effect::default() };
                mention.closed = true;
                repaint
            }
            ChatCommand::Remove(index) => {
                let Some(entry) = self.state.chat_attached().into_iter().nth(index) else { return Effect::default() };
                let Some(view) = self.state.chat.as_mut() else { return Effect::default() };
                if entry.follows { view.follow = false; } else { view.pinned.retain(|r| *r != entry.reference); }
                repaint
            }
            ChatCommand::New => self.chat_new(),
            ChatCommand::Show(id) => {
                if self.state.chat.as_ref().is_some_and(|v| v.id == id) { self.state.chat_list = None; return repaint; }
                let Some(at) = self.state.chats.iter().position(|v| v.id == id) else { return self.chat_load(id) };
                let view = self.state.chats.remove(at);
                self.chat_show(view)
            }
            ChatCommand::List => {
                let open = self.state.chat_list.take().is_none();
                let view = self.state.chat.get_or_insert_with(ChatView::new);
                view.shown = true;
                if open { self.chat_list_open(Some(Target::Chat(self.state.conversation()))); }
                repaint
            }
            ChatCommand::ListMove(by) => {
                let entries = self.state.chat_entries();
                let (Some(list), Some(last)) = (self.state.chat_list.as_mut(), entries.len().checked_sub(1)) else { return Effect::default() };
                let to = list.index(&entries).checked_add_signed(by).filter(|to| *to <= last);
                list.at = Some(entries[to.unwrap_or(if (by > 0) == (by.abs() > 1) { last } else { 0 })].target);
                list.asks = false;
                repaint
            }
            ChatCommand::ListBack => {
                let Some(list) = self.state.chat_list.as_mut() else { return Effect::default() };
                if list.asks { list.asks = false; } else if !list.filter.is_empty() { (list.filter, list.cursor, list.at) = Default::default(); } else { self.state.chat_list = None; }
                repaint
            }
            ChatCommand::Delete(target) => {
                let Some(target) = target.or_else(|| self.chat_doomed()).filter(|t| self.chat_deletable(*t)) else { return Effect::default() };
                let view = self.state.chat.get_or_insert_with(ChatView::new);
                view.shown = true;
                if !self.state.chat_entries().iter().any(|e| e.target == target) { self.chat_list_open(None); }
                if let Some(list) = self.state.chat_list.as_mut() { (list.at, list.asks) = (Some(target), true); }
                repaint
            }
            ChatCommand::DeleteNow => {
                let Some(target) = self.chat_doomed().filter(|_| self.state.chat_list.as_ref().is_some_and(ChatList::asking)) else { return Effect::default() };
                self.chat_delete(target)
            }
            ChatCommand::Reopen { kind, view } => self.chat_reopen(kind, view),
            ChatCommand::Copy(turn) => {
                let Some(view) = self.state.chat.as_ref() else { return Effect::default() };
                let answered = match turn {
                    Some(turn) => view.turns.get(turn),
                    None => view.turns.iter().rev().find(|t| t.answer.is_some()),
                };
                let Some(answer) = answered.and_then(|t| t.answer.clone()) else { return Effect::default() };
                self.state.messages.push("Copied the answer".into());
                Effect { repaint: true, copy: Some(answer), ..Effect::default() }
            }
            ChatCommand::Select(selection) => {
                // Only the conversation's text is selected, and one selection at a time: what Copy takes is what shows.
                if self.state.chat_listed() { return Effect::default(); }
                if let Some(view) = self.state.chat.as_mut() { view.selection = selection; view.cursor.anchor = None; }
                Effect { repaint: true, ..Effect::default() }
            }
            ChatCommand::CopySelection => {
                let Some(text) = self.state.chat_selected_text() else { return Effect::default() };
                self.state.messages.push("Copied".into());
                Effect { repaint: true, copy: Some(text), ..Effect::default() }
            }
            ChatCommand::OpenCite { turn, cite } => {
                let Some(cite) = self.state.chat.as_ref().and_then(|v| v.turns.get(turn)).and_then(|t| t.cites.get(cite)) else { return Effect::default() };
                let (file, line) = (cite.file.clone(), cite.start);
                self.chat_open_lines(&file, line)
            }
            ChatCommand::OpenCanvas { turn, drawn } => {
                let drew = self.state.chat.as_ref().and_then(|v| Some(CanvasId { chat: v.id, name: v.turns.get(turn)?.drawn.get(drawn)?.clone() }));
                drew.map_or_else(Effect::default, |id| self.show_canvas(id))
            }
            ChatCommand::Change { turn, change, undo } => {
                let Some(request) = self.state.chat.as_ref().and_then(|v| v.turns.get(turn)).filter(|t| t.card.is_none()).map(|t| t.request) else { return Effect::default() };
                self.chat_change(request, change, undo)
            }
            ChatCommand::OpenChange { turn, change } => self.chat_open_change(turn, change),
            ChatCommand::FoldChange { turn, change } => self.chat_fold_change(turn, change),
            ChatCommand::AtOnce => self.chat_set_at_once(),
        }
    }

    /// Opens the project's `file` at `line`.
    pub(super) fn chat_open_lines(&mut self, file: &str, line: u32) -> Effect {
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()) else { return Effect::default() };
        let Ok(path) = lenz_agent::tools::project_path(&root, file) else { return Effect::default() };
        let effect = self.command(Command::OpenAt { path, at: lenz_content::goto::LineColumn { line, column: None } });
        Effect { repaint: true, ..effect }
    }

    /// Attaches `reference` for the next questions, showing the pane.
    pub(super) fn chat_add(&mut self, reference: Reference) -> Effect {
        // The composer shows what was attached.
        self.state.chat_list = None;
        let view = self.state.chat.get_or_insert_with(ChatView::new);
        view.shown = true;
        if view.pinned.contains(&reference) {
            self.state.messages.push(format!("{} is already attached to the chat", reference.described()));
        } else if view.pinned.len() == MAX_REFERENCES {
            self.state.messages.push(format!("The chat holds {MAX_REFERENCES} references: remove one first"));
        } else {
            view.pinned.push(reference);
        }
        Effect { repaint: true, ..Effect::default() }
    }

    /// Attaches what `paths` name in the project, and says what it left out.
    fn chat_add_paths(&mut self, paths: Vec<PathBuf>) -> Effect {
        let mut missing = Vec::new();
        for path in paths {
            let reference = self.state.project.as_ref().and_then(|project| {
                if path == project.root() { return Some(Reference::Folder(String::new())); }
                // A file manager gives the path with its links resolved, the explorer the one under the folder as opened.
                let file = crate::agent::lineage::project_file(project.root(), &path)
                    .or_else(|| crate::agent::lineage::project_file(&std::fs::canonicalize(project.root()).ok()?, &path))?;
                if project.has_dir(&file) { Some(Reference::Folder(file)) } else { project.has_file(&file).then_some(Reference::File(file)) }
            });
            match reference { Some(reference) => { self.chat_add(reference); } None => missing.push(path) }
        }
        match &missing[..] {
            [] => {}
            [path] => self.state.messages.push(format!("{} was not attached: {NOT_PROJECT}", lenz_content::display::field_text(&path.file_name().unwrap_or(path.as_os_str()).to_string_lossy()))),
            more => self.state.messages.push(format!("{} files were not attached: {NOT_PROJECT}", more.len())),
        }
        Effect { repaint: true, ..Effect::default() }
    }

    /// Asks a worker what the `@word` at the composer's caret offers; `again`: the project's files changed.
    pub(super) fn chat_mention(&mut self, again: bool) {
        let Some(view) = self.state.chat.as_mut() else { return };
        let Some((start, word)) = mention::word_at(&view.draft, &view.cursor).map(|(start, word)| (start, word.to_owned())) else {
            view.mention = None;
            return;
        };
        let old = view.mention.take().filter(|m| m.start == start).unwrap_or_default();
        if old.closed || old.word == word && !again {
            view.mention = Some(Mention { start, word, ..old });
            return;
        }
        let (name, lines) = mention::split_lines(word.strip_prefix('@').unwrap_or_default());
        let name = name.to_owned();
        // What is listed stays until the new ranking comes, so the list does not flicker as a name is typed.
        view.mention = Some(Mention { start, word, hits: old.hits, at: if again { old.at } else { 0 }, moved: again && old.moved, ready: false, closed: false });
        let (entries, generation) = self.state.project.as_ref().map(|p| (p.entries(), p.generation())).unwrap_or_default();
        // No name yet: the open files, the active one first.
        let open = if name.is_empty() { self.chat_open_files() } else { Vec::new() };
        let workspace = lines.and_then(|_| self.agent_workspace());
        let (latest, tx) = (self.chat_env.mention.clone(), self.tx.clone());
        let seq = latest.fetch_add(1, Ordering::Relaxed) + 1;
        self.jobs.submit(Priority::Visible, move || {
            let current = || latest.load(Ordering::Relaxed) == seq;
            let found = if name.is_empty() { Some(open.into_iter().map(|file| (file.into(), false)).take(mention::MAX_HITS).collect()) } else { project::rank_with_folders(&entries, &name, lines.is_none(), mention::MAX_HITS, current) };
            let Some(found) = found else { return };
            let hits = found.into_iter().filter_map(|(path, folder): (Arc<str>, bool)| {
                let file = path.to_string();
                let Some((start, end)) = lines else { return Some(if folder { Reference::Folder(file) } else { Reference::File(file) }) };
                // Only files that have the line, and no line past their end: the question would fail on it.
                let total = if current() { workspace.as_ref()?.text_of(&file).ok()?.lines().count() as u32 } else { 0 };
                (start <= total).then(|| Reference::Lines { file, start, end: end.min(total) })
            }).collect();
            let _ = tx.send_blocking(Completion::ChatMention { generation, seq, hits });
        });
    }

    /// Another folder opens: what an `@word` listed was the old one's. The new folder's scan ranks the word again.
    pub(super) fn chat_forget_mention(&mut self) {
        self.chat_env.mention.fetch_add(1, Ordering::Relaxed);
        if let Some(mention) = self.state.chat.as_mut().and_then(|v| v.mention.as_mut()) { (mention.hits, mention.at, mention.ready) = (Vec::new(), 0, false); }
    }

    /// The open tabs' files in the project, the active one first.
    fn chat_open_files(&self) -> Vec<String> {
        let Some(project) = self.state.project.as_ref() else { return Vec::new() };
        let mut files: Vec<String> = Vec::new();
        for tab in self.state.active().into_iter().chain(self.state.tabs()) {
            let Some(file) = crate::agent::lineage::project_file(project.root(), tab.source()).filter(|file| project.has_file(file)) else { continue };
            if !files.contains(&file) { files.push(file); }
        }
        files
    }

    /// A worker ranked `seq`: dropped when the word or the project changed since.
    pub(super) fn chat_mentioned(&mut self, generation: u64, seq: u64, hits: Vec<Reference>) -> Effect {
        if seq != self.chat_env.mention.load(Ordering::Relaxed) || self.state.project.as_ref().map(|p| p.generation()).unwrap_or_default() != generation { return Effect::default(); }
        let Some(mention) = self.state.chat.as_mut().and_then(|v| v.mention.as_mut()) else { return Effect::default() };
        // A row the user moved to stays highlighted when the project's files changed under the list.
        mention.at = mention.hits.get(mention.at).filter(|_| mention.moved).and_then(|at| hits.iter().position(|h| h == at)).unwrap_or(0);
        (mention.hits, mention.ready) = (hits, true);
        Effect { repaint: true, ..Effect::default() }
    }

    /// Attaches a hit of the `@word` at the caret. Its name takes the word's place, so the question still reads.
    fn chat_pick(&mut self, index: Option<usize>) -> Effect {
        let Some((range, reference)) = self.state.chat.as_ref().and_then(|v| v.mention()).and_then(|m| Some((m.range(), m.hits.get(index.unwrap_or(m.at))?.clone()))) else { return Effect::default() };
        let effect = self.chat_add(reference.clone());
        let Some(view) = self.state.chat.as_mut().filter(|v| v.pinned.contains(&reference)) else { return effect };
        // Two attached files of one name are told apart by their paths.
        let twin = view.pinned.iter().any(|r| *r != reference && r.label() == reference.label());
        let mut name = if twin { reference.full() } else { reference.label() };
        if !view.draft.get(range.end..).is_some_and(|rest| rest.starts_with(char::is_whitespace)) { name.push(' '); }
        let mut text = std::mem::take(&mut view.draft);
        view.cursor.execute_limited(&mut text, field_edit::Command::Replace { range, text: name, selection: None }, MAX_MESSAGE_BYTES);
        view.draft = text;
        view.mention = None;
        effect
    }

    /// Keeps the card of the Lineage or Sketch just asked, in the conversation it belongs to.
    pub(super) fn chat_card(&mut self) {
        let Some((card, _)) = self.state.chat_live() else { return };
        let Some(of) = self.state.lineage.as_ref().map(|v| v.conversation).or(self.state.sketch.as_ref().map(|v| v.conversation)) else { return };
        let Some(view) = self.state.chats_mut().find(|v| v.id == of) else { return };
        if !view.has_card(card.kind, card.view) { view.push(Turn::card(card)); }
        self.chat_save(of);
    }

    /// Before the open Lineage or Sketch goes (closed, or replaced by another): its card keeps what it showed last,
    /// and the chat what the card opens again.
    pub(super) fn chat_keep_card(&mut self) {
        let Some((card, kept)) = self.state.chat_leaving() else { return };
        let Some(view) = self.state.chats_mut().find(|v| v.has_card(card.kind, card.view)) else { return };
        view.keep(card, kept);
        let of = view.id;
        self.chat_save(of);
    }

    /// The folder of the open project's conversations, named as its places' file is.
    fn chat_folder(&self) -> Option<PathBuf> {
        let state = self.places_dir.parent().filter(|dir| !dir.as_os_str().is_empty())?;
        Some(crate::places::file_for(&state.join("chats"), self.project_real.as_ref()?).with_extension(""))
    }

    fn chat_disk(&mut self, job: Job) -> bool {
        let tx = &self.tx;
        self.chat_env.disk.get_or_insert_with(|| {
            let tx = tx.clone();
            Disk::new(move |event| { let _ = tx.send_blocking(Completion::ChatDisk(event)); })
        }).ask(job)
    }

    /// Keeps conversation `id` on disk as it is now, once something was asked in it. The card of an open Lineage or
    /// Sketch is kept as if that closed now: Lenz may end before it does.
    pub(super) fn chat_save(&mut self, id: u64) {
        let Some(folder) = self.chat_folder() else { return };
        let Some(view) = self.state.chat_conversations().find(|v| v.id == id && !v.turns.is_empty()) else { return };
        let open = view.has_cards().then(|| self.state.chat_leaving()).flatten();
        let saved = Saved { title: view.title(), used: view.used, turns: SavedTurn::all(view, open.as_ref()) };
        if !self.chat_disk(Job::Save { id, folder, saved }) { self.chat_unsaved("The chat could not be saved: Lenz could not start a worker thread".into()); }
    }

    fn chat_unsaved(&mut self, why: String) {
        if !std::mem::replace(&mut self.chat_env.unsaved, true) { self.state.messages.push(why); }
    }

    /// After a report about the open Lineage or Sketch, or a Recording: what it came to is kept with its conversation.
    pub(super) fn chat_save_result(&mut self) {
        let Some((card, false)) = self.state.chat_live() else { return };
        let of = self.state.chat_conversations().find(|v| v.has_card(card.kind, card.view)).map(|v| v.id);
        if let Some(of) = of { self.chat_save(of); }
    }

    /// Reads a listed conversation of an earlier run, to show it.
    fn chat_load(&mut self, id: u64) -> Effect {
        let Some(list) = self.state.chat_list.as_mut().filter(|l| l.opening != Some(id)) else { return Effect::default() };
        let Some(file) = list.past.iter().find(|p| p.id == id).map(|p| p.file.clone()) else { return Effect::default() };
        (list.opening, list.at) = (Some(id), Some(Target::Chat(id)));
        self.chat_disk(Job::Load { id, file });
        Effect { repaint: true, ..Effect::default() }
    }

    /// The conversations' thread answered. What another list asked for, or one that closed since, is dropped.
    pub(super) fn chat_disk_done(&mut self, event: DiskEvent) -> Effect {
        match event {
            DiskEvent::Listed { seq, found } => {
                if self.state.chat_list.as_ref().is_none_or(|l| l.reading != Some(seq)) { return Effect::default(); }
                let past = found.into_iter().map(|(file, title, used)| Past { id: self.chat_env.number(), file, title, used }).collect();
                let Some(list) = self.state.chat_list.as_mut() else { return Effect::default() };
                (list.past, list.reading) = (past, None);
                let entries = self.state.chat_entries();
                if let Some(list) = self.state.chat_list.as_mut() { list.asks &= entries.iter().any(|e| Some(e.target) == list.at); }
            }
            DiskEvent::Loaded { id, result } => {
                let Some(list) = self.state.chat_list.as_mut().filter(|l| l.opening == Some(id)) else { return Effect::default() };
                list.opening = None;
                match result {
                    Ok(Loaded { used, mut turns, canvases }) => {
                        // The numbers of its questions are this session's, in their order; an Agent is told them. So is that of
                        // a trace, whose card opens its canvas.
                        for turn in &mut turns {
                            match &mut turn.card {
                                None => turn.request = self.chat_env.number(),
                                Some(card) => if card.reopens { card.view = self.lineage_env.number(); }
                            }
                        }
                        return self.chat_show(ChatView { id, used, turns, canvases, ..ChatView::new() });
                    }
                    Err(why) => self.state.messages.push(format!("The chat could not be opened: {why}")),
                }
            }
            DiskEvent::Failed(why) => self.chat_unsaved(why),
        }
        Effect { repaint: true, ..Effect::default() }
    }

    /// Waits until what was asked of the conversations' thread is done.
    #[cfg(any(test, feature = "test-support"))]
    pub fn chat_flush_for_test(&mut self) {
        let (done, wait) = std::sync::mpsc::channel();
        if self.chat_env.disk.is_some() && self.chat_disk(Job::Flush(done)) { let _ = wait.recv_timeout(std::time::Duration::from_secs(10)); }
    }

    /// Whether there is something `target` stands for. Until the list has read the project's folder, there may be.
    fn chat_deletable(&self, target: Target) -> bool {
        let list = self.state.chat_list.as_ref();
        let past = list.map_or(&[][..], |l| &l.past);
        match target {
            Target::Chat(id) => self.state.chat_conversations().any(|v| v.id == id && !v.blank()) || past.iter().any(|p| p.id == id),
            Target::All => !self.state.chat_conversations().all(ChatView::blank) || !past.is_empty() || list.is_none_or(|l| l.reading.is_some()) && self.chat_folder().is_some(),
        }
    }

    /// Opens the closed Lineage or Sketch of a card again, without asking the Agent. It takes the open one's place,
    /// whose own card keeps it, but not while that one's question or Recording runs: a look back would stop it.
    pub(super) fn chat_reopen(&mut self, kind: CardKind, view: u64) -> Effect {
        if self.state.chat_card_open(kind, view) { return self.show_result(); }
        // One from before a restart is a canvas of its own, which takes no other's place.
        if let Some(id) = self.state.card_canvas(kind, view) { return self.show_canvas(id); }
        let running = self.recording() || self.state.chat_live().is_some_and(|(_, running)| running);
        let Some(chat) = self.state.chat.as_mut() else { return Effect::default() };
        let Some(at) = chat.kept.iter().position(|k| k.key() == (kind, view)) else { return Effect::default() };
        let repaint = Effect { repaint: true, ..Effect::default() };
        if running {
            self.state.messages.push(PANEL_BUSY.into());
            return repaint;
        }
        let kept = chat.kept.remove(at);
        self.close_lineage();
        self.close_sketch();
        match kept {
            Kept::Lineage(view) => self.lineage_reopen(*view),
            Kept::Sketch(view) => self.sketch_reopen(*view),
        }
        self.show_result()
    }

    /// Stops what the Agents do for this session and ends their conversations: it is closing.
    pub(super) fn stop_agents(&self) {
        for view in self.state.chat_conversations() { view.cancel.cancel(); }
        for cancel in [&self.lineage_env.cancel, &self.sketch_env.cancel, &self.recording_env.cancel] { cancel.cancel(); }
        self.chat_env.runner.close();
    }

    /// New Chat: another conversation, with what is typed. The one before it goes on.
    fn chat_new(&mut self) -> Effect {
        // From the list, an empty conversation already there is the new one.
        if self.state.chat.as_ref().is_some_and(|v| v.turns.is_empty() && v.pinned.is_empty()) && self.state.chat_list.take().is_some() { return Effect { repaint: true, ..Effect::default() }; }
        let mut view = ChatView { id: self.chat_env.number(), ..ChatView::new() };
        if let Some(old) = self.state.chat.as_mut() { (view.draft, view.cursor) = (std::mem::take(&mut old.draft), std::mem::take(&mut old.cursor)); }
        self.chat_show(view)
    }

    /// Shows `view` in the pane. The conversation it showed goes on beside it, unless it holds nothing.
    fn chat_show(&mut self, mut view: ChatView) -> Effect {
        (view.shown, view.news) = (true, false);
        self.state.chat_list = None;
        if let Some(mut old) = self.state.chat.replace(view) {
            if old.blank() { self.chat_env.runner.end(old.id); } else {
                (old.shown, old.selection, old.mention) = (false, None, None);
                self.state.chats.push(old);
            }
        }
        self.chat_forget_mention();
        Effect { repaint: true, ..Effect::default() }
    }

    /// Opens the list at `at`, in the transcript's and the composer's place. The conversations of earlier runs join it
    /// once they are read.
    fn chat_list_open(&mut self, at: Option<Target>) {
        let seq = self.chat_env.number();
        let open = self.state.chat_conversations().map(|v| v.id).collect();
        let reads = self.chat_folder().is_some_and(|folder| self.chat_disk(Job::List { seq, folder, open }));
        self.state.chat_list = Some(ChatList { at, reading: reads.then_some(seq), ..ChatList::default() });
        if let Some(view) = self.state.chat.as_mut() { view.selection = None; }
    }

    /// What Delete Chat… asks about: the list's highlighted row, else the shown conversation.
    fn chat_doomed(&self) -> Option<Target> {
        let Some(list) = &self.state.chat_list else { return self.state.chat.as_ref().filter(|v| !v.blank()).map(|v| Target::Chat(v.id)) };
        let entries = self.state.chat_entries();
        entries.get(list.index(&entries)).map(|e| e.target)
    }

    /// Enter in the list: it deletes what the list asks about, else opens the highlighted conversation.
    fn chat_list_enter(&mut self) -> Effect {
        if self.state.chat_list.as_ref().is_some_and(|l| l.asks) { return self.chat(ChatCommand::DeleteNow); }
        match self.chat_doomed() {
            Some(Target::Chat(id)) => self.chat(ChatCommand::Show(id)),
            Some(Target::All) => self.chat(ChatCommand::Delete(Some(Target::All))),
            None => Effect::default(),
        }
    }

    /// Deletes a conversation, or every one that is listed, here and on disk: its question stops and its Agent process
    /// ends. An empty one takes the shown one's place, and the list stays open.
    fn chat_delete(&mut self, target: Target) -> Effect {
        let past = self.state.chat_list.take().map(|l| l.past).unwrap_or_default();
        let (gone, past): (Vec<Past>, Vec<Past>) = past.into_iter().partition(|p| target == Target::All || target == Target::Chat(p.id));
        let doomed: Vec<(u64, String)> = self.state.chat_conversations().filter(|v| !v.blank() && (target == Target::All || target == Target::Chat(v.id))).map(|v| (v.id, v.title())).collect();
        for (id, _) in &doomed {
            let gone = if self.state.conversation() == *id {
                let next = ChatView { id: self.chat_env.number(), ..ChatView::new() };
                self.state.chat.replace(next)
            } else { self.state.chats.iter().position(|v| v.id == *id).map(|at| self.state.chats.remove(at)) };
            let Some(gone) = gone else { continue };
            gone.cancel.cancel();
            self.chat_env.runner.end(*id);
            if gone.running().is_some_and(|t| t.status == Status::Confirming) { self.drop_consent(); }
        }
        // An open Lineage or Sketch of one that is gone goes on in the shown one.
        let now = self.state.conversation();
        for of in self.state.lineage.as_mut().map(|v| &mut v.conversation).into_iter().chain(self.state.sketch.as_mut().map(|v| &mut v.conversation)) {
            if doomed.iter().any(|(id, _)| id == of) { *of = now; }
        }
        self.chat_disk(Job::Delete { open: doomed.iter().map(|(id, _)| *id).collect(), files: gone.iter().map(|p| p.file.clone()).collect() });
        self.state.chat_list = Some(ChatList { past, ..ChatList::default() });
        let titles: Vec<&str> = doomed.iter().map(|(_, title)| &**title).chain(gone.iter().map(|p| &*p.title)).collect();
        self.state.messages.push(match titles[..] {
            [title] => format!("Deleted the chat “{}”", crate::chrome::ellipsize(title, 40)),
            _ => format!("Deleted {} chats of this project", titles.len()),
        });
        Effect { repaint: true, ..Effect::default() }
    }

    /// Forgets every conversation, stopping what runs: another project folder opens, whose files neither the turns nor
    /// the references would be about. What was asked stays on disk, for the list. The pane stays as it is, and so does the composer's text.
    pub(super) fn forget_chats(&mut self) {
        // Lineage, Sketch and Recording ask in a conversation too, whether or not the chat was opened; a question of
        // theirs that runs keeps it until it is done.
        self.chat_env.runner.close();
        let confirming = self.state.chat_conversations().filter_map(ChatView::running).any(|t| t.status == Status::Confirming);
        for view in self.state.chat_conversations() { view.cancel.cancel(); }
        self.state.chats.clear();
        self.state.chat_list = None;
        let id = self.chat_env.number();
        if let Some(old) = self.state.chat.take() { self.state.chat = Some(ChatView { id, shown: old.shown, draft: old.draft, cursor: old.cursor, mention: old.mention, ..ChatView::new() }); }
        self.chat_forget_mention();
        if confirming { self.drop_consent(); }
    }

    /// Closes the chat and forgets its conversations: AI Features were turned off.
    pub(super) fn close_chat(&mut self) {
        self.forget_chats();
        self.state.chat = None;
    }

    /// The chat's first-send confirmation was answered Cancel, or another question's took its place: nothing was sent.
    pub(super) fn chat_consent_cancelled(&mut self) {
        let Some((view, request)) = self.state.chat_conversations().find_map(|v| Some((v, v.running().filter(|t| t.status == Status::Confirming)?.request))) else { return };
        view.cancel.cancel();
        if let Some(turn) = self.state.chat_turn(request) { turn.note("Nothing was sent".into()); }
        self.chat_stopped(request, Status::Cancelled);
    }

    /// Ends turn `request` without an answer and gives its question back to its conversation's empty composer, so it is
    /// not typed again.
    fn chat_stopped(&mut self, request: u64, status: Status) {
        let Some(view) = self.state.chats_mut().find(|v| v.turn(request).is_some()) else { return };
        let Some(turn) = view.turn_mut(request) else { return };
        let why = if let Status::Failed(why) = &status { turn.note(why.clone()); Some(why.clone()) } else { None };
        turn.status = status;
        let question = turn.question.clone();
        if view.draft.is_empty() {
            view.draft = question;
            view.cursor = field_edit::Cursor::default();
        }
        let of = view.id;
        self.chat_save(of);
        if let Some(why) = why { self.chat_news(request, &format!("has no answer: {why}")); }
    }

    /// Says what came of question `request` when its conversation is not the shown one, and marks that nobody saw it.
    /// Whether it did.
    fn chat_news(&mut self, request: u64, what: &str) -> bool {
        let Some(view) = self.state.chats.iter_mut().find(|v| v.turn(request).is_some()) else { return false };
        view.news = true;
        let title = crate::chrome::ellipsize(&view.title(), 40);
        self.state.messages.push(format!("“{title}” {what}"));
        true
    }

    fn chat_send(&mut self) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        let Some(view) = self.state.chat.as_ref() else { return Effect::default() };
        let message = view.draft.trim().to_owned();
        let refused = if message.is_empty() { Some(NO_MESSAGE) } else if view.running().is_some() { Some(BUSY) } else if self.state.project.is_none() { Some(NO_PROJECT) } else { None };
        if let Some(why) = refused {
            self.state.messages.push(why.into());
            return repaint;
        }
        let attached = self.state.chat_attached();
        let editors_file = attached.first().is_some_and(|a| a.follows && matches!(a.reference, Reference::File(_)));
        let references: Vec<Reference> = attached.into_iter().map(|a| a.reference).collect();
        // The Context Pack fills in order and stops at what does not fit. What the user chose goes first; the
        // editor's whole file, attached unasked, goes last and is shortened around the caret.
        let mut ordered = references.clone();
        if editors_file { ordered.rotate_left(1); }
        let caret = editors_file.then(|| self.state.chat_follow()).flatten().map(|(_, line)| line);
        let request = self.chat_env.number();
        let Some(view) = self.state.chat.as_mut() else { return Effect::default() };
        (view.cancel, view.news) = (Cancel::default(), false);
        let (conversation, cancel) = (view.id, view.cancel.clone());
        view.push(Turn::new(request, message.clone(), references.clone()));
        view.draft.clear();
        view.cursor = field_edit::Cursor::default();
        let agent = match self.choose_agent(Feature::Chat) {
            Ok(agent) => agent,
            Err(why) => return self.chat_done(request, ChatEvent::Failed(why)),
        };
        let Some(workspace) = self.agent_workspace() else { return self.chat_done(request, ChatEvent::Failed(NO_PROJECT.into())) };
        let (budget, explores) = (ask::budget(&agent), ask::explores(&agent));
        let (wanted, named) = workspace.attach(&ordered, caret, explores);
        let Some(view) = self.state.chat.as_ref() else { return Effect::default() };
        // The earlier turns get a quarter of what the Agent takes; the code gets what the question leaves.
        let earlier = view.earlier(|kind, view| self.state.chat_shown(kind, view, &workspace, agent.is_local()));
        let mut given = ask::chat_given(conversation, request, &earlier, budget / 4);
        let mut question = ask::chat_question(&named, &message);
        if let Some(fate) = self.chat_fate() { question = format!("{fate}\n\n{question}"); }
        let left_out = given.left_out.len();
        let shown = earlier.iter().skip(left_out).filter(|said| matches!(said, Said::Shown(_))).count();
        let replayed = (earlier.len() - left_out - shown, shown);
        let room = budget.saturating_sub(lenz_agent::context::tokens(&given.replayed(&question))).max(lenz_agent::context::MIN_BUDGET);
        if let Some(turn) = self.state.chat_turn(request) {
            (turn.left_out, turn.replayed) = (left_out, replayed);
            turn.note(format!("Gathering the code for {}", agent.id));
        }
        let tx = self.tx.clone();
        let started = std::thread::Builder::new().name("chat-pack".into()).spawn(move || {
            let event = match workspace.pack_attached(&message, &wanted, room, explores, &cancel) {
                Ok(pack) => {
                    let (summary, trimmed) = (pack.summary(), pack.trimmed());
                    given.pack = pack.parts;
                    ChatEvent::Packed { given, summary, trimmed, question, explores }
                }
                Err(why) => ChatEvent::Failed(why),
            };
            let _ = tx.send_blocking(Completion::Chat { request, event });
        });
        if started.is_err() { return self.chat_done(request, ChatEvent::Failed("Lenz could not start a worker thread".into())); }
        repaint
    }

    /// What turn `request` sends, for the first-send confirmation: the message, the earlier turns and the Lineages and
    /// Sketches it replays, what is attached (to an Agent that `explores` by name, to another the folders' file names)
    /// and what the Context Pack holds.
    fn chat_sends(&self, request: u64, summary: &str, explores: bool) -> String {
        let Some(turn) = self.state.chat_conversations().find_map(|v| v.turn(request)) else { return summary.to_owned() };
        let mut what = String::from("your message");
        let names: Vec<String> = turn.references.iter().map(Reference::described).collect();
        if explores && !names.is_empty() { what.push_str(&format!(" (it names {})", names.join(", "))); }
        let (earlier, shown) = turn.replayed;
        if earlier > 0 { what.push_str(&format!(", {earlier} earlier turn{} of this chat", if earlier == 1 { "" } else { "s" })); }
        if shown > 0 { what.push_str(&format!(", {shown} Lineage or Sketch result{} it shows", if shown == 1 { "" } else { "s" })); }
        for folder in turn.references.iter().filter(|r| !explores && matches!(r, Reference::Folder(_))) { what.push_str(&format!(", the file names in {}", folder.described())); }
        // A pack that fit nothing but the message calls itself "the question".
        if summary != "the question" { what.push_str(&format!(", with {summary}")); }
        if explores { what.push_str(crate::agent::context::READS); }
        what
    }

    /// A worker's report; one for a cancelled or older question is dropped.
    pub(super) fn chat_done(&mut self, request: u64, event: ChatEvent) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        let Some(turn) = self.state.chat_turn(request).filter(|t| t.status.running()) else { return Effect::default() };
        match event {
            ChatEvent::Progress(p) => { turn.progress(&p); repaint }
            ChatEvent::Drew(drawn) => {
                let Some(view) = self.state.chats_mut().find(|v| v.turn(request).is_some()) else { return repaint };
                let id = CanvasId { chat: view.id, name: drawn.name.clone() };
                view.draw(request, *drawn);
                // Should Lenz end before the answer, the canvas is kept.
                self.chat_save(id.chat);
                let shown = self.state.chat.as_ref().is_some_and(|v| v.id == id.chat);
                let of = crate::tabs::ResultOf::Canvas(id.clone());
                // Behind what the user reads. Another chat's shows in its card, and in its tab where it has one.
                if shown || self.state.tabs.iter().any(|t| t.result_of() == Some(&of)) { self.open_canvas(id.clone(), false); }
                Effect { drew: shown.then_some(id), ..repaint }
            }
            ChatEvent::Failed(why) => { self.chat_stopped(request, Status::Failed(why)); repaint }
            ChatEvent::Packed { given, summary, trimmed, question, explores } => {
                turn.trimmed = trimmed;
                if self.state.consent.is_some() { return self.chat_done(request, ChatEvent::Failed(WAITING.into())); }
                let what = self.chat_sends(request, &summary, explores);
                match self.ask_agent(Feature::Chat, &what, move |s, agent| s.chat_run(request, agent, given, question)) {
                    Ok(effect) => {
                        // Still gathering: the question waits for the first-send confirmation.
                        if let Some(turn) = self.state.chat_turn(request).filter(|t| t.status == Status::Preparing) { turn.status = Status::Confirming; }
                        Effect { repaint: true, ..effect }
                    }
                    Err(why) => self.chat_done(request, ChatEvent::Failed(why)),
                }
            }
            ChatEvent::Finished { outcome, limit, kept, changes } => {
                let submitted = matches!(outcome.ending, Ending::Submitted(_));
                let (mut report, unsent) = (outcome.report(limit), outcome.unsent);
                let answer = match outcome.ending {
                    Ending::Submitted(Submitted::Answer(answer)) => answer,
                    Ending::Limit | Ending::NoResult(_) if kept.is_some() => {
                        let Some(kept) = kept else { return repaint };
                        report.push_str(". Kept the last attempt without the lines Lenz could not find");
                        kept
                    }
                    Ending::Cancelled => { self.chat_stopped(request, Status::Cancelled); return repaint }
                    Ending::Submitted(Submitted::Lineage(_) | Submitted::Sketch(_) | Submitted::Recording(_)) => {
                        self.chat_stopped(request, Status::Failed("The Agent did not answer in words".into()));
                        return repaint;
                    }
                    Ending::Limit | Ending::NoResult(_) | Ending::Failed(_) => { self.chat_stopped(request, Status::Failed(report)); return repaint }
                };
                if unsent > 0 { report.push_str(&format!(". The {} oldest turn{} did not fit and went unsent", unsent, if unsent == 1 { "" } else { "s" })); }
                turn.report = Some(report.clone());
                turn.changes = changes;
                turn.show(answer);
                let Some(view) = self.state.chats_mut().find(|v| v.turn(request).is_some()) else { return repaint };
                view.used = crate::recovery::now();
                let of = view.id;
                self.chat_save(of);
                if !self.chat_news(request, &format!("is answered: {report}")) { self.state.messages.push(format!("Chat: {report}")); }
                // What a run that stopped early had changed so far is only shown.
                if submitted { self.chat_answered_with_changes(request); }
                repaint
            }
        }
    }

    /// Runs the Agent once the question may be sent.
    fn chat_run(&mut self, request: u64, agent: Agent, given: Given, question: String) -> Effect {
        let Some((of, cancel, mut names)) = self.state.chat_conversations().find(|v| v.turn(request).is_some())
            .map(|v| (v.id, v.cancel.clone(), v.canvases.iter().map(|c| c.name.clone()).filter(|name| !name.starts_with(TRACE)).collect::<Vec<_>>())) else { return Effect::default() };
        let Some(turn) = self.state.chat_turn(request).filter(|t| t.status.running()) else { return Effect::default() };
        turn.status = Status::Asking { agent: agent.id.clone() };
        turn.wait = Wait::default();
        turn.agent = Some(format!("{} · {}", agent.id, agent.model.as_deref().unwrap_or("default")));
        turn.sent = true;
        // From here the log is what the Agent does, which the status line shows.
        turn.log.clear();
        // Asked: should Lenz end before the answer, the question is kept.
        self.chat_save(of);
        #[cfg(any(test, feature = "test-support"))]
        {
            // The latest only, so that the stress runs measure the app and not this.
            if self.chat_env.sent.len() == 64 { self.chat_env.sent.remove(0); }
            self.chat_env.sent.push((lenz_agent::context::render(&given.pack), given.replayed(&question)));
        }
        let Some(workspace) = self.agent_workspace() else { return self.chat_done(request, ChatEvent::Failed(NO_PROJECT.into())) };
        let host = self.agents_host();
        let (tx, runner) = (self.tx.clone(), self.chat_env.runner.clone());
        let relay = std::env::current_exe().unwrap_or_default();
        let progress_tx = tx.clone();
        let started = std::thread::Builder::new().name("chat-run".into()).spawn(move || {
            let send = |event| { let _ = tx.send_blocking(Completion::Chat { request, event }); };
            let key = match host.map(|h| h.read_key(&agent)).transpose() {
                Ok(key) => key.flatten(),
                Err(why) => return send(ChatEvent::Failed(why)),
            };
            let mut toolbox = Toolbox::new(Task::Chat { last_attempt: false }, &workspace, &workspace, &workspace);
            toolbox.draw_with(|drawing| {
                let drawn = Drawn::take(drawing, &names, &workspace, &workspace)?;
                if !names.contains(&drawn.name) { names.push(drawn.name.clone()); }
                let told = drawn.told();
                let _ = tx.send_blocking(Completion::Chat { request, event: ChatEvent::Drew(Box::new(drawn)) });
                Ok(told)
            });
            let system = ask::chat_system(&agent);
            let asked = lenz_agent::run::Ask { system: &system, question: &question, limits: ask::limits(&agent) };
            let place = Place { root: workspace.root(), relay: &relay };
            let mut news = crate::agent::wait::News::default();
            let mut progress = |p: Progress| {
                if !news.is(&p) { return; }
                let _ = progress_tx.send_blocking(Completion::Chat { request, event: ChatEvent::Progress(p) });
            };
            let outcome = runner.run(&agent, key, &mut toolbox, asked, &given, place, &cancel, &mut progress);
            let kept = match (&outcome.ending, &outcome.partial) {
                (Ending::Limit | Ending::NoResult(_), Some(json)) => answer::submit(json, &toolbox.with_changes(), true).ok(),
                _ => None,
            };
            let changes = changes::of(toolbox.changes());
            send(ChatEvent::Finished { outcome: Box::new(outcome), limit: agent.max_question_tokens, kept, changes });
        });
        if started.is_err() { return self.chat_done(request, ChatEvent::Failed("Lenz could not start a worker thread".into())); }
        Effect { repaint: true, ..Effect::default() }
    }
}
