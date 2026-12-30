//! Dashboards: a TOML file that lists saved charts, shown as one page over its tab. Its charts are read on sessions of
//! its own that only read; pointing at a date marks it in every chart, and picking in one filters the others.
use std::{collections::{BTreeSet, HashMap}, path::{Path, PathBuf}, time::Duration};

use code_core::{session::{Command as Code, Session}, text::{EditKind, TextEdit}};
use lenz_content::field_edit::Cursor;

pub mod board;
pub mod cross;
pub mod file;
mod read;
#[cfg(all(feature = "ai", unix))]
pub(crate) use read::plain;
pub mod values;

use crate::{Area, Command, Dialog, Editor, GridMove, Pick as List, PickKind, Prompt, PromptField, PromptKind, Ready, Sql, TextField, active_file, chart::Spot, colors::Painted, mark::Marked, panel::Item, saved};
use board::{Board, Side, View};
use file::{Change, Parameter, Show, Takes};

/// The folder of the user's dashboards, beside the consoles'.
pub(crate) const FOLDER: &str = "dashboards";
/// The largest file looked at for a dashboard.
const LARGE: usize = 1 << 20;

const NONE: &str = "Open a dashboard first";
const EMPTY: &str = "This dashboard has no charts yet";
const LAYOUT: &str = "Choose Edit Layout first";

/// What a dashboard can do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dash {
    /// A new one, named first.
    New,
    /// The selected dashboard of the Database panel to the trash.
    Delete,
    /// The saved chart selected in the panel, or whose file is open, to a dashboard chosen from a list.
    AddTo,
    /// A saved chart chosen from a list, to this one.
    AddChart,
    /// A text of its own, or the selected one's words again.
    AddText,
    /// Read every chart again.
    Refresh,
    /// The first reading the user was asked about.
    Allow,
    /// The file's text over the page, or the page alone.
    Text,
    /// How often it is read again by itself.
    Every,
    /// The values its charts' SQL takes.
    Values,
    EditLayout,
    Point(Option<(usize, Spot)>),
    Select(usize),
    Go(GridMove),
    Scroll(u16),
    /// The first row of the list over the page.
    Top(usize),
    /// Filter the other charts by a place of this one, or no longer; `add`: beside what is picked in it already.
    Pick { tile: usize, mark: Marked, add: bool },
    /// Filter by a series, from the chart's names.
    PickSeries { tile: usize, series: usize, add: bool },
    /// Filter by the place pointed at.
    PickHere,
    Unpick(usize),
    ClearPicks,
    /// The selected chart over the whole page, or back.
    Full,
    /// The rows behind the selected chart, or behind what is picked in it.
    Rows,
    /// The selected chart's file.
    Query,
    /// Back from a chart over the page, the last pick, or Edit Layout.
    Back,
    Move(Side),
    Wider,
    Narrower,
    Taller,
    Shorter,
    Place,
    Show,
    /// The colours of every chart on it.
    Colors,
    /// Those of the selected chart, here alone.
    TileColors,
    Remove,
    /// The size a chart is dragged to, not kept yet.
    Sizing(Option<(usize, u8, u16)>),
    /// The size dragged to, kept.
    Sized,
    Drop(Change),
    Undo,
    Redo,
    Save,
}

/// A dashboard's commands, in the menus while one is in front.
pub const MENU: &[Command] = &[
    Command::Dash(Dash::Refresh), Command::Dash(Dash::Every), Command::Dash(Dash::Values), Command::Dash(Dash::Allow), Command::Dash(Dash::PickHere), Command::Dash(Dash::ClearPicks),
    Command::Dash(Dash::Full), Command::Dash(Dash::Rows), Command::Dash(Dash::Query), Command::Dash(Dash::Text),
    Command::Dash(Dash::EditLayout), Command::Dash(Dash::AddChart), Command::Dash(Dash::AddText), Command::Dash(Dash::Colors), Command::Dash(Dash::TileColors),
    Command::Dash(Dash::Move(Side::Left)), Command::Dash(Dash::Move(Side::Right)), Command::Dash(Dash::Move(Side::Up)), Command::Dash(Dash::Move(Side::Down)),
    Command::Dash(Dash::Wider), Command::Dash(Dash::Narrower), Command::Dash(Dash::Taller), Command::Dash(Dash::Shorter), Command::Dash(Dash::Place), Command::Dash(Dash::Show), Command::Dash(Dash::Remove),
];

/// The commands of a chart, shown in its title's line while it is pointed at or has the keys.
pub const TILE: &[Dash] = &[Dash::Full, Dash::Rows, Dash::Query];
/// Those of a chart while the layout is edited.
pub const TILE_LAYOUT: &[Dash] = &[Dash::Move(Side::Left), Dash::Move(Side::Right), Dash::Move(Side::Up), Dash::Move(Side::Down), Dash::Narrower, Dash::Wider, Dash::Shorter, Dash::Taller, Dash::Place, Dash::Show, Dash::TileColors, Dash::Remove];

impl Dash {
    pub fn label(&self) -> &'static str {
        match self {
            Dash::New => "New Dashboard…",
            Dash::Delete => "Move Dashboard to Trash",
            Dash::AddTo => "Add to Dashboard…",
            Dash::AddChart => "Add Chart…",
            Dash::AddText => "Add or Change Text…",
            Dash::Refresh => "Refresh Dashboard",
            Dash::Allow => "Read This Dashboard",
            Dash::Text => "Show / Hide Dashboard Code",
            Dash::Every => "Refresh Every…",
            Dash::Values => "Dashboard Parameters…",
            Dash::EditLayout => "Edit Layout",
            Dash::Point(_) => "Point at Chart",
            Dash::Select(_) | Dash::Go(_) => "Move in Dashboard",
            Dash::Scroll(_) | Dash::Top(_) => "Scroll Dashboard",
            Dash::Pick { .. } | Dash::PickSeries { .. } | Dash::PickHere => "Filter Other Charts by This",
            Dash::Unpick(_) => "Clear Filter",
            Dash::ClearPicks => "Clear Dashboard Filters",
            Dash::Full => "Chart over Whole Page",
            Dash::Rows => "Show Chart's Rows",
            Dash::Query => "Open Chart's Query",
            Dash::Back => "Back",
            Dash::Move(Side::Left) => "Move Chart Left",
            Dash::Move(Side::Right) => "Move Chart Right",
            Dash::Move(Side::Up) => "Move Chart Up",
            Dash::Move(Side::Down) => "Move Chart Down",
            Dash::Wider => "Wider Chart",
            Dash::Narrower => "Narrower Chart",
            Dash::Taller => "Taller Chart",
            Dash::Shorter => "Shorter Chart",
            Dash::Place => "Beside, Below or on a New Row",
            Dash::Show => "Chart, Table or Figures",
            Dash::Colors => "Dashboard Colors…",
            Dash::TileColors => "Chart's Colors Here…",
            Dash::Remove => "Remove from Dashboard",
            Dash::Sizing(_) | Dash::Sized => "Resize Chart",
            Dash::Drop(_) => "Move Chart",
            Dash::Undo => "Undo",
            Dash::Redo => "Redo",
            Dash::Save => "Save",
        }
    }

    /// Whether it only looks around in the page, which the pointer does in the pane not in front too.
    fn looks(&self) -> bool { matches!(self, Dash::Point(_) | Dash::Scroll(_) | Dash::Top(_)) }

    /// A word for its control on a chart's own line, where its full name stands under the pointer.
    pub fn word(&self) -> &'static str {
        match self {
            Dash::Full => "Whole Page",
            Dash::Rows => "Rows",
            Dash::Query => "Query",
            Dash::Move(Side::Left) => "←",
            Dash::Move(Side::Right) => "→",
            Dash::Move(Side::Up) => "↑",
            Dash::Move(Side::Down) => "↓",
            Dash::Narrower => "−Width",
            Dash::Wider => "+Width",
            Dash::Shorter => "−Height",
            Dash::Taller => "+Height",
            Dash::Place => "Place",
            Dash::Show => "Show As",
            Dash::TileColors => "Colors",
            Dash::Remove => "Remove",
            Dash::Refresh => "Refresh",
            Dash::Text => "Code",
            Dash::Allow => "Read",
            other => other.label(),
        }
    }

    /// The key it has on the page.
    pub fn key(&self) -> Option<&'static str> {
        Some(match self {
            Dash::Refresh => "F5 on a dashboard",
            Dash::Full => "Enter on a dashboard",
            Dash::Rows => "r on a dashboard",
            Dash::Query => "o on a dashboard",
            Dash::Text => "t on a dashboard",
            Dash::Values => "p on a dashboard",
            Dash::EditLayout => "e on a dashboard",
            Dash::PickHere => "Space on a chart over the page",
            Dash::ClearPicks => "x on a dashboard",
            Dash::Move(_) => "Shift+Arrows in Edit Layout",
            Dash::Wider | Dash::Narrower => "+ and - in Edit Layout",
            Dash::Taller | Dash::Shorter => "> and < in Edit Layout",
            Dash::Place => "b in Edit Layout",
            Dash::Show => "s in Edit Layout",
            Dash::Colors => "c on a dashboard",
            Dash::TileColors => "c in Edit Layout",
            Dash::Remove => "Delete in Edit Layout",
            _ => return None,
        })
    }

    /// What a typed character does on the page.
    pub fn typed(c: char, editing: bool) -> Option<Self> {
        Some(match c {
            'r' => Dash::Rows,
            'o' => Dash::Query,
            't' => Dash::Text,
            'p' => Dash::Values,
            'e' => Dash::EditLayout,
            'x' => Dash::ClearPicks,
            ' ' => Dash::PickHere,
            '+' | '=' if editing => Dash::Wider,
            '-' if editing => Dash::Narrower,
            '>' if editing => Dash::Taller,
            '<' if editing => Dash::Shorter,
            'b' if editing => Dash::Place,
            's' if editing => Dash::Show,
            'c' => if editing { Dash::TileColors } else { Dash::Colors },
            _ => return None,
        })
    }
}

/// Whether one of Lenz Code's commands runs from its key while a page covers its file: those about files, tabs and the
/// window, and none that would change or search text the user does not see.
pub fn passes(id: code_core::session::CommandId) -> bool {
    use code_core::{actions::CommandGroup as G, session::CommandId as I};
    matches!(id, I::SearchEverywhere | I::FindFile | I::FindAction | I::FindSymbol | I::SearchProject)
        || matches!(id.group(), G::File | G::View | G::Navigate | G::Application) && !matches!(id, I::GoToLine | I::SendSelectionToTerminal | I::PasteTerminalPath | I::Expand | I::Collapse)
}

/// The dashboards that are open, and their sessions.
#[derive(Default)]
pub(crate) struct Desk {
    open: HashMap<PathBuf, Board>,
    readings: Vec<read::Reading>,
    seats: Vec<read::Seat>,
    alarm: bool,
    /// The one whose page showed at the last sync, and the pane in front then.
    front: Option<PathBuf>,
    pane: u8,
    /// A change for a dashboard that is being opened.
    add: Option<(PathBuf, Change)>,
    /// What the open list offers: a name, what it is of, its file.
    list: Vec<(String, String, PathBuf)>,
    /// The chart the list of dashboards is for.
    chart: Option<PathBuf>,
}

impl Sql {
    pub(crate) fn dash_folder(&self) -> PathBuf { self.consoles.with_file_name(FOLDER) }

    /// The dashboard in front.
    pub fn board(&self, editor: &Session) -> Option<&Board> { self.dash.open.get(&active_file(editor)?) }

    fn board_mut(&mut self, editor: &Session) -> Option<&mut Board> { self.dash.open.get_mut(&active_file(editor)?) }

    fn page_mut(&mut self, editor: &Session) -> Option<&mut Board> {
        let pane = self.page(editor)?.0;
        self.dash.open.get_mut(editor.state().shown(pane)?.source())
    }

    /// The dashboard whose page shows, and its pane: the one in front, else the other pane's of a split view.
    pub fn page<'a>(&'a self, editor: &Session) -> Option<(u8, &'a Board)> {
        let (state, front) = (editor.state(), editor.state().focused_pane());
        let of = |pane: u8| state.shown(pane).filter(|t| t.is_file()).and_then(|t| self.dash.open.get(t.source()));
        match (of(front), of(1 - front)) {
            // The file in both panes: its page stays where it is.
            (Some(b), Some(other)) if std::ptr::eq(b, other) => Some((b.pane, b)),
            (Some(b), _) => Some((front, b)),
            (None, other) => other.filter(|b| !b.text_shown).map(|b| (1 - front, b)),
        }
    }

    /// The pane whose text a page covers.
    pub fn page_covers(&self, editor: &Session) -> Option<u8> { self.page(editor).filter(|(_, b)| !b.text_shown).map(|p| p.0) }

    /// Whether a page covers the text of the pane in front, which then has no use for keys.
    pub fn page_in_front(&self, editor: &Session) -> bool { self.page_covers(editor) == Some(editor.state().focused_pane()) }

    /// A press on the page: its pane is the one in front from then on.
    pub fn focus_page(&mut self, editor: &mut dyn Editor) {
        let Some(pane) = self.page_covers(editor.session()).filter(|p| *p != editor.session().state().focused_pane()) else { return };
        editor.dispatch(Code::FocusPane(pane));
        self.sync(editor);
    }

    /// The room the adapter has for the page; it says so before it draws.
    pub fn set_page(&mut self, view: View, editor: &Session) {
        let Some(b) = self.page_mut(editor).filter(|b| b.view != view) else { return };
        let again = (b.view.narrow, b.view.gap) != (view.narrow, view.gap);
        b.view = view;
        b.place();
        if again { b.draw(); b.reveal(); }
    }

    pub(crate) fn dash_busy(&self) -> bool { !self.dash.readings.is_empty() }

    /// Lenz Code's session changed: the dashboard in front follows its text, closed ones give back what they hold.
    pub(crate) fn dash_sync(&mut self, editor: &mut dyn Editor) {
        let session = editor.session();
        let state = session.state();
        let gone: Vec<PathBuf> = self.dash.open.keys().filter(|p| !state.tabs().iter().any(|t| t.is_file() && t.source() == p.as_path())).cloned().collect();
        for path in gone { self.dash_forget(&path); }
        // The pane in front changed to one no page covers: the keys go to its text.
        let pane = state.focused_pane();
        let turned = std::mem::replace(&mut self.dash.pane, pane) != pane;
        if turned && self.area == Area::Results && self.page_covers(session).is_some_and(|p| p != pane) { self.area = Area::Editor; }
        // The one in front, else the other pane's of a split view, whose page shows too.
        let toml = |pane: u8| state.shown(pane).filter(|t| t.is_file() && t.source().extension().is_some_and(|e| e.eq_ignore_ascii_case("toml")));
        let shown = toml(pane).or_else(|| toml(1 - pane).filter(|t| self.dash.open.get(t.source()).is_none_or(|b| !b.text_shown)));
        let front = shown.map(|t| t.source().to_path_buf());
        let active = active_file(session) == front;
        let beside = state.shown(1 - pane).is_some_and(|t| Some(t.source()) == front.as_deref()) && active;
        let came = self.dash.front != front;
        self.dash.front.clone_from(&front);
        let Some(path) = front else { return };
        let Some(view) = shown.and_then(|t| state.view(t.id())) else { return };
        let snapshot = view.snapshot();
        let changed = self.dash.open.get(&path).is_none_or(|b| b.key != snapshot.key());
        if changed || came {
            let text = if snapshot.len_bytes() > LARGE { None } else { snapshot.copy_range(0..snapshot.len_bytes()) }.filter(|t| file::is_dashboard(t));
            let Some(text) = text else {
                // Text that stopped being one while it is written keeps its page.
                match self.dash.open.get_mut(&path) {
                    Some(b) if b.text_shown || beside => { b.key = snapshot.key(); b.problem = Some(format!("The file has no [{}] any more", file::HEAD)); }
                    Some(_) => self.dash_forget(&path),
                    None => {}
                }
                return;
            };
            let (new, mut board) = match self.dash.open.remove(&path) { Some(b) => (false, b), None => (true, Board::new(snapshot.key())) };
            board.key = snapshot.key();
            self.dash_take(path.parent().unwrap_or(Path::new("")), text.to_string().into(), &mut board);
            self.dash.open.insert(path.clone(), board);
            if new && active && !editor.modal() { self.area = Area::Results; }
            self.dash_want(&path, false);
        }
        if let Some((_, change)) = self.dash.add.take_if(|(p, _)| active && *p == path) {
            self.dash_change(&[change], editor);
            if let Some(b) = self.dash.open.get_mut(&path) { b.selected = usize::MAX; }
            return self.dash_sync(editor);
        }
        let now = (self.config.clock)();
        let place = self.page(editor.session()).map(|p| p.0);
        let Some(b) = self.dash.open.get_mut(&path) else { return };
        if let Some(place) = place { b.pane = place; }
        if b.selected == usize::MAX { b.selected = b.cells.len().saturating_sub(1); b.reveal(); }
        // Read again by itself, only while it is in front, and never twice at once.
        let every = b.sheet.refresh.map(|n| Duration::from_secs(u64::from(n) * 60));
        let still = b.cells.iter().any(|c| c.reading);
        if every.is_none() || came { b.due = None; }
        let again = b.due.is_some_and(|d| d <= now) && !still && b.asks.is_none();
        if again { b.due = None; }
        if let Some(every) = every && b.due.is_none() { b.due = now.checked_add(every); }
        let due = b.due;
        if again { self.dash_want(&path, true); }
        self.dash_alarm(due, now);
        if self.area == Area::Editor && self.page_in_front(editor.session()) && !editor.modal() && !editor.session().state().terminal().focused() { self.area = Area::Results; }
        if self.connections_changed_for_dash() { self.dash_pump(); }
    }

    /// Whether a session or a query of a dashboard is of a connection that was changed.
    fn connections_changed_for_dash(&self) -> bool { self.dash.readings.iter().any(|r| r.idle()) }

    fn dash_forget(&mut self, path: &Path) {
        self.dash_drop(|r| r.of(path));
        let gone = self.dash.open.remove(path);
        if self.dash.open.is_empty() { self.dash.seats.clear(); self.dash.readings.clear(); }
        // Its rows go beside the frame, and glibc is told to give back what they took, which it would keep for each thread
        // that read. A moment later, when the window has let go of its charts too.
        if let Some(gone) = gone.filter(|b| b.cells.iter().any(|c| c.shown.is_some())) {
            let _ = std::thread::Builder::new().name("lenz-sql-dashboard-end".into()).spawn(move || {
                drop(gone);
                std::thread::sleep(Duration::from_millis(300));
                lenz_content::highlight::release_freed_memory();
            });
        }
    }

    /// The dashboards of the user's folder, by name.
    pub(crate) fn dashboards(&self) -> Vec<PathBuf> { files(&self.dash_folder(), "toml") }

    /// The saved chart AddTo is about: the panel's row, else the file in front when it holds one.
    fn dash_chart(&self, editor: &Session) -> Option<PathBuf> {
        if let Some(Item::Chart(path)) = self.panel.selected_row().filter(|_| self.area == Area::Panel).map(|r| &r.item) { return Some(path.clone()); }
        let file = active_file(editor).filter(|f| crate::is_sql(f))?;
        (file.parent()?.file_name()? == saved::CHARTS || self.results.get(&file).is_some_and(|r| r.statements.len() == 1 && r.statements[0].saved.is_some())).then_some(file)
    }

    /// Why the tab of the dashboard in front cannot be changed.
    fn dash_locked(&self, editor: &Session) -> Ready {
        let state = editor.state();
        let view = state.active().and_then(|t| state.view(t.id())).ok_or(NONE)?;
        if view.edit_disabled().is_some() { return Err("This file cannot be edited"); }
        Ok(())
    }

    pub(crate) fn dash_ready(&self, d: &Dash, editor: &Session) -> Ready {
        match d {
            Dash::New => return Ok(()),
            Dash::Delete => {
                let Some(Item::Dashboard(path)) = self.panel.selected_row().map(|r| &r.item) else { return Err("Select a dashboard in the Database panel first") };
                if !cfg!(target_os = "linux") { return Err("This platform has no trash Lenz SQL can use"); }
                return if editor.state().tabs().iter().any(|t| t.is_file() && t.source() == path.as_path()) { Err("Close its tab first") } else { Ok(()) };
            }
            Dash::AddTo => return self.dash_chart(editor).map(|_| ()).ok_or("Select a saved chart first: Save Chart… keeps one"),
            _ => {}
        }
        let b = if d.looks() { self.page(editor).map(|p| p.1) } else { self.board(editor) }.ok_or(NONE)?;
        let some = if b.cells.is_empty() { Err(EMPTY) } else { Ok(()) };
        let cell = b.cells.get(b.selected);
        let layout = || {
            some?;
            if b.problem.is_some() { Err("Correct the file's text first") } else if b.editing { self.dash_locked(editor) } else { Err(LAYOUT) }
        };
        match d {
            Dash::New | Dash::Delete | Dash::AddTo => Ok(()),
            Dash::Refresh => { some?; if b.cells.iter().any(|c| c.reading) { Err("It is being read") } else { Ok(()) } }
            Dash::Allow => b.asks.as_ref().map(|_| ()).ok_or("Nothing waits for your answer"),
            Dash::Text | Dash::Undo | Dash::Redo | Dash::Save | Dash::Scroll(_) | Dash::Top(_) | Dash::Point(_) | Dash::Sizing(None) => Ok(()),
            Dash::AddChart | Dash::AddText | Dash::Every | Dash::Colors => if b.problem.is_some() { Err("Correct the file's text first") } else { self.dash_locked(editor) },
            Dash::Values => if b.wanted.is_empty() { Err("No chart here takes a value: write :name in its SQL") } else { self.dash_locked(editor) },
            Dash::EditLayout => { some?; self.dash_locked(editor) }
            Dash::TileColors => {
                some?;
                if b.problem.is_some() { return Err("Correct the file's text first"); }
                self.dash_locked(editor)?;
                if b.plot(b.selected).is_some_and(|p| !p.parts().is_empty()) { Ok(()) } else { Err("Only a chart has colors") }
            }
            Dash::Go(_) | Dash::Full => some,
            Dash::Select(i) => b.cells.get(*i).map(|_| ()).ok_or("There is no such chart"),
            Dash::Pick { tile, .. } | Dash::PickSeries { tile, .. } => b.cells.get(*tile).map(|_| ()).ok_or("There is no such chart"),
            Dash::PickHere => b.at.filter(|(t, _)| b.full.is_none() || *t == b.selected).map(|_| ()).ok_or("Point at a place of a chart first"),
            Dash::Unpick(i) => b.picks.get(*i).map(|_| ()).ok_or("There is no such filter"),
            Dash::ClearPicks => if b.picks.is_empty() { Err("Nothing is filtered") } else { Ok(()) },
            Dash::Rows => cell.and_then(|c| c.shown.as_ref()).map(|_| ()).ok_or("This has no rows yet"),
            Dash::Query => cell.and_then(|c| c.source.as_ref()).map(|_| ()).ok_or("This has no query"),
            Dash::Back => if b.full.is_some() || b.at.is_some() || !b.picks.is_empty() || b.editing { Ok(()) } else { Err("Nothing to go back from") },
            Dash::Move(side) => { layout()?; b.beside(b.selected, *side).map(|_| ()).ok_or("No chart is on that side") }
            Dash::Wider => { layout()?; if b.sheet.tiles[b.selected].width < file::COLUMNS { Ok(()) } else { Err("It has the whole width") } }
            Dash::Narrower => { layout()?; if b.sheet.tiles[b.selected].width > file::MIN_WIDTH { Ok(()) } else { Err("It is as narrow as it gets") } }
            Dash::Taller => { layout()?; if b.sheet.tiles[b.selected].height < file::HEIGHTS.1 { Ok(()) } else { Err("It is as tall as it gets") } }
            Dash::Shorter => { layout()?; if b.sheet.tiles[b.selected].height > file::HEIGHTS.0 { Ok(()) } else { Err("It is as short as it gets") } }
            Dash::Show => { layout()?; cell.and_then(|c| c.source.as_ref()).map(|_| ()).ok_or("A text has no other form") }
            Dash::Place | Dash::Remove | Dash::Drop(_) | Dash::Sizing(Some(_)) => layout(),
            Dash::Sized => { layout()?; b.sizing.map(|_| ()).ok_or("Nothing is being resized") }
        }
    }

    pub(crate) fn dash_run(&mut self, d: Dash, editor: &mut dyn Editor) {
        match d {
            Dash::New => return self.ask_dashboard(None),
            Dash::Delete => {
                let Some(Item::Dashboard(path)) = self.panel.selected_row().map(|r| r.item.clone()) else { return };
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                self.notice = Some(match code_core::trash::trash(&path, self.config.trash.as_deref()) { Ok(_) => format!("Moved dashboard {name} to the trash"), Err(e) => format!("Dashboard {name} stays: {e}") });
                self.panel.read_consoles(&self.consoles);
                self.panel_dirty = true;
                return;
            }
            Dash::AddTo => {
                let Some(chart) = self.dash_chart(editor.session()) else { return };
                self.dash.list = self.dashboards().into_iter().map(|p| (stem(&p), String::new(), p)).collect();
                if self.dash.list.is_empty() { return self.ask_dashboard(Some(chart)); }
                self.dash.chart = Some(chart);
                self.dialog = Some(Dialog::Pick(List { kind: PickKind::Dashboards, selected: 0, filter: String::new() }));
                return;
            }
            Dash::AddChart => {
                let mut list = Vec::new();
                for c in &self.connections { for p in files(&self.consoles.join(&c.id).join(saved::CHARTS), "sql") { list.push((stem(&p), c.name.clone(), p)); } }
                self.dash.list = list;
                self.dialog = Some(Dialog::Pick(List { kind: PickKind::DashCharts, selected: 0, filter: String::new() }));
                return;
            }
            Dash::Colors => return self.choose_colors(Painted::Page, editor.session()),
            Dash::TileColors => return self.choose_colors(Painted::Tile, editor.session()),
            Dash::Query => {
                let Some((path, connection)) = self.board(editor.session()).and_then(|b| b.cells.get(b.selected)?.source.as_ref()).map(|s| (s.path.clone(), s.connection.clone())) else { return };
                // A chart from a repository runs on the connection its dashboard names.
                if crate::consoles::folder_of(&self.consoles, &path).is_none() && let Err(e) = self.files.set(path.clone(), connection.clone()) { self.notice = Some(e); }
                return self.open_chart(&connection, path, editor);
            }
            Dash::Undo | Dash::Redo | Dash::Save => {
                let Some(tab) = editor.session().state().active().map(|t| t.id()) else { return };
                editor.dispatch(match d { Dash::Undo => Code::Undo { tab }, Dash::Redo => Code::Redo { tab }, _ => Code::Save { tab } });
                return;
            }
            _ => {}
        }
        let pane = self.page(editor.session()).filter(|_| d.looks()).map(|p| p.0);
        let Some(path) = pane.map_or_else(|| active_file(editor.session()), |pane| Some(editor.session().state().shown(pane)?.source().to_path_buf())) else { return };
        let Some(b) = self.dash.open.get_mut(&path) else { return };
        let i = b.selected;
        let mut changes = Vec::new();
        match d {
            Dash::New | Dash::Delete | Dash::AddTo | Dash::AddChart | Dash::Colors | Dash::TileColors | Dash::Query | Dash::Undo | Dash::Redo | Dash::Save => {}
            Dash::Refresh => {
                // Its charts' files may be others now, and "Last 7 Days" too.
                let (text, folder) = (b.text.clone(), path.parent().unwrap_or(Path::new("")).to_owned());
                b.due = None;
                if let Some(mut b) = self.dash.open.remove(&path) { self.dash_take(&folder, text.into(), &mut b); self.dash.open.insert(path.clone(), b); }
                self.dash_want(&path, true);
            }
            Dash::Allow => {
                b.allowed.extend(b.cells.iter().filter_map(|c| c.source.as_ref()).map(|s| s.connection.clone()));
                self.dash_want(&path, false);
            }
            Dash::Text => { b.text_shown = !b.text_shown; self.area = if b.text_shown { Area::Editor } else { Area::Results }; }
            Dash::Every => {
                let selected = b.sheet.refresh.and_then(|n| file::EVERY.iter().position(|e| *e == n)).map_or(0, |i| i + 1);
                self.dialog = Some(Dialog::Pick(List { kind: PickKind::DashEvery, selected, filter: String::new() }));
            }
            Dash::Values => self.ask_values(&path),
            Dash::AddText => {
                let tile = b.sheet.tiles.get(i).filter(|t| t.file.is_none()).map(|_| i);
                let text = tile.and_then(|i| b.sheet.tiles[i].text.clone()).unwrap_or_default();
                self.ask(PromptKind::DashText { tile }, "Dashboard Text", "Words of your own between the charts: what they are about, or what to look at.", vec![field("Text", text)], "Keep");
            }
            Dash::EditLayout => { b.editing = !b.editing; b.full = None; }
            Dash::Point(at) => b.point(at),
            Dash::Select(at) => { b.selected = at; if b.view.lines > 0 { b.reveal(); } self.area = Area::Results; }
            Dash::Go(to) => b.go(to),
            Dash::Scroll(to) => b.scroll = to.min(b.lines().saturating_sub(b.view.lines)),
            Dash::Top(to) => b.top = to.min(b.cells.get(i).map_or(0, |c| c.listed.len().saturating_sub(1))),
            Dash::Pick { tile, mark, add } => { let said = b.pick(tile, Some(mark), None, add); self.notice = said.err().map(str::to_owned); }
            Dash::PickSeries { tile, series, add } => { let said = b.pick(tile, None, Some(series), add); self.notice = said.err().map(str::to_owned); }
            Dash::PickHere => if let Some((tile, spot)) = b.at { let said = b.pick(tile, Some(Marked::at(spot)), None, false); self.notice = said.err().map(str::to_owned); },
            Dash::Unpick(n) => { if n < b.picks.len() { b.picks.remove(n); } b.draw(); }
            Dash::ClearPicks => { b.picks.clear(); b.draw(); }
            Dash::Full => { b.full = if b.full.is_some() { None } else { Some(false) }; if b.full.is_none() { b.reveal(); } }
            Dash::Rows => { b.full = if b.full == Some(true) { None } else { Some(true) }; if b.full.is_some() { b.list(); } }
            Dash::Back => {
                if b.full.is_some() { b.full = None; b.reveal(); }
                else if b.picks.pop().is_some() { b.draw(); }
                else if b.at.is_some() { b.point(None); }
                else { b.editing = false; }
            }
            Dash::Move(side) => if let Some(to) = b.beside(i, side) { changes.push(Change::Swap(i, to)); b.selected = to; },
            Dash::Wider => changes.push(Change::Width(i, b.sheet.tiles[i].width + 1)),
            Dash::Narrower => changes.push(Change::Width(i, b.sheet.tiles[i].width - 1)),
            Dash::Taller => changes.push(Change::Height(i, b.sheet.tiles[i].height + 1)),
            Dash::Shorter => changes.push(Change::Height(i, b.sheet.tiles[i].height - 1)),
            Dash::Place => changes.push(Change::Place(i, b.sheet.tiles[i].place.next())),
            Dash::Show => { let now = b.sheet.tiles[i].show; changes.push(Change::Show(i, Show::ALL[(now as usize + 1) % Show::ALL.len()])); }
            Dash::Remove => changes.push(Change::Remove(i)),
            Dash::Sizing(size) => { b.sizing = size.map(|(i, w, h)| (i, w.clamp(file::MIN_WIDTH, file::COLUMNS), h.clamp(file::HEIGHTS.0, file::HEIGHTS.1))); b.place(); }
            Dash::Sized => if let Some((i, w, h)) = b.sizing.take() && let Some(t) = b.sheet.tiles.get(i) {
                if t.width != w { changes.push(Change::Width(i, w)); }
                if t.height != h { changes.push(Change::Height(i, h)); }
                b.place();
            },
            Dash::Drop(change) => {
                b.selected = match &change { Change::Swap(_, to) => *to, Change::Move { from, to, .. } => if to > from { to - 1 } else { *to }, _ => i };
                changes.push(change);
            }
        }
        if !changes.is_empty() { self.dash_change(&changes, editor); }
    }

    /// Makes `changes` in the text of the dashboard in front, as one edit the user can undo.
    pub(crate) fn dash_change(&mut self, changes: &[Change], editor: &mut dyn Editor) {
        let session = editor.session();
        if let Err(why) = self.dash_locked(session) { self.notice = Some(why.into()); return; }
        let Some(b) = self.board(session) else { return };
        let old = &b.text;
        let Some(new) = changes.iter().try_fold(old.clone(), |text, c| file::changed(&text, c)) else { self.notice = Some("The file's text cannot be changed so".into()); return };
        let Some(edit) = difference(old, &new) else { return };
        let state = session.state();
        let Some((tab, key)) = state.active().and_then(|t| Some((t.id(), state.view(t.id())?.snapshot().key()))) else { return };
        if key != b.key { self.notice = Some("The file changed: try again".into()); return; }
        editor.dispatch(Code::Edit { tab, expected: key, edits: vec![edit], kind: EditKind::Replace });
    }

    fn ask(&mut self, kind: PromptKind, title: &str, note: &str, fields: Vec<PromptField>, submit: &'static str) {
        let end = fields.first().map_or(0, |f| f.value.len());
        self.dialog = Some(Dialog::Prompt(Prompt { kind, title: title.into(), note: note.into(), fields, focus: 0, submit }));
        self.field_cursor = Some((TextField::Prompt(0), Cursor { anchor: Some(0), caret: Some(end) }));
    }

    fn ask_dashboard(&mut self, chart: Option<PathBuf>) {
        let note = if chart.is_some() { "A page of charts that are read together. This chart is its first." } else { "A page of saved charts that are read together, under Dashboards in the Database panel." };
        self.ask(PromptKind::NewDashboard { chart }, "New Dashboard", note, vec![field("Name", String::new())], "Create");
    }

    fn ask_values(&mut self, path: &Path) {
        let Some(b) = self.dash.open.get(path) else { return };
        let (mut fields, mut parameters): (Vec<PromptField>, Vec<Parameter>) = (Vec::new(), Vec::new());
        for name in &b.wanted {
            let ends = matches!(name.as_str(), "from" | "to");
            let known = b.sheet.parameters.iter().find(|p| p.name == *name).or_else(|| b.sheet.parameters.iter().find(|p| ends && p.takes == Takes::Period)).cloned();
            let p = known.unwrap_or_else(|| Parameter { name: if ends { "period".into() } else { name.clone() }, takes: if ends { Takes::Period } else { Takes::Text }, values: Vec::new(), value: if ends { "This Year".into() } else { String::new() } });
            if parameters.iter().any(|q| q.name == p.name) { continue; }
            let choices = match p.takes { Takes::List => p.values.clone(), Takes::Period => values::PERIODS.iter().chain([&values::DATES]).map(|p| (*p).to_owned()).collect(), _ => Vec::new() };
            let named = values::PERIODS.iter().find(|n| n.eq_ignore_ascii_case(p.value.trim()));
            fields.push(PromptField { label: p.name.clone(), value: if p.takes == Takes::Period { named.unwrap_or(&values::DATES).to_string() } else { p.value.clone() }, choices });
            if p.takes == Takes::Period {
                let days = values::range(&p.value, board::today()).map(|(a, b)| [a, b - 1].map(|d| crate::dates::Period::Day.name(d))).unwrap_or_default();
                for (label, value) in ["First day", "Last day"].into_iter().zip(days) { fields.push(field(label, value)); }
            }
            parameters.push(p);
        }
        let period = parameters.iter().any(|p| p.takes == Takes::Period);
        self.ask(PromptKind::DashValues { parameters }, "Dashboard Parameters", if period { "A period gives :from, its first day, and :to, the day after its last. The two days are for Two Dates. All is kept in the dashboard's file." } else { "Put into the charts' SQL as values, and kept in the dashboard's file. Empty is NULL." }, fields, "Read");
    }

    pub(crate) fn dash_prompt_ready(&self, p: &Prompt) -> Ready {
        let first = p.fields.first().map_or("", |f| f.value.trim());
        match &p.kind {
            PromptKind::NewDashboard { .. } => {
                if first.is_empty() { return Err("Give the dashboard a name"); }
                if self.dash_file(first).exists() { Err("There is a dashboard of this name") } else { Ok(()) }
            }
            PromptKind::DashText { .. } => if first.is_empty() { Err("Write the text first") } else { Ok(()) },
            PromptKind::DashValues { parameters } => {
                for p in values::typed(parameters, &p.fields) {
                    if values::check(&p).is_err() {
                        return Err(match p.takes {
                            Takes::Number => "It takes a number, such as 12.5",
                            Takes::Date => "It takes a date, such as 2026-03-31",
                            Takes::Period => "Give its first and last day, such as 2026-01-01 and 2026-03-31",
                            _ => "It takes one of its list",
                        });
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn dash_submit(&mut self, p: Prompt, editor: &mut dyn Editor) {
        let first = p.fields.first().map_or(String::new(), |f| f.value.trim().to_owned());
        match p.kind {
            PromptKind::NewDashboard { chart } => {
                let path = self.dash_file(&first);
                if let Err(e) = saved::keep(&path, &file::fresh(&saved::title_line(&first))) { self.notice = Some(format!("Not made: {}: {e}", path.display())); return; }
                self.panel.read_consoles(&self.consoles);
                self.panel_dirty = true;
                self.dash_open(path, chart, editor);
            }
            PromptKind::DashText { tile: Some(i) } => self.dash_change(&[Change::Text(i, first)], editor),
            PromptKind::DashText { tile: None } => {
                let Some(n) = self.board(editor.session()).map(|b| b.cells.len()) else { return };
                self.dash_change(&[Change::Add { file: String::new(), connection: None }, Change::Text(n, first)], editor);
                if let Some(b) = self.board_mut(editor.session()) { b.selected = usize::MAX; }
            }
            PromptKind::DashValues { parameters } => {
                self.dash_change(&[Change::Values(values::typed(&parameters, &p.fields))], editor);
                self.area = Area::Results;
            }
            _ => {}
        }
    }

    pub(crate) fn dash_file(&self, name: &str) -> PathBuf { saved::named(&self.dash_folder(), name, "toml") }

    /// Opens dashboard `path`, and adds `chart` to it once it is there.
    pub(crate) fn dash_open(&mut self, path: PathBuf, chart: Option<PathBuf>, editor: &mut dyn Editor) {
        self.dash.add = chart.map(|c| (path.clone(), self.dash_adds(path.parent().unwrap_or(Path::new("")), &c)));
        self.dialog = None;
        editor.dispatch(Code::Open(path));
        self.area = Area::Editor;
    }

    /// The change that adds `chart` to a dashboard in `folder`: by its path from there, and with its connection's name
    /// where its folder does not say.
    fn dash_adds(&self, folder: &Path, chart: &Path) -> Change {
        let connection = if crate::consoles::folder_of(&self.consoles, chart).is_some() { None } else { self.connection_of(chart).map(|c| c.name.clone()) };
        Change::Add { file: between(folder, chart), connection }
    }

    /// The rows of a list about dashboards: their label, what they are of, and why one cannot be chosen.
    #[allow(clippy::type_complexity)]
    pub(crate) fn dash_rows(&self, kind: PickKind, filter: &str) -> Option<(&'static str, Vec<(String, String, Ready)>)> {
        let words = filter.to_lowercase();
        let listed = || self.dash.list.iter().filter(|(a, b, _)| words.split_whitespace().all(|w| a.to_lowercase().contains(w) || b.to_lowercase().contains(w))).map(|(a, b, _)| (a.clone(), b.clone(), Ok(())));
        Some(match kind {
            PickKind::Dashboards => ("Add to Dashboard", listed().chain([("New Dashboard…".to_owned(), String::new(), Ok(()))]).collect()),
            PickKind::DashCharts => {
                let mut rows: Vec<_> = listed().collect();
                if rows.is_empty() { rows.push((if self.dash.list.is_empty() { "No saved charts yet" } else { "No charts found" }.into(), String::new(), Err("Run a query, show its chart and choose Save Chart…"))); }
                ("Add Chart", rows)
            }
            PickKind::DashEvery => ("Refresh Every", std::iter::once("Only when asked".to_owned()).chain(file::EVERY.map(board::minutes)).map(|l| (l, String::new(), Ok(()))).collect()),
            _ => return None,
        })
    }

    pub(crate) fn dash_choose(&mut self, kind: PickKind, at: usize, filter: &str, editor: &mut dyn Editor) {
        let words = filter.to_lowercase();
        let path = self.dash.list.iter().filter(|(a, b, _)| words.split_whitespace().all(|w| a.to_lowercase().contains(w) || b.to_lowercase().contains(w))).nth(at).map(|l| l.2.clone());
        match kind {
            PickKind::Dashboards => { let chart = self.dash.chart.take(); match path { Some(path) => self.dash_open(path, chart, editor), None => self.ask_dashboard(chart) } }
            PickKind::DashCharts => {
                let (Some(chart), Some(of)) = (path, active_file(editor.session())) else { return };
                self.dialog = None;
                let change = self.dash_adds(of.parent().unwrap_or(Path::new("")), &chart);
                self.dash_change(&[change], editor);
                if let Some(b) = self.board_mut(editor.session()) { b.selected = usize::MAX; }
            }
            PickKind::DashEvery => {
                self.dialog = None;
                self.dash_change(&[Change::Refresh(at.checked_sub(1).and_then(|i| file::EVERY.get(i)).copied())], editor);
            }
            _ => {}
        }
    }
}

impl Board {
    fn pick(&mut self, tile: usize, mark: Option<Marked>, series: Option<usize>, add: bool) -> Result<(), &'static str> {
        let s = self.cells.get(tile).and_then(|c| c.shown.as_ref()).ok_or("There is nothing to pick yet")?;
        let new = cross::pick(tile, s, mark, series)?;
        let known = self.picks.iter().position(|p| p.tile == tile && p.mark == new.mark);
        if let Some(at) = known { self.picks.remove(at); } else {
            if !add { self.picks.retain(|p| p.tile != tile); }
            self.picks.push(new);
        }
        self.draw();
        Ok(())
    }
}

/// The edit that makes `new` of `old`: only what differs is replaced, so Undo and the marks at the side name that alone.
pub(crate) fn difference(old: &str, new: &str) -> Option<TextEdit> {
    let start: usize = old.chars().zip(new.chars()).take_while(|(a, b)| a == b).map(|c| c.0.len_utf8()).sum();
    let (was, is) = (old.get(start..)?, new.get(start..)?);
    if was == is { return None; }
    let end: usize = was.chars().rev().zip(is.chars().rev()).take_while(|(a, b)| a == b).map(|c| c.0.len_utf8()).sum();
    Some(TextEdit { range: start..old.len() - end, text: is.get(..is.len() - end)?.into() })
}

fn field(label: &str, value: String) -> PromptField { PromptField { label: label.into(), value, choices: Vec::new() } }

pub(crate) fn stem(path: &Path) -> String { path.file_stem().unwrap_or_default().to_string_lossy().into_owned() }

/// The files of `folder` that end in `ending`, by name.
pub(crate) fn files(folder: &Path, ending: &str) -> Vec<PathBuf> {
    let found: BTreeSet<(String, PathBuf)> = std::fs::read_dir(folder).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ending))).map(|p| (stem(&p).to_lowercase(), p)).collect();
    found.into_iter().map(|(_, p)| p).collect()
}

/// The path of `file` from `folder`, with `/` between its parts on every system; as it is when nothing leads there.
pub(crate) fn between(folder: &Path, file: &Path) -> String {
    let (a, b): (Vec<_>, Vec<_>) = (folder.components().collect(), file.components().collect());
    let same = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    if same == 0 { return file.to_string_lossy().into_owned(); }
    std::iter::repeat_n("..".to_owned(), a.len() - same).chain(b[same..].iter().map(|p| p.as_os_str().to_string_lossy().into_owned())).collect::<Vec<_>>().join("/")
}

#[cfg(test)]
impl Desk { pub(crate) fn is_empty(&self) -> bool { self.open.is_empty() && self.readings.is_empty() && self.seats.is_empty() } }
