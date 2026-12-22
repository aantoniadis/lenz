//! The Change Set Picker: the sidebar of sources and the commit log with its branch graph, above the File
//! Navigator and panes. Hidden in Focus Mode.

use super::*;
use crate::history::{self, Branches};

/// Graph lane width.
const LANE_W: f32 = 12.0;

pub(super) use crate::repository_session::{
    ConflictsEntry, Pane, Picker, SourceAction, SourceRow, Sources,
};
impl Sources {
    pub(super) fn rows(&self, palette: &theme::Palette, walking: &Branches) -> Vec<SourceRow> {
        let p = palette;
        self.rows_with_palette(
            walking,
            crate::repository_session::SourcePalette {
                fg: p.fg,
                dim: p.dim,
                accent: p.accent,
                status: [
                    p.status[0],
                    p.status[1],
                    p.status[2],
                    p.status[3],
                    p.status[4],
                ],
            },
        )
    }
}

impl Viewer {
    /// The picker sidebar's width (0 in Focus Mode or when hidden).
    pub(super) fn picker_w(&self) -> f32 {
        match self.repo.as_ref().map(|r| &r.picker) {
            Some(p) if p.shown && p.sidebar => crate::pane_layout::clamp_size(self.panes.viewport[0],self.panes.picker,100.0,self.comparison_min_width()+if self.layout.files(){100.0}else{0.0}),
            _ => 0.0,
        }
    }

    /// The log's height, header included (0 in Focus Mode or when hidden).
    pub(super) fn log_h(&self) -> f32 {
        match self.repo.as_ref().map(|r| &r.picker) {
            Some(p) if p.shown && p.log_shown => crate::pane_layout::clamp_size((self.panes.viewport[1]-toolbar_h()).max(0.0),self.panes.log,hdr_h()+list_h(),hdr_h()+4.0*line_h()),
            _ => 0.0,
        }
    }

    pub(super) fn picker_shown(&self) -> bool {
        self.repo.as_ref().map(|r| &r.picker).is_some_and(|p| p.shown)
    }

    /// Show or hide the picker (leave or enter Focus Mode); the log loads the first time it shows.
    pub(super) fn set_picker_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.nav_focused = false;
        self.panel_focused = false;
        let Some(r) = self.repo.as_mut() else { return };
        if r.picker.shown != shown {
            // the session reads the sidebar inventory the first time, and the log streams once it arrives
            r.execute(crate::repository_session::RepositoryCommand::TogglePicker);
        } else {
            r.picker.focus = if shown { Pane::Log } else { Pane::Diff };
        }
        self.poll_repository(cx);
        cx.notify();
    }


    /// Poll the shared session every 30 ms while it has background work (inventory, pull requests, log
    /// batches, a picked comparison). A paused log restarts the loop from render when the view nears its end.
    pub(super) fn poll_repository(&mut self, cx: &mut Context<Self>) {
        if self.repo.is_none() || std::mem::replace(&mut self.repo_polling, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(30)).await;
                if !this.update(cx, |v: &mut Viewer, cx| v.poll_repository_once(cx)).unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Run a repository command on the session and present what it produced at once.
    pub(crate) fn repository_command(&mut self, command: crate::repository_session::RepositoryCommand, cx: &mut Context<Self>) {
        let Some(r) = self.repo.as_mut() else { return };
        r.execute(command);
        if r.message_collapsed() { self.message_focused=false; self.message_press=None; self.message_sel=None; }
        self.present_repository(cx);
        self.poll_repository(cx);
        cx.notify();
    }

    fn poll_repository_once(&mut self, cx: &mut Context<Self>) -> bool {
        let log_rows = self.log_rows();
        let Some(r) = self.repo.as_mut() else {
            self.repo_polling = false;
            return false;
        };
        let changed = r.poll_rows(log_rows);
        let more = r.busy();
        self.repo_polling = more;
        if changed && self.conflicts.is_some() {
            // the open Conflict List's own progress, over the inventory's reading from disk
            self.update_entry();
        }
        self.present_repository(cx);
        // a tab the session opened (a PR's Conversation) shows in Focus
        if self.pr_details_shown() && !self.layout.focused(self.repo.as_ref()) { self.layout_command(crate::layout::LayoutCommand::ToggleFocus, cx); }
        cx.notify();
        more
    }

    /// The session's results: a loaded comparison, a notice, effects.
    pub(super) fn present_repository(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.repo.as_mut() else { return };
        let (ready, notice, effects) = (r.take_change_set(), r.notice.take(), r.take_effects());
        let refreshed = ready.is_some() && r.take_refresh_placement();
        match ready {
            // a refresh keeps the file on screen, its place and the edits made to it
            Some((set, spec)) if refreshed => self.accept_repository_refresh(Arc::unwrap_or_clone(set), spec, cx),
            Some((set, spec)) if self.edits_may_close(cx) => self.stage_change_set(set, spec, cx),
            _ => {}
        }
        if let Some(notice) = notice {
            self.toast(notice, cx);
        }
        for effect in effects {
            self.repository_effect(effect, cx);
        }
    }

    /// Replace the comparison once its first file is read (at most `SWAP_WAIT` later), so the panes never go blank
    /// between two comparisons; a newer change set supersedes one still being read.
    pub(super) fn stage_change_set(&mut self, set: Arc<ChangeSet>, spec: Spec, cx: &mut Context<Self>) {
        use crate::repository_session::SWAP_WAIT;
        if set.comparisons.is_empty() {
            self.incoming = None;
            self.spec = spec;
            return self.show_change_set(set, cx);
        }
        let token = Arc::new(());
        let named = |p: &str| PathBuf::from(self.name.clone().unwrap_or_else(|| p.to_string()));
        let (lp, rp) = (named(&set.comparisons[0].old_path), named(&set.comparisons[0].path));
        let current = Arc::downgrade(&self.comparison.work_id);
        let (read, wait) = (Arc::downgrade(&token), Arc::downgrade(&token));
        let reading = set.clone();
        self.incoming = Some((token, set, spec));
        cx.spawn(async move |this, cx| {
            let doc = cx.background_executor().spawn(async move {
                crate::work::document(current, move || Doc::load(&reading, 0, &lp, &rp, false).ok())
            }).await.flatten();
            this.update(cx, |v: &mut Viewer, cx| v.swap_in(&read, doc.map(Arc::new), cx)).ok();
        }).detach();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SWAP_WAIT).await;
            this.update(cx, |v: &mut Viewer, cx| v.swap_in(&wait, None, cx)).ok();
        }).detach();
    }

    /// Show the staged change set if `token` is still the latest, with its first file when it was read in time.
    fn swap_in(&mut self, token: &std::sync::Weak<()>, first: Option<Arc<Doc>>, cx: &mut Context<Self>) {
        let current = self.incoming.as_ref().is_some_and(|(t, _, _)| token.upgrade().is_some_and(|live| Arc::ptr_eq(t, &live)));
        if !current { return; }
        let Some((_, set, spec)) = self.incoming.take() else { return };
        self.spec = spec;
        self.show_change_set_with(set, first, cx);
    }

    fn repository_effect(&mut self, effect: crate::repository_session::RepositoryEffect, cx: &mut Context<Self>) {
        use crate::repository_session::RepositoryEffect as E;
        match effect {
            E::Copy(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                self.toast(format!("Copied: {text}"), cx);
            }
            E::OpenUrl(url) => self.browse(&url, cx),
            E::OpenWorktree(path) => self.new_window(&path, cx),
            E::OpenRevisions { root, revs } => self.spawn_lenz(&revs, &root, cx),
            // the next unviewed file of a pull request, at its first change
            E::OpenFile(index) => self.open(index, Place::FirstChange, cx),
            E::Conflicts => self.show_conflicts(cx),
        }
    }

    pub(super) fn browse(&mut self, url: &str, cx: &mut Context<Self>) {
        if let Err(e) = open::browse(url) {
            self.toast(e, cx);
        }
    }

    /// `lenz args` in `cwd`, as a window of its own.
    pub(super) fn spawn_lenz(&mut self, args: &[String], cwd: &std::path::Path, cx: &mut Context<Self>) {
        #[cfg(all(test,feature="gui-test"))]
        { self.spawned_comparisons.push((args.to_vec(), cwd.into())); let _ = cx; }
        #[cfg(not(all(test,feature="gui-test")))]
        if let Err(e) = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).args(args).current_dir(cwd).spawn()) {
            self.toast(format!("Cannot start lenz: {e}"), cx);
        }
    }

    pub(super) fn new_window(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        if let Err(e) = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("log").current_dir(path).spawn()) {
            self.toast(format!("Cannot start lenz: {e}"), cx);
        }
    }

    /// Keys while the log filter is being typed; false when not typing or the key isn't the filter's.
    pub(super) fn filter_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        use crate::repository_session::RepositoryCommand as C;
        if self.nav_focused || self.search.as_ref().is_some_and(|s|s.editing) { return false; }
        let Some(r) = self.repo.as_mut().filter(|r| r.picker.shown && r.picker.focus == Pane::Log && r.picker.filter_editing) else { return false;
        };
        r.picker.cancel_refresh();
        let command = match ev.keystroke.key.as_str() {
            "escape" if r.picker.filter.is_empty() => {
                r.picker.filter_editing = false;
                None
            }
            "escape" => Some(C::Filter(String::new())),
            "backspace" => {
                let mut filter = r.picker.filter.clone();
                filter.pop();
                Some(C::Filter(filter))
            }
            "enter" => {
                r.picker.filter_editing = false;
                Some(C::ApplyFilter)
            }
            "up" | "down" | "pageup" | "pagedown" => return false,
            _ => match Self::typed(ev) {
                Some(t) => Some(C::Filter(format!("{}{t}", r.picker.filter))),
                None => return false,
            },
        };
        match command {
            Some(command) => self.repository_command(command, cx),
            None => cx.notify(),
        }
        true
    }

    /// Esc in the log: leave file history or branch compare, or clear the filter; false when there's nothing to leave.
    pub(super) fn log_escape(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.repo.as_ref().map(|r| &r.picker).filter(|p| p.shown) else { return false;
        };
        if p.file_paths.is_none() && p.filter.is_empty() && p.compare.is_none() {
            return false;
        }
        self.repository_command(crate::repository_session::RepositoryCommand::ClearFilter, cx);
        true
    }

    /// File history: the log narrowed to `path`'s commits (following renames), each showing only that file.
    pub(super) fn show_file_history(&mut self, path: String, cx: &mut Context<Self>) {
        self.repository_command(crate::repository_session::RepositoryCommand::FileHistory(path), cx);
    }


    /// The branch menu (Ctrl/Cmd+B, or the header): which branches the log walks.
    pub(super) fn branch_menu(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some(p) = self.repo.as_ref().map(|r| &r.picker) else { return;
        };
        let mut items = vec![
            (crate::repository_session::command_label(&crate::repository_session::RepositoryCommand::RefreshRepository).into(),MenuAction::RepositoryRefresh),
            ("All branches".to_string(), MenuAction::Walk(Branches::All)),
            ("Current branch".to_string(), MenuAction::Walk(Branches::Current),
            ),
        ];
        items.extend(p.sources.branches.iter().take(20).map(|b| {
            (b.name.clone(), MenuAction::Walk(Branches::One(format!("refs/heads/{}", b.name))),
            )
        }));
        self.show_menu(Menu {
            x,
            y: toolbar_h() + hdr_h(),
            items,
            hover: None,
        });
        cx.notify();
    }

    /// Right-click in the picker: the commit menu in the log, branch and worktree actions in the sidebar.
    pub(super) fn picker_menu(&mut self, x: f32, y: f32, cx: &mut Context<Self>) -> bool {
        if !self.picker_shown() {
            return false;
        }
        let (pw, lh) = (self.picker_w(), self.log_h());
        let file = self.set.comparisons.get(self.comparison.current).map(|c| c.repository_path().to_owned()).unwrap_or_default();
        let Some(p) = self.repo.as_mut().map(|r| &mut r.picker) else { return false;
        };
        let mut items = Vec::new();
        if x < pw {
            let row = ((y - toolbar_h() - hdr_h()) / list_h() + p.sources.scroll).floor();
            let rows = p.sources.rows(&self.palette, &p.branches);
            // the core lists each row's entries (branches, tags, worktrees, the open PR)
            if row >= 0.0 && (row as usize) < rows.len() && let Some(r) = self.repo.as_ref() {
                items.extend(r.source_menu(row as usize).into_iter().map(|(label, entry)| {
                    let why = match &entry { crate::repository_session::SourceEntry::Command(c) => r.disabled(c), _ => None };
                    (why.map_or_else(|| label.to_string(), |why| format!("{label} ({why})")), MenuAction::Source(entry))
                }));
            }
        } else if y >= toolbar_h() + hdr_h() && y < toolbar_h() + lh {
            let row = ((y - toolbar_h() - hdr_h()) / list_h() + p.scroll).floor();
            if row < 1.0 || row as u32 >= p.rows() {
                return true;
            }
            let row = row as u32;
            let Some(i) = p.log_row(row) else { return true };
            let id = p.log.id(i);
            let Some(r) = self.repo.as_ref() else { return true };
            for command in crate::repository_session::RepositorySession::log_context_commands(row, &file) {
                let label = crate::repository_session::command_label(&command);
                let label = r.row_disabled(row, &command).map_or_else(|| label.to_string(), |why| format!("{label} ({why})"));
                items.push((label, MenuAction::RepositoryRow { row, id: id.clone(), command }));
            }
            let p = &r.picker;
            items.push(("Compare with Branch…".to_string(), MenuAction::CompareWithBranch { row, id: id.clone() }));
            if let Some(url) = github_url(&p.root) {
                items.push(("Open on GitHub".to_string(), MenuAction::Browse(format!("{url}/commit/{id}"))));
            }
        } else {
            return false;
        }
        self.show_menu(Menu { x, y, items, hover: None,
        });
        cx.notify();
        true
    }

    /// Do a picker menu entry.
    pub(super) fn picker_menu_action(&mut self, action: &MenuAction, cx: &mut Context<Self>) {
        let Some(p) = self.repo.as_mut().map(|r| &mut r.picker) else { return;
        };
        let root = p.root.clone();
        match action {
            MenuAction::Walk(b) => self.repository_command(crate::repository_session::RepositoryCommand::Walk(b.clone()), cx),
            MenuAction::RepositoryRow { row, id, command } => {
                if p.log_row(*row).is_none_or(|i| p.log.id(i) != *id) {
                    self.toast("Commits changed — reopen the menu".into(), cx);
                    return;
                }
                let Some(r) = self.repo.as_mut() else { return };
                match r.row_disabled(*row, command) {
                    Some(why) => self.toast(why.into(), cx),
                    None => {
                        r.execute_on_row(*row, command.clone());
                        self.present_repository(cx);
                        self.poll_repository(cx);
                    }
                }
            }
            MenuAction::CompareWithBranch { row, id } => {
                let items = self.repo.as_ref().map_or_else(Vec::new, |r| r.branch_targets(*row))
                    .into_iter()
                    .map(|(label, command)| (label, MenuAction::RepositoryRow { row: *row, id: id.clone(), command }))
                    .collect();
                let (x, y) = self.menu.as_ref().map_or((300.0, 120.0), |m| (m.x, m.y));
                self.show_menu(Menu { x, y, items, hover: None });
            }
            MenuAction::Browse(url) => self.browse(url, cx),
            MenuAction::Spawn(args) => self.spawn_lenz(args, &root, cx),
            _ => {}
        }
        cx.notify();
    }


    /// Shared quiet refresh: local sources/history and active comparisons; no GitHub calls.
    pub(super) fn refresh_repository(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.repo.as_mut() else { return };
        r.showing(self.set.clone(), self.spec.clone());
        self.repository_command(crate::repository_session::RepositoryCommand::RefreshRepository, cx);
    }
    pub(super) fn accept_repository_refresh(&mut self,mut set:ChangeSet,spec:Spec,cx:&mut Context<Self>){
        let identity=crate::changeset::comparison_identity(&self.set,self.comparison.current)
            .map(|(group,old,path)|(group.to_string(),old.to_string(),path.to_string()));
        let anchor=self.comparison.view.anchor_line();
        self.file_actions.retain_files(&mut set);self.edits.retain_applied_files(&self.set,&mut set);self.edits.remap_files(&self.set,&set);self.comparison.remap_files(&self.set,&set);
        let index=identity.and_then(|identity|(0..set.comparisons.len()).find(|&index|
            crate::changeset::comparison_identity(&set,index)==Some((identity.0.as_str(),identity.1.as_str(),identity.2.as_str())))).unwrap_or(0);
        self.comparison.markdown_invalidate();self.markdown=super::markdown::Adapter::default();self.markdown_poll_task=None;
        self.spec=spec;self.set=Arc::new(set);self.loaded.clear();self.comparison.cache=DiffCache::default();
        self.blames.clear();self.nav=navigator::grouped_rows(&self.set.comparisons,&self.set.groups);
        self.sel=None;self.comparison.find=None;self.popup=None;self.search=None;self.switcher=None;self.menu=None;self.command_palette=None;self.diff_options=None;self.iview=ImageView::fresh();
        self.comparison.empty=self.set.comparisons.is_empty();
        if self.set.comparisons.is_empty(){self.nothing=Some("No changes in this selection".into());self.comparison.current=0;let rows=self.comparison.view.viewport_rows();let mode=self.comparison.view.mode();self.comparison.view=View::new(0,0,&[],rows);self.comparison.view.set_mode(mode);self.comparison.begin();}
        else{self.nothing=None;self.comparison.current=index;self.load(index,Place::Anchor(anchor),false,cx);self.ensure_blame(cx);self.reveal_in_nav();}
        // files kept for their edits are part of what the session refreshes next
        if let Some(r)=self.repo.as_mut(){r.showing(self.set.clone(),self.spec.clone());}
        cx.notify();
    }


    /// Do what a sidebar row says, through the shared session.
    pub(super) fn source_action(&mut self, action: SourceAction, cx: &mut Context<Self>) {
        self.repository_command(crate::repository_session::RepositoryCommand::Source(action), cx);
    }

    /// Sidebar keys while it has the keyboard: ↑/↓ move, Enter picks, typing filters, Esc clears the filter.
    pub(super) fn sidebar_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.repo.as_mut().map(|r| &mut r.picker).filter(|p| p.shown && p.focus == Pane::Sidebar) else { return false;
        };
        let last = p.sources.rows(&self.palette, &p.branches).len().saturating_sub(1);
        let ks = &ev.keystroke;
        let (selected, page) = (p.sources.selected, p.sources_visible_rows.max(1.0) as usize);
        let to = |target: usize| crate::repository_session::RepositoryCommand::SourceMove(target as i32 - selected as i32);
        let command = match ks.key.as_str() {
            "up" => to(selected.saturating_sub(1)),
            "down" => to((selected + 1).min(last)),
            "home" => to(0),
            "end" => to(last),
            "pageup" => to(selected.saturating_sub(page)),
            "pagedown" => to(selected.saturating_add(page).min(last)),
            "left" | "right" if !(ks.modifiers.alt && ks.modifiers.shift) => return true,
            "enter" | "space" => {
                self.repository_command(crate::repository_session::RepositoryCommand::SourceSelect(selected), cx);
                return true;
            }
            "backspace" => {
                let mut filter = p.sources.filter.clone();
                filter.pop();
                crate::repository_session::RepositoryCommand::SourceFilter(filter)
            }
            "escape" if !p.sources.filter.is_empty() => crate::repository_session::RepositoryCommand::SourceFilter(String::new()),
            "tab" | "escape" => return false,
            _ => match Self::typed(ev) {
                Some(t) if !ks.modifiers.alt => crate::repository_session::RepositoryCommand::SourceFilter(format!("{}{t}", p.sources.filter)),
                _ => return false,
            },
        };
        self.repository_command(command, cx);
        let Some(p) = self.repo.as_mut().map(|r| &mut r.picker) else { return true };
        let sel = p.sources.selected as f32;
        let visible = (p.sources_visible_rows - 1.0).max(1.0);
        if sel < p.sources.scroll {
            p.sources.scroll = sel;
        } else if sel >= p.sources.scroll + visible {
            p.sources.scroll = sel - visible + 1.0;
        }
        cx.notify();
        true
    }

    /// Load the Change Set for the log's selection in the background and show it.
    pub(super) fn pick_change_set(&mut self, cx: &mut Context<Self>) {
        self.repository_command(crate::repository_session::RepositoryCommand::Select, cx);
    }

    /// Log keys while the log has the keyboard; false when `key` isn't one.
    pub(super) fn log_key(&mut self, key: &str, shift: bool, cmd: bool, cx: &mut Context<Self>,
    ) -> bool {
        let log_rows=self.log_rows();
        let Some(p) = self.repo.as_mut().map(|r| &mut r.picker).filter(|p| p.shown && p.focus == Pane::Log) else { return false;
        };
        if matches!(key, "left" | "right") { return true; }
        let last = p.rows().saturating_sub(1);
        let page = (log_rows as u32).saturating_sub(1).max(1);
        let target = |from: u32| match key {
            "up" => Some(from.saturating_sub(1)),
            "down" => Some((from + 1).min(last)),
            "pageup" => Some(from.saturating_sub(page)),
            "pagedown" => Some((from + page).min(last)),
            "home" => Some(0),
            "end" => Some(last),
            _ => None,
        };
        match key {
            "/" if cmd && !shift => {
                p.filter_editing = true;
                return true;
            }
            "g" if cmd && p.graph_notice => {
                self.repository_command(crate::repository_session::RepositoryCommand::WriteGraph, cx);
                return true;
            }
            "b" if cmd => {
                self.branch_menu(self.picker_w() + self.sidebar_w(), cx);
                return true;
            }
            "t" if cmd && p.compare.is_some() => {
                self.repository_command(crate::repository_session::RepositoryCommand::ToggleCompareMode, cx);
                return true;
            }
            _ => {}
        }
        if cmd && key == "m" && p.merge_parents() > 1 {
            let next = p.merge_parent + 1;
            self.repository_command(crate::repository_session::RepositoryCommand::Parent(next), cx);
            return true;
        }
        let two = cmd && matches!(key, "up" | "down");
        let from = if shift || two {
            p.second.unwrap_or(p.anchor)
        } else {
            p.anchor
        };
        let Some(to) = target(from) else { return false };
        self.repository_command(crate::repository_session::RepositoryCommand::Move { delta: to as i32 - from as i32, extend: shift, two }, cx);
        // keep the moved end in view
        if let Some(p) = self.repo.as_mut().map(|r| &mut r.picker) {
            let row = p.second.unwrap_or(p.anchor) as f32;
            if row < p.scroll {
                p.scroll = row;
            } else if row >= p.scroll + log_rows - 1.0 {
                p.scroll = row - log_rows + 2.0;
            }
        }
        true
    }

    /// A click in the picker (sidebar or log); true when it was there.
    pub(super) fn picker_click(&mut self, x: f32, y: f32, ev: &MouseDownEvent, cx: &mut Context<Self>,
    ) -> bool {
        if !self.picker_shown() {
            return false;
        }
        let (pw, lh) = (self.picker_w(), self.log_h());
        let Some(p) = self.repo.as_mut().map(|r| &mut r.picker) else { return false;
        };
        if x < pw {
            let row = ((y - toolbar_h() - hdr_h()) / list_h() + p.sources.scroll).floor();
            let listed = p.sources.rows(&self.palette, &p.branches).len();
            let command = if row >= 0.0 && (row as usize) < listed { crate::repository_session::RepositoryCommand::SourceSelect(row as usize) } else { crate::repository_session::RepositoryCommand::Focus(Pane::Sidebar) };
            self.repository_command(command, cx);
            return true;
        }
        let Some(r) = self.repo.as_mut() else { return false };
        if y < toolbar_h() || y >= toolbar_h() + lh {
            r.execute(crate::repository_session::RepositoryCommand::Focus(Pane::Diff));
            return false;
        }
        r.execute(crate::repository_session::RepositoryCommand::Focus(Pane::Log));
        let p = &r.picker;
        if y < toolbar_h() + hdr_h() { return true; }
        let row = ((y - toolbar_h() - hdr_h()) / list_h() + p.scroll).floor();
        if row < 0.0 || row as u32 >= p.rows() {
            return true;
        }
        let row = row as u32;
        if ev.click_count >= 2 {
            // the first click already showed this row's changes
            self.layout_command(crate::layout::LayoutCommand::ToggleFocus, cx);
            return true;
        }
        let two = ev.modifiers.control || ev.modifiers.platform;
        self.repository_command(crate::repository_session::RepositoryCommand::SelectRow { row, extend: ev.modifiers.shift, two }, cx);
        true
    }

    /// Wheel over the picker scrolls the log; true when it was there.
    pub(super) fn picker_wheel(&mut self, x: f32, y: f32, rows: f32, cx: &mut Context<Self>,
    ) -> bool {
        let log_rows=self.log_rows();
        // the last row may scroll up to the pane's bottom edge, under its header
        if self.picker_shown() && x < self.picker_w() {
            if let Some(r) = self.repo.as_mut() {
                let visible = r.picker.sources_visible_rows - 1.0;
                r.execute(crate::repository_session::RepositoryCommand::Scroll { pane: Pane::Sidebar, rows, visible });
                cx.notify();
            }
            return true;
        }
        if !self.picker_shown() || y >= toolbar_h() + self.log_h() {
            return false;
        }
        let Some(r) = self.repo.as_mut() else { return false;
        };
        r.execute(crate::repository_session::RepositoryCommand::Scroll { pane: Pane::Log, rows, visible: log_rows - 1.0 });
        cx.notify();
        true
    }

    /// The log to paint: while a restarted log (another branch, a refresh) has no rows yet, the last frame stays up
    /// for a moment, so the history never blinks empty between a click and the first new rows. Clicks on held rows
    /// reach nothing: the new log has no commit rows yet.
    pub(super) fn shown_log_frame(&mut self) -> Option<LogFrame> {
        let restarting = self.repo.as_ref().is_some_and(crate::repository_session::RepositorySession::holding_log);
        if restarting && let Some(held) = &self.held_log { return Some(held.clone()); }
        let frame = self.log_frame();
        self.held_log = frame.clone();
        frame
    }

    /// The History header: what the log lists, and how much of it.
    pub(super) fn log_title(&self, p: &Picker) -> (String, String) {
        let commits = |n: u32| format!("{n} commit{}", if n == 1 { "" } else { "s" });
        if p.pane_search.active() {
            let mut status = p.pane_search.status();
            if p.pane_search.searching(p.rows() as usize) || p.loading {
                status = status.replace("No matches", "0 matches so far") + " · searching…";
            }
            return ("History".into(), status);
        }
        let (name, mut about) = if p.filter_editing || !p.filter.is_empty() {
            let shown = p.matches.as_ref().map_or(p.log.len() as usize, Vec::len);
            ("History".into(), format!("{shown} of {} match “{}”  ·  Esc clears", commits(p.log.len()), p.filter))
        } else if let Some(pr) = self.pr_status().filter(|_| p.compare.is_none() && p.file_paths.is_none()) {
            ("Pull request".into(), pr)
        } else if let Some(c) = &p.compare {
            let how = if c.since { "Ctrl/Cmd+T compares the tips" } else { "Ctrl/Cmd+T counts from the split" };
            (c.title(), format!("{}  ·  {how}  ·  Esc leaves", commits(p.rows() - 1)))
        } else if let Some(path) = p.history_path_label() {
            (format!("History of {path}"), commits(p.rows() - 1) + if p.file_paths.is_some() { "  ·  Esc leaves" } else { "" })
        } else {
            ("History".into(), match (&p.error, p.loading) {
                (Some(e), _) => e.clone(),
                (None, true) => format!("{}, loading…", commits(p.log.len())),
                (None, false) => p.more_label().map_or_else(|| commits(p.log.len()), |more| more.to_string()),
            })
        };
        if p.graph_notice { about += "  ·  slow without a commit-graph file: Ctrl/Cmd+G writes one"; }
        (name, about)
    }

    /// What the log looks like now, for painting.
    pub(super) fn log_frame(&self) -> Option<LogFrame> {
        let log_rows=self.log_rows();
        let p=self.repo.as_ref().map(|r| &r.picker).filter(|p|p.shown&&p.log_shown)?;
        let first = p.scroll.floor() as u32;
        let end = first.saturating_add(log_rows.ceil() as u32).min(p.rows());
        let mut rows = Vec::new();
        for r in first..end {
            let selected = p.pane_search.current().map_or_else(||p.selected(r),|candidate|candidate==r as usize);
            let Some(i) = p.log_row(r) else {
                rows.push(LogRow { col: None, lane_free: false, labels: Vec::new(), subject: "Uncommitted changes".into(), author: String::new(), sha: String::new(), date: String::new(), selected,
                });
                continue;
            };
            let labels = p.refs.as_ref().map_or(Vec::new(), |refs| {
                refs.at(&p.log.id(i))
                    .iter()
                    .map(|rf| {
                        let color = match rf.kind {
                            history::RefKind::Head => 0xE0C46C,
                            history::RefKind::Branch => 0x6A9FD8,
                            history::RefKind::Remote => 0x9876AA,
                            history::RefKind::Tag => 0x6A8759,
                        };
                        (rf.name.clone(), color)
                    })
                    .collect()
            });
            let mut subject=p.log.subject(i).to_string();
            let query=p.pane_search.query();
            if !query.is_empty() {
                let id=p.log.id(i);
                let email=p.log.author(i).1;
                // Expose otherwise hidden metadata when it is what matched.
                if crate::pane_search::contains(email,query) {subject=format!("{email} · {subject}");}
                if crate::pane_search::contains(&id,query) {subject=format!("{id} · {subject}");}
            }
            rows.push(LogRow {
                col: p.matches.is_none().then(|| p.log.column(i)),
                lane_free: p.matches.is_some(),
                labels,
                subject,
                author: p.log.author(i).0.to_string(),
                sha: p.log.id(i).chars().take(8).collect(),
                date: p.log.stamp(i),
                selected,
            });
        }
        // graph edges for the log rows in view, shifted by the Uncommitted row (no graph while filtered)
        let edges = if p.matches.is_some() {
            Vec::new()
        } else {
            p.log.edges(first.saturating_sub(1)..end.saturating_sub(1)).into_iter().map(|e| (e, 1.0)).collect()
        };
        Some(LogFrame { filter_input:p.filter_editing.then(||self.projected_field(u64::MAX,&p.filter,self.field_inputs.cursor(u64::MAX,0).unwrap_or_default(),(self.panes.viewport[0]/ui_char_w(self.char_w).max(1.0)) as usize)),height:self.log_h(), rows, edges, scroll: p.scroll, char_w: self.char_w, query:p.pane_search.query().to_owned(),
        })
    }
}

#[derive(Clone)]
pub(super) struct LogRow {
    col: Option<u32>,
    /// A filtered row: no graph, subject from the left.
    lane_free: bool,
    labels: Vec<(String, u32)>,
    pub(super) subject: String,
    author: String,
    /// The commit's id, shortened.
    sha: String,
    /// Date and time in the committer's zone.
    date: String,
    selected: bool,
}

#[derive(Clone)]
pub(super) struct LogFrame {
    filter_input:Option<crate::field_edit::Snapshot>,
    query: String,
    height: f32,
    pub(super) rows: Vec<LogRow>,
    /// Edges, and the offset (in rows) from a log row to its display position.
    edges: Vec<(history::Edge, f32)>,
    scroll: f32,
    char_w: f32,
}

/// Author, short id and date columns' x, each dropped as the log narrows (date last).
fn log_metadata_columns(width:f32)->(Option<f32>,Option<f32>,Option<f32>) {
    ((width>=800.0).then_some(width-400.0),(width>=640.0).then_some(width-220.0),(width>=540.0).then_some(width-140.0))
}

#[test]
fn narrow_log_reserves_room_for_the_subject() {
    assert_eq!(log_metadata_columns(400.0),(None,None,None));
    assert_eq!(log_metadata_columns(600.0),(None,None,Some(460.0)));
    assert_eq!(log_metadata_columns(700.0),(None,Some(480.0),Some(560.0)));
    assert_eq!(log_metadata_columns(900.0),(Some(500.0),Some(680.0),Some(760.0)));
}

/// Paint the log at `(x0, y0)`, `w` wide: header, graph, ref labels, subject, author, date.
#[allow(clippy::too_many_arguments)] // Palette plus adapter layout inputs.
pub(super) fn paint_log(palette: &theme::Palette, window: &mut Window, cx: &mut App, font: &Font, ui: &Ui, x0: f32, y0: f32, w: f32, frame: &LogFrame,
) {
    let (k, row_h) = (ui_scale(1.0), list_h());
    let m = lenz_gpui::Metrics { font: &ui.font, font_size: ui_size(), line_h: row_h, num_w: 0.0 };
    let h = frame.height;
    let p = palette;
    fill(window, x0, y0, w, h, p.bg);
    header_strip(window, p, x0, y0, w);
    // the header's text and buttons are elements over this, but for the filter while it is typed
    if let Some(field)=&frame.filter_input {
        let y = y0 + (hdr_h() - ui_line_h()) / 2.0;
        let cell = ui_char_w(frame.char_w);
        ui.text(window, cx, x0 + 12.0 * k, y, ui_line_h(), "Filter", ui_size(), false, p.ink(p.header_bg).secondary);
        lenz_gpui::field::paint(lenz_gpui::field::View{text:&field.text,cursor:field.cursor,bounds:Bounds{origin:point(px(x0+8.0+8.0*cell),px(y)),size:size(px((w-16.0-8.0*cell).max(0.0)),px(ui_line_h()))},char_w:cell,active:true},window,cx,ui_metrics(font),palette);
    }
    let body = Bounds { origin: point(px(x0), px(y0 + hdr_h())), size: size(px(w), px((h - hdr_h()).max(0.0))) };
    let top = y0 + hdr_h();
    let first = frame.scroll.floor();
    let row_y = |display: f32| top + (display - frame.scroll) * row_h;
    let lanes = frame.rows.iter().filter_map(|r| r.col).max().unwrap_or(0).max(frame.edges.iter().map(|(e, _)| e.lane).max().unwrap_or(0));
    let graph_w = ((lanes + 1) as f32 * LANE_W + 12.0).min(w / 3.0);
    window.with_content_mask(Some(ContentMask { bounds: body }), |window| {
        for (k, row) in frame.rows.iter().enumerate() {
            let y = row_y(first + k as f32);
            if row.selected {
                fill(window, x0, y, w, row_h, p.selected_bg);
            }
        }
        // graph
        let lx = |lane: u32| x0 + 10.0 + lane as f32 * LANE_W;
        let mid = |log_row: u32, off: f32| row_y(log_row as f32 + off) + row_h / 2.0;
        window.with_content_mask(Some(ContentMask { bounds: Bounds { origin: point(px(x0), px(top)), size: size(px(graph_w), px((h - hdr_h()).max(0.0))),
                },
            }), |window| {
            for (e, off) in &frame.edges {
                let color = Hsla::from(rgb([0x6A9FD8, 0x629755, 0xCC7832, 0x9876AA, 0xE0C46C, 0x20999D, 0xD25252,
                    ][e.lane as usize % 7]));
                let (cx0, cy) = (lx(e.child_col), mid(e.child, *off));
                let mut path = PathBuilder::stroke(px(1.5));
                if e.stub {
                    // long edges: a short arrow at each end
                    path.move_to(point(px(cx0), px(cy)));
                    path.line_to(point(px(lx(e.lane)), px(cy + row_h * 0.8)));
                    if let Some(pr) = e.parent {
                        let py = mid(pr, *off);
                        path.move_to(point(px(lx(e.lane)), px(py - row_h * 0.8)));
                        path.line_to(point(px(lx(e.parent_col)), px(py)));
                    }
                } else {
                    path.move_to(point(px(cx0), px(cy)));
                    match e.parent {
                        Some(pr) if pr == e.child + 1 => {
                                path.line_to(point(px(lx(e.parent_col)), px(mid(pr, *off))))
                            }
                            Some(pr) => {
                            let py = mid(pr, *off);
                            path.line_to(point(px(lx(e.lane)), px(cy + row_h)));
                            path.line_to(point(px(lx(e.lane)), px(py - row_h)));
                            path.line_to(point(px(lx(e.parent_col)), px(py)));
                        }
                        None => {
                            path.line_to(point(px(lx(e.lane)), px(cy + row_h)));
                            path.line_to(point(px(lx(e.lane)), px(top + h)));
                        }
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
            for (k, row) in frame.rows.iter().enumerate() {
                if let Some(col) = row.col {
                    let (cx0, cy) = (lx(col), row_y(first + k as f32) + row_h / 2.0);
                    window.paint_quad(quad(
                        Bounds { origin: point(px(cx0 - 4.5), px(cy - 4.5)), size: size(px(9.0), px(9.0)),
                            },
                        px(4.5),
                        Hsla::from(rgb(p.fg)),
                        px(1.5),
                        Hsla::from(rgb(p.bg)),
                        Default::default(),
                    ));
                }
            }
        },
        );
        // labels, subject, author, date
        for (n, row) in frame.rows.iter().enumerate() {
            let y = row_y(first + n as f32);
            let mut tx = x0 + graph_w;
            if row.col.is_none() {
                tx = x0 + 10.0;
            }
            if row.lane_free {
                tx = x0 + 10.0;
            }
            let (author_x,sha_x,date_x)=log_metadata_columns(w/k);
            let [author_x,sha_x,date_x]=[author_x,sha_x,date_x].map(|x|x.map(|x|x*k));
            let subject_end=x0+author_x.or(sha_x).or(date_x).unwrap_or(w);
            let ground = if row.selected { p.selected_bg } else { p.bg };
            let ink = p.ink(ground);
            for (name, color) in &row.labels {
                let lw = ui.width(name, 12.0 * k, false) + 14.0 * k;
                if tx+lw+6.0*k>subject_end-120.0 {break;}
                lenz_gpui::ui::round(window, tx, y + 3.0 * k, lw, row_h - 6.0 * k, 4.0, p.header_bg);
                ui.text(window, cx, tx + 7.0 * k, y, row_h, name, 12.0 * k, false, p.readable_on(*color, p.header_bg));
                tx += lw + 6.0 * k;
            }
            // the message leads; who, what and when step back
            window.with_content_mask(Some(clip(body, tx, (subject_end - tx - 8.0).max(0.0))), |window| {
                let found:Vec<_>=crate::pane_search::ranges(&row.subject,&frame.query).into_iter().map(|r|(r,p.found_bg)).collect();
                lenz_gpui::colored_text(window,cx,m,ink.strong,tx,y,&row.subject,&[],&found);
                },
            );
            if let Some(author_x)=author_x.map(|x|x0+x) {window.with_content_mask(Some(clip(body, author_x, 162.0 * k)), |window| {
                let found:Vec<_>=crate::pane_search::ranges(&row.author,&frame.query).into_iter().map(|r|(r,p.found_bg)).collect();
                lenz_gpui::colored_text(window,cx,m,ink.secondary,author_x,y,&row.author,&[],&found);
            });}
            if let Some(sha_x)=sha_x {lenz_gpui::text(window, cx, lenz_gpui::Metrics { font, font_size: 12.0 * k, ..m }, x0+sha_x, y, &row.sha, ink.secondary);}
            if let Some(date_x)=date_x {ui.text(window, cx, x0+date_x, y, row_h, &row.date, 12.0 * k, false, ink.secondary);}
        }
    });
    fill(window, x0, y0 + h - 1.0, w, 1.0, p.border);
}

use crate::repository_session::github_url;

/// The Branches panel as painted: its rows, scroll, selection and whether it has the keyboard.
pub(super) struct SidebarFrame {
    rows: Vec<SourceRow>,
    scroll: f32,
    selected: usize,
    focused: bool,
}

impl Viewer {
    pub(super) fn sidebar_frame(&mut self, h: f32) -> Option<SidebarFrame> {
        let p = self.repo.as_mut().map(|r| &mut r.picker).filter(|p| p.shown && p.sidebar)?;
        p.sources_visible_rows = ((h - hdr_h()) / list_h()).max(1.0);
        Some(SidebarFrame {
            rows: p.sources.rows(&self.palette, &p.branches),
            scroll: p.sources.scroll,
            selected: p.sources.selected,
            focused: p.focus == Pane::Sidebar,
        })
    }
}

/// A Branches row for this window: its icon, label and the count at its end. The shared text carries the terminal's
/// one-cell marks, which are left out here.
fn source_look(row: &SourceRow) -> (Option<char>, String, String) {
    let text = row.text.trim_start_matches(['▾', '▸', '●', '⎇', '◆', '⧉', '±', '⚠', ' ']).trim_end_matches([' ', '⧉']);
    let counted = |text: &str| text.rsplit_once("  ").map_or((text.to_string(), String::new()), |(a, b)| (a.trim_end().to_string(), b.to_string()));
    let marked = row.text.starts_with('●');
    match &row.action {
        Some(SourceAction::Toggle(title)) => (Some(if row.text.starts_with('▾') { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }), title.to_string(), counted(text).1),
        Some(SourceAction::Local) => { let (label, n) = counted(text); (Some(icons::DIFF), label, n) }
        Some(SourceAction::Branch(..)) if marked => (Some(icons::CHECK), text.to_string(), String::new()),
        Some(SourceAction::AllBranches | SourceAction::Branch(..)) => (Some(icons::GIT_BRANCH), text.to_string(), String::new()),
        Some(SourceAction::Tag(_)) => (Some(icons::TAG), text.to_string(), String::new()),
        Some(SourceAction::Worktree(_)) => (Some(if marked { icons::CHECK } else { icons::FOLDER }), text.to_string(), String::new()),
        Some(SourceAction::Pr(_)) => (Some(icons::GIT_PULL_REQUEST), text.to_string(), String::new()),
        Some(SourceAction::Conflicts) if row.text.starts_with('⚠') => (Some(icons::WARNING), text.to_string(), String::new()),
        _ => (None, text.to_string(), String::new()),
    }
}

/// The Branches panel under its header, which is an element of its own: sections and sources.
#[allow(clippy::too_many_arguments)] // Palette plus adapter layout inputs.
pub(super) fn paint_picker_sidebar(palette: &theme::Palette, window: &mut Window, cx: &mut App, ui: &Ui, x0: f32, y0: f32, h: f32, picker_w: f32, f: &SidebarFrame,
) {
    let p = palette;
    let k = ui_scale(1.0);
    fill(window, x0, y0, picker_w, h, p.sidebar_bg);
    header_strip(window, p, x0, y0, picker_w);
    let list = Bounds { origin: point(px(x0), px(y0 + hdr_h())), size: size(px((picker_w - 1.0).max(0.0)), px((h - hdr_h()).max(0.0))) };
    window.with_content_mask(Some(ContentMask { bounds: list }), |window| {
        let first = f.scroll.floor() as usize;
        for (i, row) in f.rows.iter().enumerate().skip(first).take(((h - hdr_h()) / list_h()) as usize + 2) {
            let y = y0 + hdr_h() + (i as f32 - f.scroll) * list_h();
            let selected = row.current || (f.focused && i == f.selected);
            let ground = if selected { p.selected_bg } else { p.sidebar_bg };
            if selected { fill(window, x0, y, picker_w, list_h(), ground); }
            let ink = p.ink(ground);
            let (icon, label, count) = source_look(row);
            let heading = matches!(row.action, Some(SourceAction::Toggle(_)));
            let mut x = x0 + 12.0 * k;
            if let Some(icon) = icon {
                let c = match icon { icons::CHECK => p.readable_on(p.status[0], ground), icons::WARNING => p.readable_on(row.color, ground), _ => ink.secondary };
                ui.icon(window, cx, if heading { x - 2.0 * k } else { x }, y, list_h(), icon, 14.0 * k, c);
            }
            x += 20.0 * k;
            let mut right = x0 + picker_w - 12.0 * k;
            if !count.is_empty() {
                right -= ui.width(&count, 12.0 * k, false);
                ui.text(window, cx, right, y, list_h(), &count, 12.0 * k, false, ink.secondary);
                right -= 8.0 * k;
            }
            let c = if heading || row.action.is_none() || matches!(row.action, Some(SourceAction::ShowAllBranches | SourceAction::MoreRemotes | SourceAction::MorePrs)) { ink.secondary } else { ink.normal };
            ui.text(window, cx, x, y, list_h(), &ui.fit(&label, ui_size(), icon == Some(icons::CHECK), right - x), ui_size(), icon == Some(icons::CHECK), c);
        }
    });
    fill(window, x0 + picker_w - 1.0, y0, 1.0, h, p.border);
}

#[cfg(all(test,feature="gui-test"))]
mod refresh_gui_tests {
    use super::*;
    use gpui::{AppContext, Entity, TestAppContext};
    use super::super::merge_view::gui_tests::event;
    fn git(root:&std::path::Path,args:&[&str])->String{
        let output=std::process::Command::new("git").env("GIT_CONFIG_GLOBAL","/dev/null").env("GIT_CONFIG_NOSYSTEM","1")
            .args(["-c","user.name=Refresh Author","-c","user.email=refresh@example.invalid","-c","commit.gpgsign=false"])
            .args(args).current_dir(root).output().unwrap();
        assert!(output.status.success(),"git {args:?}: {}",String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().into()
    }
    fn fixture(cx:&mut TestAppContext)->(tempfile::TempDir,Entity<Viewer>){
        cx.skip_drawing();
        let dir=tempfile::Builder::new().prefix(".lenz-gui-refresh-").tempdir_in(std::env::current_dir().unwrap()).unwrap();
        let root=dir.path();git(root,&["init","-q","-b","main"]);
        for name in ["a.txt","m.txt","z.txt"]{std::fs::write(root.join(name),"base\nkeep\nkeep\nkeep\nkeep\n").unwrap();}
        git(root,&["add","."]);git(root,&["commit","-qm","Refresh base"]);
        std::fs::write(root.join("history"),"history\n").unwrap();git(root,&["add","history"]);git(root,&["commit","-qm","Refresh second"]);
        for name in ["m.txt","z.txt"]{std::fs::write(root.join(name),"changed\nkeep\nkeep\nkeep\nkeep\n").unwrap();}
        let spec=crate::repository_session::local_spec();let set=Arc::new(crate::repo::local_changes(root,false).unwrap());
        let doc=Arc::new(Doc::load(&set,0,&root.join("m.txt"),&root.join("m.txt"),false).unwrap());
        let view=doc.view(&doc.line_diff(&Options::default()),3.0);
        let mut picker=Picker::new(root.into(),true);picker.sources=Sources::read_repository(root);picker.refs=history::refs(root).ok();
        picker.start_stream();let started=Instant::now();while picker.loading{picker.poll_stream(8.0);assert!(started.elapsed().as_secs()<10);std::thread::sleep(std::time::Duration::from_millis(2));}
        let viewer=cx.new(|cx|{let mut v=Viewer::new(set,spec,false,None,doc,view,false,Options::default(),gpui::font("monospace"),Instant::now(),false,cx);v.repo = Some(crate::repository_session::RepositorySession::with_picker(picker));v});
        (dir,viewer)
    }
    #[gpui::test]
    fn gui_log_filter_field_owns_motions_clipboard_and_refilters(cx:&mut TestAppContext){
        let (_dir,viewer)=fixture(cx);
        let window=cx.update(|cx|cx.open_window(Default::default(),|_,_|viewer.clone())).unwrap();
        viewer.update(cx,|v,_|{let p=&mut v.repo.as_mut().unwrap().picker;p.focus=Pane::Log;p.filter_editing=true;p.set_filter("Refresh".into());});
        for (name,ctrl,shift) in [("home",false,false),("end",false,true),("c",true,false)]{
            window.update(cx,|v,w,cx|v.on_key(&event(name,ctrl,shift,false),w,cx)).unwrap();
        }
        assert_eq!(cx.update(|cx|cx.read_from_clipboard().and_then(|c|c.text())).as_deref(),Some("Refresh"));
        window.update(cx,|v,w,cx|v.on_key(&event("x",true,false,false),w,cx)).unwrap();
        assert!(viewer.read_with(cx,|v,_|v.repo.as_ref().unwrap().picker.filter.is_empty()));
        window.update(cx,|v,w,cx|v.on_key(&event("v",true,false,false),w,cx)).unwrap();
        viewer.read_with(cx,|v,_|{assert_eq!(v.repo.as_ref().unwrap().picker.filter,"Refresh");let frame=v.log_frame().unwrap();assert!(frame.filter_input.is_some());assert!(!v.edits.has_dirty());});
    }
    #[gpui::test]
    fn gui_narrow_overview_reserves_reading_space_without_losing_preferences(cx:&mut TestAppContext){
        let (_dir,viewer)=fixture(cx);
        viewer.update(cx,|v,_|{
            let preferred=(v.panes.picker,v.panes.navigator);
            for viewport in [[1536.,1000.],[640.,480.],[400.,240.],[1536.,1000.]]{
                v.panes.viewport=viewport;
                let reading=viewport[0]-v.diff_x();
                assert!(reading>=if viewport[0]>=600. {400.} else {viewport[0]*0.6},"{viewport:?}: {reading}");
                assert_eq!((v.panes.picker,v.panes.navigator),preferred);
                assert!(v.picker_w()>0.&&v.sidebar_w()>0.);
            }
        });
    }
    fn pump(cx:&mut TestAppContext,viewer:&Entity<Viewer>,done:impl Fn(&Viewer)->bool){
        let started=Instant::now();loop{cx.executor().run_until_parked();cx.executor().advance_clock(std::time::Duration::from_millis(35));
            if viewer.read_with(cx,|v,_|done(v)){break;}
            assert!(started.elapsed().as_secs()<15,"GUI refresh did not settle");std::thread::sleep(std::time::Duration::from_millis(2));}
    }
    fn focus_diff(v:&mut Viewer,w:&mut Window,cx:&mut Context<Viewer>) {
        for _ in 0..8 {
            if !v.nav_focused && !v.panel_focused && v.repo.as_ref().map(|r| &r.picker).is_none_or(|p|!p.shown || p.focus==Pane::Diff) {return;}
            v.on_key(&event("tab",false,false,false),w,cx);
        }
        panic!("comparison pane did not receive keyboard focus");
    }
    #[test]
    fn gui_log_rows_show_short_id_and_commit_date_with_time(){
        let mut cx=TestAppContext::single();let (_dir,viewer)=fixture(&mut cx);
        viewer.read_with(&cx,|v,_|{
            let frame=v.log_frame().expect("log shown");let p=&v.repo.as_ref().unwrap().picker;
            let row=frame.rows.iter().find(|r|!r.sha.is_empty()).expect("a commit row");
            assert_eq!(row.sha.len(),8);assert!((0..p.log.len()).any(|i|p.log.id(i).starts_with(&row.sha)));
            let (date,time)=row.date.split_once(' ').expect("date and time");
            assert_eq!(date.len(),10);assert_eq!(time.len(),5);assert_eq!(&time[2..3],":");
        });
    }

    #[test]
    fn gui_show_opens_the_requested_commit_and_message_and_can_return_to_overview(){
        let mut cx=TestAppContext::single();let(dir,viewer)=fixture(&mut cx);let root=dir.path();
        let request=crate::cli::parse(&["show".into(),"HEAD".into()],root).unwrap();
        let spec=request.spec.clone();let set=Arc::new(ChangeSet::load(&spec,root).unwrap());
        let bytes=std::fs::read(root.join("a.txt")).unwrap();
        viewer.update(&mut cx,|v,cx|{
            let session=crate::repository_session::RepositorySession::open_loaded(root.into(),false,None,None,set.clone(),spec.clone());
            v.spec=spec;v.show_change_set(set,cx);v.with_session(session,cx);v.start_in_focus();
        });
        pump(&mut cx,&viewer,|v|v.repo.as_ref().is_some_and(|r|!r.busy())&&v.doc().is_some());
        viewer.read_with(&cx,|v,_|{
            assert!(v.layout.focused(v.repo.as_ref()));
            assert!(!v.message_lines().is_empty());
            assert_eq!(v.spec,request.spec);
        });
        viewer.update(&mut cx,|v,cx|v.layout_command(crate::layout::LayoutCommand::LeaveFocus,cx));
        viewer.read_with(&cx,|v,_|assert_eq!(v.repo.as_ref().unwrap().panels(),(true,true)));
        assert_eq!(std::fs::read(root.join("a.txt")).unwrap(),bytes);
    }

    #[test]
    fn gui_directory_log_startup_shows_the_shared_scope_and_only_its_changes(){
        let mut cx=TestAppContext::single();let(dir,viewer)=fixture(&mut cx);let root=dir.path();
        std::fs::create_dir(root.join("dir space")).unwrap();std::fs::write(root.join("dir space/a.txt"),"inside\n").unwrap();
        git(root,&["add","."]);git(root,&["commit","-qm","Inside directory"]);
        std::fs::write(root.join("outside"),"outside\n").unwrap();git(root,&["add","outside"]);git(root,&["commit","-qm","Outside directory"]);
        let request=crate::cli::parse(&["log".into(),"--".into(),":(literal)dir space".into()],root).unwrap();
        let(set,spec,_)=crate::repository_session::initial_log_comparison(root,&request.spec).unwrap();
        viewer.update(&mut cx,|v,cx|{
            let set=Arc::new(set);
            let session=crate::repository_session::RepositorySession::open_loaded_with_paths(root.into(),true,Some(crate::repository_session::initial_log_branches(&request.spec)),None,crate::repository_session::log_paths(&request.spec),set.clone(),spec.clone());
            v.spec=spec;v.show_change_set(set,cx);v.with_session(session,cx);
        });
        pump(&mut cx,&viewer,|v|v.repo.as_ref().is_some_and(|r|!r.busy())&&v.doc().is_some());
        viewer.read_with(&cx,|v,_|{
            let p=&v.repo.as_ref().unwrap().picker;assert_eq!(p.log.len(),1);assert_eq!(p.log.subject(0),"Inside directory");
            assert!(v.log_title(&v.repo.as_ref().unwrap().picker)==("History of dir space".into(),"1 commit".into()));
            assert_eq!(v.set.comparisons.len(),1);assert_eq!(v.set.comparisons[0].path,"dir space/a.txt");
        });
    }

    #[test]
    fn gui_repository_refresh_real_menu_updates_history_tags_and_local_files_preserving_controls(){
        let mut cx=TestAppContext::single();let (dir,viewer)=fixture(&mut cx);let root=dir.path();
        viewer.update(&mut cx,|v,cx|{v.open(1,Place::Anchor(2.0),cx);let p=v.repo.as_mut().map(|r| &mut r.picker).unwrap();p.set_filter("author:Refresh".into());p.sources.filter="main".into();p.sources.collapsed.insert("Branches");p.sources.show_all_branches=true;});
        pump(&mut cx,&viewer,|v|v.doc().is_some()&&v.comparison.current==1);
        let anchor=viewer.read_with(&cx,|v,_|v.comparison.view.anchor_line());
        std::fs::write(root.join("new-commit"),"commit\n").unwrap();git(root,&["add","new-commit"]);git(root,&["commit","-qm","Refresh third"]);git(root,&["tag","after-refresh"]);
        std::fs::write(root.join("a.txt"),"new tracked change\n").unwrap();std::fs::write(root.join("new-local"),"untracked\n").unwrap();
        let window=cx.update(|cx|cx.open_window(Default::default(),|_,_|viewer.clone())).unwrap();
        window.update(&mut cx,|v,w,cx|v.on_key(&event("b",true,false,false),w,cx)).unwrap();
        viewer.read_with(&cx,|v,_|assert!(matches!(v.menu.as_ref().unwrap().items[0].1,MenuAction::RepositoryRefresh)));
        viewer.update(&mut cx,|v,_|v.repo.as_mut().map(|r| &mut r.picker).unwrap().focus=Pane::Sidebar);
        window.update(&mut cx,|v,w,cx|{v.on_key(&event("home",false,false,false),w,cx);v.on_key(&event("enter",false,false,false),w,cx);}).unwrap();
        pump(&mut cx,&viewer,|v|v.repo.as_ref().map(|r| &r.picker).is_some_and(|p|!p.refreshing()&&!p.loading)&&v.doc().is_some()&&v.set.comparisons.len()==4);
        viewer.read_with(&cx,|v,_|{
            let p=v.repo.as_ref().map(|r| &r.picker).unwrap();assert_eq!(v.set.comparisons[v.comparison.current].path,"z.txt");assert_eq!(v.comparison.current,2);
            assert!((v.comparison.view.anchor_line()-anchor).abs()<0.01);assert_eq!(p.filter,"author:Refresh");assert_eq!(p.sources.filter,"main");
            assert!(p.sources.collapsed.contains("Branches")&&p.sources.show_all_branches);assert_eq!(p.focus,Pane::Sidebar);
            assert_eq!(p.sources.local,4);assert!(p.sources.tags.iter().any(|tag|tag.name=="after-refresh"));
            assert!((0..p.log.len()).any(|row|p.log.subject(row)=="Refresh third"));assert!(v.set.comparisons.iter().any(|c|c.path=="new-local"));
            // the session's report, as in the terminal
            assert_eq!(v.toast.as_ref().map(|t|t.0.as_str()),Some("Repository refreshed"));
        });
    }
    #[test]
    fn gui_show_in_graph_rejects_a_held_follow_result_and_keeps_full_log(){
        let mut cx=TestAppContext::single();let (_dir,viewer)=fixture(&mut cx);
        let (request,result,selected)=viewer.update(&mut cx,|v,_|{
            let p=v.repo.as_mut().map(|r| &mut r.picker).unwrap();
            let previous=p.begin_file_history("z.txt".into());let result=previous.read_followed();
            assert!(matches!(p.accept_file_history(&previous,result),crate::repository_session::HistoryAcceptance::Followed{pick:true}));
            assert!(p.matches.is_some());
            let request=p.begin_file_history("a.txt".into());let result=request.read_followed();
            let selected=p.log.id(p.log_row(p.anchor).unwrap());(request,result,(p.anchor,selected))
        });
        let (row,selected)=selected;
        viewer.update(&mut cx,|v,cx|v.picker_menu_action(&MenuAction::RepositoryRow{row,id:selected.clone(),command:crate::repository_session::RepositoryCommand::ShowInGraph},cx));
        viewer.update(&mut cx,|v,_|{
            let p=v.repo.as_mut().map(|r| &mut r.picker).unwrap();
            assert!(matches!(p.accept_file_history(&request,result),crate::repository_session::HistoryAcceptance::Stale));
            assert!(p.file_paths.is_none()&&p.matches.is_none());assert_eq!(p.log.id(p.log_row(p.anchor).unwrap()),selected);
        });
    }
    #[test]
    fn gui_follow_requests_use_latest_path_and_filter_generation(){
        let mut cx=TestAppContext::single();let (_dir,viewer)=fixture(&mut cx);
        viewer.update(&mut cx,|v,cx|{v.show_file_history("a.txt".into(),cx);v.show_file_history("z.txt".into(),cx);});
        pump(&mut cx,&viewer,|v|v.repo.as_ref().map(|r| &r.picker).is_some_and(|p|p.file_paths.as_ref().is_some_and(|(path,_)|path=="z.txt"))
            &&v.doc().is_some()&&v.set.comparisons.len()==1&&v.set.comparisons[0].path=="z.txt");
        viewer.read_with(&cx,|v,_|{
            let p=v.repo.as_ref().map(|r| &r.picker).unwrap();assert_eq!(p.file_paths.as_ref().unwrap().0,"z.txt");
            let Spec::Git{paths,..}=&v.spec else{panic!("followed comparison is Git");};assert_eq!(paths,&["z.txt"]);
        });
        let window=cx.update(|cx|cx.open_window(Default::default(),|_,_|viewer.clone())).unwrap();
        viewer.update(&mut cx,|v,cx|{
            v.show_file_history("a.txt".into(),cx);
            let p=v.repo.as_mut().map(|r| &mut r.picker).unwrap();p.set_filter("Refresh base".into());p.filter_editing=true;
        });
        window.update(&mut cx,|v,w,cx|v.on_key(&event("enter",false,false,false),w,cx)).unwrap();
        pump(&mut cx,&viewer,|v|v.repo.as_ref().map(|r| &r.picker).is_some_and(|p|p.grep_ids.is_some()));
        viewer.read_with(&cx,|v,_|{let p=v.repo.as_ref().map(|r| &r.picker).unwrap();assert_eq!(p.file_paths.as_ref().unwrap().0,"z.txt");assert_eq!(p.filter,"Refresh base");});
    }
    #[test]
    fn gui_empty_repository_refresh_renders_and_command_menu_can_refresh_new_changes(){
        let mut cx=TestAppContext::single();let (dir,viewer)=fixture(&mut cx);
        let window=cx.update(|cx|cx.open_window(Default::default(),|_,_|viewer.clone())).unwrap();
        for name in ["m.txt","z.txt"]{std::fs::write(dir.path().join(name),"base\nkeep\nkeep\nkeep\nkeep\n").unwrap();}
        viewer.update(&mut cx,|v,cx|v.refresh_repository(cx));
        pump(&mut cx,&viewer,|v|v.repo.as_ref().map(|r| &r.picker).is_some_and(|p|!p.refreshing()&&!p.loading)&&v.set.comparisons.is_empty());
        window.update(&mut cx,|v,w,cx|{let _=v.render(w,cx);focus_diff(v,w,cx);v.on_key(&event(":",false,false,false),w,cx);}).unwrap();
        let index=viewer.read_with(&cx,|v,_|v.command_palette.as_ref().expect("palette opens").rows().position(|r|r.entry.action==crate::catalog::Action::Repository(crate::catalog::RepoAction::Refresh)).expect("empty repository keeps Refresh available"));
        std::fs::write(dir.path().join("m.txt"),"new after empty\n").unwrap();
        window.update(&mut cx,|v,w,cx|{v.on_key(&event("home",false,false,false),w,cx);for _ in 0..index{v.on_key(&event("down",false,false,false),w,cx);}v.on_key(&event("enter",false,false,false),w,cx);}).unwrap();
        pump(&mut cx,&viewer,|v|v.repo.as_ref().map(|r| &r.picker).is_some_and(|p|!p.refreshing()&&!p.loading)&&v.doc().is_some()&&v.set.comparisons.len()==1);
        viewer.read_with(&cx,|v,_|{assert!(v.nothing.is_none());assert_eq!(v.set.comparisons[0].path,"m.txt");assert_eq!(v.doc().unwrap().text(Side::Right),"new after empty\n");});
    }
    #[test]
    fn gui_repository_reload_refreshes_sources_and_retains_applied_file_for_safe_undo(){
        let mut cx=TestAppContext::single();let (dir,viewer)=fixture(&mut cx);
        viewer.update(&mut cx,|v,cx|v.open(1,Place::FirstChange,cx));pump(&mut cx,&viewer,|v|v.doc().is_some()&&v.comparison.current==1);
        let window=cx.update(|cx|cx.open_window(Default::default(),|_,_|viewer.clone())).unwrap();
        window.update(&mut cx,|v,w,cx|{focus_diff(v,w,cx);v.on_key(&event("right",false,true,true),w,cx);}).unwrap();
        pump(&mut cx,&viewer,|v|v.doc().is_some()&&!v.edits.applied(v.comparison.current).is_empty());
        window.update(&mut cx,|v,w,cx|v.on_key(&event("s",true,false,false),w,cx)).unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("z.txt")).unwrap(),"base\nkeep\nkeep\nkeep\nkeep\n");
        std::fs::write(dir.path().join("a.txt"),"new tracked change\n").unwrap();
        viewer.update(&mut cx,|v,cx|v.reload(cx));
        pump(&mut cx,&viewer,|v|v.repo.as_ref().map(|r| &r.picker).is_some_and(|p|!p.refreshing()&&!p.loading)&&v.doc().is_some()&&v.set.comparisons.iter().any(|c|c.path=="a.txt"));
        viewer.read_with(&cx,|v,_|{assert_eq!(v.set.comparisons[v.comparison.current].path,"z.txt");assert_eq!(v.edits.applied(v.comparison.current).len(),1);});
        window.update(&mut cx,|v,w,cx|v.on_key(&event("z",true,false,false),w,cx)).unwrap();
        pump(&mut cx,&viewer,|v|v.doc().is_some());
        window.update(&mut cx,|v,w,cx|v.on_key(&event("s",true,false,false),w,cx)).unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("z.txt")).unwrap(),"changed\nkeep\nkeep\nkeep\nkeep\n");
        assert_eq!(std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),"new tracked change\n");
    }
}
