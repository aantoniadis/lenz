//! The command palette over the shared catalog (`:` and F10): scope, availability, dispatch, drawing and input.
use unicode_width::UnicodeWidthStr;
use crate::app::{App, Prompt};
use crate::chrome::color;
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use lenz::catalog::{self, Action, Availability, HelpAction, PrAction, RepoAction, Scope, Surface};
use lenz::palette::{Outcome, Palette, PaletteCommand};
use lenz::repository_session::RepositoryCommand as R;
use ratatui::layout::Rect;
use std::borrow::Cow;

impl App {
    /// What the comparison shows now, for the catalog.
    pub(crate) fn scope(&self) -> Scope {
        let markdown = self.session.disabled(lenz::commands::Command::SetPresentation(lenz::markdown::PresentationMode::Rendered)) != Some("Not a Markdown comparison");
        Scope { surface: Surface::Comparison, sticky: self.visual.sticky, unified: self.session.view().unified(), repository: self.repository.is_some(), focused: self.layout.focused(self.repository.as_ref().map(|r| &r.core)), pr_tab: self.repository.as_ref().and_then(|r| r.core.pr.as_ref()).and_then(|p| p.details()).map(|d| d.tab), pr: self.repository.as_ref().is_some_and(|r| r.core.pr.is_some()),
                image: self.visual.image().is_some(), image_source: self.visual.rendering().is_some_and(|d| d.source), markdown, options: self.session.options(), scroll: self.session.view().mode(),
                presentation: self.session.markdown_mode(), context_hidden: self.session.context_hidden(), blame: self.blame[self.focus as usize],
                image_mode: self.visual.image_state().mode(), markdown_layout: self.session.markdown_layout(), find: self.find_open().then(|| self.session.find_options()) }
    }

    pub(crate) fn open_palette(&mut self) {
        self.toolbar.close();
        self.prompt = None;
        // a list search ends as with Esc: the palette's commands act on the accepted selection
        self.navigator.cancel_search();
        if let Some(repo) = &mut self.repository { repo.cancel_log_search(); }
        self.command_palette = Some(Palette::new(terminal_keys(catalog::entries(&self.scope())), &*self));
    }

    /// The branch list the core opened (Compare with Branch…, Change Base…), in the palette; else why not.
    pub(crate) fn show_branch_list(&mut self, opened: Option<Result<(), String>>) {
        match opened {
            Some(Ok(())) => {
                let entries = self.repository.as_ref().map_or_else(Vec::new, |r| r.core.branch_pick_entries());
                self.toolbar.close();
                self.prompt = None;
                self.command_palette = Some(Palette::new(entries, &*self));
            }
            Some(Err(why)) => self.session.set_notice(why),
            None => {}
        }
    }

    /// Run a catalog action; every variant is handled here and nowhere else. The palette closes first.
    pub(crate) fn run_action(&mut self, action: Action) {
        // an action on the diff or a file shows the diff first
        let on_diff = matches!(action, Action::Comparison(_) | Action::Edit(_) | Action::File(_) | Action::Image(_) | Action::Interaction(_)
            | Action::Repository(RepoAction::Back | RepoAction::Forward) | Action::Pr(PrAction::MarkViewedNext | PrAction::Threads | PrAction::OutdatedThreads))
            && !matches!(action, Action::Interaction(lenz::commands::Interaction::About | lenz::commands::Interaction::ChangeTheme | lenz::commands::Interaction::ReportLastError | lenz::commands::Interaction::ResetPaneSizes));
        if on_diff && self.pr_details_shown() { self.pr_command(lenz::pr_session::PrCommand::Close); }
        self.run_action_inner(action);
        self.sync_pr_tab();
    }
    fn run_action_inner(&mut self, action: Action) {
        self.command_palette = None;
        match action {
            Action::NewComparison => self.open_comparison = Some(crate::repo_picker::View::new(lenz::repo_picker::RepoPicker::new(self.session.cwd().into()).with_comparisons(true))),
            Action::Comparison(lenz::commands::Command::SetDiffLayout(lenz::commands::DiffLayout::Unified)) if let Some(why) = self.unified_disabled() => self.session.set_notice(why),
            Action::Comparison(command) => { if let Some(why) = self.session.disabled(command) { self.session.set_notice(why); } else { self.comparison_command(command); } }
            // as Ctrl-F: the focused Files, Branches or History pane's own search, else Find in the comparison
            Action::Interaction(lenz::commands::Interaction::Find) => { self.handle(Event::Key(crossterm::event::KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL))); }
            Action::Interaction(command) => self.interaction(command),
            Action::Edit(command) => self.edit_menu(command),
            Action::Folder(folder) => { self.close_pr_details(); self.session.folder_action(folder); }
            Action::File(file) => { if let Some(why) = Availability::disabled(&*self, action) { self.session.set_notice(why); } else { self.file_action(file, self.session.current()); } }
            Action::Image(index) => if let Some(entry) = lenz::image_session::image_commands().get(index) { self.visual.image_execute(entry.command, self.image_area()); },
            Action::Repository(RepoAction::Refresh) => self.reload(),
            Action::Repository(RepoAction::Branches) => self.show_branches(),
            Action::Repository(RepoAction::Filter) => {
                // from Focus: the panels it hid come back first
                if self.layout.focused(self.repository.as_ref().map(|r| &r.core)) { self.layout_command(lenz::layout::LayoutCommand::LeaveFocus); }
                if let Some(repo) = &mut self.repository { repo.begin_filter(); }
            }
            Action::Repository(RepoAction::OpenWorktree) => match self.repository.as_ref().map(|r| r.core.selected_worktree()) {
                Some(Ok(path)) => self.repository_effect(lenz::repository_session::RepositoryEffect::OpenWorktree(path)),
                Some(Err(why)) => self.session.set_notice(why),
                None => {}
            },
            Action::Repository(action @ (RepoAction::StagedChanges | RepoAction::CopyUrl | RepoAction::OpenUrl | RepoAction::LocalChanges
                | RepoAction::AllBranches | RepoAction::CurrentBranch | RepoAction::CompareBranch { .. } | RepoAction::CompareCommit
                | RepoAction::NextParent | RepoAction::FileHistory | RepoAction::WriteGraph | RepoAction::CopyHash | RepoAction::CopySubject
                | RepoAction::CopyDetails | RepoAction::ShowInGraph | RepoAction::ToggleMessage | RepoAction::BranchChanges)) => {
                let path = self.session.comparisons().get(self.session.current()).map_or(String::new(), |c| c.repository_path().to_owned());
                match self.repository.as_ref().map(|r| r.core.action_command(action, &path)) {
                    Some(Ok(Some(command))) => self.repository_command(command),
                    Some(Err(why)) => self.session.set_notice(why),
                    Some(Ok(None)) | None => {}
                }
            }
            Action::Repository(action @ (RepoAction::CompareWithBranch | RepoAction::ChangeBase)) => {
                let opened = self.repository.as_mut().map(|r| r.core.start_branch_pick(action));
                self.show_branch_list(opened);
            }
            Action::Branch(n) => self.repository_command(R::PickBranch(n)),
            Action::Repository(RepoAction::NewBranch) => if let Some(repo) = &mut self.repository { repo.begin_new_branch(None); },
            Action::Repository(RepoAction::CheckoutRevision) => if let Some(repo) = &mut self.repository { repo.begin_revision(); },
            Action::Repository(RepoAction::Back) => self.navigate(false),
            Action::Repository(RepoAction::Forward) => self.navigate(true),
            Action::Pr(PrAction::Details(tab)) => self.repository_command(R::PrDetails(tab)),
            Action::Pr(PrAction::Diff) => self.repository_command(R::CloseOverlay),
            Action::Pr(PrAction::MarkViewedNext) => self.repository_command(R::Viewed { index: self.session.current(), jump: true }),
            Action::Pr(PrAction::Refresh) => self.repository_command(R::RefreshPr),
            Action::Pr(PrAction::Threads) => {
                let path = self.session.comparisons().get(self.session.current()).map(|c| c.path.clone()).unwrap_or_default();
                self.repository_command(R::Threads { path, outdated: false });
            }
            Action::Pr(PrAction::CheckHead) => self.repository_command(R::CheckPrHead),
            Action::Pr(PrAction::OutdatedThreads) => {
                let path = self.session.comparisons().get(self.session.current()).map(|c| c.path.clone()).unwrap_or_default();
                self.repository_command(R::Threads { path, outdated: true });
            }
            // the merge view and Version Picker run these; a comparison never lists them
            Action::Merge(_) | Action::Pick(_) => self.session.set_notice("Only in the merge view"),
            Action::Layout(command) => self.layout_command(command),
            Action::Help(HelpAction::Shortcuts) => self.begin(Prompt::Help),
            // the View menu; when it folded into ⋯ on a narrow terminal, the palette's Diff group
            Action::Help(HelpAction::DiffOptions) => if !self.toolbar.open(crate::app::DIFF_OPTIONS) {
                self.open_palette();
                if let Some(p) = &mut self.command_palette { p.command(PaletteCommand::Type("diff ".into())); }
            },
            Action::Help(HelpAction::Settings) => self.open_settings(),
        }
    }

    /// A repository command; one that rewrites the working tree waits until no draft is unsaved.
    pub(crate) fn git_command(&mut self, command: R) {
        use lenz::branches::CheckoutChoice as K;
        let writes = matches!(&command, R::Checkout(_) | R::NewBranch { checkout: true, .. } | R::CheckoutChoice(K::Smart | K::ConfirmForce));
        if writes && self.session.has_dirty() {
            self.session.set_notice("Unsaved changes — Save or Discard unsaved changes before checking out");
            return;
        }
        self.repository_command(command);
    }

    pub(crate) fn repository_command(&mut self, command: R) {
        let Some(repo) = &mut self.repository else { return };
        if let Some(why) = repo.core.disabled(&command) { self.session.set_notice(why); return; }
        repo.core.execute(command);
        if repo.core.message_collapsed() { self.commit_panel.focused=false; }
    }

    /// Branches…: the repository sidebar, shown and focused.
    fn show_branches(&mut self) {
        let Some(repo) = &mut self.repository else { return };
        if !repo.core.picker.shown { repo.core.execute(R::TogglePicker); }
        if !repo.core.picker.sidebar { repo.core.execute(R::ToggleSidebar); }
        repo.core.execute(R::Focus(lenz::repository_session::Pane::Sidebar));
        self.navigator.focused = false;
    }

    /// Back (`forward` false) or Forward: the session restores the log and selection; the file and line follow once
    /// the comparison settles, as a launch's saved place does.
    fn navigate(&mut self, forward: bool) {
        if self.repository.is_none() { return; }
        if let Some(why) = Availability::disabled(&*self, Action::Repository(if forward { RepoAction::Forward } else { RepoAction::Back })) { self.session.set_notice(why); return; }
        let Some(repo) = &mut self.repository else { return };
        if forward { repo.core.go_forward() } else { repo.core.go_back() }
        if let Some(restore) = repo.core.take_nav_restore() { self.pending_place = Some(restore); }
    }

    /// Files, Branches, History and Focus through the shared layout.
    pub(crate) fn layout_command(&mut self, command: lenz::layout::LayoutCommand) {
        use lenz::layout::LayoutCommand as L;
        if let Some(why) = self.layout.disabled(command, self.repository.as_ref().map(|r| &r.core)) { self.session.set_notice(why); return; }
        if command == L::ToggleFiles && !self.navigator.can_show() && !self.navigator.shown() { self.begin(Prompt::Files); return; }
        // until a command decides it, Files follows the Change Set (shown for several files or a repository)
        // what Files shows by default, a list hidden for a PR's reading tab included
        let default = self.repository.as_ref().is_some_and(|r| r.core.picker.shown) || self.session.comparisons().len() > 1;
        if self.navigator.visible != Some(self.layout.files()) { self.layout.set_files(self.navigator.visible.unwrap_or(default)); }
        self.layout.execute(command, self.repository.as_mut().map(|r| &mut r.core));
        // details are a Focus tab: the Overview shows the diff
        if !self.layout.focused(self.repository.as_ref().map(|r| &r.core)) && let Some(pr) = self.repository.as_mut().and_then(|r| r.core.pr.as_mut()) && pr.details().is_some() {
            pr.execute(lenz::pr_session::PrCommand::Close);
        }
        self.navigator.visible = Some(self.layout.files());
        if !self.layout.files() { self.navigator.focused = false; }
    }

    fn open_settings(&mut self) { let notice = open_settings(); self.session.set_notice(notice); }

}

impl Availability for App {
    fn disabled(&self, action: Action) -> Option<Cow<'static, str>> {
        match action {
            Action::NewComparison => None,
            Action::Comparison(lenz::commands::Command::SetDiffLayout(lenz::commands::DiffLayout::Unified)) => self.unified_disabled().map(Cow::Borrowed),
            Action::Comparison(command) => self.session.disabled(command).map(Cow::Borrowed),
            Action::Interaction(command) => self.interaction_disabled(command).map(Cow::Borrowed),
            Action::Edit(command) => self.session.edit_disabled(command).map(Cow::Owned),
            Action::Folder(folder) => self.session.folder_disabled(folder).map(Cow::Borrowed),
            Action::File(file) => {
                let why = if file == lenz::file_actions::FileAction::UndoLenz { self.session.markdown_edit_disabled() } else { None };
                why.or_else(|| self.file_disabled(file, self.session.current())).map(Cow::Borrowed)
            }
            Action::Image(index) => lenz::image_session::image_commands().get(index).zip(self.visual.rendering()).and_then(|(e, doc)| e.disabled(doc, self.visual.image_state())).map(Cow::Borrowed),
            Action::Repository(RepoAction::Refresh | RepoAction::Branches | RepoAction::NewBranch | RepoAction::CheckoutRevision) => None,
            Action::Repository(RepoAction::Filter) => None,
            Action::Branch(_) => None,
            Action::Repository(action @ (RepoAction::CompareWithBranch | RepoAction::ChangeBase)) =>
                self.repository.as_ref().and_then(|r| r.core.action_command(action, "").err()).map(Cow::Borrowed),
            Action::Repository(action @ (RepoAction::StagedChanges | RepoAction::CopyUrl | RepoAction::OpenUrl | RepoAction::LocalChanges
                | RepoAction::AllBranches | RepoAction::CurrentBranch | RepoAction::CompareBranch { .. } | RepoAction::CompareCommit
                | RepoAction::NextParent | RepoAction::FileHistory | RepoAction::WriteGraph | RepoAction::CopyHash | RepoAction::CopySubject
                | RepoAction::CopyDetails | RepoAction::ShowInGraph | RepoAction::OpenWorktree | RepoAction::ToggleMessage | RepoAction::BranchChanges)) => {
                let path = self.session.comparisons().get(self.session.current()).map_or("", |c| c.repository_path());
                self.repository.as_ref().and_then(|r| r.core.action_command(action, path).err()).map(Cow::Borrowed)
            }
            Action::Repository(RepoAction::Back) => (!self.repository.as_ref().is_some_and(|r| r.core.can_go_back())).then_some(Cow::Borrowed("Nowhere to go back to")),
            Action::Repository(RepoAction::Forward) => (!self.repository.as_ref().is_some_and(|r| r.core.can_go_forward())).then_some(Cow::Borrowed("Nowhere to go forward to")),
            Action::Pr(_) => None,
            Action::Merge(_) | Action::Pick(_) => Some(Cow::Borrowed("Only in the merge view")),
            Action::Layout(command) => self.layout.disabled(command, self.repository.as_ref().map(|r| &r.core)).map(Cow::Borrowed),
            Action::Help(_) => None,
        }
    }
}

/// The catalog's key hints, with the terminal's keys where they differ from the GUI's (`f` opens Find file here).
pub(crate) fn terminal_keys(mut entries: Vec<catalog::Entry>) -> Vec<catalog::Entry> {
    for entry in &mut entries {
        if entry.action == Action::Layout(lenz::layout::LayoutCommand::ToggleFocus) { entry.shortcut = Some("alt-0"); }
        // Ctrl+[ is Escape in a terminal
        if entry.action == Action::Comparison(lenz::commands::Command::PreviousFile) { entry.shortcut = Some("["); }
        if entry.action == Action::Comparison(lenz::commands::Command::NextFile) { entry.shortcut = Some("]"); }
    }
    entries
}

/// Open the settings file with the system's default app, first creating the commented template when there is none;
/// the notice to show.
pub(crate) fn open_settings() -> String {
    let path = match lenz::settings::ensure_template() { Ok(path) => path, Err(e) => return format!("Cannot create settings: {e}") };
    #[cfg(test)]
    return format!("Settings: {}", path.display());
    #[cfg(not(test))]
    {
        let plan = lenz::open::plan(&lenz::open::Host::current(), &lenz::open::Target { file: &path, binary: false, line: None, column: None, cwd: None }, true);
        if let Err(e) = lenz::open::spawn(&plan.launch) { return format!("Cannot start {}: {e}", plan.launch.program); }
        plan.toast.unwrap_or_else(|| format!("Settings apply on the next start: {}", path.display()))
    }
}

/// The palette box: centred under the toolbar in `area`, as tall as its rows allow.
pub(crate) fn rect(area: Rect, p: &Palette) -> Rect {
    let w = 78.min(area.width.saturating_sub(2));
    let h = (listed(p, 0..p.len()).max(1) as u16 + 5).min(area.height.saturating_sub(2));
    Rect::new(area.x + (area.width - w) / 2, area.y + 1.min(area.height), w, h)
}

/// Whether `row` starts a group of an unfiltered list, which then has the group's name above it. While words are typed
/// each row names its own group.
fn heads(p: &Palette, row: usize, first: usize) -> bool {
    if !p.query().is_empty() { return false; }
    let mut groups = p.rows().skip(row.saturating_sub(1)).map(|r| r.entry.group);
    row == first || groups.next() != groups.next()
}
/// The lines `range` takes, with its groups' names.
fn listed(p: &Palette, range: std::ops::Range<usize>) -> usize { range.len() + range.clone().filter(|&i| heads(p, i, range.start)).count() }

/// The rows' part of the box: under the field, over the keys where the box is tall enough for them.
fn body(rect: Rect) -> Rect {
    let keys = if rect.height >= 8 { 2 } else { 0 };
    Rect::new(rect.x + 1, rect.y + 2, rect.width.saturating_sub(2), rect.height.saturating_sub(3 + keys))
}
/// The rows that `height` lines show, their groups' names among them.
fn window(p: &mut Palette, height: u16) -> std::ops::Range<usize> {
    let height = usize::from(height);
    let mut rows = height;
    loop {
        let range = p.window(rows);
        if rows <= 1 || listed(p, range.clone()) <= height { return range; }
        rows -= 1;
    }
}

/// The field, then one row per matching entry under its group's name; disabled rows dim with their reason. Shortcuts
/// sit in a right-aligned column, as does each row's group while words are typed.
pub(crate) fn paint(p: &mut Palette, frame: &mut ratatui::Frame, rect: Rect, icons: crate::icons::Icons, palette: &lenz::theme::Palette) {
    if rect.width < 4 || rect.height < 3 { return; }
    use lenz_terminal_ui::frame;
    let base = frame::dialog(frame.buffer_mut(), rect, "", palette);
    frame::field(frame, Rect::new(rect.x + 1, rect.y + 1, rect.width - 2, 1), &icons.label(crate::icons::Icon::Search, ""), "Type a command", (p.query(), p.input().cursor()), palette);
    let body = body(rect);
    let range = window(p, body.height);
    let buf = frame.buffer_mut();
    let selected = p.selected();
    if p.is_empty() && body.height > 0 { frame::text(buf, body.x + 2, body.y, body.right(), "No matching commands", base.fg(color(palette.dim))); }
    if rect.height >= 8 {
        frame::hints(buf, Rect::new(rect.x + 3, rect.bottom() - 2, rect.width.saturating_sub(6), 1), &[("Enter", "run"), ("↑↓", "choose"), ("Esc", "close")], palette);
    }
    let query = p.query().to_string();
    let rows: Vec<_> = p.rows().enumerate().skip(range.start).take(range.len()).collect();
    let key_w = rows.iter().filter_map(|(_, e)| e.entry.shortcut).map(UnicodeWidthStr::width).max().unwrap_or(0) as u16;
    let mut y = body.y;
    for (i, entry) in rows {
        let group = entry.entry.group.label();
        if heads(p, i, range.start) && body.height > 1 {
            let quiet = base.fg(color(palette.dim));
            let x = frame::text(buf, body.x + 2, y, body.right(), group, quiet) + 1;
            let rule = "─".repeat(usize::from(body.right().saturating_sub(x + 2)));
            frame::text(buf, x, y, body.right(), &rule, quiet.fg(color(lenz::theme::blend(palette.dim, palette.status_bg, 40))));
            y += 1;
        }
        if y >= body.bottom() { break; }
        let line = Rect::new(body.x, y, body.width, 1);
        y += 1;
        let on = selected == Some(i);
        let fill = if on { palette.menu_selected(palette.status_bg) } else { palette.status_bg };
        let style = if on { frame::current(base.bg(color(fill))) } else { base };
        let fg = |c: u32| style.fg(color(c));
        let mark = if entry.entry.current { " ✓ " } else { "   " };
        let reason = entry.disabled.as_deref().map_or(String::new(), |why| format!(" ({why})"));
        buf.set_style(line, style);
        // right to left: a two-cell margin, the shortcut column, two cells, the group
        let text = format!("{mark}{}{reason}", entry.entry.label);
        let key_x = line.right().saturating_sub(2 + key_w);
        let group = if query.is_empty() { "" } else { group };
        let group_x = key_x.saturating_sub(group.width() as u16 + if key_w > 0 { 2 } else { 0 });
        // a disabled row's reason outranks its group and shortcut: it takes the whole row when they would cut it
        let columns = group_x > line.x + 1 && (entry.disabled.is_none() || (text.width() as u16) < group_x - line.x);
        let label_w = if columns { group_x - line.x - 1 } else { line.width };
        crate::visual::safe_text(buf, Rect { width: label_w, ..line }, &text, fg(if entry.disabled.is_some() { palette.dim } else { palette.fg }));
        // the typed words, marked where the filter found them
        let (in_label, in_group) = lenz::palette::match_ranges(&entry.entry.label, group, &query);
        let matched = ratatui::style::Style::default().fg(color(palette.readable_on(palette.accent, fill))).add_modifier(ratatui::style::Modifier::BOLD);
        let mark_at = |buf: &mut ratatui::buffer::Buffer, from: u16, limit: u16, text: &str, range: std::ops::Range<usize>| {
            let (Some(before), Some(hit)) = (text.get(..range.start), text.get(range)) else { return };
            let x = from + before.width() as u16;
            let w = (hit.width() as u16).min(limit.saturating_sub(x));
            if x < limit { buf.set_style(Rect::new(x, line.y, w, 1), matched); }
        };
        for r in in_label { mark_at(buf, line.x + mark.width() as u16, line.x + label_w, &entry.entry.label, r); }
        if columns {
            crate::visual::safe_text(buf, Rect::new(group_x, line.y, line.right() - group_x, 1), group, fg(palette.dim));
            for r in in_group { mark_at(buf, group_x, line.right(), group, r); }
            if let Some(key) = entry.entry.shortcut { crate::visual::safe_text(buf, Rect::new(line.right().saturating_sub(2 + key.width() as u16), line.y, key.width() as u16, 1), key, fg(palette.dim)); }
        }
        if on { frame::mark(buf, line.x, line.y, palette); }
    }
    lenz_terminal_ui::scroll_thumb(buf, rect.right() - 1, body.y, body.height, (p.len(), range.start, range.len()), base);
}

/// What an event did to an open palette.
pub(crate) enum Input { Ignored, Handled, Close, Copy(String), Done(Outcome) }

/// Keys, wheel, clicks and paste while the palette in `rect` is open; it takes every key and click (it is modal).
pub(crate) fn handle(p: &mut Palette, event: &Event, rect: Rect) -> Input {
    if let Event::Key(key)=event && key.kind!=KeyEventKind::Release && let Some(command)=lenz_terminal_ui::command(*key) {
        return p.edit(command).copy.map_or(Input::Handled,Input::Copy);
    }
    match event {
        Event::Key(key) if key.kind != KeyEventKind::Release => match key.code {
            KeyCode::Esc => return Input::Close,
            KeyCode::Enter => return Input::Done(p.run()),
            KeyCode::Up => p.command(PaletteCommand::Move(-1)),
            KeyCode::Down => p.command(PaletteCommand::Move(1)),
            KeyCode::PageUp => p.command(PaletteCommand::Move(-8)),
            KeyCode::PageDown => p.command(PaletteCommand::Move(8)),
            KeyCode::Home => p.command(PaletteCommand::Home),
            KeyCode::End => p.command(PaletteCommand::End),
            KeyCode::Backspace => p.command(PaletteCommand::Backspace),
            KeyCode::Char(c) if !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => p.command(PaletteCommand::Type(c.to_string())),
            _ => {}
        },
        Event::Key(_) => {}
        Event::Mouse(mouse) => match mouse.kind {
            MouseEventKind::ScrollUp => p.command(PaletteCommand::Move(-3)),
            MouseEventKind::ScrollDown => p.command(PaletteCommand::Move(3)),
            MouseEventKind::Down(MouseButton::Left) => {
                if !rect.contains((mouse.column, mouse.row).into()) { return Input::Close; }
                let body = body(rect);
                let range = window(p, body.height);
                // the line pressed, counted past the groups' names; a name itself runs nothing
                let mut y = body.y;
                for i in range.clone() {
                    if heads(p, i, range.start) && body.height > 1 { y += 1; }
                    if y == mouse.row && y < body.bottom() {
                        p.command(PaletteCommand::Select(i));
                        return Input::Done(p.run());
                    }
                    y += 1;
                }
            }
            _ => {}
        },
        Event::Paste(text) => p.command(PaletteCommand::Type(lenz::document::one_line(text))),
        _ => return Input::Ignored,
    }
    Input::Handled
}

pub(crate) fn draw(app: &mut App, frame: &mut ratatui::Frame) {
    let theme = app.palette.clone();
    let area = app.popup_area;
    if let Some(p) = &mut app.command_palette { let rect = rect(area, p); paint(p, frame, rect, app.icons, &theme); }
}

pub(crate) fn input(app: &mut App, event: &Event) -> bool {
    let area = app.popup_area;
    let Some(p) = &mut app.command_palette else { return false };
    match handle(p, event, rect(area, p)) {
        Input::Ignored => return false,
        Input::Handled => {}
        Input::Copy(text) => app.copy(&text),
        Input::Close => app.command_palette = None,
        Input::Done(Outcome::Run(action)) => app.run_action(action),
        Input::Done(Outcome::Disabled(why)) => app.session.set_notice(why.into_owned()),
        Input::Done(Outcome::Nothing) => {}
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEvent, MouseEvent};
    use ratatui::{Terminal, backend::TestBackend};
    struct Free;
    impl Availability for Free { fn disabled(&self, _: Action) -> Option<Cow<'static, str>> { None } }
    fn rows(p: &mut Palette, w: u16, h: u16) -> (Rect, Vec<String>) {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        let rect = rect(Rect::new(0, 0, w, h), p);
        t.draw(|f| paint(p, f, rect, crate::icons::Icons::Plain, &lenz::theme::DARCULA)).unwrap();
        let b = t.backend().buffer();
        (rect, (0..h).map(|y| (0..w).map(|x| b[(x, y)].symbol()).collect()).collect())
    }

    #[test]
    fn a_click_runs_the_row_under_it_and_a_groups_name_runs_nothing() {
        let mut p = Palette::new(catalog::entries(&Scope::comparison()), &Free);
        let (rect, shown) = rows(&mut p, 100, 40);
        let click = |p: &mut Palette, row: usize| handle(p, &Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: rect.x + 10, row: row as u16, modifiers: KeyModifiers::NONE }), rect);
        let at = |what: &str| shown.iter().position(|r| r.contains(what)).unwrap();
        assert!(matches!(click(&mut p, at("Navigate ─")), Input::Handled), "{shown:?}");
        assert!(matches!(click(&mut p, at("Next change ")), Input::Done(Outcome::Run(Action::Comparison(lenz::commands::Command::NextChange)))));
        // typed words leave the groups' rows out
        handle(&mut p, &Event::Paste("next change".into()), rect);
        assert!(!rows(&mut p, 100, 40).1.iter().any(|r| r.contains("Navigate ─")));
    }

    #[test]
    fn the_selected_row_shows_at_every_size() {
        for (w, h) in [(0, 0), (1, 1), (8, 3), (30, 5), (40, 9), (80, 12), (100, 30)] {
            let mut p = Palette::new(catalog::entries(&Scope::comparison()), &Free);
            for code in [KeyCode::End, KeyCode::Up, KeyCode::PageUp, KeyCode::PageUp, KeyCode::Down, KeyCode::Home] {
                let area = rect(Rect::new(0, 0, w, h), &p);
                handle(&mut p, &Event::Key(KeyEvent::new(code, KeyModifiers::NONE)), area);
                let shown = rows(&mut p, w, h).1;
                if w >= 30 && h >= 7 { assert!(shown.iter().any(|r| r.contains('▎')), "{w}x{h} {code:?}: {shown:#?}"); }
            }
        }
    }
}
