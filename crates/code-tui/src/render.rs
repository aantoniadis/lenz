//! Terminal presentation. Coordinates here are cells; every source hit keeps its UTF-8 byte.
mod forms;
mod activity;
mod terminal;
mod details;
#[cfg(feature = "ai")]
pub(crate) mod canvas;
#[cfg(feature = "ai")]
mod result;
#[cfg(feature = "ai")]
mod walk;
use crate::app::{App, Focus, Prompt};
use lenz_content::find::FindOption;
use lenz_content::icons::Icon;
use lenz_content::{markdown::BlockKind, scrollbar::Scrollbar, theme::Palette};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap},
};
use code_core::{
    navigation::{Kind, Scope},
    session::{Command, CommandId, MenuEntry, Rendering, Split, StartItem, State, View},
    tabs::{Tab, TabId},
    terminal::Panel,
    text::SnapshotKey,
};
use std::{ops::Range, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Default)]
pub(crate) struct Geometry {
    pub controls: Vec<(CommandId, Rect)>,
    /// The toolbar's application menu button.
    pub app_menu: Rect,
    pub command_menus: Vec<Rect>,
    pub tree: Rect,
    /// The file panes' area: split by the shared layout's share, dragged at the panes' boundary.
    pub reading: Rect,
    pub results: Rect,
    /// The whole results panel, and the column between its list and the preview beside it (if so shown).
    pub results_panel: Rect,
    pub results_divider: Option<u16>,
    pub activity: Rect,
    /// The line between the agents' panel at a side and the rest of the window.
    pub agent_edge: Rect,
    /// The canvases on screen, one for each pane that shows one.
    #[cfg(feature = "ai")]
    pub canvases: Vec<canvas::CanvasGeometry>,
    pub terminal: crate::terminal::Geometry,
    pub agents: crate::terminal::Geometry,
    pub panes: Vec<PaneGeometry>,
    pub modal: Rect,
    pub modal_rows: Rect,
    pub modal_content_rows: usize,
    pub modal_items: Vec<usize>,
    /// The column between side-by-side panes (empty when not split so).
    pub divider: Rect,
    pub form_buttons: Option<[Rect; 2]>,
    pub form_checkbox: Rect,
    pub details_copy: Rect,
    /// The commit popup's Show Diff button.
    pub details_diff: Rect,
    /// The checkout-problem dialog's buttons, in the core's order.
    pub details_choices: Vec<Rect>,
    pub details_close: Rect,
    /// The completion popup's rows, and the index of its first shown suggestion.
    pub completion: Rect,
    pub completion_first: usize,
    /// The browsed suggestion's documentation and the parameter information, as drawn.
    pub completion_doc: Rect,
    pub completion_doc_top: usize,
    pub completion_doc_rows: usize,
    completion_doc_layout: Option<Arc<MarkdownLayout>>,
    pub signature: Rect,
    /// The quick-fix list's rows, and the index of its first shown action.
    pub code_actions: Rect,
    pub code_actions_first: usize,
    pub navigation_scopes: Vec<(Scope, Rect)>,
    pub navigation_revision: Option<u64>,
    /// Project search: its text and file-pattern fields, and each option's toggle.
    pub search_fields: Vec<Rect>,
    pub search_toggles: Vec<(CommandId, Rect)>,
    /// The find prompt: its query and replacement fields, and each control's mark with the command it runs.
    pub find_fields: Vec<Rect>,
    pub find_marks: Vec<(CommandId, Rect)>,
}

impl Geometry {
    pub(crate) fn panel(&self, panel: Panel) -> &crate::terminal::Geometry {
        match panel { Panel::Shells => &self.terminal, Panel::Agents => &self.agents }
    }
    fn panel_mut(&mut self, panel: Panel) -> &mut crate::terminal::Geometry {
        match panel { Panel::Shells => &mut self.terminal, Panel::Agents => &mut self.agents }
    }
    pub(crate) fn invalidate_source(&mut self) {
        for pane in &mut self.panes {
            pane.source = None;
        }
    }
}

#[derive(Default)]
pub(crate) struct PaneGeometry {
    pub csv: Option<crate::app::csv::Geometry>,
    pub controls: Vec<(CommandId, Rect)>,
    /// A preview's Copy controls: where each is, the preview version it was drawn from, and the rendered byte its
    /// code block starts at.
    pub copies: Vec<(Rect, u64, usize)>,
    pub pane: u8,
    pub preview: bool,
    pub preview_top: usize,
    pub preview_total: usize,
    pub preview_source_lines: std::sync::Arc<[usize]>,
    markdown: Option<std::sync::Arc<MarkdownLayout>>,
    pub tabs: Vec<(TabId, Rect)>,
    pub tab_bar: Rect,
    pub crumbs: Vec<(usize, Rect)>,
    /// The start screen's rows, by their index in the core's start items.
    pub start: Vec<(usize, Rect)>,
    pub text: Rect,
    /// The scrollbar: one column right of the text, as tall as it (empty: none).
    pub strip: Rect,
    /// Where the gutter starts, and the blame column's width there (0: none).
    pub gutter_x: u16,
    pub ann: u16,
    pub rows: Vec<(u16, usize, usize)>,
    /// The test run controls drawn: their column (right of the line numbers) and each one's row and 0-based line.
    pub run_x: Option<u16>,
    pub runs: Vec<(u16, usize)>,
    /// The hierarchy markers drawn: the ↑ column (↓ is the one right of it) and each marked row's 0-based line and
    /// arrows.
    pub mark_x: Option<u16>,
    pub marks: Vec<(u16, code_core::index::Mark)>,
    pub hits: Vec<TextHit>,
    /// The values drawn: their cells and their line from 0.
    pub values: Vec<(Rect, usize)>,
    source: Option<SourceIdentity>,
    /// The rows of the sticky lines over the text's top.
    pinned: u16,
    room: WalkRoom,
    #[cfg(feature = "ai")]
    walk: walk::WalkGeometry,
}

/// What a Walkthrough takes of a pane: a row over the text, cells between the line numbers and the code, a column right of
/// the code or rows under it.
#[derive(Clone, Copy, Default)]
struct WalkRoom { head: u16, rail: u16, column: u16, foot: u16 }

impl PaneGeometry {
    /// The pane's scrollbar: the core's over shown lines, with its marks; a Markdown preview's (layout rows) or a CSV
    /// table's (rows) measured here, without marks. `None` without a strip or anything to measure.
    pub(crate) fn scrollbar(&self, app: &App) -> Option<(Scrollbar, Vec<lenz_content::scrollbar::Mark>)> {
        if self.strip.is_empty() { return None; }
        let state = app.session.state();
        if let Some(bar) = state.scrollbar(self.pane) { return Some(bar); }
        let tab = state.shown(self.pane)?;
        if let Some(table) = state.csv(tab.id()) {
            return Some((Scrollbar { total: table.row_count() as f64, top: table.top as f64, visible: table.rows.max(1) as f64 }, Vec::new()));
        }
        let view = state.view(tab.id()).filter(|_| self.preview)?;
        // As the wheel reads it: the remembered top of this version, else the drawn one.
        let top = app.preview_scroll.get(&tab.id()).filter(|(source, _)| source.matches(&view)).map_or(self.preview_top, |(_, top)| *top);
        Some((Scrollbar { total: self.preview_total as f64, top: top as f64, visible: f64::from(self.text.height.max(1)) }, Vec::new()))
    }

    /// Whether the Walkthrough has that cell.
    #[cfg_attr(not(feature = "ai"), allow(unused_variables))]
    pub(crate) fn over_walk(&self, at: ratatui::layout::Position) -> bool {
        #[cfg(feature = "ai")]
        return self.walk.contains(at);
        #[cfg(not(feature = "ai"))]
        false
    }

    pub(crate) fn source_view<'a>(&self, app: &'a App) -> Option<View<'a>> {
        let state = app.session.state();
        let tab = state.shown(self.pane)?;
        let view = state.view(tab.id())?;
        self.source.as_ref().filter(|held| held.matches(&view, app))?;
        Some(view)
    }
}

struct SourceIdentity {
    tab: TabId,
    snapshot: SnapshotKey,
    metadata: Arc<code_core::document::SourceMeta>,
    top: (usize, usize),
    column: usize,
    cols: Option<usize>,
    size: Option<(usize, usize)>,
    visible: Arc<code_core::folds::Visible>,
    breadcrumbs: bool,
    split: Option<Split>,
    explorer: bool,
    results: bool,
    terminals: [bool; 2],
    rendering: SourceRendering,
    image_source: bool,
    hints: Option<Arc<code_core::decor::Hints>>,
    declarations: Option<Arc<lenz_content::highlight::Declarations>>,
    sticky: bool,
    annotation_cols: usize,
}

/// Which panels of terminals take room from the files.
fn panels(state: &code_core::session::State) -> [bool; 2] { Panel::ALL.map(|panel| state.terminal().view(panel).shown()) }

fn same_arc<T>(held: Option<&Arc<T>>, current: Option<&Arc<T>>) -> bool {
    match (held, current) {
        (None, None) => true,
        (Some(held), Some(current)) => Arc::ptr_eq(held, current),
        _ => false,
    }
}

enum SourceRendering {
    Text,
    Pending,
    Preview(Arc<code_core::markdown::Preview>),
}

impl SourceRendering {
    fn new(view: &View<'_>) -> Self {
        match view.rendering() {
            Some(Rendering::Preview(preview)) => Self::Preview(preview.clone()),
            Some(Rendering::Pending) => Self::Pending,
            _ => Self::Text,
        }
    }
    fn matches(&self, view: &View<'_>) -> bool {
        match (self, view.rendering()) {
            (Self::Text, None | Some(Rendering::Source)) | (Self::Pending, Some(Rendering::Pending)) => true,
            (Self::Preview(held), Some(Rendering::Preview(current))) => Arc::ptr_eq(held, current),
            _ => false,
        }
    }
}

impl SourceIdentity {
    fn new(view: &View<'_>, app: &App) -> Self {
        let state = app.session.state();
        let tab = view.tab();
        Self {
            tab: tab.id(), snapshot: view.snapshot().key(),
            metadata: view.snapshot().source_meta().clone(),
            top: (tab.top_line(), tab.top_row()), column: tab.column(), cols: state.wrap_cols(tab),
            size: state.text_size(tab.pane()), visible: view.visible(),
            breadcrumbs: state.breadcrumbs(), split: state.split(),
            explorer: app.tree_shown && state.shows_explorer(), results: state.results().is_some(),
            terminals: panels(state),
            rendering: SourceRendering::new(view), image_source: tab.image_source(),
            hints: view.inlay_hints().cloned(), declarations: view.declarations_handle().cloned(),
            sticky: state.sticky_scroll(), annotation_cols: state.annotation_cols(tab),
        }
    }
    fn matches(&self, view: &View<'_>, app: &App) -> bool {
        let state = app.session.state();
        let tab = view.tab();
        app.session.native_reveal(tab.pane()).is_none()
            && self.tab == tab.id() && self.snapshot == view.snapshot().key()
            && Arc::ptr_eq(&self.metadata, view.snapshot().source_meta())
            && self.top == (tab.top_line(), tab.top_row()) && self.column == tab.column()
            && self.cols == state.wrap_cols(tab) && self.size == state.text_size(tab.pane())
            && Arc::ptr_eq(&self.visible, &view.visible())
            && self.breadcrumbs == state.breadcrumbs() && self.split == state.split()
            && self.explorer == (app.tree_shown && state.shows_explorer())
            && self.results == state.results().is_some()
            && self.terminals == panels(state)
            && self.rendering.matches(view) && self.image_source == tab.image_source()
            && same_arc(self.hints.as_ref(), view.inlay_hints())
            && same_arc(self.declarations.as_ref(), view.declarations_handle())
            && self.sticky == state.sticky_scroll() && self.annotation_cols == state.annotation_cols(tab)
    }
}

/// Byte `at` of `tab`'s shown text as its line and the byte within that line, as text hits record them.
fn line_byte(state: &code_core::session::State, tab: code_core::tabs::TabId, at: usize) -> Option<(usize, usize)> {
    let snapshot = state.view(tab)?.snapshot().clone();
    let line = snapshot.line_of(at);
    Some((line, at - snapshot.line_range(line)?.start))
}

/// Underline the cells a diagnostic of the version shown covers (an empty range marks the cell it starts at), errors
/// and warnings in their colour; the status line names the one at the caret.
fn mark_problems(buf: &mut Buffer, state: &code_core::session::State, tab: code_core::tabs::TabId, hits: &[TextHit], p: &Palette) {
    use code_core::semantics::diagnostics::Severity;
    let Some(found) = state.diagnostics(tab).filter(|f| !f.items.is_empty()) else { return };
    let Some(snapshot) = state.view(tab).map(|v| v.snapshot().clone()) else { return };
    // Hits name a line and a byte within it; the problems are document bytes.
    let at = |h: &TextHit| snapshot.line_range(h.line).map(|r| r.start + h.byte);
    let (Some(low), Some(high)) = (hits.iter().filter_map(at).min(), hits.iter().filter_map(at).max()) else { return };
    let near: Vec<_> = found.items.iter().filter(|d| d.range.start <= high && d.range.end >= low).collect();
    if near.is_empty() { return; }
    for hit in hits {
        let Some(byte) = at(hit) else { continue };
        let covers = |d: &&&code_core::semantics::diagnostics::Diagnostic| d.range.start <= byte && (byte < d.range.end || d.range.start == d.range.end && byte == d.range.start);
        let Some(d) = near.iter().filter(covers).min_by_key(|d| d.severity) else { continue };
        let width = if d.range.is_empty() { 1 } else { hit.width.max(1) };
        for x in hit.x..hit.x.saturating_add(width) {
            let Some(cell) = buf.cell_mut((x, hit.y)) else { continue };
            let mut style = cell.style().add_modifier(Modifier::UNDERLINED);
            match d.severity {
                Severity::Error => style = style.fg(color(p.error)),
                Severity::Warning => style = style.fg(color(p.accent)),
                Severity::Information | Severity::Hint => {}
            }
            cell.set_style(style);
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TextHit {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub line: usize,
    pub byte: usize,
}

/// The terminal About logo as half-block cells (two pixel rows per cell), blended over `bg`.
fn draw_about_logo(buf: &mut Buffer, area: Rect, bg: u32) {
    let size = lenz_content::about::LOGO_TERMINAL_SIZE;
    let pixel = |x: usize, y: usize| {
        let i = (y * size + x) * 4;
        let [r, g, b, a] = [0, 1, 2, 3].map(|k| u32::from(lenz_content::about::LOGO_TERMINAL[i + k]));
        let mix = |c: u32, shift: u32| (c * a + ((bg >> shift) & 0xFF) * (255 - a)) / 255;
        Color::Rgb(mix(r, 16) as u8, mix(g, 8) as u8, mix(b, 0) as u8)
    };
    for row in 0..area.height.min((size / 2) as u16) {
        for col in 0..area.width.min(size as u16) {
            let (x, y) = (col as usize, row as usize * 2);
            if let Some(cell) = buf.cell_mut((area.x + col, area.y + row)) {
                cell.set_symbol("▀").set_fg(pixel(x, y)).set_bg(pixel(x, y + 1));
            }
        }
    }
}

pub(crate) fn color(rgb: u32) -> Color {
    Color::Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}
fn style(fg: u32, bg: u32) -> Style {
    Style::default().fg(color(fg)).bg(color(bg))
}
fn line(buf: &mut Buffer, area: Rect, text: &str, st: Style) {
    if area.height > 0 {
        buf.set_stringn(area.x, area.y, text, area.width as usize, st);
    }
}
fn row(area: Rect, offset: u16) -> Rect {
    Rect::new(
        area.x,
        area.y.saturating_add(offset),
        area.width,
        u16::from(offset < area.height),
    )
}
fn fill(buf: &mut Buffer, area: Rect, st: Style) {
    buf.set_style(area, st);
}
fn inner(area: Rect) -> Rect {
    Rect::new(
        area.x.saturating_add(1),
        area.y.saturating_add(1),
        area.width.saturating_sub(2),
        area.height.saturating_sub(2),
    )
}
/// [`clamp`] for a list the wheel scrolls on its own: `at` is scrolled into view only when it moved since `seen`.
fn clamp_moved(at: &mut usize, top: &mut usize, seen: &mut usize, len: usize, height: usize) {
    let moved = (*at).min(len.saturating_sub(1)) != *seen;
    if moved {
        clamp(at, top, len, height);
    } else {
        *at = (*at).min(len.saturating_sub(1));
        *top = (*top).min(len.saturating_sub(height));
    }
    *seen = *at;
}

fn clamp(at: &mut usize, top: &mut usize, len: usize, height: usize) {
    *at = (*at).min(len.saturating_sub(1));
    *top = (*top).min(len.saturating_sub(height));
    if *at < *top {
        *top = *at;
    }
    if height > 0 && *at >= top.saturating_add(height) {
        *top = *at + 1 - height;
    }
}

/// The most suggestions the completion popup shows at once (Page Up/Down moves by this many).
pub(crate) const COMPLETION_ROWS: usize = 8;

impl App {
    /// The completion popup: under the name being completed (above it without room), clamped to the terminal,
    /// scrolled to the selection. Unavailable suggestions are dim.
    fn draw_completion(&self, frame: &mut ratatui::Frame, geometry: &mut Geometry, p: &Palette) {
        let state = self.session.state();
        let Some(c) = state.completion() else { return };
        let area = frame.area();
        let Some(pane) = geometry.panes.iter().find(|g| state.shown(g.pane).is_some_and(|t| t.id() == c.tab)) else { return };
        let Some((at_line, word)) = line_byte(state, c.tab, c.word()) else { return };
        let at_line = Some(at_line);
        let anchor = pane.hits.iter().filter(|h| Some(h.line) == at_line && h.byte <= word)
            .max_by_key(|h| h.byte).map(|h| if h.byte == word { (h.x, h.y) } else { (h.x + h.width, h.y) });
        let Some((x, y)) = anchor.or_else(|| pane.hits.iter().find(|h| Some(h.line) == at_line).map(|h| (h.x, h.y))) else { return };
        let n = c.rows().len();
        let below = area.bottom().saturating_sub(y + 1);
        let room = below.max(y.saturating_sub(area.y)) as usize;
        let room=if c.documentation_preview().is_some() && area.width<72 {room.min((area.height as usize/2).max(1))}else{room};
        let shown = n.min(COMPLETION_ROWS).min(room);
        if shown == 0 || area.width == 0 { return; }
        let first = c.selected().saturating_sub(shown - 1).min(n - shown);
        let label = |r: &code_core::session::Suggestion| match &r.detail { Some(d) => format!(" {}  {d} ", r.label), None => format!(" {} ", r.label) };
        let width = c.rows().skip(first).take(shown).map(|r| label(r).width()+r.kind.map_or(0,str::len)+2).max().unwrap_or(1).min(area.width as usize).min(48) as u16;
        let top = if below as usize >= shown { y + 1 } else { y - shown as u16 };
        let left = x.min(area.right().saturating_sub(width));
        let stack=c.documentation_preview().is_some() && area.right().saturating_sub(left+width)<12 && left.saturating_sub(area.x)<12;
        let top=if stack {top.min(area.bottom().saturating_sub(shown as u16+(area.height/2).max(1)))}else{top};
        let popup = Rect::new(left, top, width, shown as u16);
        frame.render_widget(Clear, popup);
        for (i, r) in c.rows().enumerate().skip(first).take(shown) {
            let selected = i == c.selected();
            let bg = if selected { p.menu_selected(p.status_bg) } else { p.status_bg };
            let at = row(popup, (i - first) as u16);
            fill(frame.buffer_mut(), at, style(p.fg, bg));
            let group = i > 0 && c.rows().nth(i-1).is_some_and(|previous|previous.kind != r.kind);
            let kind = r.kind.unwrap_or("");
            let kind_width = (kind.width() as u16+1).min(at.width/2);
            let label_area = Rect::new(at.x+1,at.y,at.width.saturating_sub(kind_width+1),1);
            if selected { line(frame.buffer_mut(),Rect::new(at.x,at.y,1,1),"›",style(p.accent,bg).add_modifier(Modifier::BOLD)); }
            let matches = c.matches(&r.label);
            let mut spans = Vec::new(); let mut offset=0;
            for matched in matches {
                if offset < matched.start { spans.push(ratatui::text::Span::styled(r.label.get(offset..matched.start).unwrap_or_default(),style(if r.unavailable.is_some(){p.dim}else{p.fg},bg))); }
                spans.push(ratatui::text::Span::styled(r.label.get(matched.clone()).unwrap_or_default(),style(p.accent,bg).add_modifier(Modifier::BOLD|Modifier::UNDERLINED))); offset=matched.end;
            }
            if offset < r.label.len() { spans.push(ratatui::text::Span::styled(r.label.get(offset..).unwrap_or_default(),style(if r.unavailable.is_some(){p.dim}else{p.fg},bg))); }
            if let Some(detail)=&r.detail { spans.push(ratatui::text::Span::styled(format!("  {detail}"),style(p.dim,bg))); }
            frame.render_widget(ratatui::widgets::Paragraph::new(ratatui::text::Line::from(spans)),label_area);
            if kind_width>0 { line(frame.buffer_mut(),Rect::new(at.right()-kind_width,at.y,kind_width,1),kind,style(p.accent,bg).add_modifier(if group {Modifier::UNDERLINED}else{Modifier::empty()})); }
        }
        geometry.completion = popup;
        geometry.completion_first = first;
        let Some(preview) = c.documentation_preview() else { return };
        let right = area.right().saturating_sub(popup.right());
        let left = popup.x.saturating_sub(area.x);
        let (dx, cols, stacked) = if right >= 12 { (popup.right(), right.min(60), false) } else if left >= 12 { (popup.x-left.min(60),left.min(60),false) } else { (area.x,area.width,true) };
        if cols==0 {return;}
        let Some(view)=state.view(c.tab) else{return};
        let layout = self.layout.completion_doc_layout.as_ref().filter(|l|Arc::ptr_eq(&l.preview,preview)&&l.width==cols).cloned()
            .unwrap_or_else(||Arc::new(MarkdownLayout::doc(preview.clone(),cols,view.snapshot())));
        let height = layout.rows.len().min((area.height as usize/2).max(1)) as u16;
        let top = if self.layout.completion_doc_layout.as_ref().is_some_and(|l|Arc::ptr_eq(&l.preview,preview)) {self.layout.completion_doc_top}else{0};
        let top = top.min(layout.rows.len().saturating_sub(height as usize));
        let dy = if stacked { if popup.bottom().saturating_add(height)<=area.bottom(){popup.bottom()}else{popup.y.saturating_sub(height)} }else{popup.y.min(area.bottom().saturating_sub(height))};
        let rect=Rect::new(dx,dy,cols,height);
        frame.render_widget(Clear,rect); fill(frame.buffer_mut(),rect,style(p.fg,p.bg));
        let mut doc_geometry=PaneGeometry{text:rect,preview_top:top,..Default::default()};
        draw_markdown(frame.buffer_mut(),&mut doc_geometry,None,&layout,p);
        geometry.completion_doc=rect; geometry.completion_doc_top=top; geometry.completion_doc_rows=layout.rows.len(); geometry.completion_doc_layout=Some(layout);

    }

    /// The quick fixes: under the caret's row (above it without room), scrolled to the selection; actions that are
    /// not applied are dim, and the selected one's reason shows on a last row.
    fn draw_code_actions(&self, frame: &mut ratatui::Frame, geometry: &mut Geometry, p: &Palette) {
        let state = self.session.state();
        let Some(c) = state.code_actions() else { return };
        let area = frame.area();
        let Some(pane) = geometry.panes.iter().find(|g| state.shown(g.pane).is_some_and(|t| t.id() == c.tab)) else { return };
        let Some((at_line, caret)) = line_byte(state, c.tab, c.caret()) else { return };
        let at_line = Some(at_line);
        let Some((x, y)) = pane.hits.iter().filter(|h| Some(h.line) == at_line && h.byte <= caret).max_by_key(|h| h.byte).map(|h| (h.x, h.y))
            .or_else(|| pane.hits.iter().find(|h| Some(h.line) == at_line).map(|h| (h.x, h.y))) else { return };
        let reason = c.actions.get(c.selected).and_then(|a| a.unavailable.as_deref());
        let n = c.actions.len();
        let below = area.bottom().saturating_sub(y + 1);
        let room = (below.max(y.saturating_sub(area.y)) as usize).saturating_sub(usize::from(reason.is_some()));
        let shown = n.min(COMPLETION_ROWS).min(room);
        if shown == 0 || area.width == 0 { return; }
        let first = c.selected.saturating_sub(shown - 1).min(n - shown);
        let label = |a: &code_core::session::CodeAction| format!(" {}{} ", if a.preferred { "★ " } else { "" }, a.title);
        let width = (c.actions.iter().skip(first).take(shown).map(|a| label(a).width()).chain(reason.map(|r| r.width() + 2)).max().unwrap_or(1) as u16).min(area.width).min(72);
        let height = shown as u16 + u16::from(reason.is_some());
        let top = if below >= height { y + 1 } else { y.saturating_sub(height) };
        let left = x.min(area.right().saturating_sub(width));
        let popup = Rect::new(left, top, width, shown as u16);
        frame.render_widget(Clear, Rect::new(left, top, width, height));
        for (i, a) in c.actions.iter().enumerate().skip(first).take(shown) {
            let bg = if i == c.selected { p.menu_selected(p.status_bg) } else { p.status_bg };
            let at = row(popup, (i - first) as u16);
            fill(frame.buffer_mut(), at, style(p.fg, bg));
            line(frame.buffer_mut(), at, &code_core::chrome::ellipsize(&label(a), width as usize), style(if a.unavailable.is_some() { p.dim } else { p.fg }, bg));
        }
        if let Some(reason) = reason {
            let at = Rect::new(left, popup.bottom(), width, 1);
            fill(frame.buffer_mut(), at, style(p.dim, p.status_bg));
            line(frame.buffer_mut(), at, &code_core::chrome::ellipsize(&format!(" {reason}"), width as usize), style(p.dim, p.status_bg));
        }
        geometry.code_actions = popup;
        geometry.code_actions_first = first;
    }

    /// Parameter information: above the caret's row (under it without room), the active parameter marked with the
    /// selection colour, then the overload count and the documentation.
    fn draw_signature(&self, frame: &mut ratatui::Frame, geometry: &mut Geometry, p: &Palette) {
        let state = self.session.state();
        let Some(h) = state.signature_help() else { return };
        let Some(sig) = h.active_signature() else { return };
        let area = frame.area();
        let Some(pane) = geometry.panes.iter().find(|g| state.shown(g.pane).is_some_and(|t| t.id() == h.tab)) else { return };
        let Some((at_line, caret)) = line_byte(state, h.tab, h.caret()) else { return };
        let at_line = Some(at_line);
        let Some((x, y)) = pane.hits.iter().filter(|hit| Some(hit.line) == at_line && hit.byte <= caret).max_by_key(|hit| hit.byte).map(|hit| (hit.x, hit.y))
            .or_else(|| pane.hits.iter().find(|hit| Some(hit.line) == at_line).map(|hit| (hit.x, hit.y))) else { return };
        if area.width < 3 || area.height == 0 { return; }
        let cols = area.width.min(80);
        let mut lines: Vec<(String, Option<std::ops::Range<usize>>, bool)> = vec![(sig.label.clone(), sig.active_parameter.map(|i| sig.parameters[i].label.clone()).filter(|r| !r.is_empty()), false)];
        if h.signatures.len() > 1 { lines.push((format!("{} of {} signatures", h.active + 1, h.signatures.len()), None, true)); }
        if let Some(doc) = sig.active_parameter.and_then(|i| sig.parameters[i].documentation.as_deref()) { lines.extend(wrap(doc, cols.saturating_sub(2) as usize, 3).into_iter().map(|l| (l, None, false))); }
        if let Some(doc) = sig.documentation.as_deref() { lines.extend(wrap(doc, cols.saturating_sub(2) as usize, 3).into_iter().map(|l| (l, None, true))); }
        let width = (lines.iter().map(|l| l.0.width() + 2).max().unwrap_or(1) as u16).min(cols);
        let above = y.saturating_sub(area.y);
        let below = area.bottom().saturating_sub(y + 1);
        let shown = (lines.len() as u16).min(above.max(below));
        if shown == 0 { return; }
        let top = if above >= shown { y - shown } else { y + 1 };
        let rect = Rect::new(x.min(area.right().saturating_sub(width)), top, width, shown);
        frame.render_widget(Clear, rect);
        for (i, (text, active, dim)) in lines.iter().enumerate().take(shown as usize) {
            let at = row(rect, i as u16);
            fill(frame.buffer_mut(), at, style(p.fg, p.status_bg));
            line(frame.buffer_mut(), at, &format!(" {text}"), style(if *dim { p.dim } else { p.fg }, p.status_bg));
            // The active parameter: its cells take the selection colour (and keep their text), not colour alone.
            if let Some((before, param)) = active.as_ref().and_then(|r| Some((text.get(..r.start)?, text.get(r.clone())?))) {
                let start = at.x + 1 + before.width() as u16;
                let len = param.width() as u16;
                for cx in start..(start + len).min(at.right()) {
                    let cell = &mut frame.buffer_mut()[(cx, at.y)];
                    cell.set_style(style(p.fg, p.selected_bg).add_modifier(ratatui::style::Modifier::UNDERLINED));
                }
            }
        }
        geometry.signature = rect;
    }

    pub fn draw(&mut self, frame: &mut ratatui::Frame) {
        self.show_documentation();
        for pane in 0..2 { self.session.dispatch(Command::SetNativeContext { pane, context: 1 }); }
        self.source_cache.borrow_mut().begin(self.session.state());
        let screen = frame.area();
        let palette = **self.session.state().palette();
        let p = &palette;
        let mut geometry = Geometry::default();
        fill(frame.buffer_mut(), screen, style(p.fg, p.bg));
        if screen.is_empty() {
            self.layout = geometry;
            if let Some(modal) = &mut self.modal { modal.top = 0; }
            for command in self.source_cache.borrow_mut().finish() { self.source_redraw |= self.session.dispatch(command).repaint; }
            self.sync_prompts();
            return;
        }
        let area = self.draw_agents(frame, &mut geometry, screen, p);
        self.draw_toolbar(frame, &mut geometry, row(area, 0), p);
        let mut body = Rect::new(
            area.x,
            area.y.saturating_add(1),
            area.width,
            area.height.saturating_sub(1 + u16::from(area.height >= 2)),
        );
        self.draw_activity(frame, &mut geometry, &mut body, p);
        self.draw_terminals(frame, &mut geometry, &mut body, p);
        // A browser with no document uses the available cells; a focused virtual tree also remains
        // usable below the usual split threshold. Opening a member returns narrow windows to text.
        let archive_browser = !self.session.state().archive_tree().rows().is_empty()
            && (self.session.state().active().is_none() || area.width < 36 && self.focus == Focus::Tree
                && self.session.state().tree_rows().nth(self.tree_at).is_some_and(|row| self.session.state().archive_tree().is_virtual(&row.path)));
        let tree_width =
            if self.tree_shown && self.session.state().shows_explorer() && archive_browser { body.width }
            else if self.tree_shown && self.session.state().shows_explorer() && area.width >= 36 {
                let dragged = self.explorer_drag.or_else(|| self.session.state().layout().explorer_columns.map(|w| w.min(u32::from(u16::MAX)) as u16));
                dragged.map_or((area.width / 4).clamp(16, 32), |w| w.clamp(12, area.width - 24))
            } else {
                0
            };
        geometry.tree = Rect::new(body.x, body.y, tree_width, body.height);
        let main = Rect::new(
            body.x + tree_width,
            body.y,
            body.width.saturating_sub(tree_width),
            body.height,
        );
        // A third of the height, or the share dragged or remembered (shared with the GUI); the text keeps 3 rows.
        let results_height = if self.session.state().results().is_some() && main.height >= 6 {
            match self.results_drag.or(self.session.state().layout().results_permille) {
                Some(k) => (((u32::from(main.height) * k + 500) / 1000) as u16).max(4).min(main.height.saturating_sub(3).max(4)),
                None => (main.height / 3).max(4),
            }
        } else {
            0
        };
        geometry.results = Rect::new(
            main.x,
            main.bottom().saturating_sub(results_height),
            main.width,
            results_height,
        );
        let reading = Rect::new(
            main.x,
            main.y,
            main.width,
            main.height.saturating_sub(results_height),
        );
        geometry.reading = reading;
        // The first pane's share, as dragged or remembered (shared with the GUI); each pane keeps a few cells.
        let share = self.split_drag.or(self.session.state().layout().split_permille).map_or(500, |k| k.clamp(100, 900));
        let cut = |len: u16| ((u32::from(len) * share + 500) / 1000) as u16;
        let panels = match self.session.state().split() {
            Some(Split::Columns) => {
                let half = cut(reading.width).clamp(reading.width.min(12), reading.width.saturating_sub(12).max(reading.width.min(12)));
                // The first pane's last column is the divider (and the boundary to drag).
                geometry.divider = Rect::new(reading.x + half.saturating_sub(1), reading.y, u16::from(half > 1), reading.height);
                vec![
                    Rect::new(reading.x, reading.y, half.saturating_sub(u16::from(half > 1)), reading.height),
                    Rect::new(
                        reading.x + half,
                        reading.y,
                        reading.width - half,
                        reading.height,
                    ),
                ]
            }
            Some(Split::Rows) => {
                let half = cut(reading.height).clamp(reading.height.min(4), reading.height.saturating_sub(4).max(reading.height.min(4)));
                vec![
                    Rect::new(reading.x, reading.y, reading.width, half),
                    Rect::new(
                        reading.x,
                        reading.y + half,
                        reading.width,
                        reading.height - half,
                    ),
                ]
            }
            None => vec![reading],
        };
        // Resize commands own view clamping and wrap state in the core.
        for (pane, rect) in panels.iter().copied().enumerate() {
            let (text, _) = text_area(&self.session, pane as u8, rect);
            if self
                .layout
                .panes
                .get(pane)
                .is_none_or(|old| (old.text.width, old.text.height) != (text.width, text.height))
            {
                self.dispatch(Command::SetTextSize {
                    pane: pane as u8,
                    cols: text.width as usize,
                    rows: text.height as usize,
                });
            }
        }
        // The explorer's last column is its edge, drawn as the split's divider is: the cell to drag.
        let edge = u16::from(geometry.tree.width >= 2);
        let listing = Rect { width: geometry.tree.width - edge, ..geometry.tree };
        self.draw_tree(frame, listing, p);
        if edge == 1 {
            for y in geometry.tree.top()..geometry.tree.bottom() {
                frame.buffer_mut()[(listing.right(), y)].set_symbol("│").set_style(style(p.border, p.bg));
            }
            // The explorer's scrollbar, on that edge below the title row.
            let visible = listing.height.saturating_sub(1);
            lenz_terminal_ui::scroll_thumb(frame.buffer_mut(), listing.right(), listing.y + 1.min(listing.height), visible, (self.session.state().tree_rows().count(), self.tree_top, usize::from(visible)), style(p.fg, p.bg));
        }
        if listing.width >= 3 && listing.height > 0 {
            let rect = Rect::new(listing.right() - 3, listing.y, 3, 1);
            geometry
                .controls
                .push((code_core::session::CommandId::LocateFile, rect));
            line(
                frame.buffer_mut(),
                rect,
                " ◎ ",
                style(
                    if self
                        .session
                        .disabled(code_core::session::CommandId::LocateFile)
                        .is_none()
                    {
                        p.fg
                    } else {
                        p.dim
                    },
                    p.header_bg,
                ),
            );
        }
        geometry.tree.y = geometry
            .tree
            .y
            .saturating_add(u16::from(geometry.tree.height > 0));
        geometry.tree.height = geometry.tree.height.saturating_sub(1);
        for (pane, rect) in panels.into_iter().enumerate() {
            if self.session.state().focused_pane() == pane as u8 && self.session.state().shown(pane as u8).is_some_and(|tab| self.session.state().csv(tab.id()).is_some()) {
                let (area, _) = text_area(&self.session, pane as u8, rect);
                self.session.dispatch(Command::Csv(code_core::csv::Command::Size { rows: area.height.saturating_sub(2) as usize, columns: usize::from(area.width / 18).max(1) }));
            }
            let mut pane = draw_pane(frame, self, pane as u8, rect, p);
            #[cfg(feature = "ai")]
            self.draw_walk(frame.buffer_mut(), &mut pane, rect, p);
            draw_file_toggle(frame, self, &mut pane, p);
            draw_scrollbar(frame.buffer_mut(), self, &pane, p);
            geometry.panes.push(pane);
        }
        for pane in &geometry.panes {
            geometry.controls.extend(pane.controls.iter().copied());
            if pane.preview
                && let Some(tab) = self.session.state().shown(pane.pane)
                && let Some(view) = self.session.state().view(tab.id())
            {
                self.preview_scroll.insert(tab.id(), (crate::app::PreviewSource::new(&view), pane.preview_top));
            }
        }
        #[cfg(feature = "ai")]
        self.draw_canvases(frame, &mut geometry, p);
        for y in geometry.divider.top()..geometry.divider.bottom() {
            frame.buffer_mut()[(geometry.divider.x, y)].set_symbol("│").set_style(style(p.border, p.bg));
        }
        let results_area = geometry.results;
        self.draw_results(frame, &mut geometry, results_area, p);
        geometry.results_panel = geometry.results;
        let list_width = self.results_list_width(geometry.results.width);
        geometry.results_divider = (list_width < geometry.results.width).then_some(geometry.results.x + list_width);
        geometry.results.width = list_width;
        geometry.results.y = geometry
            .results
            .y
            .saturating_add(u16::from(geometry.results.height > 0));
        geometry.results.height = geometry.results.height.saturating_sub(1);
        if area.height >= 2 {
            self.draw_status(frame, &mut geometry, row(area, area.height - 1), p);
        }
        if self.session.state().terminal().focused() && self.modal.is_none()
            && let panel = geometry.panel(self.session.state().terminal().panel())
            && let Some(screen) = panel.frame.as_ref()
            && let Some((row, column)) = screen.cursor
            && row < panel.cells.height as usize && column < panel.cells.width as usize {
            frame.set_cursor_position((panel.cells.x + column as u16, panel.cells.y + row as u16));
        }
        if self.modal.is_some() {
            self.draw_modal(frame, &mut geometry, p);
        } else if let Some(doc) = self.session.state().documentation() {
            let popup = centered(
                screen,
                screen.width.saturating_sub(4).min(88),
                screen.height.saturating_sub(4).min(24),
            );
            frame.render_widget(Clear, popup);
            frame.render_widget(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(color(p.border)))
                    .title(format!(" {} · Esc closes ", doc.title))
                    .title_style(style(p.fg, p.status_bg).add_modifier(Modifier::BOLD))
                    .style(style(p.fg, p.status_bg)),
                popup,
            );
            frame.render_widget(
                Paragraph::new(doc.preview.doc.text.as_str())
                    .wrap(Wrap { trim: false })
                    .style(style(p.fg, p.status_bg)),
                inner(popup),
            );
        } else {
            self.draw_signature(frame, &mut geometry, p);
            self.draw_completion(frame, &mut geometry, p);
            self.draw_code_actions(frame, &mut geometry, p);
        }
        self.layout = geometry;
        for command in self.source_cache.borrow_mut().finish() { self.source_redraw |= self.session.dispatch(command).repaint; }
        self.sync_prompts();
    }

    fn draw_toolbar(&self, frame: &mut ratatui::Frame, geometry: &mut Geometry, area: Rect, p: &Palette) {
        fill(frame.buffer_mut(), area, style(p.fg, p.header_bg));
        let menu = " ☰ Menu ";
        let width = (menu.width() as u16).min(area.width);
        let rect = Rect::new(area.x, area.y, width, 1);
        let open = self
            .modal
            .as_ref()
            .is_some_and(|m| matches!(m.kind, Prompt::Menu(_)));
        let st = style(p.fg, if open { p.selected_bg } else { p.header_bg }).add_modifier(Modifier::BOLD);
        fill(frame.buffer_mut(), rect, st);
        line(
            frame.buffer_mut(),
            rect,
            &code_core::chrome::ellipsize(menu, width as usize),
            st,
        );
        geometry.app_menu = rect;
        let mut x = rect.right().saturating_add(1);
        for (id, label) in self.session.toolbar() {
            let label = if id == CommandId::GitBranches { self.session.branch_label().unwrap_or_else(|| label.into()) } else { label.into() };
            let room = area.right().saturating_sub(x);
            if room < 3 { break; }
            let label = code_core::chrome::ellipsize(&label, room.saturating_sub(2) as usize);
            let width = (label.width() + 2) as u16;
            if width > area.right().saturating_sub(x) {
                break;
            }
            let rect = Rect::new(x, area.y, width, 1);
            let disabled = self.session.disabled(id).is_some();
            let active = id == CommandId::ToggleExplorer && self.tree_shown;
            let bg = if active { p.selected_bg } else { p.header_bg };
            let st = style(if disabled { p.dim } else { p.fg }, bg).add_modifier(if active {
                Modifier::BOLD | Modifier::UNDERLINED
            } else {
                Modifier::empty()
            });
            fill(frame.buffer_mut(), rect, st);
            line(frame.buffer_mut(), rect, &format!(" {label} "), st);
            geometry.controls.push((id, rect));
            x = rect.right().saturating_add(1);
        }
    }

    fn draw_status(&self, frame: &mut ratatui::Frame, geometry: &mut Geometry, area: Rect, p: &Palette) {
        fill(frame.buffer_mut(), area, style(p.fg, p.status_bg));
        let commands = if area.width >= 120 { " F10 Commands " } else { " F10 " };
        let commands_width = (commands.width() as u16).min(area.width);
        let commands_rect = Rect::new(area.right() - commands_width, area.y, commands_width, 1);
        line(
            frame.buffer_mut(),
            commands_rect,
            &code_core::chrome::ellipsize(commands, commands_width as usize),
            style(p.fg, p.status_bg).add_modifier(Modifier::UNDERLINED),
        );
        geometry.command_menus.push(commands_rect);
        if self.focus == Focus::Tree && let Some(row) = self.session.state().tree_rows().nth(self.tree_at)
            && let Some(hint) = self.session.state().archive_tree().hint(&row.path) {
            let message = if area.width >= 80 {
                self.session.state().archive_tree().display_path(&row.path).map_or_else(|| hint.to_owned(), |path| format!("{hint} · {path}"))
            } else { hint.to_owned() };
            let rect = Rect::new(area.x, area.y, area.width.saturating_sub(commands_width), 1);
            line(frame.buffer_mut(), rect, &code_core::chrome::ellipsize(&message, rect.width as usize), style(p.fg, p.status_bg));
            return;
        }
        // A host (Lenz SQL) presents its own status: no log item.
        let log_width = if self.session.state().plain() { 0 } else { 10.min(area.width.saturating_sub(commands_width)) };
        let log_rect = Rect::new(commands_rect.x.saturating_sub(log_width), area.y, log_width, 1);
        if log_width > 0 {
            line(frame.buffer_mut(), log_rect, &format!("Logs ({})", self.session.state().activity_log().len()), style(p.accent, p.status_bg));
            geometry.controls.push((CommandId::ToggleActivityLog, log_rect));
        }
        // "Details" left of the log: Status Details (Shift+F2), named where it can be found; narrow terminals keep the
        // key and the menus.
        let details_width = if area.width >= 120 { 8u16 } else { 0 };
        let details_rect = Rect::new(log_rect.x.saturating_sub(details_width), area.y, details_width, 1);
        if details_width > 0 {
            line(frame.buffer_mut(), details_rect, "Details ", style(p.accent, p.status_bg));
            geometry.controls.push((CommandId::StatusDetails, details_rect));
        }
        // "Results (4)" left of the details while the results panel is hidden; a click shows it again.
        let hidden = self.session.hidden_results_label().map(|label| format!("{label} ")).unwrap_or_default();
        let results_width = (hidden.width() as u16).min(area.width.saturating_sub(commands_width + log_width + details_width) / 3);
        let results_rect = Rect::new(details_rect.x.saturating_sub(results_width), area.y, results_width, 1);
        if results_width > 0 {
            line(frame.buffer_mut(), results_rect, &code_core::chrome::ellipsize(&hidden, results_width as usize), style(p.accent, p.status_bg));
            geometry.controls.push((CommandId::ToggleResults, results_rect));
        }
        let available = area.width.saturating_sub(commands_width + log_width + details_width + results_width);
        let state = self.session.state();
        let (server_label, server_action) = self.session.language_server_control();
        let lsp = if server_label.is_empty() { String::new() } else { format!(" {server_label} [F2] ") };
        let sql = self.session.sql_dialect_label().map(|label| format!(" {label} ")).unwrap_or_default();
        let save_notice = area.width < 60 && state.active().and_then(|tab| state.view(tab.id()))
            .is_some_and(|view| view.save_status().message().is_some());
        let position = match self.independent_view {
            Some((index, count)) => format!(
                " {} · View {index}/{count} ",
                self.session.status_position()
            ),
            None => format!(" {} ", self.session.status_position()),
        };
        let position_width = if save_notice { 0 } else { (position.width() as u16).min(available / 2) };
        let position_rect = Rect::new(area.x, area.y, position_width, 1);
        line(
            frame.buffer_mut(),
            position_rect,
            &code_core::chrome::ellipsize(&position, position_width as usize),
            style(p.fg, p.status_bg),
        );
        // The position opens Go to Line, as in the GUI.
        if position_width > 0 && !position.trim().is_empty() {
            geometry.controls.push((CommandId::GoToLine, position_rect));
        }
        let available = available.saturating_sub(position_width);
        let lsp_width = if save_notice { 0 } else { (lsp.width() as u16).min(available / 2) };
        let lsp_rect = Rect::new(position_rect.right(), area.y, lsp_width, 1);
        let attention = state.provider().is_some_and(|v| {
            matches!(
                v.status,
                code_core::semantics::Status::Missing(_)
                    | code_core::semantics::Status::Failed(_)
                    | code_core::semantics::Status::Disabled
                    | code_core::semantics::Status::Restricted(_)
            )
        });
        line(
            frame.buffer_mut(),
            lsp_rect,
            &code_core::chrome::ellipsize(&lsp, lsp_width as usize),
            style(if attention { p.error } else { p.accent }, p.status_bg)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        );
        if !state.hidden(server_action) { geometry.controls.push((server_action, lsp_rect)); }
        // The SQL dialect the file is written for, including "not set": never assumed, always visible.
        let sql_width = if save_notice { 0 } else { (sql.width() as u16).min(available.saturating_sub(lsp_width) / 2) };
        let sql_rect = Rect::new(lsp_rect.right(), area.y, sql_width, 1);
        if sql_width > 0 {
            line(
                frame.buffer_mut(),
                sql_rect,
                &code_core::chrome::ellipsize(&sql, sql_width as usize),
                // A host's warning about the active file (Lenz SQL's Production connections) colours it.
                style(if state.host_warns_active() { p.error } else { p.accent }, p.status_bg).add_modifier(Modifier::UNDERLINED),
            );
            if !state.hidden(CommandId::SqlDialect) { geometry.controls.push((CommandId::SqlDialect, sql_rect)); }
        }
        // "Restricted" while the open folder is not trusted (Lenz runs no code from it), in the message's room: a click
        // opens the folder-trust dialog.
        let restricted = self.session.restricted_label().map(|label| format!(" {label} ")).unwrap_or_default();
        let restricted_width = (restricted.width() as u16).min(results_rect.x.saturating_sub(sql_rect.right()) / 2);
        let restricted_rect = Rect::new(results_rect.x.saturating_sub(restricted_width), area.y, restricted_width, 1);
        if restricted_width > 0 {
            line(frame.buffer_mut(), restricted_rect, &code_core::chrome::ellipsize(&restricted, restricted_width as usize), style(p.error, p.status_bg).add_modifier(Modifier::BOLD));
            geometry.controls.push((CommandId::FolderTrust, restricted_rect));
        }
        // The agent in Lenz's terminal: a click does what it needs next. Cut short it would say nothing, so in a
        // narrow terminal it is the first to make room, and only what waits for the user comes before the message.
        let room = restricted_rect.x.saturating_sub(sql_rect.right());
        let claude = self.session.claude_status().zip(self.session.claude_click()).filter(|(status, _)| status.label().width() as u16 + 2 <= if status.waits() { room } else { room / 2 });
        let claude_width = claude.map_or(0, |(status, _)| status.label().width() as u16 + 2);
        let claude_rect = Rect::new(restricted_rect.x.saturating_sub(claude_width), area.y, claude_width, 1);
        if let Some((status, id)) = claude {
            line(frame.buffer_mut(), claude_rect, &format!(" {} ", status.label()),
                style(if status.waits() { p.accent } else { p.fg }, p.status_bg).add_modifier(Modifier::UNDERLINED));
            geometry.controls.push((id, claude_rect));
        }
        let message_rect = Rect::new(
            sql_rect.right(),
            area.y,
            claude_rect.x.saturating_sub(sql_rect.right()),
            1,
        );
        let message = self.session.status_message();
        // A terminal has no pointer hover: with nothing more specific to say, the caret line's test run control does.
        let message = if message.is_empty() { self.session.caret_test_tooltip().or_else(|| self.session.caret_hierarchy_tooltip()).unwrap_or(message) } else { message };
        line(
            frame.buffer_mut(),
            message_rect,
            &code_core::chrome::ellipsize(&format!(" {message}"), message_rect.width as usize),
            style(p.fg, p.status_bg),
        );
        // A cell is a control only while it says something; blank space between cells does nothing.
        if !message.is_empty() {
            geometry.controls.push((CommandId::StatusDetails, message_rect));
        }
    }

    fn draw_tree(&mut self, frame: &mut ratatui::Frame, area: Rect, p: &Palette) {
        if area.is_empty() {
            return;
        }
        fill(frame.buffer_mut(), area, style(p.fg, p.sidebar_bg));
        let state = self.session.state();
        let archive = state.project().is_none() || state.tree_rows().nth(self.tree_at).is_some_and(|row| state.archive_tree().is_virtual(&row.path));
        let title = state.explorer_search().label().or_else(|| if archive { state.archive_tree().title() } else { None }).map(std::borrow::Cow::Owned)
            .unwrap_or_else(|| state.project().map(|p| p.root().file_name().unwrap_or_default().to_string_lossy()).unwrap_or_else(|| "Files".into()));
        line(
            frame.buffer_mut(),
            area,
            &format!(
                " {}",
                Icon::FolderOpen.label(
                    self.nerd_icons(),
                    &title
                )
            ),
            style(
                if self.focus == Focus::Tree {
                    p.accent
                } else {
                    p.fg
                },
                p.header_bg,
            )
            .add_modifier(Modifier::BOLD),
        );
        // A moved highlight comes into view; a wheel-scrolled view keeps it where it is.
        let rows = self.session.state().tree_rows();
        let (len, height) = (rows.clone().count(), area.height.saturating_sub(1) as usize);
        let moved = self.tree_at.min(len.saturating_sub(1)) != self.tree_seen;
        self.tree_at = self.tree_at.min(len.saturating_sub(1));
        self.tree_top = lenz_content::tree::scroll(self.tree_top, self.tree_at, len, height, moved);
        self.tree_seen = self.tree_at;
        let state = self.session.state();
        let visible: Vec<_> = rows.enumerate().skip(self.tree_top).take(height)
            .map(|(i, entry)| (i, entry, state.explorer_search().ranges(&entry.name).collect::<Vec<_>>())).collect();
        // At the row's end, right to left: the Compare Selected check, the Git status letter (its color is extra), the
        // unsaved-draft mark and the problems mark.
        let painted = visible.iter().map(|(i, entry, highlight)| {
            let marked = state.tree_marks().contains(&entry.path);
            lenz_content::tree::Row {
                id: &entry.path,
                depth: entry.depth,
                label: &entry.name,
                icon: match entry.dir {
                    Some(open) => lenz_content::file_icons::folder(open),
                    None => lenz_content::file_icons::file(&entry.name),
                },
                expanded: entry.dir,
                tone: state.row_tone(entry).color(p),
                highlight,
                selected: *i == self.tree_at,
                marked,
                ends: [
                    marked.then_some(("✓", p.fg)),
                    state.row_status(entry).map(|s| (s.letter(), s.color(p))),
                    state.row_dirty(entry).then_some(("●", p.accent)),
                    (state.row_problem_count(entry) > 0).then_some(("•", p.error)),
                ],
                disabled: None,
            }
        });
        let list = Rect::new(area.x, area.y + 1, area.width, area.height - 1);
        lenz_terminal_ui::tree::paint(frame.buffer_mut(), list, painted, p, self.focus == Focus::Tree, self.nerd_icons());
        #[cfg(feature = "ai")]
        {
            let counts: Vec<_> = visible.iter().zip(list.y..).filter_map(|((i, entry, _), y)| {
                let steps = Some(state.walk_steps(&entry.path)).filter(|steps| *steps > 0)?;
                let marks = [state.tree_marks().contains(&entry.path), state.row_status(entry).is_some(), state.row_dirty(entry), state.row_problem_count(entry) > 0].into_iter().filter(|mark| *mark).count();
                let name = 3 + 2 * entry.depth.min(20) + lenz_content::file_icons::file(&entry.name).label(self.nerd_icons(), &entry.name).width();
                let ground = if *i == self.tree_at && self.focus == Focus::Tree { p.selected_bg } else if state.tree_marks().contains(&entry.path) { p.fold_bg } else { p.sidebar_bg };
                Some((Rect { y, height: 1, ..list }, (steps, marks, name), ground))
            }).collect();
            if !counts.is_empty() {
                let look = code_core::agent::canvas::hues::Look::new(&self.inks(p));
                for (row, of, ground) in counts { walk::count(frame.buffer_mut(), &look, row, of, ground); }
            }
        }
    }

    /// The results list's width in a panel `width` wide: a share of it while the preview sits beside the list (64
    /// columns or more), half unless its line was dragged; else all of it.
    fn results_list_width(&self, width: u16) -> u16 {
        let beside = width >= 64 && self.session.state().results().is_some_and(|r| r.preview().is_some());
        if !beside { return width; }
        let share = self.results_list_drag.or(self.session.state().layout().results_list_permille).map_or(500, |k| k.clamp(150, 850));
        (u32::from(width) * share / 1000) as u16
    }

    fn draw_results(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, area: Rect, p: &Palette) {
        if area.is_empty() {
            return;
        }
        let Some(results) = self.session.state().results() else {
            return;
        };
        fill(frame.buffer_mut(), area, style(p.fg, p.sidebar_bg));
        // What was asked in bold, then what was found; the keys at the right when they fit.
        let header = self.session.results_header().unwrap_or_default();
        let title = format!(" {}", header.title);
        let head = Icon::Search.label(self.nerd_icons(), &title);
        let title_fg = if header.error { p.error } else if self.focus == Focus::Results { p.accent } else { p.fg };
        fill(frame.buffer_mut(), Rect::new(area.x, area.y, area.width, 1), style(p.fg, p.header_bg));
        line(frame.buffer_mut(), area, &head, style(title_fg, p.header_bg).add_modifier(Modifier::BOLD));
        let detail_x = area.x.saturating_add(head.width() as u16 + 2);
        // The buttons at the right, over a narrow heading's text; the keys left of them when they fit.
        let mut right = area.right();
        for (id, label) in self.session.results_controls().into_iter().rev() {
            let width = (label.width() as u16 + 2).min(right.saturating_sub(area.x));
            if width == 0 { break; }
            right -= width;
            let rect = Rect::new(right, area.y, width, 1);
            line(frame.buffer_mut(), rect, &format!(" {label} "), style(p.accent, p.header_bg));
            geometry.controls.push((id, rect));
        }
        // The found count and progress up to the buttons, ending in `…` when cut.
        let room = right.saturating_sub(detail_x + 1) as usize;
        if room > 0 {
            let mut detail = header.detail.clone();
            if detail.width() > room {
                let mut used = 0;
                detail = detail.chars().take_while(|c| { used += unicode_width::UnicodeWidthChar::width(*c).unwrap_or(0); used < room }).collect();
                detail.push('…');
            }
            line(frame.buffer_mut(), Rect::new(detail_x, area.y, room as u16, 1), &detail, style(p.dim, p.header_bg));
        }
        let hint_w = header.hint.width() as u16 + 1;
        if detail_x + header.detail.width() as u16 + 3 + hint_w <= right {
            line(frame.buffer_mut(), Rect::new(right - hint_w, area.y, hint_w, 1), &header.hint, style(p.dim, p.header_bg));
        }
        let list_width = self.results_list_width(area.width);
        let list = Rect::new(
            area.x,
            area.y + 1,
            list_width,
            area.height.saturating_sub(1),
        );
        clamp_moved(
            &mut self.results_at,
            &mut self.results_top,
            &mut self.results_seen,
            results.rows().len(),
            list.height as usize,
        );
        let grouped = results.grouped();
        for (i, entry) in results
            .rows()
            .iter()
            .enumerate()
            .skip(self.results_top)
            .take(list.height as usize)
        {
            use code_core::search::Row;
            // The row's text, the part of it dimmed, and the matches emphasized (byte ranges of the text).
            let indent = "  ".repeat(results.row_depth(i).min(16));
            // A folder or file of the tree: its chevron, icon and name (as the explorer shows them), then how many
            // results it holds, dimmed.
            let nerd = self.nerd_icons();
            let node = |label: &str, icon: lenz_content::file_icons::Icon, open: bool, count: usize| {
                let head = format!(" {indent}{} {}", if open { "▾" } else { "▸" }, icon.label(nerd, label));
                let tail = format!("  {count}");
                (format!("{head}{tail}"), head.len()..head.len() + tail.len(), Vec::new())
            };
            let (text, dim, matches) = match entry {
                Row::Dir { label, count, open, .. } => node(&format!("{label}/"), lenz_content::file_icons::folder(*open), *open, *count),
                Row::File { path, count, open } => {
                    let name = results.file_label(path).0;
                    node(name, lenz_content::file_icons::file(name), *open, *count)
                }
                Row::Hit(h) => {
                    let Some(hit) = results.hits().get(*h) else { continue };
                    let call = results.call(*h).map_or(String::new(), |c| {
                        format!(
                            "{}{} ",
                            "  ".repeat(c.depth.min(16) as usize),
                            if c.fold == code_core::search::Fold::Closed { "▸" } else { "▾" }
                        )
                    });
                    // Under its file a line shows its number and its text without the indentation, every result on
                    // it emphasized; elsewhere its place comes first.
                    let prefix = if grouped { format!(" {indent}{:>4}  ", hit.line + 1) } else { format!(" {call}{}  ", results.location(*h).unwrap_or_default()) };
                    let stale = if results.is_stale(*h) { " [changed]" } else { "" };
                    // A long line starts a little before its match, after `…`, so the match is in view.
                    let full = hit.text.replace(['\t', '\r'], " ");
                    let indent = hit.indent().min(full.len());
                    let room = (list.width as usize).saturating_sub(prefix.len() + stale.len());
                    let start = code_core::search::clip_start(&full, indent, hit.range.clone(), room);
                    let ellipsis = if start > indent { "…" } else { "" };
                    let body = full.get(start..).unwrap_or_default();
                    let at = |b: usize| prefix.len() + ellipsis.len() + b.saturating_sub(start).min(body.len());
                    let matches = results.hits()[results.line_hits(*h)].iter()
                        .filter(|m| m.decl.is_none() && m.range.end <= m.text.len())
                        .map(|m| at(m.range.start)..at(m.range.end))
                        .collect();
                    (format!("{prefix}{ellipsis}{body}{stale}"), 0..prefix.len() + ellipsis.len(), matches)
                }
            };
            let r = row(list, (i - self.results_top) as u16);
            let bg = if i == self.results_at && self.focus == Focus::Results {
                p.selected_bg
            } else {
                p.sidebar_bg
            };
            fill(frame.buffer_mut(), r, style(p.fg, bg));
            line(frame.buffer_mut(), r, &text, style(p.fg, bg));
            // Recolour by display column: the dimmed part, then the matches.
            let column = |b: usize| r.x.saturating_add(text.get(..b).map_or(0, |t| t.width()) as u16);
            for (range, st) in std::iter::once((dim, style(p.dim, bg))).chain(matches.into_iter().map(|m| (m, style(p.fg, p.found_bg)))) {
                let (from, to) = (column(range.start).min(r.right()), column(range.end).min(r.right()));
                if from < to {
                    frame.buffer_mut().set_style(Rect::new(from, r.y, to - from, 1), st);
                }
            }
        }
        if list_width < area.width
            && let Some(preview) = results.preview()
        {
            let hit = results.hits().get(preview.index);
            // the line the pointer drags to share the width
            for y in list.y..list.bottom() {
                frame.buffer_mut()[(area.x + list_width, y)].set_symbol("│").set_style(style(p.border, p.sidebar_bg));
            }
            // The preview names its file and line; its rows start below that.
            let title = Rect::new(area.x + list_width + 1, list.y, area.width.saturating_sub(list_width + 1), list.height.min(1));
            line(frame.buffer_mut(), title, &results.location(preview.index).unwrap_or_default(), style(p.dim, p.sidebar_bg));
            let first = hit.map_or(0, |h| h.line.saturating_sub(list.height.saturating_sub(1) as usize / 2));
            let preview_area = Rect::new(
                area.x + list_width + 1,
                list.y + list.height.min(1),
                area.width.saturating_sub(list_width + 1),
                list.height.saturating_sub(1),
            );
            for (n, l) in (first..preview.doc.line_count())
                .take(preview_area.height as usize)
                .enumerate()
            {
                let bg = if hit.is_some_and(|h| h.line == l) {
                    p.found_bg
                } else {
                    p.bg
                };
                line(
                    frame.buffer_mut(),
                    row(preview_area, n as u16),
                    &format!("{:>4} ", l + 1),
                    style(p.fg, bg),
                );
                let shown = code_core::shown::shown_line(preview.doc.line(l), &[]);
                let spans = preview
                    .highlights()
                    .and_then(|parsed| parsed.spans(l..l + 1).pop())
                    .unwrap_or_default();
                for cell in source_cells(
                    &shown,
                    0..shown.text.len(),
                    0,
                    preview_area.width.saturating_sub(5) as usize,
                ) {
                    let fg = spans
                        .iter()
                        .find(|(range, _)| range.contains(&cell.byte))
                        .map_or(p.fg, |(_, capture)| p.syntax_color(*capture));
                    let selected = hit.is_some_and(|h| h.line == l && h.range.contains(&cell.byte));
                    frame.buffer_mut().set_stringn(
                        preview_area.x + 5 + cell.x,
                        preview_area.y + n as u16,
                        cell.text,
                        cell.width as usize,
                        style(fg, if selected { p.found_bg } else { p.bg }),
                    );
                }
            }
        }
    }

    /// Project search as a centered dialog: labelled fields, option toggles and a hint (or why the expression is
    /// refused), wrapping in a narrow terminal.
    /// The find box at the top right, below the toolbar and tabs, so the matches stay in view: the query row (the
    /// replace row's chevron, the query, the option toggles, the counter, previous, next, find in selection, close),
    /// the replace row when it is open (the replacement, Preserve Case, Replace, Replace All), and a footer with the
    /// hovered mark's tooltip, an invalid expression's reason, or the keys. Every mark is clickable.
    fn draw_find(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, p: &Palette) {
        let nerd = self.nerd_icons();
        let Some(modal) = &self.modal else { return };
        let find = self.session.state().active().and_then(|tab| tab.find());
        let open = self.session.replace_open();
        let screen = frame.area();
        let width = screen.width.min(72);
        let height = (3 + u16::from(open) + 1).min(screen.height.saturating_sub(2));
        let area = Rect::new(screen.right() - width, screen.y + 2.min(screen.height), width, height);
        geometry.modal = area;
        geometry.modal_rows = Rect::default();
        if area.width < 3 || area.height < 3 { return; }
        frame.render_widget(Clear, area);
        frame.render_widget(
            Block::default().borders(Borders::ALL).border_type(BorderType::Rounded)
                .border_style(Style::default().fg(color(if find.is_some_and(|f| f.error().is_some()) { p.error } else { p.border })))
                .style(style(p.fg, p.status_bg)),
            area,
        );
        let content = inner(area);
        let o = self.session.find_options();
        let counter = find.map(|f| f.counter()).unwrap_or_default();
        let problem = find.is_some_and(|f| f.error().is_some() || (!f.pending() && f.matches().is_empty() && !f.query().is_empty()));
        let layout = find_layout(content.width, &counter, nerd, open && content.height >= 3);
        let on = |id: CommandId| match id {
            CommandId::MatchCase => o.case,
            CommandId::WholeWord => o.word,
            CommandId::RegularExpression => o.regex,
            CommandId::FindInSelection => find.is_some_and(|f| f.scope().is_some()),
            CommandId::PreserveCase => self.session.preserve_case(),
            _ => false,
        };
        let mut fields = Vec::new();
        for (r, (text, field)) in [(&modal.input, layout.query), (&modal.secondary, layout.replace)].into_iter().enumerate() {
            let Some((x, w)) = field else { continue };
            let y = content.y + r as u16;
            if y >= content.bottom().saturating_sub(1) && r == 1 { continue; }
            let rect = Rect::new(content.x + x, y, w, 1);
            let active = modal.secondary_focus == (r == 1);
            let cursor = modal.editors[r].unwrap_or_else(|| if active { Self::field_cursor(modal) } else { Default::default() });
            fill(frame.buffer_mut(), rect, style(p.fg, p.bg));
            if text.is_empty() && !active {
                line(frame.buffer_mut(), rect, if r == 0 { "Find" } else { CommandId::ReplaceMatch.label() }, style(p.dim, p.bg));
            } else {
                lenz_terminal_ui::paint(frame, lenz_terminal_ui::Field { text, cursor, area: rect, active }, style(p.fg, p.bg), style(p.fg, p.selected_bg));
            }
            fields.push(rect);
        }
        let buf = frame.buffer_mut();
        geometry.find_marks.clear();
        for (id, x, w, r) in &layout.marks {
            let rect = Rect::new(content.x + x, content.y + r, *w, 1);
            if rect.y >= content.bottom() { continue; }
            let disabled = self.session.disabled(*id).is_some();
            let hovered = self.find_hover == Some(*id) && !disabled;
            let st = if on(*id) { style(p.accent, p.selected_bg).add_modifier(Modifier::BOLD) }
                else if hovered { style(p.fg, p.selected_bg) }
                else if disabled { style(p.border, p.status_bg) }
                else { style(p.fg, p.status_bg) };
            line(buf, rect, &find_mark(*id, open, nerd), st);
            geometry.find_marks.push((*id, rect));
        }
        if let Some((x, w)) = layout.counter {
            line(buf, Rect::new(content.x + x, content.y, w, 1), &counter, style(if problem { p.error } else { p.dim }, p.status_bg));
        }
        geometry.find_fields = fields;
        // The footer: the hovered mark's tooltip, else an invalid expression's reason, else the keys.
        if content.height >= 2 {
            let footer = self.find_hover.filter(|id| geometry.find_marks.iter().any(|(m, _)| m == id)).map(|id| self.session.find_terminal_tooltip(id))
                .or_else(|| find.and_then(|f| f.error()).map(str::to_owned))
                .unwrap_or_else(|| if modal.secondary_focus { FIND_HINT } else { FIND_QUERY_HINT }.to_owned());
            let tone = if find.is_some_and(|f| f.error().is_some()) && self.find_hover.is_none() { p.error } else { p.dim };
            line(frame.buffer_mut(), row(content, content.height - 1), &footer, style(tone, p.status_bg));
        }
    }

    fn draw_search(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, p: &Palette) {
        let Some(modal) = &self.modal else { return };
        let options = [
            CommandId::MatchCase,
            CommandId::WholeWord,
            CommandId::RegularExpression,
        ];
        let o = self.session.find_options();
        let on = [o.case, o.word, o.regex];
        let width = frame.area().width.saturating_sub(2).min(72);
        let inner_w = width.saturating_sub(4);
        let labels: Vec<(CommandId, String)> = options
            .into_iter()
            .zip(FindOption::ALL)
            .zip(on)
            .map(|((id, option), on)| {
                let mark = if on { "✓" } else { "○" };
                (id, format!(" {mark} {} {} ", option.symbol(), option.label()))
            })
            .collect();
        // Toggle rows: (row, x offset, width) per toggle, wrapping when the next does not fit.
        let (mut rows, mut x) = (0u16, 0u16);
        let mut placed = Vec::new();
        for (_, label) in &labels {
            let w = (label.width() as u16).min(inner_w);
            if x > 0 && x + w > inner_w {
                (rows, x) = (rows + 1, 0);
            }
            placed.push((rows, x, w));
            x += w + 2;
        }
        let refused = self.session.search_refusal(&modal.input);
        let hint = match &refused {
            Some(e) => format!("{e} — fix the expression to search"),
            None => "Enter search · Tab switch field · Alt+C/W/R options · Esc close".to_owned(),
        };
        let hint = wrap_text(&hint, inner_w.max(1) as usize);
        let toggles_y = 5;
        let hint_y = toggles_y + rows + 2;
        let height = hint_y + hint.len() as u16 + 3;
        let area = centered(frame.area(), width, height);
        geometry.modal = area;
        if area.is_empty() {
            return;
        }
        frame.render_widget(Clear, area);
        frame.render_widget(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(color(p.border)))
                .title(" Search in Project ")
                .title_style(
                    Style::default()
                        .fg(color(p.fg))
                        .add_modifier(Modifier::BOLD),
                )
                .style(style(p.fg, p.status_bg)),
            area,
        );
        let content = inner(area);
        let content = Rect::new(
            content.x.saturating_add(1),
            content.y,
            content.width.saturating_sub(2),
            content.height,
        );
        if content.is_empty() {
            return;
        }
        const LABEL: u16 = 7;
        let fields = [
            ("Find", &modal.input, "Text to search for"),
            ("Files", &modal.secondary, "All files — e.g. *.rs, src/, !*.test.ts"),
        ];
        for (i, (label, value, placeholder)) in fields.into_iter().enumerate() {
            let r = row(content, 1 + 2 * i as u16);
            let active = modal.secondary_focus == (i == 1);
            line(
                frame.buffer_mut(),
                r,
                label,
                if active {
                    style(p.accent, p.status_bg).add_modifier(Modifier::BOLD)
                } else {
                    style(p.dim, p.status_bg)
                },
            );
            let field = Rect::new(
                r.x + LABEL.min(r.width),
                r.y,
                r.width.saturating_sub(LABEL),
                r.height,
            );
            geometry.search_fields.push(field);
            fill(frame.buffer_mut(), field, style(p.fg, p.bg));
            let text_area = Rect::new(
                field.x.saturating_add(1),
                field.y,
                field.width.saturating_sub(2),
                field.height,
            );
            let cursor = modal.editors[i].unwrap_or_else(|| if active { Self::field_cursor(modal) } else { Default::default() });
            lenz_terminal_ui::paint(frame, lenz_terminal_ui::Field { text: value, cursor, area: text_area, active }, style(p.fg,p.bg), style(p.fg,p.selected_bg));
            if value.is_empty() { line(frame.buffer_mut(), text_area, placeholder, style(p.dim,p.bg)); }


        }
        for (((id, label), (dy, dx, w)), on) in labels.iter().zip(placed).zip(on) {
            let r = row(content, toggles_y + dy);
            let rect = Rect::new(
                r.x + dx.min(r.width),
                r.y,
                w.min(r.width.saturating_sub(dx)),
                r.height,
            );
            line(
                frame.buffer_mut(),
                rect,
                label,
                if on {
                    style(p.accent, p.selected_bg).add_modifier(Modifier::BOLD)
                } else {
                    style(p.fg, p.bg)
                },
            );
            geometry.search_toggles.push((*id, rect));
        }
        for (i, text) in hint.iter().enumerate() {
            line(
                frame.buffer_mut(),
                row(content, hint_y + i as u16),
                text,
                style(if refused.is_some() { p.error } else { p.dim }, p.status_bg),
            );
        }
    }

    fn draw_navigation(
        &mut self,
        frame: &mut ratatui::Frame,
        geometry: &mut Geometry,
        p: &Palette,
    ) {
        let status = self.session.navigation_status();
        let nerd = self.nerd_icons();
        let Some(search) = self.session.state().navigation() else {
            return;
        };
        let Some(modal) = &mut self.modal else { return };
        let area = centered(
            frame.area(),
            frame.area().width.saturating_sub(2).min(100),
            frame.area().height.saturating_sub(2).min(28),
        );
        geometry.modal = area;
        geometry.navigation_revision = Some(search.revision);
        if area.is_empty() {
            return;
        }
        frame.render_widget(Clear, area);
        frame.render_widget(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(color(p.border)))
                .title(if search.scope == Scope::Recent {
                    " Recent Files "
                } else {
                    " Search Everywhere "
                })
                .title_style(
                    Style::default()
                        .fg(color(p.fg))
                        .add_modifier(Modifier::BOLD),
                )
                .style(style(p.fg, p.status_bg)),
            area,
        );
        let content = inner(area);
        if content.is_empty() {
            return;
        }
        let mut x = content.x;
        let scopes: &[Scope] = if search.scope == Scope::Recent {
            &[Scope::Recent]
        } else {
            &Scope::ALL
        };
        for &scope in scopes {
            if content.width < 42 && scope != search.scope {
                continue;
            }
            let label = format!(" {} ", scope.label());
            let width = (label.width() as u16).min(content.right().saturating_sub(x));
            if width == 0 {
                break;
            }
            let rect = Rect::new(x, content.y, width, 1);
            let selected = scope == search.scope;
            line(
                frame.buffer_mut(),
                rect,
                &label,
                style(
                    if selected { p.accent } else { p.dim },
                    if selected { p.menu_selected(p.status_bg) } else { p.status_bg },
                )
                .add_modifier(if selected {
                    Modifier::BOLD | Modifier::UNDERLINED
                } else {
                    Modifier::empty()
                }),
            );
            geometry.navigation_scopes.push((scope, rect));
            x = x.saturating_add(width + 1);
        }
        if content.height > 1 {
            let r=row(content,1);
            line(frame.buffer_mut(),r,"› ",style(p.fg,p.status_bg));
            let area=Rect::new(r.x+2.min(r.width),r.y,r.width.saturating_sub(2),r.height);
            lenz_terminal_ui::paint(frame,lenz_terminal_ui::Field{text:&modal.input,cursor:Self::field_cursor(modal),area,active:true},style(p.fg,p.status_bg),style(p.fg,p.selected_bg));
        }
        let list_y = 2.min(content.height);
        let reserve = u16::from(content.height > list_y);
        let list = Rect::new(
            content.x,
            content.y + list_y,
            content.width,
            content.height.saturating_sub(list_y + reserve),
        );
        geometry.modal_rows = list;
        let row_height = if list.height >= 4 { 2 } else { 1 };
        let visible = (list.height / row_height).max(1) as usize;
        modal.at = modal.at.min(search.rows.len().saturating_sub(1));
        modal.top = modal.top.min(search.rows.len().saturating_sub(visible));
        if modal.reveal_selection {
            clamp(&mut modal.at, &mut modal.top, search.rows.len(), visible);
            modal.reveal_selection = false;
        }
        geometry.modal_content_rows = search.rows.len();
        lenz_terminal_ui::scroll_thumb(frame.buffer_mut(), list.right(), list.y, (visible as u16 * row_height).min(list.height), (search.rows.len(), modal.top, visible), style(p.fg, p.status_bg));
        for (index, result) in search.rows.iter().enumerate().skip(modal.top).take(visible) {
            let screen = ((index - modal.top) * row_height as usize) as u16;
            if screen >= list.height {
                break;
            }
            let selected = index == modal.at;
            let bg = if selected { p.menu_selected(p.status_bg) } else { p.status_bg };
            let fg = if result.disabled.is_some() {
                p.dim
            } else {
                p.fg
            };
            let icon = match result.kind {
                Kind::File => lenz_content::file_icons::file(&result.label)
                    .label(nerd, &result.label),
                Kind::Symbol => Icon::Book.label(nerd, &result.label),
                Kind::Action => Icon::Commands.label(nerd, &result.label),
            };
            let setting = code_core::chrome::toggle_mark(result.on);
            let label = format!(
                "{}{}{}  {}{}",
                if selected { "› " } else { "  " },
                setting,
                icon,
                result.kind.label(),
                result
                    .shortcut
                    .as_deref()
                    .map(|s| format!("  {s}"))
                    .unwrap_or_default()
            );
            let rect = row(list, screen);
            fill(frame.buffer_mut(), rect, style(fg, bg));
            line(
                frame.buffer_mut(),
                rect,
                &label,
                style(fg, bg).add_modifier(if selected {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
            );
            geometry.modal_items.push(index);
            if row_height > 1 {
                let detail = result.disabled.unwrap_or(&result.detail);
                let rect = row(list, screen + 1);
                fill(frame.buffer_mut(), rect, style(p.dim, bg));
                line(
                    frame.buffer_mut(),
                    rect,
                    &format!("  {detail}"),
                    style(p.dim, bg),
                );
                geometry.modal_items.push(index);
            }
        }
        if search.rows.is_empty() && list.height > 0 {
            line(
                frame.buffer_mut(),
                list,
                if search.pending {
                    "  Searching…"
                } else {
                    "  No matching results"
                },
                style(p.dim, p.status_bg),
            );
        }
        if reserve > 0 {
            line(
                frame.buffer_mut(),
                row(content, content.height - 1),
                &status,
                style(p.dim, p.status_bg),
            );
        }
    }

    fn draw_modal(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, p: &Palette) {
        if let Some(text) = self.form_text() {
            self.draw_form(frame, geometry, p, text);
            return;
        }
        if self
            .modal
            .as_ref()
            .is_some_and(|m| m.kind == Prompt::Navigation)
        {
            self.draw_navigation(frame, geometry, p);
            return;
        }
        if self
            .modal
            .as_ref()
            .is_some_and(|m| m.kind == Prompt::Search)
        {
            self.draw_search(frame, geometry, p);
            return;
        }
        if self.modal.as_ref().is_some_and(|m| m.kind == Prompt::Find) {
            self.draw_find(frame, geometry, p);
            return;
        }
        let title = if self.modal.as_ref().is_some_and(|m| m.kind == Prompt::Branches) { self.session.state().branches().map_or_else(|| "Branches".to_string(), |b| b.heading().to_string()) } else { self.modal_title() };
        let details_buttons = self.details_buttons();
        let details_focus = self.details_focus(crate::app::Details::Trust);
        let theme_source = self
            .modal
            .as_ref()
            .filter(|m| m.kind == Prompt::Themes)
            .map(|_| self.session.theme_source());
        let runtime_message = self
            .session
            .state()
            .server_runtime()
            .map(|m| m.message.clone());
        let choices = if self
            .modal
            .as_ref()
            .is_some_and(|m| matches!(m.kind, Prompt::LanguageServer | Prompt::ServerRuntime))
        {
            self.choices_for(
                frame
                    .area()
                    .width
                    .saturating_sub(4)
                    .min(98)
                    .saturating_sub(2)
                    .max(1) as usize,
            )
        } else {
            self.choices()
        };
        let branch_notice = self.modal.as_ref().filter(|m| m.kind == Prompt::Branches)
            .and_then(|_| self.session.state().branches())
            .and_then(|b| b.state_text()).map(str::to_owned);
        let branch_footer = self.session.state().branches().map(|b| {
            if b.worktrees_only || b.revisions_only {
                "Enter compares · Alt+Enter actions · Alt+Home/End jumps · Esc closes"
            } else {
                "Enter selects · → / Alt+Enter actions · Alt+Home/End jumps · Esc closes"
            }
        });
        let Some(modal) = &mut self.modal else {
            return;
        };
        let context = matches!(modal.kind, Prompt::Context { .. } | Prompt::Menu(_));
        let action_list = context || matches!(modal.kind, Prompt::Commands | Prompt::LanguageServer);
        let themes = modal.kind == Prompt::Themes;
        let mut separators = Vec::new();
        let hint = |c: &crate::app::Choice| match c.target { crate::app::ChoiceTarget::Action(id) => self.session.key_hint(id).map_or(0, |key| key.width() + 3), _ => 0 };
        let area = if let Prompt::Menu(_) = modal.kind {
            // A dropdown under the toolbar's button, as wide as its longest row with its shortcut.
            let width = (choices.iter().map(|c| c.label.width() + hint(c)).max().unwrap_or(0) + 6)
                .max(34)
                .min(frame.area().width as usize) as u16;
            // Above the status bar; a long group scrolls.
            let height = (choices.len() as u16 + 3).min(frame.area().height.saturating_sub(2));
            Rect::new(geometry.app_menu.x.min(frame.area().right().saturating_sub(width)), frame.area().y + 1.min(frame.area().height), width, height)
        } else if let Prompt::Context { x, y, ref entries } = modal.kind {
            // Wide enough for each row's shortcut where the terminal leaves room around it; otherwise as wide as the
            // longest label, and rows whose shortcut no longer fits drop it rather than wrap.
            let labels = choices.iter().map(|c| c.label.width()).max().unwrap_or(0) + 4;
            let hinted = choices.iter().map(|c| c.label.width() + hint(c)).max().unwrap_or(0) + 4;
            let width = (if hinted + 4 <= frame.area().width as usize { hinted } else { labels })
                .max(20)
                .min(frame.area().width as usize) as u16;
            let height = (entries.len() + 3).min(frame.area().height as usize) as u16;
            let mut choice = 0;
            for entry in entries {
                match entry {
                    MenuEntry::Separator => separators.push(choice),
                    MenuEntry::Command(_) => choice += 1,
                }
            }
            Rect::new(
                x.min(frame.area().right().saturating_sub(width)),
                y.min(frame.area().bottom().saturating_sub(height)),
                width,
                height,
            )
        } else {
            let (mut width, mut height) = (
                frame.area().width.saturating_sub(2).min(if themes { 70 } else { 100 }),
                frame.area().height.saturating_sub(2).min(if themes { 22 } else { 28 }),
            );
            // A dialog is as wide as its longest line (at least 44 columns) and as tall as its text and buttons.
            if let Prompt::Details { body, logo: false, .. } = &modal.kind {
                let longest = body.lines().map(UnicodeWidthStr::width).max().unwrap_or(0) as u16;
                width = width.min(longest.saturating_add(4).max(44));
                let inner = width.saturating_sub(2);
                let rows = wrap_text(body, inner.max(1) as usize).len() as u16;
                let footer = details::footer_rows(&details_buttons, inner, height.saturating_sub(3));
                height = height.min(rows.saturating_add(footer).saturating_add(3 + u16::from(footer > 0)));
            }
            centered(frame.area(), width, height)
        };
        geometry.modal = area;
        if area.is_empty() {
            modal.top = 0;
            return;
        }
        frame.render_widget(Clear, area);
        frame.render_widget(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(color(p.border)))
                .title(if title.is_empty() { String::new() } else { format!(" {title} ") })
                .title_style(
                    Style::default()
                        .fg(color(p.fg))
                        .add_modifier(Modifier::BOLD),
                )
                .style(style(p.fg, p.status_bg)),
            area,
        );
        let content = inner(area);
        if matches!(modal.kind, Prompt::Help | Prompt::Details { .. }) {
            let mut content = content;
            if let Prompt::Details { kind, .. } = modal.kind {
                let rows = details::footer_rows(&details_buttons, content.width, content.height.saturating_sub(1)).min(content.height);
                let footer = Rect::new(content.x, content.bottom().saturating_sub(rows), content.width, rows);
                content.height = content.height.saturating_sub(rows + u16::from(content.height > rows + 2));
                details::paint_footer(frame, geometry, footer, &details_buttons, kind, if kind == crate::app::Details::Trust { details_focus } else { 0 }, p);
            }
            let body = match &modal.kind {
                Prompt::Details { body, .. } => body.as_str(),
                _ => HELP,
            };
            // About's logo at the right, when the text keeps at least 30 columns beside it.
            let logo = lenz_content::about::LOGO_TERMINAL_SIZE as u16;
            if matches!(modal.kind, Prompt::Details { logo: true, .. }) && content.width >= logo + 32 && content.height >= logo / 2 {
                draw_about_logo(frame.buffer_mut(), Rect::new(content.right() - logo, content.y, logo, logo / 2), p.status_bg);
                content.width -= logo + 2;
            }
            let wrapped: Vec<(usize, &str)> = wrap_rows(body, content.width.max(1) as usize).collect();
            // A name's documentation or a value: its code in the code's colours.
            let code = self.session.state().documentation().map(|d| &d.preview).filter(|preview| preview.doc.text == body);
            geometry.modal_content_rows = wrapped.len();
            geometry.modal_rows = content;
            modal.top = modal
                .top
                .min(wrapped.len().saturating_sub(content.height as usize));
            for (n, &(from, text)) in wrapped
                .iter()
                .enumerate()
                .skip(modal.top)
                .take(content.height as usize)
            {
                // As in the GUI: a section heading bold, a label dimmer than its value.
                let at = row(content, (n - modal.top) as u16);
                if let Some(spans) = code.and_then(|preview| code_spans(preview, from)) {
                    let mut x = at.x;
                    for (part, capture) in cuts(spans, from..from + text.len()) {
                        let fg = capture.map_or(p.fg, |capture| p.syntax_color(capture));
                        (x, _) = frame.buffer_mut().set_stringn(x, at.y, body.get(part).unwrap_or_default(), (at.right() - x) as usize, style(fg, p.status_bg));
                    }
                    continue;
                }
                match code_core::chrome::detail_line(n.checked_sub(1).map(|i| wrapped[i].1), text) {
                    code_core::chrome::DetailLine::Heading => line(frame.buffer_mut(), at, text, style(p.fg, p.status_bg).add_modifier(Modifier::BOLD)),
                    code_core::chrome::DetailLine::Labelled(end) => {
                        let (label, value) = text.split_at(end.min(text.len()));
                        let width = (label.width() as u16).min(at.width);
                        line(frame.buffer_mut(), Rect { width, ..at }, label, style(p.dim, p.status_bg));
                        line(frame.buffer_mut(), Rect { x: at.x + width, width: at.width - width, ..at }, value, style(p.fg, p.status_bg));
                    }
                    code_core::chrome::DetailLine::Plain => line(frame.buffer_mut(), at, text, style(p.fg, p.status_bg)),
                }
            }
            return;
        }
        let input_rows = if context || themes || matches!(modal.kind, Prompt::LanguageServer | Prompt::BranchMenu { .. }) {
            0
        } else {
            1 + usize::from(
                matches!(modal.kind, Prompt::Search)
                    || !modal.secondary.is_empty()
                    || modal.secondary_focus,
            )
        };
        for i in 0..input_rows.min(content.height as usize) {
            let active=(i==1)==modal.secondary_focus;
            let prefix=if modal.kind==Prompt::Branches { "Filter: ".to_string() } else if active { "› ".into() } else { "  ".into() };
            let r=row(content,i as u16);let bg=if modal.kind==Prompt::Branches {p.bg}else{p.status_bg};
            fill(frame.buffer_mut(),r,style(p.fg,bg));line(frame.buffer_mut(),r,&prefix,style(p.dim,bg));
            let offset=(prefix.width() as u16).min(r.width);
            let text=if i==1{&modal.secondary}else{&modal.input};
            let cursor=modal.editors[i].unwrap_or_else(||if active {Self::field_cursor(modal)}else{Default::default()});
            lenz_terminal_ui::paint(frame,lenz_terminal_ui::Field{text,cursor,area:Rect::new(r.x+offset,r.y,r.width.saturating_sub(offset),r.height),active},style(p.fg,bg),style(p.fg,p.selected_bg));
        }
        let list_y = input_rows.min(content.height as usize) as u16;
        let reserve = u16::from(!themes && content.height > list_y);
        geometry.modal_rows = Rect::new(
            content.x,
            content.y + list_y,
            content.width,
            content.height.saturating_sub(list_y + reserve),
        );
        let list = geometry.modal_rows;
        // Wrapped details participate in scrolling: selection remains a choice index, top is a visual row.
        let width = list.width.max(1) as usize;
        let mut rendered = Vec::new();
        if modal.kind == Prompt::Branches {
            let notice = branch_notice.as_deref().or(choices.is_empty().then_some("Nothing matches this filter"));
            if let Some(notice) = notice {
                for text in wrap_text(notice, width) {
                    rendered.push((usize::MAX, text, true));
                }
            }
        }
        if themes {
            for header in [
                "↑/↓ choose · Enter select · Esc close".to_owned(),
                format!("Current: {}", theme_source.as_deref().unwrap_or_default()),
            ] {
                for text in wrap_text(&header, width) {
                    rendered.push((usize::MAX, text, false));
                }
            }
        }
        let mut selected = 0..0;
        let branch_list = modal.kind == Prompt::Branches;
        let menu_marks = matches!(modal.kind, Prompt::Menu(_) | Prompt::LanguageServer) && choices.iter().any(|c| code_core::chrome::toggle_split(&c.label).1.is_some());
        modal.at = modal.at.min(choices.len().saturating_sub(1));
        let mut previous_section = None;
        let headings = if modal.kind == Prompt::LanguageServer { self.session.language_server_headings() } else { Vec::new() };
        for (i, choice) in choices.iter().enumerate() {
            if choice.section != previous_section {
                if let Some(section) = choice.section {
                    // The branch picker: a rule above every section, its heading with its size.
                    if branch_list && !rendered.is_empty() { rendered.push((usize::MAX, "─".repeat(width), true)); }
                    let heading = if branch_list { code_core::branches::section_heading(section, self.session.state().branch_section_len(section, &modal.input)) } else { code_core::branches::branch_section_label(section).to_string() };
                    for text in wrap_text(&heading, width) {
                        rendered.push((usize::MAX, text, true));
                    }
                }
                previous_section = choice.section;
            }
            // A branch row: one line, its name cut in the middle when long, its detail on the right.
            if branch_list {
                let path = matches!(choice.target, crate::app::ChoiceTarget::Branch(code_core::branches::BranchTarget::Worktree(_)));
                let (name, detail) = code_core::branches::fit_text(&choice.label, choice.detail.as_deref().unwrap_or_default(), path, width.saturating_sub(2));
                let marker = if i == modal.at { "› " } else { "  " };
                let pad = width.saturating_sub(marker.width() + name.width() + detail.width());
                if i == modal.at { selected = rendered.len()..rendered.len() + 1; }
                rendered.push((i, format!("{marker}{name}{}{detail}", " ".repeat(pad)), false));
                continue;
            }
            if modal.kind == Prompt::LanguageServer && let Some((_, title)) = headings.iter().find(|(at, _)| *at == i) {
                rendered.push((usize::MAX, title.to_string(), true));
            }
            if separators.contains(&i) {
                rendered.push((usize::MAX, "─".repeat(width), true));
            }
            let start = rendered.len();
            let suffix = if action_list {
                String::new()
            } else {
                choice
                    .disabled
                    .map(|why| format!(" — {why}"))
                    .or_else(|| choice.detail.as_ref().map(|d| format!(" — {d}")))
                    .unwrap_or_default()
            };
            let shortcut = if action_list { match choice.target { crate::app::ChoiceTarget::Action(id) => self.session.key_hint(id), _ => None } } else { None };
            let shortcut = shortcut.filter(|key| key.width() + 3 < width / 2 && choice.label.width() + suffix.width() + 2 + key.width() + 3 <= width);
            let label_width = shortcut.as_ref().map_or(width, |key| width.saturating_sub(key.width() + 3).max(1));
            // A menu draws a setting's state as a mark in a column of its own, as the command list does.
            let label = if !menu_marks || choice.label.starts_with('─') { choice.label.clone() } else {
                let (label, on) = code_core::chrome::toggle_split(&choice.label);
                format!("{}{label}", if on.is_some() { code_core::chrome::toggle_mark(on) } else { "  " })
            };
            // A wrapped label's continuation keeps the label's indent, clear of the selection marker.
            for (part, text) in wrap_text(&format!("{label}{suffix}"), label_width.saturating_sub(2).max(1))
                .into_iter()
                .enumerate()
                .map(|(part, text)| (part, format!("{}{text}", if part == 0 && i == modal.at { "› " } else { "  " }))) {
                let text = match shortcut.as_ref().filter(|key| part == 0 && key.width() + 3 < width / 2) {
                    Some(key) => format!("{text}{}{key}", " ".repeat(width.saturating_sub(text.width() + key.width()))),
                    None => text,
                };
                rendered.push((i, text, choice.disabled.is_some()));
            }
            if i == modal.at {
                selected = start..rendered.len();
            }
        }
        geometry.modal_content_rows = rendered.len();
        modal.top = modal
            .top
            .min(rendered.len().saturating_sub(list.height as usize));
        if modal.reveal_selection {
            if selected.start < modal.top {
                modal.top = selected.start;
            }
            if list.height > 0 && selected.start >= modal.top + list.height as usize {
                modal.top = selected.start + 1 - list.height as usize;
            }
            modal.reveal_selection = false;
        }
        lenz_terminal_ui::scroll_thumb(frame.buffer_mut(), list.right(), list.y, list.height, (rendered.len(), modal.top, list.height as usize), style(p.fg, p.status_bg));
        for (n, (i, text, disabled)) in rendered
            .iter()
            .skip(modal.top)
            .take(list.height as usize)
            .enumerate()
        {
            geometry.modal_items.push(*i);
            let bg = if *i == modal.at {
                p.menu_selected(p.status_bg)
            } else {
                p.status_bg
            };
            let r = row(list, n as u16);
            fill(frame.buffer_mut(), r, style(p.fg, bg));
            line(
                frame.buffer_mut(),
                r,
                text,
                style(
                    // a section heading is not one more (disabled) command
                    if (themes || matches!(modal.kind, Prompt::Branches | Prompt::LanguageServer)) && *i == usize::MAX {
                        p.accent
                    } else if *disabled {
                        p.dim
                    } else {
                        p.fg
                    },
                    bg,
                ),
            );
            // A branch row's parts: its mark (the current one in the accent), its dim detail, a Show more row a link.
            if branch_list && let Some(choice) = choices.get(*i) {
                let target = match &choice.target { crate::app::ChoiceTarget::Branch(t) => Some(t), _ => None };
                let buf = frame.buffer_mut();
                if matches!(target, Some(code_core::branches::BranchTarget::More(_))) {
                    let link = (choice.label.trim().width() as u16).min(r.width.saturating_sub(4));
                    buf.set_style(Rect { x: r.x + 4, width: link, ..r }, style(p.accent, bg).add_modifier(Modifier::UNDERLINED));
                } else if r.width > 3 {
                    // the mark after its folder's indent: the current one and a star in the accent
                    let trimmed = choice.label.trim_start_matches(' ');
                    let indent = (choice.label.len() - trimmed.len()) as u16;
                    if let Some(mark) = code_core::branches::MARKS.iter().find(|m| trimmed.starts_with(**m)) {
                        let tone = if matches!(*mark, "●" | "★") { p.accent } else { p.dim };
                        buf.set_style(Rect { x: (r.x + 2 + indent).min(r.right().saturating_sub(1)), width: 1, ..r }, style(tone, bg));
                    }
                    let path = matches!(target, Some(code_core::branches::BranchTarget::Worktree(_)));
                    let detail = code_core::branches::fit_text(&choice.label, choice.detail.as_deref().unwrap_or_default(), path, width.saturating_sub(2)).1.width() as u16;
                    if detail > 0 { buf.set_style(Rect { x: r.right().saturating_sub(detail), width: detail.min(r.width), ..r }, style(p.dim, bg)); }
                }
            }
        }
        if reserve > 0 {
            let recent_hint = code_core::start::recent_hint(self.session.primary_modifier());
            // A branch name cut short on its row reads in full here while it is highlighted.
            let full_name = choices.get(modal.at).filter(|_| branch_list).and_then(|c| {
                let path = matches!(c.target, crate::app::ChoiceTarget::Branch(code_core::branches::BranchTarget::Worktree(_)));
                let detail = c.detail.as_deref().unwrap_or_default();
                (code_core::branches::fit_text(&c.label, detail, path, width.saturating_sub(2)).0 != c.label)
                    .then(|| if detail.is_empty() { c.label.trim_start().to_string() } else { format!("{}  ·  {detail}", c.label.trim_start()) })
            });
            let footer = modal
                .error
                .as_deref()
                .or(full_name.as_deref())
                .or_else(|| {
                    action_list
                        .then(|| choices.get(modal.at).and_then(|c| c.disabled))
                        .flatten()
                })
                .or_else(|| {
                    (modal.kind == Prompt::ServerRuntime)
                        .then_some(runtime_message.as_deref())
                        .flatten()
                })
                .or(branch_footer.filter(|_| modal.kind == Prompt::Branches))
                .unwrap_or(if modal.kind == Prompt::LanguageServer {
                    "Ctrl+C copies details · Enter runs action · Esc closes"
                } else if modal.kind == Prompt::Menu(None) {
                    "Enter / → open · Esc closes"
                } else if matches!(modal.kind, Prompt::Menu(Some(_))) {
                    "Enter runs · ← back · Esc closes"
                } else if modal.kind == Prompt::RecentRoots {
                    recent_hint.as_str()
                } else if matches!(modal.kind, Prompt::OpenFolder | Prompt::OpenFolderInProjectTab) {
                    "Enter open · Tab complete · Ctrl+Enter new project tab · ↑↓ choose · Esc close"
                } else if matches!(modal.kind, Prompt::BranchMenu { .. }) {
                    "Enter runs · ← / Esc back"
                } else {
                    "Enter accepts · Esc closes · ↑↓ selects · Tab field"
                });
            line(
                frame.buffer_mut(),
                row(content, content.height - 1),
                footer,
                style(
                    if modal.error.is_some() {
                        p.error
                    } else {
                        p.dim
                    },
                    p.status_bg,
                ),
            );
        }

    }
}

/// What the find prompt's footer says under its fields.
const FIND_HINT: &str = "Enter replaces · Alt+A all · Shift+Tab query · F6 editor · Esc closes";
const FIND_QUERY_HINT: &str = "Enter next · Shift+Enter previous · Tab replace · F6 editor · ↑↓ history · Esc closes";

/// The find prompt's rows laid out in `width` cells: the fields' and counter's (x, width), and each mark's command,
/// x, width and row. The query keeps priority: the toggles (and the chevron) go first, then the buttons, then the
/// counter. The counter is as wide as any current match of its total, so stepping never moves a mark.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct FindLayout {
    pub query: Option<(u16, u16)>,
    pub replace: Option<(u16, u16)>,
    pub counter: Option<(u16, u16)>,
    pub marks: Vec<(CommandId, u16, u16, u16)>,
}

pub(crate) fn find_layout(width: u16, counter: &str, nerd: bool, replace: bool) -> FindLayout {
    let mark_w = |id: CommandId| find_mark(id, false, nerd).width() as u16;
    let counter_w = match counter.split_once(" of ") {
        Some((_, total)) => 2 * total.width() as u16 + 4,
        None => (counter.width() as u16).clamp(10, 24),
    };
    let toggles = [CommandId::MatchCase, CommandId::WholeWord, CommandId::RegularExpression];
    let buttons = [CommandId::PreviousMatch, CommandId::NextMatch, CommandId::FindInSelection, CommandId::CloseFind];
    let group = |ids: &[CommandId]| ids.iter().map(|id| mark_w(*id) + 1).sum::<u16>();
    let (toggles_w, buttons_w) = (group(&toggles) + 2, group(&buttons));
    let min_field = 8;
    let need = |c: bool, b: bool, t: bool| min_field + if c { counter_w + 1 } else { 0 } + if b { buttons_w } else { 0 } + if t { toggles_w } else { 0 };
    let has_counter = need(true, false, false) <= width;
    let has_buttons = has_counter && need(true, true, false) <= width;
    let has_toggles = has_buttons && need(true, true, true) <= width;
    let mut out = FindLayout::default();
    let mut left = 0;
    if has_toggles {
        out.marks.push((CommandId::ToggleReplace, 0, 1, 0));
        left = 2;
    }
    let mut right = width;
    if has_buttons {
        for id in buttons.into_iter().rev() {
            right = right.saturating_sub(mark_w(id));
            out.marks.push((id, right, mark_w(id), 0));
            right = right.saturating_sub(1);
        }
    }
    if has_counter {
        right = right.saturating_sub(counter_w);
        out.counter = Some((right, counter_w));
        right = right.saturating_sub(1);
    }
    if has_toggles {
        for id in toggles.into_iter().rev() {
            right = right.saturating_sub(mark_w(id));
            out.marks.push((id, right, mark_w(id), 0));
            right = right.saturating_sub(1);
        }
    }
    out.query = Some((left, right.saturating_sub(left)));
    if replace {
        let mut end = width;
        let actions = [CommandId::ReplaceAll, CommandId::ReplaceMatch];
        if end > left + min_field + group(&actions) {
            for id in actions {
                end = end.saturating_sub(mark_w(id));
                out.marks.push((id, end, mark_w(id), 1));
                end = end.saturating_sub(1);
            }
        }
        if has_toggles {
            end = end.saturating_sub(mark_w(CommandId::PreserveCase) + 1);
            out.marks.push((CommandId::PreserveCase, end + 1, mark_w(CommandId::PreserveCase), 1));
        }
        out.replace = Some((left, end.saturating_sub(left)));
    }
    out
}

/// A find control's mark: a Nerd Font codicon where the editor shows file icons, else plain marks and words.
pub(crate) fn find_mark(id: CommandId, open: bool, nerd: bool) -> String {
    let (glyph, plain) = match id {
        CommandId::ToggleReplace if open => ('\u{eab4}', "▾"),
        CommandId::ToggleReplace => ('\u{eab6}', "▸"),
        CommandId::MatchCase => ('\u{eab1}', "Aa"),
        CommandId::WholeWord => ('\u{eb7e}', "ab"),
        CommandId::RegularExpression => ('\u{eb38}', ".*"),
        CommandId::PreviousMatch => ('\u{eaa1}', "↑"),
        CommandId::NextMatch => ('\u{ea9a}', "↓"),
        CommandId::FindInSelection => ('\u{eb85}', "≡"),
        CommandId::CloseFind => ('\u{ea76}', "×"),
        CommandId::PreserveCase => ('\u{eb2e}', "AB"),
        CommandId::ReplaceMatch => ('\u{eb3d}', "Replace"),
        CommandId::ReplaceAll => ('\u{eb3c}', "All"),
        _ => (' ', ""),
    };
    // The replace codicons spill past their cell in terminals; the words read better there.
    if nerd && !matches!(id, CommandId::ReplaceMatch | CommandId::ReplaceAll) { glyph.to_string() } else { plain.to_owned() }
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + area.height.saturating_sub(height) / 2,
        width.min(area.width),
        height.min(area.height),
    )
}

/// Cells for the largest line number `lines` (no allocation: this runs for every drawn row).
fn number_cells(lines: usize) -> u16 {
    lines.checked_ilog10().map_or(1, |d| d as u16 + 1)
}

/// The blame column's cells left of the line numbers in pane `pane` of `width` columns (0: none, also when it would
/// leave the text fewer than 8 columns).
fn annotation_cells(state: &State, pane: u8, width: u16) -> u16 {
    let Some(t) = state.shown(pane) else { return 0 };
    let Some(view) = state.view(t.id()) else { return 0 };
    let text = (view.snapshot().image().is_none() || t.image_source()) && !matches!(state.view(t.id()).and_then(|v| v.rendering()), Some(Rendering::Preview(_) | Rendering::Pending));
    let cells = state.annotation_cols(t) as u16 + 1;
    let digits = number_cells(view.line_count()) + 3;
    if text && cells > 1 && width >= digits + cells + 8 { cells } else { 0 }
}

/// Cells the draft change markers draw in, left of the line numbers: the change letter, then the deletion above.
const MARKER_CELLS: u16 = 2;

/// Those cells for pane `pane`: a text file has them (it is given a baseline), an image or preview does not.
fn marker_cells(state: &State, pane: u8) -> u16 {
    let Some(tab) = state.shown(pane) else { return 0 };
    let Some(view) = state.view(tab.id()) else { return 0 };
    let text = (view.snapshot().image().is_none() || tab.image_source())
        && !matches!(view.rendering(), Some(Rendering::Preview(_) | Rendering::Pending));
    if text { MARKER_CELLS } else { 0 }
}

/// The test run control's cell right of the line numbers, in a pane showing a file with tests (no cell for any other
/// file, so its gutter is unchanged), and none when it would leave the text fewer than 8 columns: the glyphs go first.
fn run_cells(state: &State, pane: u8, width: u16) -> u16 {
    if marker_cells(state, pane) == 0 { return 0; }
    let Some(tab) = state.shown(pane) else { return 0 };
    let Some(view) = state.view(tab.id()) else { return 0 };
    let gutter = number_cells(view.line_count()) + 3 + MARKER_CELLS;
    u16::from(width >= gutter + 1 + 8 && state.has_test_controls(tab.id()))
}

/// The hierarchy markers' two cells (↑, ↓) right of the run control's, in a pane showing a file with markers (none
/// for any other file, so its gutter is unchanged), and none when they would leave the text fewer than 8 columns.
fn mark_cells(state: &State, pane: u8, width: u16) -> u16 {
    if marker_cells(state, pane) == 0 { return 0; }
    let Some(tab) = state.shown(pane) else { return 0 };
    let Some(view) = state.view(tab.id()) else { return 0 };
    let gutter = number_cells(view.line_count()) + 3 + MARKER_CELLS + run_cells(state, pane, width);
    if width >= gutter + 2 + 8 && state.has_hierarchy_marks(tab.id()) { 2 } else { 0 }
}

/// Pane `pane`'s text within `area`: right of the gutter and left of the scrollbar column, which a pane showing text, a
/// preview or a table has unless its text would be narrower than 12 columns (the strip goes before the text does).
fn text_area(session: &code_core::session::Session, pane: u8, area: Rect) -> (Rect, WalkRoom) {
    let state = session.state();
    // A canvas takes everything under the tabs.
    if state.shown(pane).is_some_and(Tab::is_canvas) { return (Rect { y: area.y + 1.min(area.height), height: area.height.saturating_sub(1), ..area }, WalkRoom::default()); }
    let text = text_below(state, pane, area, 1 + u16::from(state.breadcrumbs()));
    #[cfg(feature = "ai")]
    let room = walk::room(session, pane, area, text);
    #[cfg(not(feature = "ai"))]
    let room = WalkRoom::default();
    (Rect { x: text.x + room.rail, y: text.y + room.head, width: text.width - room.rail - room.column, height: text.height - room.head - room.foot }, room)
}

/// [`text_area`] under `bars` rows of the pane's own bars.
fn text_below(state: &State, pane: u8, area: Rect, bars: u16) -> Rect {
    let view = state.shown(pane).and_then(|t| Some((t, state.view(t.id())?)));
    let gutter = view
        .as_ref()
        .map_or(3 + MARKER_CELLS, |(_, view)| number_cells(view.line_count()) + 3 + marker_cells(state, pane) + run_cells(state, pane, area.width) + mark_cells(state, pane, area.width))
        .saturating_add(annotation_cells(state, pane, area.width))
        .min(area.width);
    let scrolls = view.is_some_and(|(tab, view)| view.snapshot().image().is_none() || tab.image_source());
    let strip = u16::from(scrolls && area.width - gutter > 12);
    Rect::new(
        area.x + gutter,
        area.y + bars.min(area.height),
        area.width - gutter - strip,
        area.height.saturating_sub(bars),
    )
}

/// The scrollbar column beside a pane's text: empty when the pane has none.
/// The file's Preview/Table toggle, over the top-right of its text (one cell in from the edge), drawn after the
/// pane so it stays on top. Panes too narrow for it keep the F10 and key action.
fn draw_file_toggle(frame: &mut ratatui::Frame, app: &App, geometry: &mut PaneGeometry, p: &Palette) {
    let text = geometry.text;
    let Some(control) = app.session.csv_control(geometry.pane).or_else(|| app.session.preview_control(geometry.pane)) else { return };
    if text.width < 17 || text.height < 2 { return; }
    let button = Rect::new(text.right() - 10, text.y, 9, 1);
    let st = style(if control.disabled.is_none() { p.fg } else { p.dim }, p.fold_bg);
    fill(frame.buffer_mut(), button, st);
    line(frame.buffer_mut(), button, &format!(" {} ", control.label), st);
    geometry.controls.push((control.id, button));
}

fn strip_area(text: Rect, column: u16, area: Rect) -> Rect {
    let x = text.right() + column;
    Rect::new(x, text.y, area.right().saturating_sub(x).min(1), text.height)
}

/// Nothing open: the start screen's commands, then each group of recents under its heading, each a click target.
/// The welcome screen: a centred column with the name, the tagline, each section's heading over a rule, its rows
/// (a badge, the label, and a shortcut or location at the right edge; the keys' choice raised) and the tip. Each row is
/// a click target; rows past the pane's bottom are left out.
fn draw_start(frame: &mut ratatui::Frame, app: &App, items: &[StartItem], geometry: &mut PaneGeometry, p: &Palette) {
    let pane = geometry.text;
    let w = pane.width.saturating_sub(4).min(76);
    if w == 0 || pane.height == 0 { return; }
    let x = pane.x + (pane.width - w) / 2;
    let bottom = pane.bottom();
    // A short pane gives its rows to the commands: the name and tagline only show with room for the Start rows too.
    // A host (Lenz SQL) has its own name: no Lenz Code heading.
    let compact = app.session.state().plain() || (pane.height as usize) < items.len().min(4) + 6;
    let mut y = if compact { pane.y } else { pane.y.saturating_add(1) };
    let buf = frame.buffer_mut();
    let put = |buf: &mut Buffer, y: u16, x: u16, text: &str, width: u16, st: Style| { if y < bottom && width > 0 { buf.set_stringn(x, y, text, width as usize, st); } };
    if !compact {
        put(buf, y, x, code_core::chrome::APP_NAME, w, style(p.fg, p.bg).add_modifier(Modifier::BOLD));
        y = y.saturating_add(1);
        put(buf, y, x, code_core::start::TAGLINE, w, style(p.dim, p.bg));
        y = y.saturating_add(2);
    }
    let home = code_core::start::home();
    let selected = app.session.state().start_selected();
    let mut section = None;
    let colors = code_core::start::badge_colors(p);
    for (i, item) in items.iter().enumerate() {
        let heading = item.heading().unwrap_or("Start");
        if section != Some(heading) {
            if section.is_some() { y = y.saturating_add(1); }
            let rule = "─".repeat((w as usize).saturating_sub(heading.width() + 1));
            put(buf, y, x, heading, w, style(p.dim, p.bg));
            put(buf, y, x + heading.width() as u16 + 1, &rule, w.saturating_sub(heading.width() as u16 + 1), style(p.border, p.bg));
            y = y.saturating_add(1);
            section = Some(heading);
        }
        if y >= bottom { break; }
        let chosen = i == selected;
        let bg = if chosen { p.selected_bg } else { p.bg };
        let row = Rect::new(x, y, w, 1);
        fill(buf, row, style(p.fg, bg));
        if chosen { put(buf, y, x, "›", 1, style(p.accent, bg).add_modifier(Modifier::BOLD)); }
        let label = item.label();
        let (badge, badge_style) = match item {
            StartItem::Command(CommandId::OpenFolder) => (" ▸ ".to_string(), style(p.accent, bg)),
            StartItem::Command(CommandId::OpenFolderInProjectTab) => (" » ".to_string(), style(p.accent, bg)),
            StartItem::Command(CommandId::NewDocument) => (" + ".to_string(), style(p.accent, bg)),
            StartItem::Command(_) => (" ≡ ".to_string(), style(p.accent, bg)),
            _ => (format!("{:^3}", code_core::start::initials(&label)), style(p.bg, colors[code_core::start::tint(&label) % colors.len()]).add_modifier(Modifier::BOLD)),
        };
        put(buf, y, x + 2, &badge, 3.min(w.saturating_sub(2)), badge_style);
        let label_style = if matches!(item, StartItem::Command(_)) { style(p.accent, bg) } else { style(p.fg, bg).add_modifier(Modifier::BOLD) };
        let label_x = x + 6;
        put(buf, y, label_x, &label, w.saturating_sub(6), label_style);
        let detail = item.command().and_then(|id| app.session.key_hint(id)).or_else(|| item.location(home.as_deref())).unwrap_or_default();
        let room = (w as usize).saturating_sub(6 + label.width() + 3);
        let detail = if detail.width() <= room { detail } else if room < 2 { String::new() } else {
            let tail: String = detail.chars().rev().scan(0, |used, c| { *used += c.to_string().width(); (*used < room).then_some(c) }).collect::<Vec<_>>().into_iter().rev().collect();
            format!("…{tail}")
        };
        if !detail.is_empty() { put(buf, y, x + w - 1 - detail.width() as u16, &detail, detail.width() as u16, style(p.dim, bg)); }
        geometry.start.push((i, row));
        y = y.saturating_add(1);
    }
    y = y.saturating_add(1);
    for line in wrap(&app.session.welcome_tip(), w as usize, usize::MAX) {
        if y >= bottom { break; }
        put(buf, y, x, &line, w, style(p.dim, p.bg));
        y = y.saturating_add(1);
    }
}

/// Whether track cell `cell` lies on `thumb`, as [`lenz_content::scrollbar::hit`] decides for a press at its centre.
pub(crate) fn on_thumb(thumb: Option<(f32, f32)>, cell: u16) -> bool {
    thumb.is_some_and(|(start, size)| (start..=start + size).contains(&(f32::from(cell) + 0.5)))
}

/// A pane's scrollbar column: the track `│`, the thumb's cells in its colour, and each marked cell `━` in its mark's
/// colour (the caret a thin `─`). Bounded by the marks the core holds and the column's cells.
fn draw_scrollbar(buf: &mut Buffer, app: &App, g: &PaneGeometry, p: &Palette) {
    use code_core::markers::{scrollbar_mark_color, scrollbar_thumb_color};
    use lenz_content::scrollbar::MarkKind;
    let strip = g.strip;
    if strip.is_empty() { return; }
    let (thumb, placed, marks) = g.scrollbar(app).map_or_else(Default::default, |(bar, marks)| {
        let placed = lenz_content::scrollbar::place(&marks, bar.total, usize::from(strip.height));
        (bar.thumb(f32::from(strip.height), 1.0), placed, marks)
    });
    let (thumb_bg, track) = (scrollbar_thumb_color(p), lenz_content::theme::mix(p.gutter_bg, p.border, 0.5));
    for cell in 0..strip.height {
        let on = on_thumb(thumb, cell);
        let (symbol, fg) = match placed.get(usize::from(cell)).copied().flatten().map(|i| marks[i].kind) {
            Some(MarkKind::Caret) => ("─", scrollbar_mark_color(MarkKind::Caret, p)),
            Some(kind) => ("━", scrollbar_mark_color(kind, p)),
            None if on => (" ", thumb_bg),
            None => ("│", track),
        };
        buf[(strip.x, strip.y + cell)].set_symbol(symbol).set_style(style(fg, if on { thumb_bg } else { lenz_content::scrollbar::track_color(p) }));
    }
}

fn draw_pane(
    frame: &mut ratatui::Frame,
    app: &App,
    pane: u8,
    area: Rect,
    p: &Palette,
) -> PaneGeometry {
    let state = app.session.state();
    let focus = app.focus;
    let crumb_at = app.crumb_at;
    let preview_selection = app.preview_selection.clone();
    let preview_scroll = state
        .shown(pane)
        .and_then(|tab| app.preview_scroll.get(&tab.id()).cloned());
    let old_markdown = app
        .layout
        .panes
        .get(pane as usize)
        .and_then(|pane| pane.markdown.clone());
    let (text, room) = text_area(&app.session, pane, area);
    let mut geometry = PaneGeometry {
        pane,
        text,
        room,
        strip: strip_area(text, room.column, area),
        gutter_x: area.x,
        ann: annotation_cells(state, pane, area.width),
        ..Default::default()
    };
    if area.is_empty() {
        return geometry;
    }
    let active = state.shown(pane).map(Tab::id);
    fill(frame.buffer_mut(), row(area, 0), style(p.fg, p.header_bg));
    let tab_end = area.right();
    let mut x = area.x;
    let tab_width = tab_end.saturating_sub(x);
    geometry.tab_bar = Rect::new(x, area.y, tab_width, 1);
    let tabs: Vec<_> = state.pane_tabs(pane).collect();
    let widths: Vec<_> = tabs
        .iter()
        .map(|tab| {
            (UnicodeWidthStr::width(tab.title().as_str()) as u16
                + UnicodeWidthStr::width(state.problem_badge(tab.id()).as_str()) as u16
                + 4
                + if state.tab_dirty(tab.id()) { 2 } else { 0 }
                + if tab.recovered() { 2 } else { 0 }
                + if state.tab_status(tab.id()).is_some() { 2 } else { 0 }
                + if app.nerd_icons() { 2 } else { 0 })
            .min(32)
            .min(tab_width)
        })
        .collect();
    let selected = tabs
        .iter()
        .position(|tab| Some(tab.id()) == active)
        .unwrap_or(0);
    let mut last = widths.len().saturating_sub(1);
    let mut used = widths.get(last).copied().unwrap_or(0);
    while last > 0 && used.saturating_add(widths[last - 1]) <= tab_width {
        last -= 1;
        used += widths[last];
    }
    let mut strips = app.tab_strips.get();
    let strip = &mut strips[usize::from(pane)];
    strip.last = last;
    strip.first = strip.first.min(last);
    if strip.shown != active { strip.manual = false; }
    if !strip.manual {
        if selected < strip.first { strip.first = selected; }
        else if widths.get(strip.first..selected.saturating_add(1)).unwrap_or_default().iter().fold(0u16, |sum, w| sum.saturating_add(*w)) > tab_width {
            strip.first = selected;
            let mut used = widths.get(selected).copied().unwrap_or(0);
            while strip.first > 0 && used.saturating_add(widths[strip.first - 1]) <= tab_width {
                strip.first -= 1; used += widths[strip.first];
            }
        }
        strip.shown = active;
    }
    let first = strip.first.min(last);
    app.tab_strips.set(strips);
    for (i, tab) in tabs.iter().enumerate().skip(first) {
        // The unsaved mark before the name, the Git status letter after it: independent of each other.
        let status = state.tab_status(tab.id());
        let named = format!(
            " {}{}{}{}",
            state.problem_badge(tab.id()),
            if tab.recovered() { "⟲ " } else { "" },
            if state.tab_dirty(tab.id()) { "● " } else { "" },
            lenz_content::file_icons::file(&tab.title()).label(app.nerd_icons(), &tab.title()),
        );
        let text = format!(
            "{named}{}{} ",
            status.map_or(String::new(), |s| format!(" {}", s.letter())),
            if tab.retained() { "" } else { " ◇" }
        );
        let width = widths[i].min(tab_end.saturating_sub(x));
        if width == 0 {
            break;
        }
        let r = Rect::new(x, area.y, width, 1);
        geometry.tabs.push((tab.id(), r));
        line(
            frame.buffer_mut(),
            r,
            &text,
            style(
                // A host's warning (Lenz SQL's Production connections) colours the title.
                if state.host_warned(tab) {
                    p.error
                } else if Some(tab.id()) == active {
                    p.accent
                } else {
                    p.dim
                },
                if Some(tab.id()) == active {
                    p.bg
                } else {
                    p.header_bg
                },
            )
            .add_modifier(if Some(tab.id()) == active {
                Modifier::BOLD
                    | if focus == Focus::Text && pane == state.focused_pane() {
                        Modifier::UNDERLINED
                    } else {
                        Modifier::empty()
                    }
            } else {
                Modifier::empty()
            }),
        );
        if app.nerd_icons() && width > 1 {
            let icon = lenz_content::file_icons::file(&tab.title());
            let bg = if Some(tab.id()) == active {
                p.bg
            } else {
                p.header_bg
            };
            frame.buffer_mut()[(r.x + 1, r.y)].set_fg(color(icon.color_on(p, bg)));
        }
        if let Some(s) = status
            && let letter = r.x + UnicodeWidthStr::width(named.as_str()) as u16 + 1
            && letter < r.right()
        {
            frame.buffer_mut()[(letter, r.y)].set_fg(color(s.color(p)));
        }
        x += width;
    }
    if state.breadcrumbs() && area.height > 1 && !state.shown(pane).is_some_and(Tab::is_canvas) {
        let bar_row = Rect::new(area.x, area.y + 1, area.width, 1);
        fill(frame.buffer_mut(), bar_row, style(p.fg, p.bg));
        if let Some(bar) = state.breadcrumbs_for(pane) {
            use lenz_content::highlight::DeclKind;
            use code_core::breadcrumbs::Crumb;
            let nerd = app.nerd_icons();
            let file = bar.crumbs.iter().find_map(|c| match c {
                Crumb::File { name } => Some(name.as_ref()),
                _ => None,
            });
            let note = if bar.large { " large file " } else { "" };
            let focused =
                (focus == Focus::Breadcrumbs && pane == state.focused_pane()).then_some(crumb_at);
            // Each crumb is padded by a cell on each side, with a "›" between; a file's icon takes two more.
            let kept = bar.fit(
                |name| (name.width() + 2 + if nerd && file == Some(name) { 2 } else { 0 }) as f32,
                1.0,
                f32::from(area.width.saturating_sub(note.width() as u16)),
                focused,
            );
            let last = bar.crumbs.len().saturating_sub(1);
            let (mut x, mut gap) = (area.x, false);
            for (i, crumb) in bar.crumbs.iter().enumerate() {
                let shown = if kept.get(i) == Some(&true) {
                    gap = false;
                    Some(crumb)
                } else if !gap {
                    gap = true;
                    None
                } else {
                    continue;
                };
                if x > area.x {
                    line(
                        frame.buffer_mut(),
                        Rect::new(x, bar_row.y, area.right().saturating_sub(x).min(1), 1),
                        "›",
                        style(p.dim, p.bg),
                    );
                    x += 1;
                }
                let text = match shown {
                    Some(Crumb::File { name }) => {
                        format!(" {} ", lenz_content::file_icons::file(name).label(nerd, name))
                    }
                    Some(c) => format!(" {} ", c.name()),
                    None => " … ".to_owned(),
                };
                let width = (text.width() as u16).min(area.right().saturating_sub(x));
                if width == 0 {
                    break;
                }
                let r = Rect::new(x, bar_row.y, width, 1);
                let is_focused = shown.is_some() && focused == Some(i);
                let fg = match shown {
                    None | Some(Crumb::Folder { .. }) => p.dim,
                    Some(Crumb::File { .. }) => p.fg,
                    Some(Crumb::Decl { kind, .. }) => match kind {
                        DeclKind::Function | DeclKind::Method | DeclKind::Component => {
                            p.syntax.function
                        }
                        DeclKind::Type | DeclKind::Interface | DeclKind::Impl | DeclKind::Module => {
                            p.syntax.type_
                        }
                        DeclKind::Constant => p.syntax.constant,
                        DeclKind::Macro => p.syntax.macro_,
                        DeclKind::Element | DeclKind::Selector => p.syntax.tag,
                        DeclKind::Heading => p.accent,
                    },
                };
                let bg = if is_focused { p.selected_bg } else { p.bg };
                line(
                    frame.buffer_mut(),
                    r,
                    &text,
                    style(if is_focused { p.accent } else { fg }, bg).add_modifier(
                        if is_focused || (shown.is_some() && i == last) {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        },
                    ),
                );
                if let Some(Crumb::File { name }) = shown
                    && nerd
                    && width > 1
                {
                    let icon = lenz_content::file_icons::file(name);
                    frame.buffer_mut()[(r.x + 1, r.y)].set_fg(color(icon.color_on(p, bg)));
                }
                if shown.is_some() {
                    geometry.crumbs.push((i, r));
                }
                x += width;
            }
            let note_w = note.width() as u16;
            if note_w > 0 && area.right().saturating_sub(note_w) >= x {
                line(
                    frame.buffer_mut(),
                    Rect::new(area.right() - note_w, bar_row.y, note_w, 1),
                    note,
                    style(p.dim, p.bg).add_modifier(Modifier::ITALIC),
                );
            }
        }
    }
    let Some(tab) = state.shown(pane) else {
        let items = if pane == 0 { state.start_items() } else { Vec::new() };
        if items.is_empty() {
            line(
                frame.buffer_mut(),
                geometry.text,
                "Open a file with Ctrl+P or F10",
                style(p.dim, p.bg),
            );
        }
        draw_start(frame, app, &items, &mut geometry, p);
        return geometry;
    };
    if tab.is_canvas() { return geometry; }
    let Some(view) = state.view(tab.id()) else {
        line(
            frame.buffer_mut(),
            geometry.text,
            "Loading…",
            style(p.dim, p.bg),
        );
        return geometry;
    };
    if state.csv(tab.id()).is_some() {
        geometry.csv = crate::app::csv::draw(frame, app, pane, geometry.text, p);
        return geometry;
    }
    geometry.source = Some(SourceIdentity::new(&view, app));
    if let Some(image) = view.snapshot().image().filter(|_| !tab.image_source()) {
        match &image.pixels {
            Ok(pixels) => draw_image(frame.buffer_mut(), geometry.text, pixels, p),
            Err(why) => line(
                frame.buffer_mut(),
                geometry.text,
                &format!("Image {}×{} · {why}", image.width, image.height),
                style(p.dim, p.bg),
            ),
        }
        return geometry;
    }
    if let Some(note) = view.snapshot().source_meta().binary_note() {
        line(frame.buffer_mut(), geometry.text, &note, style(p.dim, p.bg));
        return geometry;
    }
    if let Some(rendering) = state.view(tab.id()).and_then(|v| v.rendering()) {
        match rendering {
            Rendering::Preview(preview) => {
                geometry.preview = true;
                let remap = old_markdown.as_ref().is_some_and(|layout| {
                    layout.width != geometry.text.width
                        || !std::sync::Arc::ptr_eq(&layout.preview, preview)
                });
                let anchor = preview_scroll.as_ref()
                    .filter(|(source, _)| source.matches(&view))
                    .and_then(|(_, top)| {
                        old_markdown
                            .as_ref()
                            .filter(|old| std::sync::Arc::ptr_eq(&old.preview.doc, &preview.doc))
                            .and_then(|old| old.rows.get(*top))
                            .map(|row| (row.block, row.range.start))
                    });
                let layout = old_markdown
                    .filter(|layout| {
                        layout.width == geometry.text.width
                            && std::sync::Arc::ptr_eq(&layout.preview, preview)
                    })
                    .unwrap_or_else(|| {
                        std::sync::Arc::new(MarkdownLayout::new(
                            preview.clone(),
                            geometry.text.width,
                            view.snapshot(),
                        ))
                    });
                geometry.preview_total = layout.rows.len();
                geometry.preview_source_lines = layout.source_lines.clone();
                geometry.preview_top = preview_scroll
                    .filter(|(source, _)| source.matches(&view))
                    .map(|(_, top)| {
                        if remap && let Some((block, offset)) = anchor {
                            layout
                                .rows
                                .iter()
                                .position(|row| {
                                    row.block >= block
                                        && (row.range.end > offset || row.range.start >= offset)
                                })
                                .unwrap_or(top)
                        } else {
                            top
                        }
                    })
                    .unwrap_or_else(|| {
                        layout
                            .source_lines
                            .partition_point(|&line| line < tab.top_line())
                    })
                    .min(
                        layout
                            .rows
                            .len()
                            .saturating_sub(geometry.text.height as usize),
                    );
                draw_markdown(
                    frame.buffer_mut(),
                    &mut geometry,
                    preview_selection
                        .filter(|(id, source, _)| *id == tab.id() && source.matches(&view))
                        .map(|(_, _, selection)| selection),
                    &layout,
                    p,
                );
                geometry.markdown = Some(layout);
                return geometry;
            }
            Rendering::Pending => {
                line(
                    frame.buffer_mut(),
                    geometry.text,
                    "Preparing Markdown preview…",
                    style(p.dim, p.bg),
                );
                return geometry;
            }
            Rendering::Source => {}
        }
    }
    draw_source(frame.buffer_mut(), &app.session, &app.source_cache, pane, area, &mut geometry, p);
    geometry
}

/// Pane `pane`'s source text in `geometry.text`, its gutter from `area.x`: the rows, sticky lines and marks, without
/// a tab strip or breadcrumbs. Layout work it finds missing is queued in `cache`.
#[allow(clippy::too_many_arguments)]
fn draw_source(buf: &mut Buffer, session: &code_core::session::Session, cache: &std::cell::RefCell<crate::source::Cache>, pane: u8, area: Rect, geometry: &mut PaneGeometry, p: &Palette) {
    let state = session.state();
    let Some(tab) = state.shown(pane) else { return };
    let Some(view) = state.view(tab.id()) else { return };
    let cols = state.wrap_cols(tab);
    use code_core::layout::Query;
    let (sticky, sticky_pending) = if state.sticky_scroll() {
        match view.layout_sticky(code_core::tabs::sticky_cap(geometry.text.height as usize), cols) {
            Query::Ready(lines) => (lines, None),
            Query::Pending(work) => (Arc::from([]), Some(work)),
        }
    } else { (Arc::from([]), None) };
    let layout = view.layout_rows(geometry.text.height as usize, cols);
    let layout_complete = layout.pending.is_none() && sticky_pending.is_none();
    let rows = layout.rows;
    // Test run controls, for the shown lines only (none, and no lookup, for a file without tests).
    let run = run_cells(state, pane, area.width);
    let controls = match (run, rows.first(), rows.last()) {
        (1.., Some(first), Some(last)) => state.test_controls(tab.id(), first.line..last.line + 1),
        _ => Vec::new(),
    };
    let hier = mark_cells(state, pane, area.width);
    let marks = match (hier, rows.first(), rows.last()) {
        (1.., Some(first), Some(last)) => state.hierarchy_marks(tab.id(), first.line..last.line + 1).to_vec(),
        _ => Vec::new(),
    };
    let rail = geometry.room.rail;
    if run > 0 { geometry.run_x = geometry.text.x.checked_sub(2 + hier + rail); }
    if hier > 0 { geometry.mark_x = geometry.text.x.checked_sub(3 + rail); }
    geometry.pinned = sticky.iter().map(|pinned| pinned.row as u16 + 1).max().unwrap_or(0);
    if rows.is_empty() && layout.pending.is_some() {
        line(buf, geometry.text, "Preparing text…", style(p.dim, p.bg));
    }
    let agent = state.agent_marks(tab.id());
    let mut extent = Some(0usize);
    for (n, r) in rows.iter().enumerate() {
        let y = geometry.text.y + n as u16;
        let native = native_source_row(session, cache, pane, &view, r, cols, geometry.text.width);
        extent = extent.zip(native.as_ref().and_then(|row| row.extent)).map(|(a, b)| a.max(b));
        let control = controls.binary_search_by_key(&r.line, |c| c.line).ok().filter(|_| r.index == 0).and_then(|i| controls.get(i));
        if control.is_some() { geometry.runs.push((y, r.line)); }
        let mark = marks.binary_search_by_key(&r.line, |m| m.line as usize).ok().filter(|_| r.index == 0).map(|i| marks[i]);
        if let Some(m) = mark { geometry.marks.push((y, m)); }
        draw_source_row(
            buf,
            state,
            &view,
            r,
            native,
            geometry.text,
            y,
            area.x,
            false,
            (run, control),
            (hier, mark),
            rail,
            &agent,
            (&mut geometry.hits, &mut geometry.values),
            p,
        );
        geometry.rows.push((y, r.line, r.index));
    }
    // Past the last line the number column keeps its background down the pane, without numbers.
    if layout.pending.is_none() {
        for y in geometry.text.y + rows.len() as u16..geometry.text.bottom() {
            fill(buf, Rect::new(area.x, y, geometry.text.x.saturating_sub(area.x), 1), style(p.num_fg, p.gutter_bg));
        }
    }
    for pinned in sticky.iter() {
        let r = match view.layout_row(pinned.line, 0, cols) {
            Query::Ready(Some(row)) => row,
            Query::Ready(None) => continue,
            Query::Pending(work) => { cache.borrow_mut().layout(pane, tab.id(), work); continue; }
        };
        let y = geometry.text.y + pinned.row as u16;
        let native = native_source_row(session, cache, pane, &view, &r, cols, geometry.text.width);
        extent = extent.zip(native.as_ref().and_then(|row| row.extent)).map(|(a, b)| a.max(b));
        geometry.hits.retain(|h| h.y != y);
        geometry.rows.retain(|(cy, ..)| *cy != y);
        geometry.runs.retain(|(cy, _)| *cy != y);
        geometry.marks.retain(|(cy, _)| *cy != y);
        geometry.values.retain(|(at, _)| at.y != y);
        let control = (run > 0 && r.index == 0).then(|| state.test_control(tab.id(), r.line)).flatten();
        if control.is_some() { geometry.runs.push((y, r.line)); }
        let mark = (hier > 0 && r.index == 0).then(|| state.hierarchy_marks(tab.id(), r.line..r.line + 1).first().copied()).flatten();
        if let Some(m) = mark { geometry.marks.push((y, m)); }
        // The pinned line covers the whole row: nothing of the scrolled line beneath shows past its end.
        let row = Rect::new(area.x, y, geometry.text.right().saturating_sub(area.x), 1);
        ratatui::widgets::Widget::render(ratatui::widgets::Clear, row, buf);
        fill(buf, row, style(p.fg, p.header_bg));
        draw_source_row(
            buf,
            state,
            &view,
            &r,
            native,
            geometry.text,
            y,
            area.x,
            true,
            (run, control.as_ref()),
            (hier, mark),
            rail,
            &agent,
            (&mut geometry.hits, &mut geometry.values),
            p,
        );
        geometry.rows.push((y, r.line, r.index));
    }
    mark_problems(buf, state, tab.id(), &geometry.hits, p);
    if let Some(work) = layout.pending.or(sticky_pending) {
        cache.borrow_mut().layout(pane, tab.id(), work);
    }
    if layout_complete && let Some(extent) = extent {
        cache.borrow_mut().clamp(session.native_viewport(pane), &view, geometry.text.width as usize, extent);
    }
}

fn native_source_row(session: &code_core::session::Session, cache: &std::cell::RefCell<crate::source::Cache>, pane: u8, view: &View<'_>, row: &code_core::layout::Row, cols: Option<usize>, width: u16) -> Option<crate::source::Row> {
    if cols.is_none() {
        return Some(cache.borrow_mut().row(pane, view, row.line, view.tab().column(), width as usize, session.projection(pane).map(AsRef::as_ref), session.native_reveal(pane).filter(|goal| goal.identity.line() == row.line)));
    }
    let held = cache.borrow().cursor(pane, view, row.line, row.display.start);
    let cursor = if let Some(cursor) = held { cursor } else {
        match view.layout_cursor(row.line, row.display.start, cols) {
            code_core::layout::Query::Ready(cursor) => cursor?,
            code_core::layout::Query::Pending(work) => { cache.borrow_mut().layout(pane, view.tab().id(), work); return None; }
        }
    };
    let goal = session.native_reveal(pane).filter(|goal| goal.identity.line() == row.line).filter(|goal| {
        match view.layout_position(goal.source, cols) {
            code_core::layout::Query::Ready(position) => position.is_some_and(|position| position.row == row.index),
            code_core::layout::Query::Pending(work) => { cache.borrow_mut().layout(pane, view.tab().id(), work); false }
        }
    });
    Some(cache.borrow_mut().wrapped(pane, view, cursor, row.display.clone(), row.complete.then(|| row.end_byte()), view.tab().column(), row.indent, width as usize, session.projection(pane).map(AsRef::as_ref), goal))
}

struct SourceCell<'a> {
    x: u16,
    width: u16,
    byte: usize,
    text: &'a str,
}
fn source_cells(
    shown: &code_core::shown::Shown,
    range: Range<usize>,
    skip: usize,
    width: usize,
) -> Vec<SourceCell<'_>> {
    let mut cells = Vec::new();
    let mut col = 0usize;
    let Some(text) = shown.text.get(range.clone()) else {
        return cells;
    };
    for (byte, grapheme) in text.grapheme_indices(true) {
        let w = UnicodeWidthStr::width(grapheme);
        if col >= skip && col + w <= skip.saturating_add(width) {
            let display = range.start + byte;
            let source = shown
                .hints
                .iter()
                .find(|(_, r, _)| r.contains(&display))
                .map_or_else(
                    || {
                        shown
                            .map
                            .partition_point(|&d| d <= display)
                            .saturating_sub(1)
                    },
                    |(b, ..)| *b,
                );
            cells.push(SourceCell {
                x: (col - skip) as u16,
                width: w as u16,
                byte: source,
                text: grapheme,
            });
        }
        col += w;
        if col >= skip.saturating_add(width) {
            break;
        }
    }
    cells
}

/// The cells the buttons after `line` need at the pane's edge with the gap before them; none where they would hide most of the
/// line, as they do not show there.
fn buttons_room(walk: &code_core::agent_marks::FileWalk, line: usize, text: Rect) -> u16 {
    let all: u16 = walk.jumps.iter().filter(|j| j.line == line).map(|j| j.label.width() as u16 + 3).sum();
    if all == 0 || text.width.saturating_sub(all - 1) < text.width / 2 { 0 } else { all + 1 }
}

#[allow(clippy::too_many_arguments)]
fn draw_source_row(
    buf: &mut Buffer,
    state: &State,
    view: &View<'_>,
    r: &code_core::layout::Row,
    native: Option<crate::source::Row>,
    area: Rect,
    y: u16,
    gutter_x: u16,
    sticky: bool,
    (run, control): (u16, Option<&code_core::test_results::Control>),
    (hier, mark): (u16, Option<code_core::index::Mark>),
    rail: u16,
    agent: &code_core::agent_marks::AgentMarks,
    (hits, values): (&mut Vec<TextHit>, &mut Vec<(Rect, usize)>),
    p: &Palette,
) {
    if area.width == 0 || y >= area.bottom() {
        return;
    }
    let tab = view.tab();
    let Some(source_line) = view.snapshot().line_range(r.line) else { return };
    let changed = state.comparison_changed_line(tab.id(), r.line);
    // The line a canvas's stop or the Walkthrough is at is lit.
    let lit = !sticky && agent.lit(r.line);
    let base = if sticky { p.header_bg } else if lit { agent.ground } else if changed { p.block[2] } else { p.bg };
    fill(
        buf,
        Rect::new(gutter_x, y, area.right().saturating_sub(gutter_x), 1),
        style(p.fg, base),
    );
    let bookmark = state.places().bookmark(tab.source(), r.line);
    let fold = if r.index == 0 {
        view.fold_at(r.line)
    } else {
        None
    };
    // A Walkthrough has the step's number there instead.
    let pointer = r.index == 0 && !sticky && agent.step == Some(r.line) && agent.walk.is_empty();
    let mark_glyph = if pointer { '▶' } else if changed { '▌' } else if bookmark.is_some() { '●' } else { ' ' };
    let fold_mark = fold.map_or(" ", |(_, shut)| if shut { "▸" } else { "▾" });
    // The blame column first: the line's date and author on its commit's age shade (none on wrapped and sticky rows).
    let digits = number_cells(view.line_count()) as usize + 3;
    let ann = (area.x.saturating_sub(gutter_x) as usize).saturating_sub(digits + usize::from(MARKER_CELLS + run + hier + rail)) as u16;
    if ann > 0 {
        let a = matches!(tab.blame_status(), Some(code_core::blame::Status::Ready))
            .then(|| tab.annotation_with_width(r.line, state.layout().annotation_cols())).flatten().filter(|_| r.index == 0 && !sticky);
        let bg = match a.as_ref().and_then(|a| a.shade) {
            Some(s) => lenz_content::theme::mix(p.gutter_bg, p.blame_new, s * 0.6),
            None => p.gutter_bg,
        };
        let fg = if a.as_ref().is_some_and(|a| a.shade.is_some()) { p.fg } else { p.dim };
        let status = tab.blame_status().and_then(code_core::blame::Status::label).filter(|_| r.index == 0 && !sticky);
        let label = status.map_or_else(|| a.map_or(String::new(), |a| format!("{:<1$}", a.label, ann as usize)), str::to_owned);
        let cell = Rect::new(gutter_x, y, ann, 1);
        fill(buf, cell, style(fg, bg));
        line(buf, cell, &label, style(fg, bg));
    }
    let gutter_x = gutter_x + ann;
    let gutter = area.x.saturating_sub(gutter_x) as usize;
    // The draft's change against its baseline: the change's letter, then whether lines above it were deleted.
    let markers = state.markers(tab.id()).filter(|_| r.index == 0);
    let change = markers.and_then(|m| m.change(r.line));
    let deleted = markers.map_or(0, |m| m.deleted_above(r.line));
    let marker = format!(
        "{}{}",
        change.map_or(" ", code_core::markers::LineChange::letter),
        if deleted > 0 { code_core::markers::DELETED } else { " " }
    );
    // A test's run control right of its line number (a blank cell on other lines of a file with tests).
    let mut glyph = [0u8; 4];
    let glyph: &str = match (run, control) {
        (0, _) => "",
        (_, Some(c)) => c.mark.glyph().encode_utf8(&mut glyph),
        (_, None) => " ",
    };
    // The hierarchy markers right of it: ↑ then ↓ (blank cells on other lines of a file with markers).
    let arrows = match (hier, mark) {
        (0, _) => "",
        (_, Some(m)) => match (m.up, m.down) { (true, true) => "↑↓", (true, false) => "↑ ", (false, true) => " ↓", _ => "  " },
        (_, None) => "  ",
    };
    let number = if r.index == 0 {
        format!(
            "{marker}{}{:>width$}{glyph}{arrows}{:rail$}{}",
            mark_glyph,
            state.line_number(tab.id(), r.line),
            "",
            fold_mark,
            width = gutter.saturating_sub(2 + usize::from(MARKER_CELLS + run + hier + rail)),
            rail = usize::from(rail)
        )
    } else {
        " ".repeat(gutter)
    };
    line(
        buf,
        Rect::new(gutter_x, y, area.x - gutter_x, 1),
        &number,
        style(
            if bookmark.is_some() {
                p.accent
            } else if lit {
                p.fg
            } else {
                p.num_fg
            },
            if lit { agent.ground } else { p.gutter_bg },
        ),
    );
    // The pointer of a canvas's stop, in the gutter.
    if pointer && let Some(cell) = buf.cell_mut((gutter_x.saturating_add(MARKER_CELLS), y)).filter(|_| gutter_x.saturating_add(MARKER_CELLS) < area.x) {
        cell.set_fg(color(agent.pointer));
    }
    if r.index == 0 && gutter_x.saturating_add(MARKER_CELLS) <= area.x {
        if let Some(change) = change {
            buf[(gutter_x, y)].set_fg(color(change.color(p)));
        }
        if deleted > 0 {
            buf[(gutter_x + 1, y)].set_fg(color(code_core::markers::deleted_color(p)));
        }
    }
    if let Some(c) = control && run > 0 && area.x >= gutter_x + 2 + hier + rail && let Some(cell) = buf.cell_mut((area.x - 2 - hier - rail, y)) {
        cell.set_fg(color(c.color(p, p.gutter_bg)));
    }
    if mark.is_some() && hier > 0 && area.x >= gutter_x + 3 + rail {
        for x in [area.x - 3 - rail, area.x - 2 - rail] { if let Some(cell) = buf.cell_mut((x, y)) { cell.set_fg(color(p.accent)); } }
    }
    let Some(native) = native.as_ref() else {
        line(buf, Rect::new(area.x, y, area.width, 1), "Preparing text…", style(p.dim, base));
        return;
    };
    if native.failed || (native.pending && native.cells.is_empty()) {
        line(buf, Rect::new(area.x, y, area.width, 1), if native.failed { "Text layout failed" } else { "Preparing text…" }, style(p.dim, base));
        return;
    }
    let start = source_line.start;
    // Every selection of the view: the primary one and the cursors added below or above it.
    let selections: Vec<_> = tab.selections().collect();
    let find = tab.find();
    let occurrences = (state.active().is_some_and(|a| a.id() == tab.id()))
        .then(|| state.occurrences())
        .flatten();
    let mark = state.host_mark(tab);
    let skip = tab.column().saturating_sub(r.indent);
    let indent = r.indent.saturating_sub(tab.column()).min(area.width as usize);
    let mut end_x = area.x + indent as u16;
    for cell in native.cells.iter() {
        let source = cell.byte;
        let byte = source.saturating_sub(start);
        let width = cell.width.min(area.width as usize) as u16;
        let mut st = style(p.fg, base);
        let (capture, mods) = view.style_at(r.line, byte);
        if let Some(capture) = capture { st = st.fg(color(p.syntax_color(capture))); }
        if mods & code_core::decor::MUTABLE != 0 { st = st.add_modifier(Modifier::UNDERLINED); }
        if mods & code_core::decor::DEPRECATED != 0 { st = st.add_modifier(Modifier::CROSSED_OUT); }
        let hint = cell.hint;
        if hint {
            st = style(p.dim, base).add_modifier(Modifier::ITALIC);
        }
        if !hint && mark.as_ref().is_some_and(|m| m.contains(&source)) {
            st = st.bg(color(p.banner_bg));
        }
        if !hint && occurrences.is_some_and(|o| o.ranges.iter().any(|(r, _)| r.contains(&source))) {
            st = st.bg(color(p.fold_bg));
        }
        if !hint
            && find.is_some_and(|f| {
                f.in_line(r.line)
                    .iter()
                    .any(|(_, range)| range.contains(&byte))
            })
        {
            st = st.bg(color(p.found_bg));
        }
        if !hint && selections.iter().any(|s| s.range().contains(&source)) {
            st = st.bg(color(p.sel_bg));
        }
        if selections.iter().any(|s| s.anchor == s.head && s.head == source) && cell.caret {
            st = st.add_modifier(Modifier::REVERSED);
        }
        let x = area.x + indent as u16 + cell.column.saturating_sub(skip) as u16;
        buf.set_stringn(x, y, if cell.width > area.width as usize { "▏" } else { cell.text() }, width as usize, st);
        hits.push(TextHit {
            x,
            y,
            width: width.max(1),
            line: r.line,
            byte,
        });
        end_x = x + width;
    }
    if end_x < area.right() && let Some(end) = native.end.map(|end| end.saturating_sub(start)) {
        hits.push(TextHit {
            x: end_x,
            y,
            width: area.right() - end_x,
            line: r.line,
            byte: end,
        });
        if !sticky && r.last && start + end == source_line.end
            && native.extent.is_some_and(|extent| extent > tab.column())
            && selections.iter().any(|s| view.snapshot().line_ending_selected(r.line, s.range())) {
            buf.set_stringn(end_x, y, " ", 1, style(p.fg, p.sel_bg));
        }
        if selections.iter().any(|s| s.anchor == s.head && s.head == start + end) {
            buf.set_stringn(
                end_x,
                y,
                " ",
                1,
                style(p.fg, base).add_modifier(Modifier::REVERSED),
            );
        }
        if fold.is_some_and(|(_, shut)| shut) {
            buf.set_stringn(
                end_x,
                y,
                " …",
                (area.right() - end_x) as usize,
                style(p.dim, p.fold_bg),
            );
        }
    }
    // What stands after the text ends before the line's buttons.
    let right = area.right() - if sticky { 0 } else { buttons_room(&agent.walk, r.line, area) };
    if r.last && native.end.is_some() && !native.pending && let Some(problem) = state.inline_problem(tab.id(), r.line) {
        use code_core::semantics::diagnostics::Severity;
        let fg = match problem.severity { Severity::Error => p.error, Severity::Warning => p.accent, Severity::Information | Severity::Hint => p.dim };
        // Empty/EOF diagnostics have no glyph to underline: keep one source-coordinate anchor visible.
        if problem.empty {
            if let Some(hit) = hits.iter().find(|hit| hit.y == y && hit.line == r.line && hit.byte == problem.byte) {
                if let Some(cell) = buf.cell_mut((hit.x, y)) {
                    if problem.byte == source_line.len() { cell.set_symbol("!"); }
                    cell.set_style(style(fg, base).add_modifier(Modifier::UNDERLINED));
                }
            } else if area.x > gutter_x && let Some(cell) = buf.cell_mut((area.x - 1, y)) {
                if cell.symbol().trim().is_empty() { cell.set_symbol("!"); }
                cell.set_style(style(fg, p.gutter_bg).add_modifier(Modifier::UNDERLINED));
            }
        }
        let after = end_x.saturating_add(if fold.is_some_and(|(_, shut)| shut) { 2 } else { 0 });
        let x = after.saturating_add(2);
        if x < right {
            let extra = if problem.other_count > 0 { format!(" (+{})", problem.other_count) } else { String::new() };
            let message = format!("{}: {}{extra}", problem.severity.label(), problem.message);
            line(buf, Rect::new(x, y, right - x, 1), &lenz_content::display::field_clip(&message, usize::from(right - x)), style(fg, base));
        }
    } else if r.last && native.end.is_some() && !native.pending && let Some(chip) = agent.chip(r.line) {
        // An example value, where no problem is labelled on that line.
        let x = end_x.saturating_add(if fold.is_some_and(|(_, shut)| shut) { 2 } else { 0 }).saturating_add(2);
        if x + 2 < right {
            let room = right - x;
            let text = format!(" {} ", lenz_content::display::field_clip(&format!("{}{}", chip.lead, chip.text), usize::from(room - 2)));
            line(buf, Rect::new(x, y, room, 1), &text, style(chip.fg, chip.fill));
            values.push((Rect::new(x, y, room.min(u16::try_from(text.width()).unwrap_or(u16::MAX)), 1), r.line));
            buf.set_style(Rect::new(x, y, room.min(1 + chip.lead.len() as u16), 1), style(chip.quiet, chip.fill));
        }
    } else if r.last && !sticky && native.end.is_some() && !native.pending
        && let Some((_, commit)) = state.caret_blame(tab.id()).filter(|(line, _)| *line == r.line) {
        // Inline blame: the caret line's commit, faint, where no problem is labelled on that line.
        let x = end_x.saturating_add(if fold.is_some_and(|(_, shut)| shut) { 2 } else { 0 }).saturating_add(2);
        if x < right {
            line(buf, Rect::new(x, y, right - x, 1), &lenz_content::display::field_clip(&commit, usize::from(right - x)), style(p.dim, base));
        }
    }

}

fn draw_image(buf: &mut Buffer, area: Rect, pixels: &lenz_content::image::Pixels, p: &Palette) {
    if area.is_empty() || pixels.width() == 0 || pixels.height() == 0 {
        return;
    }
    let scale = (area.width as f64 / pixels.width() as f64)
        .min(area.height as f64 * 2.0 / pixels.height() as f64);
    let width = (pixels.width() as f64 * scale).floor().max(1.0) as u16;
    let height = (pixels.height() as f64 * scale / 2.0).ceil().max(1.0) as u16;
    let blend = |pixel: &[u8; 4]| {
        let a = pixel[3] as u32;
        let channel = |i: usize, shift: u32| {
            ((pixel[i] as u32 * a + ((p.bg >> shift) & 255) * (255 - a)) / 255) as u8
        };
        Color::Rgb(channel(0, 16), channel(1, 8), channel(2, 0))
    };
    for y in 0..height.min(area.height) {
        for x in 0..width.min(area.width) {
            let sx = ((x as f64 / scale) as u32).min(pixels.width() - 1);
            let sy = ((y as f64 * 2.0 / scale) as u32).min(pixels.height() - 1);
            let sy2 = (((y as f64 * 2.0 + 1.0) / scale) as u32).min(pixels.height() - 1);
            buf.set_stringn(
                area.x + x,
                area.y + y,
                "▀",
                1,
                Style::default()
                    .fg(blend(&pixels.get_pixel(sx, sy).0))
                    .bg(blend(&pixels.get_pixel(sx, sy2).0)),
            );
        }
    }
}

struct MarkdownLayout {
    preview: std::sync::Arc<code_core::markdown::Preview>,
    width: u16,
    rows: Vec<MarkdownRow>,
    source_lines: std::sync::Arc<[usize]>,
}

struct MarkdownRow {
    block: usize,
    range: Range<usize>,
    kind: MarkdownRowKind,
}

/// A part of the front matter's line under the title.
#[derive(Clone, Copy, PartialEq)]
enum BylinePart { Key, Value, Status, Tag }

enum MarkdownRowKind {
    Text { first: bool },
    /// A code block's header on its band: its language, and Copy at its right.
    CodeHeader,
    /// A code or literal block's line on its band.
    Code,
    /// A callout's first row: its icon, then its title (the row's text), or its kind's name when it has none.
    CalloutTitle,
    /// Front matter as one line under the title: each part's text and how it is drawn; then the minutes it reads in.
    Byline { parts: Vec<(Range<usize>, BylinePart)>, minutes: usize },
    /// The label over front matter shown as properties.
    PropertiesLabel,
    /// A front matter property: the row's text is its key; its values follow at `column`, tags as chips.
    Property { column: u16, values: Vec<Range<usize>>, tags: bool },
    /// One line of a table row: each cell's column and text, and where the separators go.
    Table { cells: Vec<(u16, Range<usize>)>, edges: Vec<u16>, header: bool },
    /// A rule `width` columns long, crossed where a table's separators meet it.
    Rule { edges: Vec<u16>, width: u16 },
    Image(usize),
    /// An image's description, centred under its `width` columns.
    Caption(u16),
    MissingImage,
    Blank,
}

/// Prose wraps at most this many columns, which lines longer than that are hard to follow at, and a table keeps to
/// them unless it has many columns; code uses the whole width.
const MEASURE: u16 = 100;
/// Columns between a table's cells: a separator with a space on each side.
const CELL_GAP: usize = 3;

impl MarkdownLayout {
    /// A file's page: with its front matter's line under the title, code headers and captions.
    fn new(preview: std::sync::Arc<code_core::markdown::Preview>, width: u16, source: &code_core::text::TextSnapshot) -> Self {
        Self::build(preview, width, source, true)
    }

    /// A popup's documentation: the same elements without the page's.
    fn doc(preview: std::sync::Arc<code_core::markdown::Preview>, width: u16, source: &code_core::text::TextSnapshot) -> Self {
        Self::build(preview, width, source, false)
    }

    fn build(
        preview: std::sync::Arc<code_core::markdown::Preview>,
        width: u16,
        source: &code_core::text::TextSnapshot,
        page: bool,
    ) -> Self {
        let mut rows = Vec::new();
        let mut lines = Vec::new();
        let doc = &preview.doc;
        let text = |r: &Range<usize>| doc.text.get(r.clone()).unwrap_or_default();
        // Front matter leads a page as a line under its title (when a title follows it), else at the top.
        let front = page && doc.blocks.first().is_some_and(|b| matches!(b.kind, BlockKind::Properties) && lenz_content::markdown::properties(text(&b.text)).is_some());
        let titled_front = front && doc.blocks.get(1).is_some_and(|b| matches!(b.kind, BlockKind::Heading(1)));
        // The table being laid out: its column widths; and the callouts given a title row (an outer one resumed after
        // an inner one is not titled again).
        let mut table: Option<Vec<usize>> = None;
        let mut titled = std::collections::HashSet::new();
        for (index, block) in doc.blocks.iter().enumerate() {
            if index == 0 && titled_front {
                continue;
            }
            if index == 2 && titled_front {
                front_under_title(doc, width, &mut rows, &mut lines);
            }
            let mut push = |range: Range<usize>, kind| {
                let offset = preview_source(doc, range.start).unwrap_or(block.source.start);
                let line = source.line_of(offset.min(source.len_bytes()));
                lines.push(line.max(lines.last().copied().unwrap_or(0)));
                rows.push(MarkdownRow { block: index, range, kind });
            };
            // A table ends at a block that is not a row of it, or at the header of another table right after it.
            if !matches!(block.kind, BlockKind::TableRow { header: false, .. }) {
                table = None;
            }
            let prefix = UnicodeWidthStr::width(markdown_prefix(block, width).as_str());
            let mut body = markdown_body(block);
            if block.callout.is_some_and(|c| titled.insert(c.id)) {
                // The title is the block's first line when its runs say so.
                let has_title = block.runs.first().is_some_and(|r| r.style.callout_title);
                let end = if has_title { text(&body).find('\n').map_or(body.end, |n| body.start + n) } else { body.start };
                push(body.start..end, MarkdownRowKind::CalloutTitle);
                if has_title {
                    body.start = (end + 1).min(body.end);
                }
            }
            match &block.kind {
                BlockKind::Image { alt, .. } => {
                    if let Some(Ok(image)) = preview.images.as_ref().and_then(|images| images.get(&index)) {
                        let (_, columns, height) = markdown_image_size(image, width);
                        for row in 0..height {
                            push(block.text.clone(), MarkdownRowKind::Image(row));
                        }
                        if page && !alt.trim().is_empty() {
                            push(block.text.end..block.text.end, MarkdownRowKind::Caption(columns));
                        }
                    } else {
                        push(block.text.clone(), MarkdownRowKind::MissingImage);
                    }
                }
                BlockKind::Properties if lenz_content::markdown::properties(text(&body)).is_some() => {
                    for (range, kind) in front_rows(doc, index, width, page) {
                        push(range, kind);
                    }
                }
                BlockKind::Code { .. } | BlockKind::Literal | BlockKind::Properties => {
                    // On a band a column wider than the text each side, wrapped to it.
                    let cols = (width as usize).saturating_sub(prefix + 2).max(1);
                    if page && matches!(block.kind, BlockKind::Code { .. }) {
                        push(body.start..body.start, MarkdownRowKind::CodeHeader);
                    }
                    let code = text(&body);
                    let code = code.strip_suffix('\n').unwrap_or(code);
                    let mut at = body.start;
                    for line in code.split('\n') {
                        for r in wrap_ranges(line, cols) {
                            push(at + r.start..at + r.end, MarkdownRowKind::Code);
                        }
                        at += line.len() + 1;
                    }
                }
                BlockKind::TableRow { cells, header, alignment } => {
                    // As wide as the prose; only a table of many columns may use more of the terminal.
                    let room = lenz_content::markdown::table_room(cells.len(), f32::from(width.min(MEASURE)) - prefix as f32, f32::from(width) - prefix as f32, 20.0 + CELL_GAP as f32);
                    let widths = table.get_or_insert_with(|| table_columns(doc, &doc.blocks[index..], room.max(1.0) as usize)).clone();
                    let mut offsets = Vec::new();
                    let mut edges = Vec::new();
                    let mut x = 0;
                    for w in &widths {
                        offsets.push(x);
                        x += w + CELL_GAP;
                        edges.push((x - 2) as u16);
                    }
                    edges.pop();
                    let wrapped: Vec<Vec<Range<usize>>> = cells.iter().zip(&widths)
                        .map(|(c, w)| wrap_ranges(text(c), *w).into_iter().map(|r| c.start + r.start..c.start + r.end).collect())
                        .collect();
                    for i in 0..wrapped.iter().map(Vec::len).max().unwrap_or(1).max(1) {
                        let cells = wrapped.iter().enumerate().filter_map(|(j, lines)| {
                            let r = lines.get(i)?;
                            let extra = widths[j].saturating_sub(UnicodeWidthStr::width(text(r)));
                            let before = match alignment.get(j) {
                                Some(lenz_content::markdown::TableAlignment::Right) => extra,
                                Some(lenz_content::markdown::TableAlignment::Center) => extra / 2,
                                _ => 0,
                            };
                            Some(((offsets[j] + before) as u16, r.clone()))
                        }).collect::<Vec<_>>();
                        let range = cells.first().map_or(block.text.start..block.text.start, |(_, r)| r.clone());
                        push(range, MarkdownRowKind::Table { cells, edges: edges.clone(), header: *header });
                    }
                    if *header {
                        push(block.text.end..block.text.end, MarkdownRowKind::Rule { edges, width: x.saturating_sub(CELL_GAP) as u16 });
                    }
                }
                _ => {
                    let cols = (width.min(MEASURE) as usize).saturating_sub(prefix).max(1);
                    for (i, range) in wrap_ranges(text(&body), cols).into_iter().enumerate() {
                        push(body.start + range.start..body.start + range.end, MarkdownRowKind::Text { first: i == 0 });
                    }
                }
            }
            // Items of one list, and rows of one table, follow each other without a blank row.
            let next = doc.blocks.get(index + 1).map(|b| &b.kind);
            let together = matches!((&block.kind, next), (BlockKind::ListItem { .. }, Some(BlockKind::ListItem { .. })) | (BlockKind::TableRow { .. }, Some(BlockKind::TableRow { header: false, .. })));
            if !together {
                push(block.text.end..block.text.end, MarkdownRowKind::Blank);
            }
        }
        if titled_front && doc.blocks.len() == 2 {
            front_under_title(doc, width, &mut rows, &mut lines);
        }
        Self {
            preview,
            width,
            rows,
            source_lines: lines.into(),
        }
    }
}

/// The front matter's rows put under the title's (whose closing blank row they take the place of).
fn front_under_title(doc: &lenz_content::markdown::MarkdownDocument, width: u16, rows: &mut Vec<MarkdownRow>, lines: &mut Vec<usize>) {
    let line = lines.last().copied().unwrap_or(0);
    if rows.last().is_some_and(|r| matches!(r.kind, MarkdownRowKind::Blank)) {
        rows.pop();
        lines.pop();
    }
    let end = doc.blocks.first().map_or(0, |b| b.text.end);
    for (range, kind) in front_rows(doc, 0, width, true).into_iter().chain([(end..end, MarkdownRowKind::Blank)]) {
        rows.push(MarkdownRow { block: 0, range, kind });
        lines.push(line);
    }
}

/// Front matter block `b`'s rows: on a page one line (its status and tags as chips, other keys beside their values,
/// the reading time at its right) over a rule; the property table when that is too long for a line, or in a popup.
fn front_rows(doc: &lenz_content::markdown::MarkdownDocument, b: usize, width: u16, page: bool) -> Vec<(Range<usize>, MarkdownRowKind)> {
    let Some(block) = doc.blocks.get(b) else { return Vec::new() };
    let text = |r: &Range<usize>| doc.text.get(r.clone()).unwrap_or_default();
    // Each key with its values, as `properties` reads them: `key: value`, `key: [a, b]` or `- item` lines.
    let mut keys: Vec<(Range<usize>, Vec<Range<usize>>)> = Vec::new();
    let mut at = block.text.start;
    for line in text(&block.text).split('\n') {
        let start = at;
        at += line.len() + 1;
        let trimmed = line.trim_start();
        let lead = start + line.len() - trimmed.len();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("- ") && let Some(key) = keys.last_mut() {
            key.1.push(lead + 2..lead + 2 + item.trim_end().len());
            continue;
        }
        let Some((name, rest)) = line.split_once(':') else { continue };
        let value = rest.trim();
        let from = start + name.len() + 1 + (rest.len() - rest.trim_start().len());
        let mut values = Vec::new();
        if let Some(list) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
            let mut item = from + 1;
            for part in list.split(',') {
                let trimmed = part.trim().trim_matches(['"', '\'']);
                let offset = part.find(trimmed).unwrap_or(0);
                if !trimmed.is_empty() {
                    values.push(item + offset..item + offset + trimmed.len());
                }
                item += part.len() + 1;
            }
        } else if !value.is_empty() {
            values.push(from..from + value.len());
        }
        keys.push((start..start + name.len(), values));
    }
    let measure = width.min(MEASURE) as usize;
    let minutes = doc.text.split_whitespace().count().div_ceil(200).max(1);
    let mut parts = Vec::new();
    let mut used = 0;
    for (key, values) in &keys {
        let name = text(key).trim();
        let chips = name == "tags" || name == "status";
        if !chips {
            parts.push((key.clone(), BylinePart::Key));
            used += UnicodeWidthStr::width(text(key)) + 1;
        }
        for value in values {
            parts.push((value.clone(), if name == "status" { BylinePart::Status } else if chips { BylinePart::Tag } else { BylinePart::Value }));
            used += UnicodeWidthStr::width(text(value)) + if chips { 3 } else { 1 };
        }
        used += 1;
    }
    if page && keys.len() <= 6 && used + format!("{minutes} min read").len() + 2 <= measure {
        let end = block.text.end;
        return vec![(block.text.start..block.text.start, MarkdownRowKind::Byline { parts, minutes }), (end..end, MarkdownRowKind::Rule { edges: Vec::new(), width: measure as u16 })];
    }
    let column = keys.iter().map(|k| UnicodeWidthStr::width(text(&k.0))).max().unwrap_or(0) + 4;
    let mut rows = vec![(block.text.start..block.text.start, MarkdownRowKind::PropertiesLabel)];
    for (key, values) in keys {
        let tags = text(&key).trim() == "tags";
        rows.push((key, MarkdownRowKind::Property { column: column.min(width as usize / 2) as u16, values, tags }));
    }
    rows
}

/// The column widths of the table starting at `rows[0]` (its consecutive rows) in `room` columns: whole cells when
/// they fit, else wrapped by [`lenz_content::markdown::table_widths`].
fn table_columns(doc: &lenz_content::markdown::MarkdownDocument, rows: &[lenz_content::markdown::Block], room: usize) -> Vec<usize> {
    let (mut natural, mut minimum) = (Vec::<f32>::new(), Vec::<f32>::new());
    for (i, block) in rows.iter().enumerate() {
        let BlockKind::TableRow { cells, header, .. } = &block.kind else { break };
        // another table's header: this one's rows are over
        if *header && i > 0 { break; }
        natural.resize(natural.len().max(cells.len()), 0.0);
        minimum.resize(natural.len(), 0.0);
        for (j, cell) in cells.iter().enumerate() {
            let text = doc.text.get(cell.clone()).unwrap_or_default();
            natural[j] = natural[j].max(UnicodeWidthStr::width(text) as f32);
            minimum[j] = minimum[j].max(text.split_whitespace().map(UnicodeWidthStr::width).max().unwrap_or(0) as f32);
        }
    }
    let gaps = CELL_GAP * natural.len().saturating_sub(1);
    let available = room.saturating_sub(gaps).max(natural.len()) as f32;
    lenz_content::markdown::table_widths(&natural, &minimum, available).into_iter().map(|w| (w.floor() as usize).max(1)).collect()
}

fn markdown_image_size(image: &lenz_content::image::Pixels, width: u16) -> (f64, u16, usize) {
    // Bound image layout metadata even for extremely tall, narrow decoded images.
    const MAX_ROWS: usize = 20;
    let scale = (width as f64 / image.width().max(1) as f64)
        .min((MAX_ROWS * 2) as f64 / image.height().max(1) as f64)
        .min(1.0);
    (
        scale,
        (image.width() as f64 * scale).floor().max(1.0) as u16,
        (image.height() as f64 * scale / 2.0).ceil().max(1.0) as usize,
    )
}

fn preview_source(doc: &lenz_content::markdown::MarkdownDocument, offset: usize) -> Option<usize> {
    use lenz_content::markdown::Origin;
    let i = doc
        .segments
        .partition_point(|segment| segment.text.end <= offset);
    let segment = doc.segments.get(i)?;
    if !segment.text.contains(&offset) {
        return None;
    }
    match &segment.origin {
        Origin::Direct(range) => Some(range.start + offset - segment.text.start),
        Origin::Normalized(range) => Some(range.start),
        Origin::Synthetic => None,
    }
}

/// A block's text as drawn after its prefix: a list item's text starts with its marker (and a task's `[ ] `), which
/// the prefix shows instead.
fn markdown_body(block: &lenz_content::markdown::Block) -> Range<usize> {
    match &block.kind {
        BlockKind::ListItem { marker, checked } => (block.text.start + marker.len() + 1 + if checked.is_some() { 4 } else { 0 }).min(block.text.end)..block.text.end,
        _ => block.text.clone(),
    }
}

fn markdown_prefix(block: &lenz_content::markdown::Block, width: u16) -> String {
    let bars = "│ ".repeat(block.quote_depth.min(6) as usize);
    match &block.kind {
        BlockKind::ListItem { marker, checked } => format!(
            "{bars}{}{} ",
            "  ".repeat(block.list_depth.min(12) as usize),
            checked.map_or_else(
                || marker.clone(),
                // geometric squares: terminals draw ☑ as a double-width emoji
                |checked| if checked { "▣".into() } else { "□".into() }
            )
        ),
        BlockKind::Rule => "─".repeat(width.min(MEASURE) as usize),
        _ => bars,
    }
}

fn wrap_ranges(text: &str, columns: usize) -> Vec<Range<usize>> {
    let (mut first, mut width) = (0, 0);
    let mut space = None;
    let mut rows = Vec::new();
    for (at, g) in text.grapheme_indices(true) {
        if g == "\n" {
            rows.push(first..at);
            first = at + 1;
            width = 0;
            space = None;
            continue;
        }
        let w = if g == "\t" {
            4
        } else {
            UnicodeWidthStr::width(g)
        };
        if width + w > columns.max(1) && width > 0 {
            if let Some((end, used)) = space.filter(|&(end, _)| end > first && end <= at) {
                rows.push(first..end);
                first = end;
                width -= used;
            }
            if width + w > columns.max(1) && width > 0 {
                rows.push(first..at);
                first = at;
                width = 0;
            }
            space = None;
        }
        width += w;
        if g.chars().all(char::is_whitespace) { space = Some((at + g.len(), width)); }
    }
    rows.push(first..text.len());
    rows
}

fn draw_markdown(
    buf: &mut Buffer,
    geometry: &mut PaneGeometry,
    selection: Option<code_core::session::Selection>,
    layout: &MarkdownLayout,
    p: &Palette,
) {
    let area = geometry.text;
    let preview = &layout.preview;
    // The reading colours both frontends share: neutral prose, one link colour, a neutral chip for inline code.
    let c = lenz_content::theme::ReadingColors::new(p);
    for (n, row) in layout
        .rows
        .iter()
        .skip(geometry.preview_top)
        .take(area.height as usize)
        .enumerate()
    {
        let y = area.y + n as u16;
        let block = &preview.doc.blocks[row.block];
        // A callout's bar and title take its colour; quote bars and list markers are quiet.
        let tone = block.callout.map_or(c.muted, |k| c.callout_title(p, k.kind));
        let bars = "│ ".repeat(block.quote_depth.min(6) as usize);
        let indent = UnicodeWidthStr::width(markdown_prefix(block, area.width).as_str()).min(area.width as usize) as u16;
        let full = Rect::new(area.x, y, area.width, 1);
        let text = style(c.text, p.bg);
        match &row.kind {
            MarkdownRowKind::Blank => {
                // Inside a callout or quote the bar runs on between its blocks.
                let next = preview.doc.blocks.get(row.block + 1);
                if block.quote_depth > 0 && next.is_some_and(|b| b.quote_depth > 0 && b.callout.map(|c| c.id) == block.callout.map(|c| c.id)) {
                    line(buf, full, bars.trim_end(), style(tone, p.bg));
                }
                continue;
            }
            MarkdownRowKind::Image(image_row) => {
                if let Some(Ok(image)) = preview
                    .images
                    .as_ref()
                    .and_then(|images| images.get(&row.block))
                {
                    let (scale, width, _) = markdown_image_size(image, area.width);
                    if scale <= 0.0 {
                        continue;
                    }
                    for x in 0..width.min(area.width) {
                        let sx = ((x as f64 / scale) as u32).min(image.width() - 1);
                        let sy = ((*image_row as f64 * 2.0 / scale) as u32).min(image.height() - 1);
                        let sy2 = (((*image_row as f64 * 2.0 + 1.0) / scale) as u32)
                            .min(image.height() - 1);
                        let pixel = |sy| {
                            let rgba = image.get_pixel(sx, sy).0;
                            let alpha = rgba[3] as u32;
                            let ch = |i: usize, shift: u32| {
                                ((rgba[i] as u32 * alpha + ((p.bg >> shift) & 255) * (255 - alpha))
                                    / 255) as u8
                            };
                            Color::Rgb(ch(0, 16), ch(1, 8), ch(2, 0))
                        };
                        buf.set_stringn(
                            area.x + x,
                            y,
                            "▀",
                            1,
                            Style::default().fg(pixel(sy)).bg(pixel(sy2)),
                        );
                    }
                }
            }
            MarkdownRowKind::Caption(width) => {
                if let BlockKind::Image { alt, .. } = &block.kind {
                    let alt = alt.trim();
                    let lead = (*width as usize).saturating_sub(UnicodeWidthStr::width(alt)) as u16 / 2;
                    line(buf, Rect::new(area.x + lead.min(area.width), y, area.width.saturating_sub(lead), 1), alt, style(c.muted, p.bg));
                }
            }
            MarkdownRowKind::MissingImage => {
                if let BlockKind::Image { alt, .. } = &block.kind {
                    let why = preview
                        .images
                        .as_ref()
                        .and_then(|images| images.get(&row.block))
                        .and_then(|image| image.as_ref().err())
                        .copied()
                        .unwrap_or("loading image…");
                    line(buf, full, &format!("[Image: {alt} · {why}]"), style(c.muted, p.bg));
                }
            }
            MarkdownRowKind::Text { first } => {
                // A list marker on an item's first row only; quote bars on every row.
                let prefix = if *first { markdown_prefix(block, area.width) } else { bars.clone() };
                line(buf, full, &prefix, style(if matches!(block.kind, BlockKind::ListItem { checked: Some(_), .. }) { c.text } else { tone }, p.bg));
                geometry.rows.push((y, n, 0));
                // A quotation is set in italic, in the heading's brighter colour.
                let quoted = block.quote_depth > u16::from(block.callout.is_some()) && matches!(block.kind, BlockKind::Paragraph);
                let base = if quoted { style(c.heading, p.bg).add_modifier(Modifier::ITALIC) } else { text };
                let mut x = draw_range(buf, geometry, n, (area.x + indent, y, area.right()), preview, row.block, row.range.clone(), selection, p, base);
                end_hit(geometry, n, x, y, area.right(), row.range.end);
                if matches!(block.kind, BlockKind::Heading(_)) && row.range.end >= markdown_body(block).end {
                    // How far its section's tasks have come, beside the heading.
                    let tasks: Vec<bool> = preview.doc.blocks[row.block + 1..].iter().take_while(|b| !matches!(b.kind, BlockKind::Heading(_))).filter_map(|b| match b.kind { BlockKind::ListItem { checked, .. } => checked, _ => None }).collect();
                    if !tasks.is_empty() {
                        let done = tasks.iter().filter(|d| **d).count();
                        let filled = (6 * done + tasks.len() / 2) / tasks.len();
                        x = x.saturating_add(2);
                        for (part, colour) in [("━".repeat(filled), c.text), ("━".repeat(6 - filled), c.rule), (format!(" {done} of {}", tasks.len()), c.muted)] {
                            if x < area.right() {
                                line(buf, Rect::new(x, y, area.right() - x, 1), &part, style(colour, p.bg));
                            }
                            x = x.saturating_add(UnicodeWidthStr::width(part.as_str()) as u16);
                        }
                    }
                }
            }
            MarkdownRowKind::CodeHeader | MarkdownRowKind::Code => {
                line(buf, full, &bars, style(tone, p.bg));
                let band = style(c.text, c.block_bg);
                let left = area.x + indent;
                line(buf, Rect::new(left, y, area.right().saturating_sub(left), 1), "", band);
                if matches!(row.kind, MarkdownRowKind::CodeHeader) {
                    let language = match &block.kind { BlockKind::Code { language: Some(language) } => language.as_str(), _ => "text" };
                    line(buf, Rect::new(left + 1, y, area.right().saturating_sub(left + 1), 1), language, style(c.muted, c.block_bg));
                    // Copy at the band's right: a press chooses this block and runs the shared command.
                    let button = Rect::new(area.right().saturating_sub(6).max(left), y, 6.min(area.right().saturating_sub(left)), 1);
                    line(buf, button, " Copy ", style(c.heading, c.chip_bg));
                    geometry.copies.push((button, preview.version, block.text.start));
                    continue;
                }
                geometry.rows.push((y, n, 0));
                let x = draw_range(buf, geometry, n, (left + 1, y, area.right()), preview, row.block, row.range.clone(), selection, p, band);
                end_hit(geometry, n, x, y, area.right(), row.range.end);
            }
            MarkdownRowKind::CalloutTitle => {
                let icon = block.callout.map_or("", |c| lenz_content::theme::callout_icon(c.kind));
                let lead = format!("{bars}{icon} ");
                line(buf, full, &lead, style(tone, p.bg).add_modifier(Modifier::BOLD));
                let left = area.x + UnicodeWidthStr::width(lead.as_str()).min(area.width as usize) as u16;
                geometry.rows.push((y, n, 0));
                if row.range.is_empty() {
                    let label = block.callout.map_or("", |c| c.kind.label());
                    line(buf, Rect::new(left, y, area.right().saturating_sub(left), 1), label, style(tone, p.bg).add_modifier(Modifier::BOLD));
                } else {
                    let x = draw_range(buf, geometry, n, (left, y, area.right()), preview, row.block, row.range.clone(), selection, p, style(tone, p.bg).add_modifier(Modifier::BOLD));
                    end_hit(geometry, n, x, y, area.right(), row.range.end);
                }
            }
            MarkdownRowKind::Byline { parts, minutes } => {
                geometry.rows.push((y, n, 0));
                let mut x = area.x;
                for (i, (range, part)) in parts.iter().enumerate() {
                    let chip = matches!(part, BylinePart::Status | BylinePart::Tag);
                    let base = match part {
                        BylinePart::Status => style(c.text, c.chip_bg).add_modifier(Modifier::BOLD),
                        BylinePart::Tag => style(c.text, c.chip_bg),
                        BylinePart::Key | BylinePart::Value => style(c.muted, p.bg),
                    };
                    // A key starts a group, a space further from the one before it.
                    if *part == BylinePart::Key && i > 0 { x = x.saturating_add(1); }
                    if chip && x < area.right() {
                        line(buf, Rect::new(x, y, 1, 1), " ", base);
                        x += 1;
                    }
                    x = draw_range(buf, geometry, n, (x, y, area.right()), preview, row.block, range.clone(), selection, p, base);
                    if chip && x < area.right() {
                        line(buf, Rect::new(x, y, 1, 1), " ", base);
                        x += 1;
                    }
                    x = x.saturating_add(1);
                }
                let label = format!("{minutes} min read");
                let right = area.x + area.width.min(MEASURE);
                let at = right.saturating_sub(label.len() as u16);
                if at > x {
                    line(buf, Rect::new(at, y, right - at, 1), &label, style(c.muted, p.bg));
                }
            }
            MarkdownRowKind::PropertiesLabel => line(buf, full, "Properties", style(c.muted, p.bg)),
            MarkdownRowKind::Property { column, values, tags } => {
                geometry.rows.push((y, n, 0));
                draw_range(buf, geometry, n, (area.x, y, area.right()), preview, row.block, row.range.clone(), selection, p, style(c.muted, p.bg));
                let mut x = area.x + column;
                for value in values {
                    let chip = if *tags { style(c.text, c.chip_bg) } else { text };
                    if *tags && x < area.right() {
                        line(buf, Rect::new(x, y, 1, 1), " ", chip);
                        x += 1;
                    }
                    x = draw_range(buf, geometry, n, (x, y, area.right()), preview, row.block, value.clone(), selection, p, chip);
                    if *tags && x < area.right() {
                        line(buf, Rect::new(x, y, 1, 1), " ", chip);
                        x += 1;
                    }
                    x = x.saturating_add(2);
                }
            }
            MarkdownRowKind::Table { cells, edges, header } => {
                line(buf, full, &bars, style(tone, p.bg));
                let left = area.x + indent;
                for edge in edges {
                    if left + edge < area.right() {
                        line(buf, Rect::new(left + edge, y, 1, 1), "│", style(c.rule_strong, p.bg));
                    }
                }
                geometry.rows.push((y, n, 0));
                let base = if *header { style(c.muted, p.bg).add_modifier(Modifier::BOLD) } else { text };
                for (at, range) in cells {
                    draw_range(buf, geometry, n, (left + at, y, area.right()), preview, row.block, range.clone(), selection, p, base);
                }
            }
            MarkdownRowKind::Rule { edges, width } => {
                let mut rule: Vec<char> = vec!['─'; *width as usize];
                for edge in edges {
                    if let Some(c) = rule.get_mut(*edge as usize) {
                        *c = '┼';
                    }
                }
                let left = area.x + indent;
                line(buf, full, &bars, style(tone, p.bg));
                line(buf, Rect::new(left, y, area.right().saturating_sub(left), 1), &rule.into_iter().collect::<String>(), style(c.rule_strong, p.bg));
            }
        }
    }
}

/// Draw `range` of block `b`'s rendered text from `x` on row `y` (cut at `right`) in `base` with its inline styles,
/// syntax colours and the selection, recording where each grapheme is; returns the column after it.
#[allow(clippy::too_many_arguments)]
fn draw_range(
    buf: &mut Buffer,
    geometry: &mut PaneGeometry,
    n: usize,
    (mut x, y, right): (u16, u16, u16),
    preview: &code_core::markdown::Preview,
    b: usize,
    range: Range<usize>,
    selection: Option<code_core::session::Selection>,
    p: &Palette,
    base: Style,
) -> u16 {
    let Some(block) = preview.doc.blocks.get(b) else { return x };
    let c = lenz_content::theme::ReadingColors::new(p);
    let prose = !matches!(block.kind, BlockKind::Code { .. } | BlockKind::Literal | BlockKind::Properties);
    for (local, grapheme) in preview.doc.text.get(range.clone()).unwrap_or_default().grapheme_indices(true) {
        let offset = range.start + local;
        let mut st = base;
        // Three heading tiers, by weight and rule rather than colour: the title underlined, sections bright, the rest
        // bold.
        match block.kind {
            BlockKind::Heading(1) => st = st.fg(color(c.heading)).add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            BlockKind::Heading(2) => st = st.fg(color(c.heading)).add_modifier(Modifier::BOLD),
            BlockKind::Heading(_) => st = st.add_modifier(Modifier::BOLD),
            _ => {}
        }
        if let Some(run) = block.runs.iter().find(|run| run.text.contains(&offset)) {
            let s = run.style;
            if s.strong {
                st = st.fg(color(c.heading)).add_modifier(Modifier::BOLD);
            }
            if s.emphasis {
                st = st.add_modifier(Modifier::ITALIC);
            }
            if s.strike {
                st = st.add_modifier(Modifier::CROSSED_OUT);
            }
            // Every link: the one hue in running text, underlined.
            if s.link || s.wikilink {
                st = st.fg(color(c.link)).add_modifier(Modifier::UNDERLINED);
            }
            if (s.code || s.tag) && prose {
                st = st.fg(color(c.chip_fg)).bg(color(c.chip_bg));
            }
            if s.highlight {
                st = st.bg(color(c.highlight));
            }
        }
        if let Some(spans) = preview.syntax.get(&b)
            && let Some((_, capture)) =
                spans.iter().find(|(range, _)| range.contains(&offset))
        {
            st = st.fg(color(p.syntax_color(*capture)));
        }
        if selection.is_some_and(|s| s.range().contains(&offset)) {
            st = st.bg(color(p.sel_bg));
        }
        if selection.is_some_and(|s| s.anchor == s.head && s.head == offset) {
            st = st.add_modifier(Modifier::REVERSED);
        }
        let width = if grapheme == "\t" {
            4
        } else {
            UnicodeWidthStr::width(grapheme) as u16
        };
        if x.saturating_add(width) <= right {
            buf.set_stringn(
                x,
                y,
                if grapheme == "\t" { "    " } else { grapheme },
                width as usize,
                st,
            );
            geometry.hits.push(TextHit {
                x,
                y,
                width: width.max(1),
                line: n,
                byte: offset,
            });
        }
        x = x.saturating_add(width);
    }
    x
}

/// The rest of row `y` from `x` selects the end of its text.
fn end_hit(geometry: &mut PaneGeometry, n: usize, x: u16, y: u16, right: u16, byte: usize) {
    if x < right {
        geometry.hits.push(TextHit { x, y, width: right - x, line: n, byte });
    }
}


/// `text` wrapped to `columns`, at most `max` lines, the last ending in `…` when cut.
fn wrap(text: &str, columns: usize, max: usize) -> Vec<String> {
    let mut lines: Vec<String> = text.lines().flat_map(|l| wrap_text(l, columns.max(8))).collect();
    while lines.last().is_some_and(|l| l.trim().is_empty()) { lines.pop(); }
    if lines.len() > max {
        lines.truncate(max);
        if let Some(last) = lines.last_mut() { last.push('…'); }
    }
    lines
}

/// Dialog and list text in rows of `columns` cells, broken after spaces and punctuation as the editor wraps (a word
/// longer than the row is cut at the edge).
pub(crate) fn wrap_text(text: &str, columns: usize) -> Vec<String> {
    wrap_rows(text, columns).map(|(_, row)| row.to_owned()).collect()
}

/// The rows of [`wrap_text`], each with the byte of the text it starts at.
fn wrap_rows(text: &str, columns: usize) -> impl Iterator<Item = (usize, &str)> {
    let mut start = 0;
    text.split('\n').flat_map(move |line| {
        let (from, mut at) = (start, 0);
        start += line.len() + 1;
        lenz_content::wrap::wrap_starts(line, columns).into_iter().chain([line.len()]).map(move |end| {
            let row = (from + at, line.get(at..end).unwrap_or_default().trim_end_matches(' '));
            at = end;
            row
        })
    })
}

/// The colours of the block of code that byte `at` of a preview's text is in; None outside of one.
fn code_spans(preview: &code_core::markdown::Preview, at: usize) -> Option<&[(Range<usize>, lenz_content::highlight::Capture)]> {
    let block = preview.doc.blocks.iter().position(|b| matches!(b.kind, BlockKind::Code { .. }) && b.text.start <= at && at <= b.text.end)?;
    Some(preview.syntax.get(&block).map_or(&[], Vec::as_slice))
}

/// `row` in the parts that have one colour each.
fn cuts(spans: &[(Range<usize>, lenz_content::highlight::Capture)], row: Range<usize>) -> Vec<(Range<usize>, Option<lenz_content::highlight::Capture>)> {
    let (mut parts, mut at) = (Vec::new(), row.start);
    for (span, capture) in spans {
        let (from, to) = (span.start.max(at), span.end.min(row.end));
        if from >= to { continue; }
        if at < from { parts.push((at..from, None)); }
        parts.push((from..to, Some(*capture)));
        at = to;
    }
    if at < row.end { parts.push((at..row.end, None)); }
    parts
}

const HELP: &str = "Lenz Code\n\nF10 opens every shared editor command, including its availability and disabled reason. Type to filter, use arrows to choose, Enter to run.\n\nCtrl+K / Double Shift  Search Everywhere\nCtrl+P / Ctrl+Shift+N  Find file (name:line:column)\nCtrl+Alt+Shift+N  Find symbol\nCtrl+Shift+A / Ctrl+Shift+P  Find action\nTab / Shift+Tab in Search Everywhere  Change scope\nCtrl+O  Open file\nF10 → Open folder  Browse folder\nCtrl+F  Find in file\nF3 / Shift+F3  Next / previous match (Up / Down in find: earlier searches)\nAlt+C / W / R / L  Find case / word / regex / in selection · Tab or Ctrl+Alt+R: replace\nCtrl+Shift+F  Search project\nCtrl+G  Go to line\nCtrl+Shift+E  Focus explorer\nTab / Shift+Tab  Indent / outdent in editable source; cycle controls outside source input mode\nArrows / PageUp / PageDown  Navigate\nShift+arrows  Extend selection\nCtrl+A / Ctrl+C  Select all / copy\nCtrl+S  Save draft\nCtrl+Z / Ctrl+Shift+Z  Undo / redo\nTyping / bracketed paste  Edit source on supported input backends\nClick or drag  Select source text (double: word, triple: its syntax group)\nAlt+B  Annotate with Git blame (click an annotation for its commit)\nCtrl+`  Git branches (or click the branch in the top bar)\nSpace in the explorer, then Ctrl+D  Compare two entries\nRight-click text  Shared context actions\nClick a fold mark  Fold or unfold\nClick a test's ▶ in the gutter  Run it (F10 → Run: rerun, stop, results)\nCtrl+F4  Close tab\nCtrl+W / Ctrl+Shift+W  Grow / shrink selection (VS Code keymap: Alt+Shift+Right / Left)\nCtrl+Alt+Down / Up  Add a cursor below / above (in both keymaps; the palette has both)\nAlt+Shift+Down / Up  Duplicate the line or selection below / above\nCtrl+Shift+Down / Up  Move the line or selection down / up (VS Code keymap: Alt+Down / Up)\nCtrl+/ or Alt+/  Comment or uncomment the selection\nAlt+J  Select the word, then the next occurrence, at every cursor\nEsc  Back to one cursor, then close a dialog or pending request\nCtrl+Q  Close this view (Ctrl+Shift+Q: all views)\nF2  Language server status and recovery\nShift+F2  Full status details (Ctrl+C copies)\nEsc  Close dialog, documentation or cancel a pending request\n\nThe Application group in F10 holds Keymap… (preset, rebinding, every chord). F10 also provides bookmarks, history, results, provider controls, themes, split panes, breadcrumbs, hints, sticky scroll, source/preview presentation and the Git comparisons in Lenz Diff.\n\nTerminal capabilities\nImages use true-color half-block cells; Markdown images fit within 20 terminal rows. Text uses terminal fonts and cell widths; italic, underline and strike depend on the terminal. Markdown is rendered from the same parsed document and local images as the GUI. Source selection keeps UTF-8 coordinates. Clipboard uses OSC 52 and requires terminal support. Double Shift needs modifier key reports from a terminal supporting the enhanced keyboard protocol; Ctrl+K always opens Search Everywhere. Modified arrows are reported as such only by terminals that send them, and Ctrl+/ often arrives as Ctrl+_, so Add Cursor Below / Above, Move Lines, Duplicate Lines and Toggle Comment stay in the Edit menu and the palette (F10). Independent windows retain their own views.\n\nEditing changes an unsaved draft; Ctrl+S writes it. Closing its last view asks Save, Discard or Cancel. Read-only mode blocks editing. Git checkouts and branches also change your repository.\n\nEsc closes this help.";

#[cfg(test)]
#[path = "render_tests.rs"]
mod render_tests;
