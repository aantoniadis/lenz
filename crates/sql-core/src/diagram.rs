//! The schema diagram: a connection's tables with their columns and a link per foreign key, where each table stands,
//! which ones show their columns, the table selected, the related table marked and what is typed to find one. The
//! places come from the links ([`layout`]): a table stands right of those it references and beside the tables it is
//! related to, each group of related tables apart from the others, and the tables with no link after them all.
use std::sync::Arc;

use crate::{Command, Editor, Move, Ready, Sql, connections::Kind, dash::board::Side, meta::{TableInfo, TableRef}};

/// A character's width, a column's row and a table's heading in the units places and sizes are counted in: half a
/// character each way.
pub const CHAR: i32 = 2;
pub const ROW: i32 = 5;
pub const HEAD: i32 = 7;
/// The widest a table gets, in characters; longer names are cut.
pub const WIDEST: usize = 44;
/// The most columns a table lists; one more row counts the rest.
pub const COLUMNS: usize = 30;
/// The colours the most referenced tables have, with the links to them.
pub const HUES: usize = 5;

const NO_TABLE: &str = "Select a table first";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagramTable {
    /// Its name as shown: unquoted, its schema first when it has one.
    pub name: String,
    /// The table, as a statement names it.
    pub table: Option<TableRef>,
    /// Name, type, part of the primary key, a foreign key's column.
    pub columns: Vec<(String, String, bool, bool)>,
}

/// A foreign key: table `from`'s columns, each with the column of table `to` it references.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub from: usize,
    pub to: usize,
    pub columns: Vec<(String, String)>,
}

/// A schema's tables and foreign keys, and how they are shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diagram {
    pub title: String,
    /// The connection it is of, by id.
    connection: String,
    pub tables: Vec<DiagramTable>,
    pub links: Vec<Link>,
    /// Why some of the schema's tables are not in it; empty when all are.
    pub note: String,
    /// Each table's top left corner.
    pub at: Vec<(i32, i32)>,
    /// The tables that show their name alone.
    pub collapsed: Vec<bool>,
    /// Which of the [`HUES`] a table has: the most referenced ones, the first the most.
    pub hue: Vec<Option<u8>>,
    pub selected: Option<usize>,
    /// Which of the selected table's [`Diagram::relations`] is marked.
    pub relation: Option<usize>,
    /// The tables whose name holds this stand out, and the moves go between them.
    pub find: String,
    /// The find takes the typing.
    pub finding: bool,
    /// A table was moved by hand since [`Diagram::arrange`].
    moved: bool,
    /// Counts the arrangements: a window shows the whole of a new one.
    pub arranged: u32,
    /// In front of the window; else kept for the next time this schema's diagram opens.
    pub(crate) front: bool,
}

/// What the diagram can do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    Select(Option<usize>),
    /// To the nearest table on that side.
    Go(Side),
    /// To the next table by name, the one before, the first or the last.
    Step(Move),
    /// Mark the selected table's next related table, or the one before (`false`).
    Relation(bool),
    /// Select the marked related table (the first when none is marked), or the other end of link `0`.
    Follow(Option<usize>),
    /// The selected table as a table view.
    Open,
    /// A table's columns shown or its name alone: table `0`'s, else the selected one's.
    Toggle(Option<usize>),
    ToggleAll,
    Arrange,
    /// A table dragged: its corner is there now.
    Move { table: usize, to: (i32, i32) },
    /// Start typing what to find.
    Find,
    /// Stop typing, keeping what was found.
    EndFind,
    /// Out of the find, then out of the diagram.
    Back,
    Close,
}

/// The colours of the most referenced tables in a theme: its colours for charts without the accent, which is the
/// selection's, and without the one most like the error's, which would be read as one.
pub fn hues(palette: &lenz_content::theme::Palette) -> [u32; HUES] {
    let far = |c: u32| [16, 8, 0].map(|s| ((c >> s & 255) as i32 - (palette.error >> s & 255) as i32).pow(2)).iter().sum::<i32>();
    let mut rest = crate::colors::Colors::Theme.list(palette)[1..].to_vec();
    if let Some(at) = (0..rest.len()).min_by_key(|&i| far(rest[i])) { rest.remove(at); }
    std::array::from_fn(|i| rest[i])
}

/// The diagram's commands, in the menus while it is in front.
pub const MENU: &[Command] = &[
    Command::Diagram(Do::Find), Command::Diagram(Do::Relation(true)), Command::Diagram(Do::Relation(false)), Command::Diagram(Do::Follow(None)), Command::Diagram(Do::Open),
    Command::Diagram(Do::Toggle(None)), Command::Diagram(Do::ToggleAll), Command::Diagram(Do::Arrange), Command::Diagram(Do::Close),
];

impl Do {
    pub fn label(&self) -> &'static str {
        match self {
            Do::Select(_) | Do::Go(_) | Do::Step(_) => "Move in Diagram",
            Do::Relation(true) => "Next Related Table",
            Do::Relation(false) => "Previous Related Table",
            Do::Follow(_) => "Go to Related Table",
            Do::Open => "Open Selected Table",
            Do::Toggle(_) => "Show / Hide Table's Columns",
            Do::ToggleAll => "Show / Hide All Tables' Columns",
            Do::Arrange => "Arrange Tables",
            Do::Move { .. } => "Move Table",
            Do::Find => "Find Table in Diagram…",
            Do::EndFind => "Keep Found Tables",
            Do::Back => "Back",
            Do::Close => "Close Schema Diagram",
        }
    }

    /// The key it has in the diagram.
    pub fn key(&self) -> Option<&'static str> {
        Some(match self {
            Do::Find => "/ or Ctrl+F in the diagram",
            Do::Relation(true) => "Tab in the diagram",
            Do::Relation(false) => "Shift+Tab in the diagram",
            Do::Follow(_) => "g in the diagram",
            Do::Open => "Enter in the diagram",
            Do::Toggle(_) => "Space in the diagram",
            Do::ToggleAll => "c in the diagram",
            Do::Arrange => "a in the diagram",
            Do::Close => "Esc in the diagram",
            _ => return None,
        })
    }
}

impl Diagram {
    /// The diagram of `tables`: their columns with keys and references, and a link per foreign key whose table is
    /// there. A reference names its table in full, or by its name alone: then the table of that name in the
    /// referencing table's schema is meant (on a server, the one in `public` first), else the only one so named.
    pub(crate) fn new(title: String, connection: &str, kind: Kind, tables: &[Arc<TableInfo>], note: String) -> Diagram {
        let mut tables: Vec<(&TableRef, &TableInfo)> = tables.iter().filter_map(|t| Some((t.table.as_ref()?, &**t))).collect();
        tables.sort_by(|a, b| a.0.sql.cmp(&b.0.sql));
        let same = |a: &[String], b: &[String]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.eq_ignore_ascii_case(b));
        let schema = |t: &TableRef| t.parts.split_last().map_or(Vec::new(), |(_, schema)| schema.to_vec());
        let referenced = |from: &TableRef, target: &str| -> Option<usize> {
            let parts = TableRef::of_catalog(kind, target).map_or_else(|| vec![target.to_owned()], |t| t.parts);
            if parts.len() > 1 { return tables.iter().position(|(t, _)| same(&t.parts, &parts)); }
            let named: Vec<usize> = tables.iter().enumerate().filter(|(_, (t, _))| same(&[t.name().to_owned()], &parts)).map(|(i, _)| i).collect();
            let beside = named.iter().copied().find(|&i| same(&schema(tables[i].0), &schema(from)));
            let public = named.iter().copied().find(|&i| !kind.file() && same(&schema(tables[i].0), &["public".to_owned()]));
            public.or(beside).or(if named.len() == 1 { named.first().copied() } else { None })
        };
        let mut links = Vec::new();
        for (i, (table, info)) in tables.iter().enumerate() {
            for fk in &info.foreign_keys {
                let Some(to) = referenced(table, &fk.table) else { continue };
                links.push(Link { from: i, to, columns: fk.columns.iter().cloned().zip(fk.references.iter().cloned()).collect() });
            }
        }
        // The tables two others or more reference, the most referenced first.
        let mut by: Vec<(usize, usize)> = (0..tables.len()).map(|i| {
            let mut from: Vec<usize> = links.iter().filter(|l| l.to == i && l.from != i).map(|l| l.from).collect();
            from.sort_unstable();
            from.dedup();
            (from.len(), i)
        }).filter(|(n, _)| *n >= 2).collect();
        by.sort_by_key(|&(n, i)| (std::cmp::Reverse(n), i));
        let mut hue = vec![None; tables.len()];
        for (k, (_, i)) in by.into_iter().take(HUES).enumerate() { hue[i] = Some(k as u8); }
        let tables: Vec<DiagramTable> = tables.iter().map(|(table, info)| DiagramTable {
            name: table.parts.join("."),
            table: Some((*table).clone()),
            columns: info.columns.iter().map(|c| (c.name.clone(), c.data_type.clone(), info.primary_key.contains(&c.name),
                info.foreign_keys.iter().any(|f| f.columns.contains(&c.name)))).collect(),
        }).collect();
        // A large schema opens as its tables' names: the links between them are what is read first.
        let collapsed = vec![tables.len() > 24; tables.len()];
        let mut d = Diagram { title, connection: connection.to_owned(), at: vec![(0, 0); tables.len()], collapsed, hue, tables, links, note, front: true, ..Diagram::default() };
        d.arrange();
        d
    }

    /// Whether `other` shows the same tables and links.
    pub(crate) fn same(&self, other: &Diagram) -> bool {
        self.connection == other.connection && self.tables == other.tables && self.links == other.links && self.note == other.note
    }

    /// A table's rows under its heading: its columns, or the first [`COLUMNS`] and a row for the rest.
    pub fn rows(&self, i: usize) -> usize {
        let n = self.tables[i].columns.len();
        n.min(COLUMNS) + usize::from(n > COLUMNS)
    }

    /// A table's width and height.
    pub fn size(&self, i: usize) -> (i32, i32) {
        let t = &self.tables[i];
        let name = t.name.chars().count() + 5;
        if self.collapsed[i] { return (CHAR * name.clamp(12, WIDEST + 2) as i32, HEAD); }
        let chars = t.columns.iter().take(COLUMNS).map(|(name, ty, ..)| name.chars().count() + ty.chars().count() + 6).chain([name]).max().unwrap_or(16).clamp(16, WIDEST);
        (CHAR * (chars as i32 + 2), HEAD + ROW * self.rows(i) as i32 + 2)
    }

    /// How far under a table's top the middle of `column`'s row is: its heading's while it shows no columns, and the
    /// last row's for a column it does not list.
    pub fn row_middle(&self, i: usize, column: &str) -> f32 {
        if self.collapsed[i] { return HEAD as f32 / 2.0; }
        match self.tables[i].columns.iter().position(|c| c.0 == column) {
            Some(n) => (HEAD + 1) as f32 + ROW as f32 * (n.min(COLUMNS) as f32 + 0.5),
            None => HEAD as f32 / 2.0,
        }
    }

    /// Whether a table's name holds what is being found; every table's does while nothing is.
    pub fn found(&self, i: usize) -> bool {
        self.find.is_empty() || self.tables[i].name.to_lowercase().contains(&self.find.to_lowercase())
    }

    /// The tables the moves go between: those found.
    pub fn shown(&self) -> Vec<usize> { (0..self.tables.len()).filter(|&i| self.found(i)).collect() }

    /// Table `i`'s related tables, as (link, table, whether `i` references it): the ones it references first.
    pub fn relations(&self, i: usize) -> Vec<(usize, usize, bool)> {
        let links = self.links.iter().enumerate();
        links.clone().filter(|(_, l)| l.from == i).map(|(n, l)| (n, l.to, true)).chain(links.filter(|(_, l)| l.to == i && l.from != i).map(|(n, l)| (n, l.from, false))).collect()
    }

    /// The link marked among the selected table's.
    pub fn marked(&self) -> Option<usize> {
        let relations = self.relations(self.selected?);
        relations.get(self.relation?).map(|r| r.0)
    }

    /// A link in words: `orders.user_id → users.id`.
    pub fn link_text(&self, link: usize) -> String {
        let Some(l) = self.links.get(link) else { return String::new() };
        let side = |table: usize, columns: Vec<&str>| format!("{}.{}", self.tables[table].name, if columns.len() == 1 { columns[0].to_owned() } else { format!("({})", columns.join(", ")) });
        format!("{} → {}", side(l.from, l.columns.iter().map(|c| c.0.as_str()).collect()), side(l.to, l.columns.iter().map(|c| c.1.as_str()).collect()))
    }

    /// A table in a line: its name, its columns' count, the tables it references and those that reference it.
    pub fn summary(&self, i: usize) -> String {
        let Some(t) = self.tables.get(i) else { return String::new() };
        let names = |out: bool| {
            let mut names: Vec<&str> = self.relations(i).into_iter().filter(|r| r.2 == out).map(|r| self.tables[r.1].name.as_str()).collect();
            names.dedup();
            let more = names.len().saturating_sub(4);
            let shown = names.into_iter().take(4).collect::<Vec<_>>().join(", ");
            if more > 0 { format!("{shown} and {more} more") } else { shown }
        };
        let mut text = format!("{} · {} {}", t.name, t.columns.len(), if t.columns.len() == 1 { "column" } else { "columns" });
        for (out, word) in [(true, "references"), (false, "referenced by")] {
            let names = names(out);
            if !names.is_empty() { text += &format!(" · {word} {names}"); }
        }
        text
    }

    /// How many tables and references it shows.
    pub fn counts(&self) -> String {
        let plural = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
        format!("{} · {}", plural(self.tables.len(), "table"), plural(self.links.len(), "reference"))
    }

    /// Whether every table shows its name alone, so Show / Hide All shows the columns next.
    pub fn all_collapsed(&self) -> bool { self.collapsed.iter().all(|c| *c) }

    /// Places every table by the links ([`layout`]), as large as it is now.
    pub fn arrange(&mut self) {
        let sizes: Vec<(i32, i32)> = (0..self.tables.len()).map(|i| self.size(i)).collect();
        let mut edges: Vec<(usize, usize)> = self.links.iter().filter(|l| l.from != l.to).map(|l| (l.from, l.to)).collect();
        edges.sort_unstable();
        edges.dedup();
        self.at = layout(&sizes, &edges);
        (self.moved, self.arranged) = (false, self.arranged + 1);
    }

    /// Moves what table `i`, grown, now covers: a table under its heading down, one beside it right, and what these
    /// cover in turn.
    fn make_room(&mut self, i: usize) {
        let (gap, mut todo, mut left) = (GAP_Y as i32, vec![i], self.tables.len() * 8);
        while let Some(a) = todo.pop() {
            let ((ax, ay), (aw, ah)) = (self.at[a], self.size(a));
            for b in (0..self.tables.len()).filter(|b| *b != a) {
                let ((bx, by), (bw, bh)) = (self.at[b], self.size(b));
                if bx >= ax + aw + gap || bx + bw + gap <= ax || by >= ay + ah + gap || by + bh + gap <= ay { continue; }
                if by >= ay + HEAD { self.at[b].1 = ay + ah + gap; } else if bx > ax { self.at[b].0 = ax + aw + GAP_X as i32 / 2; } else { continue; }
                if left == 0 { return; }
                left -= 1;
                todo.push(b);
            }
        }
    }

    /// The table nearest to table `from` on `side`, by their corners (a column's tables share their left edge): how
    /// far it is that way counts once, how far off the line twice.
    fn toward(&self, from: usize, side: Side) -> Option<usize> {
        let (x, y) = self.at[from];
        self.shown().into_iter().filter(|&i| i != from).filter_map(|i| {
            let (dx, dy) = (self.at[i].0 - x, self.at[i].1 - y);
            let (along, off) = match side { Side::Left => (-dx, dy), Side::Right => (dx, dy), Side::Up => (-dy, dx), Side::Down => (dy, dx) };
            (along > 0).then_some((along + 2 * off.abs(), i))
        }).min().map(|(_, i)| i)
    }

    fn select(&mut self, to: Option<usize>) { (self.selected, self.relation) = (to, None); }

    /// The find's text is now `text`: a selected table it leaves out gives way to the first it finds.
    pub(crate) fn set_find(&mut self, text: String) {
        self.find = text;
        if !self.selected.is_some_and(|i| self.found(i)) && let Some(&first) = self.shown().first() { self.select(Some(first)); }
    }

    fn ready(&self, what: &Do) -> Ready {
        let related = || if self.relations(self.selected.ok_or(NO_TABLE)?).is_empty() { Err("This table references no other, and none references it") } else { Ok(()) };
        match what {
            Do::Select(Some(i)) | Do::Toggle(Some(i)) | Do::Move { table: i, .. } => self.tables.get(*i).map(|_| ()).ok_or("No such table"),
            Do::Follow(Some(link)) => self.links.get(*link).map(|_| ()).ok_or("No such reference"),
            Do::Toggle(None) | Do::Open => self.selected.map(|_| ()).ok_or(NO_TABLE),
            Do::Relation(_) | Do::Follow(None) => related(),
            Do::Go(_) | Do::Step(_) => if self.shown().is_empty() { Err("No table's name holds this") } else { Ok(()) },
            Do::EndFind => if self.finding { Ok(()) } else { Err("Nothing is being typed") },
            Do::Select(None) | Do::ToggleAll | Do::Arrange | Do::Find | Do::Back | Do::Close => Ok(()),
        }
    }

    fn run(&mut self, what: Do) {
        match what {
            Do::Select(to) => self.select(to),
            Do::Go(side) => {
                let Some(&first) = self.shown().first() else { return };
                let to = self.selected.filter(|&i| self.found(i)).map_or(first, |from| self.toward(from, side).unwrap_or(from));
                self.select(Some(to));
            }
            Do::Step(step) => {
                let shown = self.shown();
                let (Some(last), at) = (shown.len().checked_sub(1), self.selected.and_then(|s| shown.iter().position(|&i| i == s))) else { return };
                let to = match (step, at) {
                    (Move::Up, Some(at)) => at.saturating_sub(1),
                    (Move::Down, Some(at)) => (at + 1).min(last),
                    (Move::First | Move::Down, _) => 0,
                    (Move::Last | Move::Up, _) => last,
                };
                self.select(Some(shown[to]));
            }
            Do::Relation(next) => {
                let n = self.selected.map_or(0, |i| self.relations(i).len());
                if n > 0 { self.relation = Some(match self.relation { None if next => 0, None => n - 1, Some(at) if next => (at + 1) % n, Some(at) => (at + n - 1) % n }); }
            }
            Do::Follow(link) => {
                let to = match link {
                    Some(link) => self.links.get(link).map(|l| if self.selected == Some(l.to) { l.from } else { l.to }),
                    None => self.selected.and_then(|i| { let r = self.relations(i); r.get(self.relation.unwrap_or(0).min(r.len().saturating_sub(1))).map(|r| r.1) }),
                };
                if to.is_some() { self.select(to); }
            }
            Do::Toggle(i) => {
                let Some(i) = i.or(self.selected) else { return };
                self.collapsed[i] = !self.collapsed[i];
                if !self.collapsed[i] { self.make_room(i); }
            }
            // Tables moved by hand stay where they were put, and only give each other room.
            Do::ToggleAll => {
                let collapse = !self.all_collapsed();
                self.collapsed.fill(collapse);
                if !self.moved { return self.arrange(); }
                let mut down: Vec<usize> = (0..self.tables.len()).collect();
                down.sort_by_key(|&i| (self.at[i].1, self.at[i].0));
                if !collapse { for i in down { self.make_room(i); } }
            }
            Do::Arrange => self.arrange(),
            Do::Move { table, to } => (self.at[table], self.moved) = (to, true),
            Do::Find => self.finding = true,
            Do::EndFind => self.finding = false,
            Do::Back => { self.find.clear(); self.finding = false; }
            Do::Open | Do::Close => {}
        }
    }
}

impl Sql {
    /// The schema diagram, while it is in front of the window.
    pub fn diagram(&self) -> Option<&Diagram> { self.diagram.as_ref().filter(|d| d.front) }

    /// With the diagram in front, its own commands run, the command menu's, and the few that do not need what it covers.
    pub(crate) fn diagram_gate(&self, command: &Command) -> Ready {
        let through = matches!(command, Command::Diagram(_) | Command::SchemaDiagram | Command::ShowCommands | Command::Dismiss | Command::MenuMove(_) | Command::MenuRun
            | Command::MenuPick(_) | Command::MenuSelect(_) | Command::Edit(_) | Command::Quit | Command::Stop | Command::About);
        if through || self.diagram().is_none() { Ok(()) } else { Err("Close the Schema Diagram first") }
    }

    pub(crate) fn diagram_ready(&self, what: &Do) -> Ready { self.diagram().ok_or("Open the Schema Diagram first")?.ready(what) }

    pub(crate) fn diagram_run(&mut self, what: Do, editor: &mut dyn Editor) {
        let Some(d) = self.diagram.as_mut().filter(|d| d.front) else { return };
        match what {
            Do::Close => d.front = false,
            Do::Back if d.find.is_empty() && !d.finding => d.front = false,
            // The table opens as a table view, under the diagram, which is kept as it is for the next time.
            Do::Open => {
                let Some((id, table)) = d.selected.and_then(|i| d.tables.get(i)).and_then(|t| Some((d.connection.clone(), t.table.clone()?))) else { return };
                d.front = false;
                self.open_table_view(&id, &table, None, editor);
            }
            what => d.run(what),
        }
    }

    /// The diagram read: in front, as it was left when the schema is the one it showed last.
    pub(crate) fn show_diagram(&mut self, new: Diagram) {
        match &mut self.diagram {
            Some(kept) if kept.same(&new) => { kept.front = true; kept.run(Do::Back); }
            slot => *slot = Some(new),
        }
    }

    /// Schema Diagram again closes the one in front; whether there was one.
    pub(crate) fn hide_diagram(&mut self) -> bool { self.diagram.as_mut().filter(|d| d.front).map(|d| d.front = false).is_some() }

    pub(crate) fn set_diagram_find(&mut self, text: String) { if let Some(d) = &mut self.diagram { d.set_find(text); } }
}

/// Room between two columns of tables, for the links, and between two tables of one column.
const GAP_X: f32 = 28.0;
const GAP_Y: f32 = 5.0;
/// Room between two groups of related tables.
const APART: f32 = 24.0;
/// How much wider than tall the whole is meant to be: a window's shape.
const ASPECT: f32 = 1.6;
/// How often each column is put in the order of the tables its own are related to, and its tables beside them.
const SWEEPS: usize = 8;

/// Where each table of `sizes` (width, height) stands, its top left corner. `edges` are (a table, one it
/// references), no pair twice and no table with itself.
///
/// The tables that links join are a group, and each group is laid out in columns: a table right of all it references,
/// one that references nothing right before the first table that references it. A column taller than the whole is
/// meant to be becomes several. In each column the tables are in the order of those they are related to in the other
/// columns, and as near to them as the tables above and below allow, so few links cross and most are short. The groups
/// stand in rows, the largest first, and the tables with no link in rows of their own under them.
pub fn layout(sizes: &[(i32, i32)], edges: &[(usize, usize)]) -> Vec<(i32, i32)> {
    let n = sizes.len();
    let size = |i: usize| (sizes[i].0 as f32, sizes[i].1 as f32);
    let (mut near, mut up, mut down) = (vec![Vec::new(); n], vec![Vec::new(); n], vec![Vec::new(); n]);
    for &(a, b) in edges {
        near[a].push(b);
        near[b].push(a);
        up[a].push(b);
        down[b].push(a);
    }
    let area: f32 = sizes.iter().map(|&(w, h)| (w as f32 + GAP_X) * (h as f32 + GAP_Y)).sum();
    // Columns are not full, so the whole comes out wider than it is tall by more than this alone would give.
    let tall = (area * 1.3 / ASPECT).sqrt().max(sizes.iter().map(|s| s.1 as f32).fold(0.0, f32::max));

    // A table's column: one more than the furthest of those it references. A reference back into a ring of them is
    // left out of this.
    fn column(i: usize, up: &[Vec<usize>], state: &mut [u8], col: &mut [usize]) -> usize {
        if state[i] == 2 { return col[i]; }
        state[i] = 1;
        let mut at = 0;
        for &to in &up[i] { if state[to] != 1 { at = at.max(column(to, up, state, col) + 1); } }
        (state[i], col[i]) = (2, at);
        at
    }
    let (mut state, mut col) = (vec![0u8; n], vec![0usize; n]);
    for i in 0..n { column(i, &up, &mut state, &mut col); }
    for i in 0..n {
        if col[i] == 0 && let Some(first) = down[i].iter().map(|&c| col[c]).filter(|&c| c > 0).min() { col[i] = first - 1; }
    }

    let mut group = vec![usize::MAX; n];
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for i in (0..n).filter(|&i| !near[i].is_empty()) {
        if group[i] != usize::MAX { continue; }
        let (mut members, mut k) = (vec![i], 0);
        group[i] = groups.len();
        while k < members.len() {
            for &j in &near[members[k]] { if group[j] == usize::MAX { group[j] = groups.len(); members.push(j); } }
            k += 1;
        }
        members.sort_unstable();
        groups.push(members);
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.len()));

    // Each group's tables from its own top left corner, and its width and height.
    let mut middle = vec![0.0f32; n];
    let mut blocks = Vec::new();
    for members in &groups {
        let mut by: Vec<usize> = members.iter().map(|&i| col[i]).collect();
        by.sort_unstable();
        by.dedup();
        let mut cols: Vec<Vec<usize>> = Vec::new();
        for c in by {
            let mut tables: Vec<usize> = members.iter().copied().filter(|&i| col[i] == c).collect();
            let high: f32 = tables.iter().map(|&i| size(i).1 + GAP_Y).sum();
            let parts = ((high / tall).ceil() as usize).max(1);
            // By turns, so the tables that reference one table are spread over the columns.
            tables.sort_by_key(|&i| (up[i].iter().min().copied(), i));
            for part in 0..parts { cols.push(tables.iter().copied().skip(part).step_by(parts).collect()); }
        }
        let mut of = std::collections::HashMap::new();
        for (c, tables) in cols.iter().enumerate() {
            let mut y = 0.0;
            for &i in tables {
                of.insert(i, c);
                middle[i] = y + size(i).1 / 2.0;
                y += size(i).1 + GAP_Y;
            }
        }
        // The last two times nothing changes its order: each table goes to the middle of all it is related to.
        for sweep in 0..SWEEPS + 2 {
            let (right, order) = (sweep % 2 == 0, sweep < SWEEPS);
            let turn: Vec<usize> = if right { (0..cols.len()).collect() } else { (0..cols.len()).rev().collect() };
            for c in turn {
                let want = |i: usize| {
                    let mean = |before: bool| {
                        let at: Vec<f32> = near[i].iter().filter(|j| of[*j] != c && (!before || (of[*j] < c) == right)).map(|&j| middle[j]).collect();
                        (!at.is_empty()).then(|| at.iter().sum::<f32>() / at.len() as f32)
                    };
                    order.then(|| mean(true)).flatten().or_else(|| mean(false)).unwrap_or(middle[i])
                };
                let mut wanted: Vec<(f32, usize)> = cols[c].iter().map(|&i| (want(i), i)).collect();
                if order { wanted.sort_by(|a, b| a.0.total_cmp(&b.0)); }
                // As near to where each would stand as the others allow: tables that would overlap share what they
                // are off by.
                let (mut runs, mut offsets, mut y): (Vec<(f32, usize)>, Vec<f32>, f32) = (Vec::new(), Vec::new(), 0.0);
                for &(want, i) in &wanted {
                    offsets.push(y);
                    runs.push((want - size(i).1 / 2.0 - y, 1));
                    y += size(i).1 + GAP_Y;
                    while let [.., a, b] = runs[..] && a.0 / a.1 as f32 > b.0 / b.1 as f32 {
                        runs.truncate(runs.len() - 2);
                        runs.push((a.0 + b.0, a.1 + b.1));
                    }
                }
                let tops = runs.iter().flat_map(|&(sum, count)| std::iter::repeat_n(sum / count as f32, count)).zip(&offsets).map(|(top, offset)| top + offset);
                for ((_, i), top) in wanted.iter().zip(tops) { middle[*i] = top + size(*i).1 / 2.0; }
                cols[c] = wanted.into_iter().map(|w| w.1).collect();
            }
        }
        let top = members.iter().map(|&i| middle[i] - size(i).1 / 2.0).fold(f32::MAX, f32::min);
        let (mut places, mut x, mut high) = (Vec::new(), 0.0f32, 0.0f32);
        for tables in &cols {
            for &i in tables {
                places.push((i, x, middle[i] - size(i).1 / 2.0 - top));
                high = high.max(middle[i] + size(i).1 / 2.0 - top);
            }
            x += tables.iter().map(|&i| size(i).0).fold(0.0, f32::max) + GAP_X;
        }
        blocks.push((places, x - GAP_X, high));
    }

    let wide = blocks.iter().map(|b| b.1).fold((area * ASPECT).sqrt(), f32::max);
    let mut at = vec![(0, 0); n];
    let (mut x, mut y, mut high) = (0.0f32, 0.0f32, 0.0f32);
    for (places, w, h) in blocks {
        if x > 0.0 && x + w > wide { (x, y, high) = (0.0, y + high + APART, 0.0); }
        for (i, left, top) in places { at[i] = ((x + left).round() as i32, (y + top).round() as i32); }
        (x, high) = (x + w + APART, high.max(h));
    }
    if high > 0.0 { (x, y, high) = (0.0, y + high + APART, 0.0); }
    for i in (0..n).filter(|&i| near[i].is_empty()) {
        let (w, h) = size(i);
        if x > 0.0 && x + w > wide { (x, y, high) = (0.0, y + high + 2.0 * GAP_Y, 0.0); }
        at[i] = (x.round() as i32, y.round() as i32);
        (x, high) = (x + w + GAP_X / 2.0, high.max(h));
    }
    at
}
