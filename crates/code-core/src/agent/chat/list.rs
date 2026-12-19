//! The list of the project's conversations, which the pane shows in the transcript's place, the same in both adapters:
//! the one used last first, each with how long ago that was or what it does now, narrowed by what is typed in the
//! composer's place. Deleting asks first, in the list itself.
use lenz_content::field_edit;
use lenz_content::wrap;

use super::rows::{self, Mark, Row, RowKind};
use super::store::Past;

/// The composer's text while the list is open and nothing is typed.
pub const PLACEHOLDER: &str = "Filter chats";
pub const TITLE: &str = "Chats";
const HINT: &str = "Enter open · Del delete · Esc back";
const ASKING: &str = "Enter delete · Esc keep";
/// Rows PageUp and PageDown move the highlight.
pub const PAGE: isize = 10;

/// What a row of the list stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// The conversation of that number.
    Chat(u64),
    /// Every conversation of the project: the last row deletes them.
    All,
}

/// The open list.
#[derive(Clone, Debug, Default)]
pub struct ChatList {
    pub filter: String,
    pub cursor: field_edit::Cursor,
    /// The highlighted row, by what it stands for: rows move when an answer arrives. None, or gone: the first.
    pub at: Option<Target>,
    /// That row asks whether to delete.
    pub asks: bool,
    /// The conversations on disk that are not open in this session, the one used last first.
    pub past: Vec<Past>,
    /// The request that still reads them.
    pub reading: Option<u64>,
    /// The one being read to be shown.
    pub opening: Option<u64>,
}

impl ChatList {
    pub fn hint(&self) -> &'static str { if self.asking() { ASKING } else { HINT } }

    /// Whether the question to delete shows. It waits for the conversations on disk: how many go is what it says.
    pub fn asking(&self) -> bool { self.asks && self.reading.is_none() }

    /// The highlighted one of `entries`.
    pub fn index(&self, entries: &[Entry]) -> usize { entries.iter().position(|e| Some(e.target) == self.at).unwrap_or(0) }

    /// Whether a conversation called `title` is listed: it holds every word typed, whatever their case.
    pub fn shows(&self, title: &str) -> bool {
        let title = title.to_lowercase();
        self.filter.to_lowercase().split_whitespace().all(|word| title.contains(word))
    }
}

/// How a conversation goes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Going {
    Rests,
    /// What its Agent does now.
    Works(String),
    /// Its question waits for the first-send confirmation.
    Asks,
    /// Its question ended and nobody has seen how.
    News { answered: bool },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Entry {
    pub target: Target,
    pub title: String,
    /// When something was last asked or answered in it, in seconds since the epoch.
    pub used: u64,
    pub going: Going,
}

/// How long ago something `seconds` old was, for a narrow column: `now`, `5 min`, `3 h`, `2 d`, `6 w`, `2 y`.
pub fn ago(seconds: u64) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    match seconds {
        0..MINUTE => "now".into(),
        MINUTE..HOUR => format!("{} min", seconds / MINUTE),
        HOUR..DAY => format!("{} h", seconds / HOUR),
        DAY..1_209_600 => format!("{} d", seconds / DAY),
        1_209_600..31_536_000 => format!("{} w", seconds / (7 * DAY)),
        _ => format!("{} y", seconds / (365 * DAY)),
    }
}

/// The list as rows `cols` columns wide; a row's `turn` is its entry's index.
pub fn rows(entries: &[Entry], list: &ChatList, now: u64, cols: usize) -> Vec<Row> {
    let cols = cols.max(1);
    let mut out = Vec::new();
    let chats = entries.iter().filter(|e| e.target != Target::All).count();
    let none = if list.reading.is_some() { "Looking for this project’s chats…" } else if list.filter.trim().is_empty() { "No chats in this project yet." } else { "No chat has these words in its name." };
    if chats == 0 { rows::wrap_plain(0, RowKind::Note, none, cols, &mut out); }
    let highlighted = list.index(entries);
    for (n, entry) in entries.iter().enumerate() {
        let at = n == highlighted;
        out.push(match entry.target {
            Target::Chat(id) => chat_row(n, id, entry, at, now, cols),
            Target::All => {
                let text = padded(&crate::chrome::ellipsize(&entry.title, cols), cols);
                Row { turn: n, kind: RowKind::Chat { at }, marks: vec![(0..text.len(), Mark::Dim), (0..text.len(), Mark::Forget(Target::All))], text, joins: None }
            }
        });
        if let (Going::Works(doing), Target::Chat(id)) = (&entry.going, entry.target) {
            let mut live = rows::live_row(n, RowKind::Note, doing, cols);
            live.marks.push((0..live.text.len(), Mark::Chat(id)));
            out.push(live);
        }
        if at && list.asking() {
            let question = match (entry.target, chats) {
                (Target::Chat(_), _) => "Delete this chat? It cannot be brought back.".into(),
                (Target::All, 1) => "Delete 1 chat? It cannot be brought back.".into(),
                (Target::All, _) => format!("Delete {chats} chats? They cannot be brought back."),
            };
            rows::wrap_plain(n, RowKind::Failed, &question, cols, &mut out);
            let text = crate::chrome::ellipsize("Delete  Keep", cols);
            let mut marks = vec![(0..6.min(text.len()), Mark::DeleteNow)];
            if text.ends_with("Keep") { marks.push((8..12, Mark::Keep)); }
            // A pane too narrow for both words cuts the text with a sign of more bytes: the marks keep to whole characters.
            marks.retain(|(range, _)| text.get(range.clone()).is_some());
            out.push(Row { turn: n, kind: RowKind::Cites, marks, text, joins: None });
        }
    }
    out
}

fn padded(text: &str, cols: usize) -> String { format!("{text}{}", " ".repeat(cols.saturating_sub(wrap::width(text)))) }

/// A conversation's row: its title, at the right how it goes or how long ago it was used, and the `×` that deletes it.
/// A narrow pane keeps the title.
fn chat_row(n: usize, id: u64, entry: &Entry, at: bool, now: u64, cols: usize) -> Row {
    let news = matches!(entry.going, Going::News { .. });
    let how = match &entry.going {
        Going::Asks => "asks you".into(),
        Going::News { answered: true } => "answered".into(),
        Going::News { answered: false } => "failed".into(),
        Going::Works(_) | Going::Rests => ago(now.saturating_sub(entry.used)),
    };
    let end = if cols >= wrap::width(&how) + 16 { format!("  {how}  ×") } else { String::new() };
    let title = crate::chrome::ellipsize(&rows::visible(&entry.title).replace(['\n', '\t'], " "), cols - wrap::width(&end));
    let mut text = padded(&title, cols - wrap::width(&end));
    let from = text.len();
    text.push_str(&end);
    let mut marks = Vec::new();
    if news { marks.push((0..title.len(), Mark::Strong)); }
    if !end.is_empty() {
        let cross = text.len() - '×'.len_utf8() - 1;
        marks.push((from + 2..from + 2 + how.len(), if news { Mark::Strong } else { Mark::Dim }));
        marks.push((cross..text.len(), Mark::Forget(Target::Chat(id))));
    }
    marks.push((0..text.len(), Mark::Chat(id)));
    Row { turn: n, kind: RowKind::Chat { at }, marks, text, joins: None }
}

/// The first of `rows` a pane with `visible` of them shows, so that the highlighted row and what belongs to it are in view.
pub fn first(rows: &[Row], visible: usize) -> usize {
    let Some(at) = rows.iter().position(|r| r.kind == RowKind::Chat { at: true }) else { return 0 };
    let end = rows[at..].iter().skip(1).position(|r| matches!(r.kind, RowKind::Chat { .. })).map_or(rows.len(), |next| at + 1 + next);
    end.saturating_sub(visible).min(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u64, title: &str, used: u64, going: Going) -> Entry { Entry { target: Target::Chat(id), title: title.into(), used, going } }

    #[test]
    fn a_row_names_the_chat_and_says_at_its_right_how_it_goes() {
        let now = 1_000_000;
        let entries = [
            entry(1, "Why is qty cast here and not where the order is made?", now - 7_300, Going::Rests),
            entry(2, "What is RATE?", now - 5, Going::Works("Reading lib/tax.rb…".into())),
            entry(3, "Tab\there\u{202e}", now - 90_000, Going::News { answered: true }),
            Entry { target: Target::All, title: "Delete all chats of this project…".into(), used: 0, going: Going::Rests },
        ];
        let list = ChatList { at: Some(Target::Chat(2)), ..ChatList::default() };
        let shown = rows(&entries, &list, now, 40);
        assert_eq!(shown.iter().map(|r| (r.turn, r.kind, r.text.as_str())).collect::<Vec<_>>(), [
            (0, RowKind::Chat { at: false }, "Why is qty cast here and not wh…  2 h  ×"),
            (1, RowKind::Chat { at: true }, "What is RATE?                     now  ×"),
            (1, RowKind::Note, "Reading lib/tax.rb…"),
            (2, RowKind::Chat { at: false }, "Tab here\u{fffd}                    answered  ×"),
            (3, RowKind::Chat { at: false }, "Delete all chats of this project…       "),
        ]);
        let marked = |row: &Row| row.marks.iter().map(|(range, mark)| (row.text[range.clone()].to_owned(), *mark)).collect::<Vec<_>>();
        assert_eq!(marked(&shown[3])[..3], [("Tab here\u{fffd}".into(), Mark::Strong), ("answered".into(), Mark::Strong), (" ×".into(), Mark::Forget(Target::Chat(3)))]);
        assert_eq!(marked(&shown[2]), [("Reading lib/tax.rb…".into(), Mark::Live), ("Reading lib/tax.rb…".into(), Mark::Chat(2))]);
        // Any width gives rows no wider than it, with marks on whole characters.
        for cols in 1..60 {
            for asks in [false, true] {
                for row in rows(&entries, &ChatList { asks, ..list.clone() }, now, cols) {
                    assert!(wrap::width(&row.text) <= cols, "{cols}: {row:?}");
                    for (range, _) in &row.marks { assert!(row.text.get(range.clone()).is_some(), "{cols}: {range:?} of {row:?}"); }
                }
            }
        }
    }

    #[test]
    fn deleting_asks_under_the_highlighted_row_and_the_list_keeps_it_in_view() {
        let entries: Vec<Entry> = (0..20).map(|n| entry(n, &format!("chat {n}"), 0, Going::Rests)).collect();
        let list = ChatList { at: Some(Target::Chat(12)), asks: true, ..ChatList::default() };
        let shown = rows(&entries, &list, 0, 50);
        assert_eq!(shown[13..15].iter().map(|r| (r.kind, r.text.as_str())).collect::<Vec<_>>(), [(RowKind::Failed, "Delete this chat? It cannot be brought back."), (RowKind::Cites, "Delete  Keep")]);
        assert_eq!(shown[14].marks, [(0..6, Mark::DeleteNow), (8..12, Mark::Keep)]);
        assert_eq!((first(&shown, 30), first(&shown, 10), first(&shown, 1)), (0, 5, 12), "the question is in view with its row, and the row before anything else");
        assert_eq!(list.hint(), "Enter delete · Esc keep");
        // A highlighted chat that is gone gives the highlight to the first.
        assert_eq!(ChatList { at: Some(Target::Chat(99)), ..ChatList::default() }.index(&entries), 0);
    }

    #[test]
    fn the_filter_takes_words_in_any_order_and_ages_are_short() {
        let list = ChatList { filter: "cast QTY".into(), ..ChatList::default() };
        assert!(list.shows("Why is qty cast?") && !list.shows("What is cast?"));
        assert!(ChatList::default().shows("anything"));
        assert_eq!([0, 59, 60, 3_599, 7_200, 86_400, 1_209_600, 40_000_000].map(ago), ["now", "now", "1 min", "59 min", "2 h", "1 d", "2 w", "1 y"]);
        let empty = rows(&[], &list, 0, 60);
        assert_eq!((empty.len(), empty[0].text.as_str()), (1, "No chat has these words in its name."));
    }
}
