//! Session-local close fences. The coordinator never owns source text.
use super::*;
use crate::{
    close::{Choice, Intent, Permit, Prompt, SessionId},
    text::BufferId,
};

#[derive(PartialEq, Eq)]
struct Owner {
    tab: TabId,
    buffer: Option<BufferId>,
    pane: u8,
    path: PathBuf,
}
struct Fence {
    buffer: BufferId,
    source: SemanticSource,
    consent: Option<Choice>,
    save_request: Option<u64>,
    rechecked: Option<crate::save::Revalidated>,
}
pub(super) struct Pending {
    ticket: u64,
    batch: Option<u64>,
    intent: Intent,
    owners: Vec<Owner>,
    removed: Vec<TabId>,
    focused: u8,
    split: Option<Split>,
    project: u64,
    buffers: Vec<Fence>,
    next: Option<super::transition_work::Transition>,
    repository: Option<Option<crate::branches::Repo>>,
}
fn current_recheck(entry: &CurrentSource) -> Option<&crate::save::Revalidated> {
    if !matches!(entry.save.status, crate::save::Status::Checked(_)) {
        return None;
    }
    entry.save.revalidated.as_ref().filter(|proof| {
        entry
            .snapshot
            .as_ref()
            .is_some_and(|source| proof.source.matches(source))
    })
}
impl Session {
    pub fn id(&self) -> SessionId {
        self.id
    }
    pub(crate) fn has_close_intent(&self) -> bool {
        self.closing.is_some()
    }
    pub(crate) fn prepare_close_batch(&mut self, batch: u64) {
        self.command(Command::PrepareClose {
            batch,
            intent: Intent::Session,
        });
    }
    pub(crate) fn cancel_close_batch(&mut self, ticket: u64) {
        self.command(Command::CancelClose { ticket });
    }
    pub(crate) fn prepare_terminal_close_batch(&mut self, permit: Permit) {
        self.command(Command::PrepareTerminalClose(permit));
    }
    pub(crate) fn commit_close_batch(&mut self, permit: Permit) {
        self.command(Command::CommitClose(permit));
    }
    pub fn last_close(&self) -> Option<&crate::close::Committed> {
        self.last_close.as_ref()
    }
    pub fn closed(&self) -> bool {
        self.closed
    }
    pub(crate) fn close_ticket(&self) -> u64 {
        self.closing.as_ref().map_or(0, |p| p.ticket)
    }
    fn close_owners(&self) -> Vec<Owner> {
        self.state
            .tabs
            .iter()
            .map(|t| Owner {
                tab: t.id,
                buffer: t.buffer,
                pane: t.pane,
                path: t.source.clone(),
            })
            .collect()
    }
    pub fn close_prompt(&self) -> Option<Prompt> {
        let pending = self.closing.as_ref()?;
        for fence in &pending.buffers {
            let entry = self.state.sources.buffers.get(&fence.buffer)?;
            let dirty = entry.draft.as_ref().is_some_and(crate::draft::Draft::dirty);
            let waiting = entry.save.status.busy() || fence.save_request.is_some();
            if fence.consent == Some(Choice::Discard) {
                continue;
            }
            if !dirty && !waiting && !entry.save.status.blocked() {
                continue;
            }
            let source = entry.snapshot.as_ref()?;
            return Some(Prompt {
                ticket: pending.ticket,
                buffer: fence.buffer,
                path: if entry.untitled { self.state.tabs.iter().find(|t| t.buffer == Some(fence.buffer)).map_or_else(|| source.source().to_owned(), |t| t.display.clone()) } else { source.source().to_owned() },
                waiting,
                // Save would be refused by the disk check; the external change dialog is where to overwrite it.
                save_disabled: if self.state.tabs.iter().any(|t| t.buffer == Some(fence.buffer) && t.stale_on_disk) {
                    Some("The file changed on disk; Resolve External Change… compares it or saves your draft over it")
                } else { self.save_buffer_disabled(fence.buffer) },
                discard_label: if pending.intent.closes_views() && entry.save.status.blocked() {
                    "Discard Draft and Close"
                } else if matches!(pending.intent, crate::close::Intent::Reload(_)) { "Discard and Reload" } else { "Discard" },
                discard_disabled: if waiting {
                    Some("Wait for the submitted operation before another close decision")
                } else if !pending.intent.closes_views()
                    && (matches!(entry.save.status, crate::save::Status::Uncertain(_))
                        || matches!(entry.save.status, crate::save::Status::Checked(_))
                            && current_recheck(entry).is_none())
                {
                    Some("Recheck the current file before discarding this draft")
                } else {
                    None
                },
            });
        }
        None
    }
    pub(crate) fn prepare_close(&mut self, intent: Intent, batch: Option<u64>) -> Effect {
        self.prepare_close_with(intent, batch, None)
    }
    pub(super) fn prepare_close_with(
        &mut self,
        intent: Intent,
        batch: Option<u64>,
        next: Option<super::transition_work::Transition>,
    ) -> Effect {
        if self.csv_pending() {
            self.state.messages.push(super::csv_work::PENDING_FIELD.into());
            return Effect { repaint: true, ..Effect::default() };
        }
        if self.closed || self.closing.is_some() {
            return Effect {
                repaint: true,
                copy: None, ..Effect::default() };
        }
        if intent == Intent::Session { self.file_clipboard.cancel(); self.cancel_explorer_copy(); }
        // A new explicit decision supersedes any earlier asynchronous replacement consent.
        self.external_pending = None;
        self.replacing = None;
        self.replacements.clear();
        self.checkout_sources.clear();
        let bulk_removed = if let Intent::Tabs { anchor, scope } = intent { Some(self.bulk_targets(anchor, scope)) } else { None };
        let keeps_comparison_anchor = matches!(intent, Intent::Tabs { anchor, scope } if scope != crate::close::Scope::All && self.state.tabs.iter().any(|t| t.id == anchor && t.comparison_side.is_some()));
        if !keeps_comparison_anchor && bulk_removed.as_ref().is_some_and(|ids| self.state.tabs.iter().any(|t| ids.contains(&t.id) && t.comparison_side.is_none())) {
            self.close_saved_comparison();
        }
        // Temporary comparison owners must not authorize dropping the ordinary draft's last view.
        if let Intent::Tab(id) = intent
            && self
                .state
                .comparison
                .as_ref()
                .is_some_and(|c| c.saved_tab() != id && c.current_tab() != id)
        {
            self.close_saved_comparison();
        }
        let removed: Vec<_> = match intent {
            Intent::Tab(id)
                if self
                    .state
                    .comparison
                    .as_ref()
                    .is_some_and(|c| c.saved_tab() == id || c.current_tab() == id) =>
            {
                self.state
                    .comparison
                    .as_ref()
                    .map(|c| vec![c.saved_tab(), c.current_tab()])
                    .unwrap_or_default()
            }
            Intent::Unsplit if self.state.comparison.is_some() => self
                .state
                .comparison
                .as_ref()
                .map(|c| vec![c.saved_tab(), c.current_tab()])
                .unwrap_or_default(),
            Intent::Tabs { .. } => bulk_removed.unwrap_or_default(),
            Intent::Tab(id) => self
                .state
                .tabs
                .iter()
                .filter(|t| t.id == id)
                .map(|t| t.id)
                .collect(),
            Intent::Session | Intent::Workspace => self.state.tabs.iter().map(|t| t.id).collect(),
            Intent::Reload(id) => {
                let buffer = self
                    .state
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .and_then(|t| t.buffer);
                self.state
                    .tabs
                    .iter()
                    .filter(|t| t.id == id || buffer.is_some() && t.buffer == buffer)
                    .map(|t| t.id)
                    .collect()
            }
            Intent::Unsplit => self
                .state
                .tabs
                .iter()
                .filter(|t| {
                    t.pane != self.state.focused
                        && self
                            .state
                            .tabs
                            .iter()
                            .any(|u| u.pane == self.state.focused && u.source == t.source)
                })
                .map(|t| t.id)
                .collect(),
        };
        let mut buffers = Vec::new();
        for tab in self.state.tabs.iter().filter(|t| removed.contains(&t.id)) {
            let Some(buffer) = tab.buffer else { continue };
            if buffers.iter().any(|f: &Fence| f.buffer == buffer)
                || self
                    .state
                    .tabs
                    .iter()
                    .any(|t| t.buffer == Some(buffer) && !removed.contains(&t.id))
            {
                continue;
            }
            if let Some(source) = self
                .state
                .sources
                .buffers
                .get(&buffer)
                .and_then(|e| e.snapshot.as_ref())
            {
                buffers.push(Fence {
                    buffer,
                    source: SemanticSource::new(source),
                    rechecked: self
                        .state
                        .sources
                        .buffers
                        .get(&buffer)
                        .and_then(current_recheck)
                        .cloned(),
                    consent: None,
                    save_request: self
                        .state
                        .sources
                        .buffers
                        .get(&buffer)
                        .filter(|e| e.save.status.busy())
                        .and_then(|e| e.save.captured.as_ref().filter(|c| !c.compacting))
                        .map(|c| c.request),
                });
            }
        }
        self.close_seq += 1;
        self.closing = Some(Pending {
            ticket: self.close_seq,
            batch,
            intent,
            owners: self.close_owners(),
            removed,
            focused: self.state.focused,
            split: self.state.settings.split,
            project: self.project_generation.load(Ordering::Acquire),
            buffers,
            repository: next
                .as_ref()
                .filter(|next| matches!(next, super::transition_work::Transition::Checkout(..)))
                .map(|_| self.state.repo.clone()),
            next,
        });
        if intent == Intent::Session { self.terminal_prepare_close(self.close_seq); }
        self.advance_close();
        Effect {
            repaint: true,
            copy: None, ..Effect::default() }
    }
    pub(crate) fn cancel_close(&mut self) {
        self.terminal_cancel_close();
        self.closing = None;
    }
    pub(crate) fn close_valid(&self, ticket: u64) -> bool {
        self.closing.as_ref().is_some_and(|p| {
            p.ticket == ticket
                && p.repository
                    .as_ref()
                    .is_none_or(|repo| repo == &self.state.repo)
                && p.owners == self.close_owners()
                && p.project == self.project_generation.load(Ordering::Acquire)
                && (!matches!(p.intent, Intent::Unsplit)
                    || p.focused == self.state.focused && p.split == self.state.settings.split)
                && p.buffers.iter().all(|f| {
                    self.state
                        .sources
                        .buffers
                        .get(&f.buffer)
                        .is_some_and(|entry| {
                            entry.snapshot.as_ref().is_some_and(|s| f.source.matches(s))
                                && f.rechecked
                                    .as_ref()
                                    .is_none_or(|proof| current_recheck(entry) == Some(proof))
                        })
                })
        })
    }
    pub(crate) fn close_ready(&self, ticket: u64) -> bool {
        self.close_consented(ticket)
            && self.closing.as_ref().is_none_or(|p| p.intent != Intent::Session || self.terminal_close_ready(ticket))
    }
    pub(crate) fn close_consented(&self, ticket: u64) -> bool {
        self.close_valid(ticket)
            && self.closing.as_ref().is_none_or(|p| p.intent != Intent::Session || self.clipboard_close_ready() && self.explorer_copy.is_none())
            && self.closing.as_ref().is_none_or(|p| p.intent != Intent::Session || self.terminal_consent_ready(ticket))
            && self.close_prompt().is_none()
            && !self
                .state
                .sources
                .buffers
                .values()
                .any(|e| e.save.status.busy() || e.save.captured.is_some())
    }
    pub(crate) fn account_close_writes(&mut self) {
        self.account_saves();
        self.advance_close();
    }
    pub(super) fn advance_close(&mut self) -> bool {
        let Some(pending) = self.closing.as_ref() else {
            return false;
        };
        let ticket = pending.ticket;
        if !self.close_valid(ticket) {
            self.cancel_close();
            return true;
        }
        for fence in &pending.buffers {
            if let Some(request) = fence.save_request {
                let Some(entry) = self.state.sources.buffers.get(&fence.buffer) else {
                    self.cancel_close();
                    return true;
                };
                if entry
                    .save
                    .written
                    .as_ref()
                    .is_some_and(|(r, source)| *r == request && source == &fence.source)
                {
                    continue;
                }
                if entry.save.status.busy() {
                    return false;
                }
                self.cancel_close();
                self.state.messages.push(
                    "Operation cancelled: the requested Save was not confirmed. The draft is retained."
                        .into(),
                );
                return true;
            }
        }
        if let Some(pending) = self.closing.as_mut() {
            for fence in &mut pending.buffers {
                if fence.save_request.is_some_and(|request| {
                    self.state
                        .sources
                        .buffers
                        .get(&fence.buffer)
                        .and_then(|e| e.save.written.as_ref())
                        .is_some_and(|(r, _)| *r == request)
                }) {
                    fence.save_request = None;
                    fence.consent = Some(Choice::Save);
                }
            }
        }
        // A coordinated close starts shutdown only after every window has consented.
        if self.closing.as_ref().is_some_and(|p| p.intent == Intent::Session && p.batch.is_none())
            && self.close_consented(ticket)
        { self.terminal_begin_close_stop(ticket); }
        if self.closing.as_ref().is_some_and(|p| p.batch.is_none()) && self.close_ready(ticket) {
            self.commit_close(Permit {
                session: self.id,
                ticket,
            });
            return true;
        }
        false
    }
    pub(super) fn choose_close(&mut self, ticket: u64, buffer: BufferId, choice: Choice) -> Effect {
        if self.close_ticket() != ticket {
            return Effect::default();
        }
        if !self.close_valid(ticket) {
            self.cancel_close();
            return Effect {
                repaint: true,
                copy: None, ..Effect::default() };
        }
        let Some(prompt) = self
            .close_prompt()
            .filter(|p| p.ticket == ticket && p.buffer == buffer)
        else {
            return Effect::default();
        };
        match choice {
            Choice::Cancel => self.cancel_close(),
            Choice::Discard if prompt.discard_disabled.is_none() => {
                if let Some(p) = self.closing.as_mut()
                    && let Some(f) = p.buffers.iter_mut().find(|f| f.buffer == buffer)
                {
                    f.consent = Some(choice);
                }
            }
            Choice::Save if prompt.save_disabled.is_none() => {
                self.save_buffer(buffer);
                let request = self
                    .state
                    .sources
                    .buffers
                    .get(&buffer)
                    .and_then(|e| e.save.captured.as_ref().filter(|c| !c.compacting))
                    .map(|c| c.request);
                if let Some(request) = request {
                    if let Some(p) = self.closing.as_mut()
                        && let Some(f) = p.buffers.iter_mut().find(|f| f.buffer == buffer)
                    {
                        f.save_request = Some(request);
                    }
                } else {
                    self.cancel_close();
                }
            }
            Choice::Save | Choice::Discard => {}
        }
        self.advance_close();
        Effect {
            repaint: true,
            copy: None, ..Effect::default() }
    }
    pub(super) fn commit_close(&mut self, permit: Permit) -> Effect {
        if permit.session != self.id || !self.close_ready(permit.ticket) {
            return Effect::default();
        }
        let Some(pending) = self.closing.take() else {
            return Effect::default();
        };
        if let Some(next) = pending.next {
            let sources = pending
                .buffers
                .into_iter()
                .map(|f| (f.buffer, f.source))
                .collect();
            return self.commit_transition(next, sources);
        }
        self.last_close = Some(crate::close::Committed {
            ticket: pending.ticket,
            intent: pending.intent,
            discarded: pending
                .buffers
                .iter()
                .filter(|f| f.consent == Some(Choice::Discard))
                .map(|f| f.buffer)
                .collect(),
        });
        match pending.intent {
            Intent::Reload(_) | Intent::Workspace => return Effect::default(),
            Intent::Tab(id) => {
                self.close_tab(id);
            }
            Intent::Tabs { .. } => {
                for id in pending.removed { self.close_tab(id); }
            }
            Intent::Unsplit => {
                self.unsplit();
            }
            Intent::Session => {
                self.terminal_release_all();
                self.closed = true;
            }
        }
        // Authorization is consumed before releasing orphan draft/history ownership.
        for fence in pending.buffers {
            // Explicit Discard: the draft is gone, and its recovery record must not bring it back, even when the
            // session closes with its tabs still listed.
            if fence.consent == Some(Choice::Discard) {
                self.forget_recovery(fence.buffer);
            }
            if !self
                .state
                .tabs
                .iter()
                .any(|t| t.buffer == Some(fence.buffer))
            {
                if fence.consent == Some(Choice::Discard) {
                    if let Some(entry) = self.state.sources.buffers.remove(&fence.buffer)
                        && let Some(source) = entry.snapshot
                    {
                        self.cache.take_any(source.source());
                    }
                    self.state
                        .sources
                        .aliases
                        .retain(|_, id| *id != fence.buffer);
                } else if let Some(entry) = self.state.sources.buffers.get_mut(&fence.buffer) {
                    // Clean cached snapshots still depend on their registry identity when reopened.
                    entry.draft = None;
                }
            }
        }
        self.release_current();
        Effect {
            repaint: true,
            copy: None, ..Effect::default() }
    }
}

impl CommandId {
    pub(crate) fn close_scope(self) -> Option<crate::close::Scope> {
        use crate::close::Scope;
        match self {
            Self::CloseAllTabs => Some(Scope::All), Self::CloseOtherTabs => Some(Scope::Others),
            Self::CloseTabsLeft => Some(Scope::Left), Self::CloseTabsRight => Some(Scope::Right),
            _ => None,
        }
    }
}
impl Session {
    pub(super) fn bulk_close_disabled(&self, id: CommandId) -> Option<&'static str> {
        let scope = id.close_scope()?;
        let Some(tab) = self.state.active() else { return Some("No tab is open") };
        self.bulk_targets(tab.id(), scope).is_empty().then_some("No tabs to close")
    }
    pub(super) fn bulk_targets(&self, anchor: TabId, scope: crate::close::Scope) -> Vec<TabId> {
        use crate::close::Scope;
        let Some(tab) = self.state.tabs.iter().find(|t| t.id == anchor) else { return Vec::new() };
        let tabs: Vec<_> = self.state.pane_tabs(tab.pane).map(|t| t.id).collect();
        let Some(at) = tabs.iter().position(|id| *id == anchor) else { return Vec::new() };
        let mut removed: Vec<_> = tabs.into_iter().enumerate().filter(|(i, _)| match scope {
            Scope::All => true, Scope::Others => *i != at, Scope::Left => *i < at, Scope::Right => *i > at,
        }).map(|(_, id)| id).collect();
        if let Some(c) = &self.state.comparison {
            let pair: Vec<_> = [Some(c.saved_tab()), Some(c.current_tab()), c.context_tab()].into_iter().flatten().collect();
            if scope != Scope::All && pair.contains(&anchor) {
                // Keeping a comparison requires both sides and at least one ordinary owner of its draft.
                removed.retain(|id| !pair.contains(id));
                let buffer = self.state.tabs.iter().find(|t| t.id == c.current_tab()).and_then(|t| t.buffer);
                let owners: Vec<_> = self.state.tabs.iter().filter(|t| t.comparison_side.is_none() && buffer.is_some() && t.buffer == buffer).map(|t| t.id).collect();
                if owners.iter().all(|id| removed.contains(id)) && let Some(owner) = owners.first() { removed.retain(|id| id != owner); }
            } else if pair.iter().any(|id| removed.contains(id)) {
                // A comparison is one view: closing any side closes its complete group.
                for id in pair { if !removed.contains(&id) { removed.push(id); } }
            }
        }
        removed
    }
    /// Adapters focus the clicked tab before showing this menu; modal input keeps that anchor fixed.
    pub fn tab_menu(&self) -> Vec<MenuEntry> { self.shown_entries(self.tab_menu_entries()) }
    fn tab_menu_entries(&self) -> Vec<MenuEntry> {
        // A Ruby tab (the one clicked: the click activates it) can run its tests, or a source file's test.
        let ruby = self.state.active().is_some_and(|t| self.offers_test_runs(t));
        let run = ruby.then_some(self.run_file_entries()).into_iter().flatten();
        run.chain([CommandId::Close, CommandId::CloseAllTabs, CommandId::CloseOtherTabs, CommandId::CloseTabsLeft, CommandId::CloseTabsRight]
            .into_iter().map(MenuEntry::Command)).collect()
    }
}
