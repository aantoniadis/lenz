//! Shared toolbar commands and status content; adapters own their layout.
pub mod forms;
pub mod multiline;
use crate::{
    actions::CommandGroup,
    project::Coverage,
    semantics::{ProviderView, Status},
    session::{CommandId, Session},
};

/// What a row of the application menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuTarget {
    /// Show the group's commands.
    Group(CommandGroup),
    /// Back from a group's commands to the groups.
    Back,
    Run(CommandId),
    /// Search every command by name.
    AllCommands,
    /// A line between rows: nothing to select or run.
    Separator,
}

/// A row of the application menu: its label, why it cannot run, and what it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuRow {
    pub label: String,
    pub disabled: Option<&'static str>,
    pub target: MenuTarget,
}

fn provider_message(mut provider: ProviderView) -> String {
    if provider.root.is_some() && matches!(provider.status, Status::Missing(_)) {
        return format!("{} unavailable · F2 → Install Language Server… or Server Details…", provider.name);
    }
    // Sampled RSS belongs in details, rather than moving the status text every sample.
    provider.memory = None;
    provider.summary()
}

/// Public identity shared by the desktop, terminal and language-server client.
/// The colour the debugger's stopped line is tinted toward (RubyMine's blue), in both editors.
pub const EXECUTION_LINE: u32 = 0x2f6fd6;

/// `a` moved `t` (0 to 1) of the way toward `b`, per RGB channel: a tint of `b` over `a`.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |c: u32, shift: u32| ((c >> shift) & 0xff) as f32;
    let at = |shift: u32| ((ch(a, shift) + (ch(b, shift) - ch(a, shift)) * t.clamp(0.0, 1.0)).round() as u32) << shift;
    at(16) | at(8) | at(0)
}

pub const APP_NAME: &str = "Lenz Code";
pub const APP_ID: &str = "lenz-code";

/// Lenz Code's About title; its text is [`about`].
pub const ABOUT_TITLE: &str = "About Lenz Code";

/// Lenz Code's About text, the same in both frontends: what it is, then the shared application rows.
pub fn about() -> String {
    std::iter::once("Code editor with language-server assistance".to_owned())
        .chain(std::iter::once(String::new()))
        .chain(lenz_content::about::ROWS.iter().map(|(k, v)| format!("{k}: {v}")))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A setting's row where only text carries its state: "Soft Wrap (on)"; a command's label as it is.
pub fn toggle_text(label: &str, on: Option<bool>) -> String {
    match on {
        Some(true) => format!("{label} (on)"),
        Some(false) => format!("{label} (off)"),
        None => label.to_string(),
    }
}

/// [`toggle_text`] undone, for an adapter that draws the state as a mark: the label and the state it carried.
pub fn toggle_split(text: &str) -> (&str, Option<bool>) {
    if let Some(label) = text.strip_suffix(" (on)") { (label, Some(true)) }
    else if let Some(label) = text.strip_suffix(" (off)") { (label, Some(false)) }
    else { (text, None) }
}

/// A setting's state as a mark before its label: on, off, and nothing for a command.
pub fn toggle_mark(on: Option<bool>) -> &'static str {
    match on { Some(true) => "✓ ", Some(false) => "○ ", None => "" }
}

/// The language of a text file that has none.
pub const PLAIN_TEXT: &str = "Plain Text";

/// The caret's `line:column` or the top line of a file without one, in words; an image's size stays as it is.
pub fn position_label(at: &str) -> String {
    let (mode, place) = at.rsplit_once("  ").unwrap_or(("", at));
    match place.split_once(':').filter(|(l, c)| [l, c].iter().all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))) {
        Some((line, column)) => format!("{mode}{}Ln {line}, Col {column}", if mode.is_empty() { "" } else { "  " }),
        None => at.replacen("Line ", "Ln ", 1),
    }
}

/// A language as the status bar names it.
pub fn language_name(language: lenz_content::highlight::Language) -> String {
    use lenz_content::highlight::Language as L;
    match language {
        L::Cpp => "C++".into(),
        L::CSharp => "C#".into(),
        L::Php => "PHP".into(),
        L::Tsx => "TSX".into(),
        L::Html => "HTML".into(),
        L::Xml => "XML".into(),
        L::Css => "CSS".into(),
        L::Json => "JSON".into(),
        L::Yaml => "YAML".into(),
        L::Toml => "TOML".into(),
        L::Sql => "SQL".into(),
        other => format!("{other:?}"),
    }
}

impl Session {
    /// Frequent actions in both toolbars. Overflow remains available in the command menu.
    pub fn toolbar(&self) -> Vec<(CommandId, &'static str)> {
        let mut controls = self.navigation();
        for (id, label) in &mut controls {
            if *id == CommandId::ToggleExplorer {
                *label = "Explorer";
            }
        }
        if self.branch_label().is_some() { controls.push((CommandId::GitBranches, "Branches")); }
        controls.retain(|(id, _)| !self.state().hidden(*id));
        controls
    }

    /// The shared menu hierarchy: root groups, every command, then after a line the application's own commands; or
    /// a parent link, direct commands and task submenus.
    pub fn menu(&self, group: Option<CommandGroup>) -> Vec<MenuRow> {
        let row = |label, disabled, target| MenuRow { label, disabled, target };
        let commands = |g: CommandGroup| self.actions().into_iter().filter(move |a| a.id.group() == g).map(|a| row(toggle_text(a.label, a.on), a.disabled, MenuTarget::Run(a.id)));
        let children = |g: CommandGroup| CommandGroup::ALL.iter().filter(move |child| child.parent() == Some(g) && self.group_shown(**child)).map(|&child| row(format!("{} ›", child.label()), None, MenuTarget::Group(child)));
        match group {
            None => {
                // Closing comes last, after the application's settings and About.
                let (quit, app): (Vec<_>, Vec<_>) = commands(CommandGroup::Application).partition(|r| matches!(r.target, MenuTarget::Run(CommandId::CloseWindow | CommandId::QuitAll)));
                CommandGroup::ALL.iter().filter(|g| g.parent().is_none() && **g != CommandGroup::Application && self.group_shown(**g))
                    .map(|&g| row(format!("{} ›", g.label()), None, MenuTarget::Group(g)))
                    .chain([row("All commands…".to_string(), None, MenuTarget::AllCommands), row(String::new(), None, MenuTarget::Separator)])
                    .chain(app)
                    .chain(children(CommandGroup::Application))
                    .chain(quit)
                    .collect()
            }
            Some(CommandGroup::LanguageServers) => std::iter::once(row(
                "‹ All menus — Language Servers".into(), None, MenuTarget::Back,
            )).chain(self.language_server_rows().into_iter().filter_map(|(label, id)| {
                id.filter(|id| id.group() == CommandGroup::LanguageServers).map(|id| row(label, self.disabled(id), MenuTarget::Run(id)))
            })).chain([row("Setup and Indexing ›".into(), None, MenuTarget::Group(CommandGroup::ServerSetup))]).collect(),
            Some(g) => std::iter::once(row(format!("‹ {} — {}", g.menu_parent().map_or("All menus", |p| p.label()), g.label()), None, g.menu_parent().map_or(MenuTarget::Back, MenuTarget::Group)))
                .chain(commands(g))
                .chain(children(g))
                .collect(),
        }
    }

    /// The primary status, without routine provider telemetry. Details retain the complete context.
    pub fn status_message(&self) -> String {
        let state = self.state();
        if let Some(asking) = state.asking() {
            return format!("{asking} (Escape cancels)");
        }
        // Only a slow load is named (switching files loads for milliseconds), by its name, never its path.
        if let Some(path) = state.slow_loading() {
            let name = match crate::archive::Location::from_uri(path) {
                Some(location) => location.member_name().map(|m| m.rsplit('/').next().unwrap_or(m).to_owned()),
                None => path.file_name().map(|n| n.to_string_lossy().into_owned()),
            };
            return format!("Loading {}…", name.unwrap_or_default());
        }
        if let Some(notice) = state.notices().last() {
            return notice.clone();
        }
        // A live snippet says which placeholder Tab is on, in both adapters, until it ends.
        if let Some(snippet) = self.snippet_hint() {
            return snippet;
        }
        // The problem at the caret, for the version shown: what Next Problem would also announce.
        if let Some(problem) = state.problem_at_caret() {
            return problem;
        }
        if let Some(provider) = state
            .provider()
            .filter(|p| matches!(p.status, Status::Missing(_) | Status::Failed(_)))
        {
            return provider_message(provider);
        }
        // Checked for syntax only: say so while nothing more specific is shown.
        if let Some((profile, _)) = self.maven_suggestion() {
            return format!("Outside the build: Maven profile {profile} adds its folder · F2 to include it");
        }
        if let Some(outside) = state.outside_build() {
            return if outside.no_project { "Not in any project: syntax errors only · F2 for details".into() } else { "Outside the build's source folders: syntax errors only · F2 for details".into() };
        }
        if let Some(status) = state.active().and_then(|tab| tab.blame_status()) {
            match status {
                crate::blame::Status::Pending => return "Blame pending…".into(),
                crate::blame::Status::Failed(error) => return format!("Blame failed: {error}"),
                crate::blame::Status::Ready => {}
            }
        }
        if let Some(a) = self.caret_annotation() {
            return match a.shade {
                None => a.label,
                Some(_) => {
                    let c = a.commit;
                    format!("{} · {} · {} · {}", c.sha.get(..7).unwrap_or(&c.sha), c.author, lenz_content::blame::date(c.author_time), c.summary)
                }
            };
        }
        // The caret line's change against its baseline, named in words, so the marker never rests on colour alone.
        // An annotation of that line is more specific about its past and comes first.
        if let Some(marker) = self.caret_marker() {
            return marker;
        }
        // The open file's name is on its tab; the status bar names it only in details.
        if state.active().is_some() || state.current_source().is_some() { String::new() } else { "No file open — Ctrl+O file, F10 commands".into() }
    }

    /// The live snippet's placeholder and what the keys do now, while Tab visits its placeholders rather than
    /// indenting (`None`: no snippet is live).
    pub fn snippet_hint(&self) -> Option<String> {
        let live = self.state().snippet()?;
        let (stop, count) = (live.stop(), live.stop_count());
        Some(if live.at_end() {
            format!("Snippet: placeholder {stop} of {count} · Tab ends · Esc done")
        } else {
            format!("Snippet: placeholder {stop} of {count} · Tab next · Esc done")
        })
    }

    /// The caret line's change marker in words (`Modified from HEAD (main · 1a2b3c4)`), when it has one.
    pub fn caret_marker(&self) -> Option<String> {
        let tab = self.state().active()?;
        let head = tab.selection()?.head;
        let line = self.state().view(tab.id())?.snapshot().line_of(head);
        self.state().markers(tab.id())?.line_label(line)
    }

    /// The shown draft's baseline and what changed against it, for the status details.
    pub fn markers_details(&self) -> Option<String> {
        let markers = self.state().active().and_then(|tab| self.state().markers(tab.id()))?;
        markers.summary().or_else(|| {
            let baseline = markers.baseline()?;
            Some(format!("vs {}", baseline.label()))
        })
    }

    /// Cursor position (line and character column, as Go to Line takes them) or image dimensions.
    pub fn status_position(&self) -> String {
        let Some(tab) = self.state().active().filter(|tab| !tab.is_canvas()) else {
            return String::new();
        };
        if let Some(image) = self.state().view(tab.id()).map(|v| v.snapshot())
            .and_then(|d| d.image())
            .filter(|_| !tab.image_source())
        {
            return format!("{}×{}", image.width, image.height);
        }
        let view = self.state().view(tab.id());
        let loading = view.is_none();
        let position = match tab.selection().zip(view.map(|v| v.snapshot())) {
            Some((selection, document)) => {
                let position = format!("{}:{}", document.line_of(selection.head) + 1, document.column_at(selection.head) + 1);
                self.shown_position.borrow_mut().insert(tab.id(), (tab.source.clone(), position.clone()));
                position
            }
            // Its text is loading (a switch or a reload, milliseconds): its caret as last drawn, not a blink. A
            // preview tab showing another file keeps its id, not its caret.
            None if loading && tab.selection().is_some() && let Some((_, position)) = self.shown_position.borrow().get(&tab.id()).filter(|(source, _)| *source == tab.source) => position.clone(),
            None => format!("Line {}", tab.top_line() + 1),
        };
        self.state().vim_status().map_or_else(|| position.clone(), |mode| format!("{mode}  {position}"))
    }

    /// Full status snapshot, built only when requested so background samples cannot move a details dialog.
    pub fn status_details(&self) -> String {
        let state = self.state();
        let shown = |p: &std::path::Path| crate::semantics::runtime::shown_path(p);
        // What needs attention first: a question in progress and the notices, each on its own line.
        let attention: Vec<String> = state.asking().map(|asking| format!("{asking} (Escape cancels)")).into_iter().chain(state.notices().iter().cloned()).collect();
        let mut file = vec!["File".to_owned()];
        match (state.loading(), state.current_source()) {
            (Some(path), _) => file.push(format!("Loading: {}", crate::archive::Location::from_uri(path).map_or_else(|| shown(path), |location| location.display_path()))),
            (None, Some(document)) if document.source_meta().archive().is_some() || state.active().is_some_and(|t| t.untitled()) => file.push(format!("Name: {}", shown_name(state, document))),
            (None, Some(document)) => {
                let path = document.source();
                file.push(format!("Name: {}", path.file_name().map_or_else(|| shown(path), |n| n.to_string_lossy().into_owned())));
                if let Some(folder) = path.parent() { file.push(format!("Folder: {}", shown(folder))); }
            }
            (None, None) => file.push("Name: none open (Ctrl+O opens a file, F10 lists commands)".into()),
        }
        let position = self.status_position();
        if !position.is_empty() { file.push(format!("Position: {position}")); }
        if let Some(changes) = self.markers_details() { file.push(format!("Changes: {changes}")); }
        if let Some(image) = state.active().filter(|t| !t.image_source()).and_then(|t| state.view(t.id())?.snapshot().image()) {
            file.push(format!("Image: {}×{} · {:?} · {} bytes{}", image.width, image.height, image.format, image.byte_size, if image.downscaled { " · downscaled" } else { "" }));
        }
        let project = state.project().map(|project| {
            let files = match project.coverage() {
                Coverage::Scanning(n) => format!("scanning, {n} so far"),
                Coverage::Complete(n) if project.refreshing() => format!("{n}, refreshing"),
                Coverage::Complete(0) if project.skipped() == 0 => "none".into(),
                Coverage::Complete(n) if project.skipped() == 0 => n.to_string(),
                Coverage::Complete(n) => format!("{n}; {} unreadable entries skipped", project.skipped()),
                Coverage::Unavailable(error) => format!("unavailable ({error})"),
            };
            format!("Project\nFolder: {}\nFiles: {files}", shown(project.root()))
        });
        (!attention.is_empty()).then(|| attention.join("\n")).into_iter()
            .chain([file.join("\n")])
            .chain(project)
            .chain(state.results().filter(|r| r.results_kind() == crate::search::ResultsKind::ProjectSyntax).map(|r| format!("Project syntax check\n{}\nThe captured project inventory skips ignored folders; links outside the project, binary/lossy text, large files, environment files and SQL without a scan provider are not checked. Per-file findings and the total result list are bounded; known explorer badges retain at most 1024 paths. Cancel Project Syntax Check stops background work; Rerun Search checks again.{}", r.kind(), if r.limited() { " The result limit was reached; coverage is incomplete." } else { "" })))
            .chain(state.terminal().active().map(|tab| format!("Terminal\nTab: {} — {}\nInitial directory: {}\nTabs: {}{}", tab.label(), tab.status(), shown(tab.cwd()), state.terminal().tabs().len(), tab.error().map_or(String::new(), |why| format!("\n{why}")))))
            // Server Details' rows, one per line under one heading (the notices are already first).
            .chain([format!("Language server\n{}", self.server_detail_rows().join("\n"))])
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

/// How a details dialog draws one of its text lines (both adapters): a section heading, a `Label: value` line (its
/// label dimmer than its value), or plain text. `previous` is the text line before it (`None`: the first).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetailLine { Heading, Labelled(usize), Plain }

pub fn detail_line(previous: Option<&str>, line: &str) -> DetailLine {
    let label = line.split_once(':').map(|(label, _)| label).filter(|label| label.len() <= 40 && !label.contains('/') && !label.contains('`') && !label.trim().is_empty());
    match label {
        Some(label) => DetailLine::Labelled(label.len() + 1),
        // A short line without a colon that opens a paragraph and is no sentence.
        None if previous.is_none_or(|p| p.trim().is_empty()) && !line.trim().is_empty() && line.chars().count() <= 24 && !line.ends_with(['.', '…', ')']) => DetailLine::Heading,
        None => DetailLine::Plain,
    }
}

/// One display line, cut by terminal columns with an ellipsis; the full text is kept by the caller.
pub fn ellipsize(text: &str, cols: usize) -> String {
    use lenz_content::wrap::width;
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if width(&text) <= cols {
        return text;
    }
    if cols == 0 {
        return String::new();
    }
    let mut used = 0;
    let end = text
        .char_indices()
        .find_map(|(i, c)| {
            used += width(c.encode_utf8(&mut [0; 4]));
            (used > cols - 1).then_some(i)
        })
        .unwrap_or(text.len());
    format!("{}…", text.get(..end).unwrap_or_default())
}

/// The active document's path, or an untitled document's name (its identity is not a path).
fn shown_name(state: &crate::session::State, document: &crate::text::TextSnapshot) -> String {
    match state.active().filter(|t| t.untitled()) {
        Some(tab) => tab.title(),
        None => document.source_meta().archive().map_or_else(|| document.source().display().to_string(), crate::archive::Location::display_path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn truncation_respects_wide_and_combining_characters_and_single_line_status() {
        assert_eq!(ellipsize("日本語", 4), "日…");
        assert_eq!(ellipsize("e\u{301}e\u{301}x", 2), "e\u{301}…");
        assert_eq!(ellipsize("one\ntwo\r\nthree", 80), "one two  three");
        assert_eq!(ellipsize("abc", 0), "");
        assert_eq!(ellipsize("abc", 1), "…");
        assert_eq!(ellipsize("日", 2), "日");
    }

    #[test]
    fn routine_memory_samples_do_not_change_the_status_message() {
        let mut provider = ProviderView {
            name: "Test server",
            root: None,
            status: Status::Failed("runtime incompatible\nUse Java 21".into()),
            version: Some("1.2".into()),
            untested: true,
            limits: "",
            memory: None,
            supports: vec![],
            error: None,
            environment: None,
            quiet: false,
        };
        let before = provider_message(provider.clone());
        provider.memory = Some((150 << 20, 30 << 20));
        assert_eq!(provider_message(provider.clone()), before);
        assert!(before.contains("runtime incompatible"));
        provider.status = Status::Missing("RAW_STARTUP_DIAGNOSTICS".into());
        provider.root = Some("/workspace".into());
        let missing = provider_message(provider);
        assert!(missing.contains("Install Language Server") && !missing.contains("RAW_STARTUP_DIAGNOSTICS"), "{missing}");
        assert!(before.contains("1.2"));
    }

    #[test]
    fn a_settings_state_reads_back_from_its_row_text() {
        for on in [Some(true), Some(false), None] {
            assert_eq!(toggle_split(&toggle_text("Soft Wrap", on)), ("Soft Wrap", on));
        }
        // a label that only looks like one keeps its text
        assert_eq!(toggle_split("Turn (on) Later"), ("Turn (on) Later", None));
    }
}
