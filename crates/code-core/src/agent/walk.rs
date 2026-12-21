//! A canvas of steps in the files themselves: which marks, lines, arrows and notes one file shows ([`file_walk`]), and the
//! steps that can be gone to there. Both adapters draw what this says.
use std::collections::{BTreeMap, HashSet};

use super::canvas::{flowed, named, one_row, CanvasView, Here, Step};
use crate::agent_marks::{Exit, FileWalk, Jump, Mark, Note, Segment, When};

/// Where step `row` is, unless it is hidden or has no code: its file and its first line, from 0. What is planned is in no file.
fn place(view: &CanvasView, row: usize) -> Option<(&str, usize)> {
    if view.planned() || view.is_hidden(row) { return None; }
    view.place(row).map(|(file, first, _)| (file, first.saturating_sub(1) as usize))
}

/// What `view` shows in `file`, as the project names it.
pub fn file_walk(view: &CanvasView, file: &str) -> FileWalk {
    let mut rows: Vec<(usize, usize)> = (0..view.rows()).filter_map(|row| place(view, row).filter(|(at, _)| *at == file).map(|(_, line)| (line, row))).collect();
    if rows.is_empty() { return FileWalk::default(); }
    let mut walk = FileWalk::default();
    let ordered = !view.canvas().edges.is_empty();
    for &(_, row) in &rows { lines_from(view, file, row, &mut walk); }
    rows.sort_unstable();
    let mut stops: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &(line, row) in &rows {
        stops.entry(line).or_default().push(row);
        walk.notes.push(note(view, file, line, row, &mut walk.exits));
    }
    let changed = |row: &usize| view.stop(*row).is_some_and(|s| s.here == Here::Changed);
    walk.stops = stops.into_iter().map(|(line, rows)| Mark {
        line,
        label: if ordered { Mark::label(&rows) } else { String::new() },
        when: if rows.contains(&view.at()) { When::Now } else if ordered && rows.iter().any(|row| *row < view.at()) { When::Past } else { When::Next },
        changed: rows.iter().any(changed),
        rows,
    }).collect();
    walk
}

/// The line from step `row` to the next steps in `file`, also over steps elsewhere, and the buttons to those it leads to in
/// other files.
fn lines_from(view: &CanvasView, file: &str, row: usize, walk: &mut FileWalk) {
    let Some((_, from)) = place(view, row) else { return };
    // A way that needs no call is as sure as one that has it: a line in the file, never a hollow one.
    let solid = |edge: usize| [&view.marks().solid, &view.marks().runs].iter().any(|all| all.get(edge).copied().unwrap_or(false));
    let (mut next, mut jumps): (BTreeMap<usize, bool>, BTreeMap<usize, String>) = Default::default();
    // By the step come to: whether all ways to it are confirmed, and whether it is behind a step in another file.
    let (mut seen, mut left) = (HashSet::new(), vec![(row, true, false)]);
    while let Some((at, sure, beyond)) = left.pop() {
        for way in view.ways().iter().filter(|w| w.from == at) {
            let (to, sure) = (way.to, sure && solid(way.edge));
            let beyond = match place(view, to) {
                Some((there, _)) if there == file => { *next.entry(to).or_default() |= sure; continue; }
                Some((there, _)) => { if !beyond { jumps.insert(to, format!("{} in {}", to + 1, short(there, file))); } true }
                None => beyond,
            };
            if seen.insert((to, sure, beyond)) { left.push((to, sure, beyond)); }
        }
    }
    for (row, solid) in next {
        let Some((_, to)) = place(view, row).filter(|(_, to)| *to != from) else { continue };
        walk.ways.push(Segment { from, to, past: row <= view.at(), solid });
    }
    walk.jumps.extend(jumps.into_iter().map(|(row, label)| Jump { line: from, row, label }));
}

/// A step's note. Where it ends early or goes back is an arrow in `exits`, or said in the note when that is not in `file`.
fn note(view: &CanvasView, file: &str, line: usize, row: usize, exits: &mut Vec<Exit>) -> Note {
    let nodes = &view.canvas().nodes;
    // A step without a title has its text for one.
    let mut text: Vec<String> = view.node(row).filter(|n| n.title.is_some()).and_then(|n| n.text.as_deref()).map(flowed).filter(|text| !text.is_empty()).into_iter().collect();
    for end in view.ends().iter().filter(|e| e.at == row) {
        let Some(edge) = view.canvas().edges.get(end.edge) else { continue };
        let Some(index) = nodes.iter().position(|n| n.id == edge.to) else { continue };
        let there = view.place_of(index).map(|(file, first, _)| (file, first.saturating_sub(1) as usize));
        if let Some((_, to)) = there.filter(|(at, to)| *at == file && *to != line) { exits.push(Exit { from: line, to }); continue; }
        let said = edge.label.as_deref().map(one_row).filter(|label| !label.is_empty());
        let title = nodes.get(index).map(named).unwrap_or_default();
        let place = there.filter(|(at, _)| *at != file).map_or_else(String::new, |(at, to)| format!(" ({}, line {})", short(at, file), to + 1));
        text.push(match end.back { Some(back) => format!("Back to {}: {title}{place}", back + 1), None => format!("{}: {title}{place}", said.as_deref().unwrap_or("Ends")) });
    }
    Note {
        row, line,
        title: view.title(row),
        text: (!text.is_empty()).then(|| text.join("\n")),
        open: row == view.at() && view.is_open(row),
        changed: view.stop(row).is_some_and(|s| s.here == Here::Changed),
    }
}

/// A file by its name, with its folder where the name alone is also that of `from`.
fn short<'a>(file: &'a str, from: &str) -> &'a str {
    let name = |path: &str| path.rsplit('/').next().unwrap_or_default().len();
    let same = file.len() >= name(file) && file.ends_with(from.rsplit('/').next().unwrap_or_default()) && name(file) == name(from);
    let slashes = if same { 2 } else { 1 };
    file.rmatch_indices('/').nth(slashes - 1).and_then(|(at, _)| file.get(at + 1..)).unwrap_or(file)
}

/// How many steps of `view` are in `file`.
pub fn count(view: &CanvasView, file: &str) -> usize { (0..view.rows()).filter(|row| place(view, *row).is_some_and(|(at, _)| at == file)).count() }

/// Where `step` goes in files: to a step that shows and has its code.
pub fn leads(view: &CanvasView, step: Step) -> Option<usize> {
    let goes = |row: &usize| place(view, *row).is_some();
    match step {
        Step::First => (0..view.at()).find(goes),
        Step::Back => (0..view.at()).rev().find(goes),
        Step::Next => (view.at() + 1..view.rows()).find(goes),
        Step::Last => (view.at() + 1..view.rows()).rev().find(goes),
    }
}

/// The step the user is on, else the next one that can be gone to, else the last one before it.
pub fn near(view: &CanvasView) -> Option<usize> { place(view, view.at()).map(|_| view.at()).or_else(|| leads(view, Step::Next)).or_else(|| leads(view, Step::Back)) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::canvas::{lines, marks};
    use lenz_agent::canvas::{At, Canvas, Checked, Edge, Kind, Node};

    fn at(file: &str, line: u32) -> Option<At> { Some(At { file: file.into(), lines: [line, line], ..At::default() }) }

    fn step(id: &str, title: &str, at: Option<At>) -> Node { Node { id: id.into(), title: Some(title.into()), at, ..Node::default() } }

    fn view(nodes: Vec<Node>, ways: &[(&str, &str)], solid: impl Fn(usize) -> bool) -> CanvasView {
        let canvas = Canvas { nodes, edges: ways.iter().map(|(a, b)| Edge { from: (*a).into(), to: (*b).into(), ..Edge::default() }).collect(), ..Canvas::default() };
        let mut checked = Checked::default();
        checked.solid = (0..ways.len()).map(solid).collect();
        let (layout, marks) = (lines::layout(&canvas), marks(&canvas, &checked));
        CanvasView::new(std::sync::Arc::new(canvas), layout, marks)
    }

    /// The approved picture: six steps, of which the third is in another file, and two that end early.
    fn checkout() -> CanvasView {
        let end = |id: &str, title: &str, line| Node { kind: Kind::Note, ..step(id, title, at("src/checkout.ts", line)) };
        let mut view = view(vec![
            step("empty", "An empty cart leaves here", at("src/checkout.ts", 4)), end("none", "Nothing is bought", 5),
            step("price", "Price with the tier discount", at("src/checkout.ts", 8)), step("tier", "The tier's rate", at("src/pricing.ts", 3)),
            step("charge", "The card is charged", at("src/checkout.ts", 9)), end("declined", "Declined", 11),
            Node { text: Some("The `card` has already been\tcharged here.\u{202e}\n".into()), ..step("save", "The order is saved after the charge", at("src/checkout.ts", 14)) },
            step("mail", "The receipt is sent", at("src/checkout.ts", 15))],
            &[("empty", "none"), ("empty", "price"), ("price", "tier"), ("tier", "charge"), ("charge", "declined"), ("charge", "save"), ("save", "mail")], |_| true);
        assert!(view.select(4));
        view
    }

    fn ways(walk: &FileWalk) -> Vec<(usize, usize, bool, bool)> { walk.ways.iter().map(|w| (w.from, w.to, w.past, w.solid)).collect() }

    fn labels(walk: &FileWalk) -> Vec<(usize, &str, When)> { walk.stops.iter().map(|m| (m.line, m.label.as_str(), m.when)).collect() }

    #[test]
    fn the_picture_is_what_the_core_says() {
        use When::{Next, Now, Past};
        let mut view = checkout();
        let walk = file_walk(&view, "src/checkout.ts");
        assert_eq!(labels(&walk), [(3, "1", Past), (7, "2", Past), (8, "4", Past), (13, "5", Now), (14, "6", Next)]);
        assert_eq!(walk.jumps, [Jump { line: 7, row: 2, label: "3 in pricing.ts".into() }]);
        assert_eq!(walk.exits, [Exit { from: 3, to: 4 }, Exit { from: 8, to: 10 }]);
        assert_eq!(ways(&walk), [(3, 7, true, true), (7, 8, true, true), (8, 13, true, true), (13, 14, false, true)]);
        assert_eq!(walk.notes.iter().map(|n| (n.row, n.line, n.title.as_str(), n.open)).collect::<Vec<_>>(), [(0, 3, "An empty cart leaves here", false), (1, 7, "Price with the tier discount", false),
            (3, 8, "The card is charged", false), (4, 13, "The order is saved after the charge", true), (5, 14, "The receipt is sent", false)]);
        assert_eq!((walk.notes[3].text.as_deref(), walk.notes[4].text.as_deref()), (Some("The card has already been charged here.\u{FFFD}"), None));

        let there = file_walk(&view, "src/pricing.ts");
        assert_eq!((labels(&there), ways(&there)), (vec![(2, "3", Past)], vec![]));
        assert_eq!(there.jumps, [Jump { line: 2, row: 3, label: "4 in checkout.ts".into() }], "and back");
        assert!(file_walk(&view, "src/mailer.ts").is_empty() && file_walk(&view, "checkout.ts").is_empty());

        // Closed by the user, its note is a title like the others.
        view.toggle();
        assert!(file_walk(&view, "src/checkout.ts").notes.iter().all(|n| !n.open));
    }

    #[test]
    fn notes_have_no_line() {
        let walk = file_walk(&view(vec![step("a", "One place", at("a.rs", 9)), step("b", "Another", at("a.rs", 2)), step("c", "A third", at("b.rs", 1))], &[], |_| true), "a.rs");
        assert_eq!(labels(&walk), [(1, "", When::Next), (8, "", When::Now)]);
        assert!(walk.ways.is_empty() && walk.jumps.is_empty() && walk.exits.is_empty());
        assert_eq!(walk.notes.iter().map(|n| (n.line, n.title.as_str())).collect::<Vec<_>>(), [(1, "Another"), (8, "One place")]);
    }

    #[test]
    fn two_steps_on_a_line_share_a_mark() {
        let four = |at_: usize| { let mut v = view(vec![step("a", "a", at("a.rs", 1)), step("b", "b", at("a.rs", 5)), step("c", "c", at("a.rs", 7)), step("d", "d", at("a.rs", 5))], &[("a", "b"), ("b", "c"), ("c", "d")], |_| true); v.select(at_); file_walk(&v, "a.rs") };
        assert_eq!(labels(&four(3)), [(0, "1", When::Past), (4, "2·4", When::Now), (6, "3", When::Past)]);
        assert_eq!(labels(&four(1))[1], (4, "2·4", When::Now));
        assert_eq!((labels(&four(2))[1], four(2).stops[1].rows.clone()), ((4, "2·4", When::Past), vec![1, 3]));
        assert_eq!(four(2).notes.iter().map(|n| (n.line, n.row)).collect::<Vec<_>>(), [(0, 0), (4, 1), (4, 3), (6, 2)], "each has its own note");
        // Two in a row on one line have no line between them.
        let same = view(vec![step("a", "a", at("a.rs", 3)), step("b", "b", at("a.rs", 3))], &[("a", "b")], |_| true);
        assert!(file_walk(&same, "a.rs").ways.is_empty());
    }

    #[test]
    fn steps_may_go_up_the_file() {
        let v = view(vec![step("a", "a", at("a.rs", 30)), step("b", "b", at("a.rs", 3)), step("c", "c", at("a.rs", 12))], &[("a", "b"), ("b", "c"), ("c", "a")], |_| true);
        let walk = file_walk(&v, "a.rs");
        assert_eq!(walk.stops.iter().map(|m| (m.line, m.label.as_str())).collect::<Vec<_>>(), [(2, "2"), (11, "3"), (29, "1")]);
        assert_eq!(walk.ways.iter().map(|w| (w.from, w.to)).collect::<Vec<_>>(), [(29, 2), (2, 11)]);
        assert_eq!(walk.exits, [Exit { from: 11, to: 29 }], "the way back");
    }

    #[test]
    fn a_way_lenz_cannot_confirm_stays_hollow() {
        // From b back into the file over a step in another one and one without code; the second way of those is not confirmed.
        let nodes = || vec![step("a", "a", at("a.rs", 1)), step("b", "b", at("a.rs", 4)), step("c", "c", at("b.rs", 4)), step("d", "d", None), step("e", "e", at("a.rs", 9))];
        let ways_ = [("a", "b"), ("b", "c"), ("c", "d"), ("d", "e")];
        let hollow = file_walk(&view(nodes(), &ways_, |i| i != 2), "a.rs");
        assert_eq!(hollow.ways.iter().map(|w| (w.from, w.to, w.solid)).collect::<Vec<_>>(), [(0, 3, true), (3, 8, false)]);
        assert_eq!(hollow.jumps.iter().map(|j| (j.line, j.row)).collect::<Vec<_>>(), [(3, 2)]);
        // One way that is confirmed all along is enough.
        let both = file_walk(&view(nodes(), &[("a", "b"), ("b", "c"), ("c", "d"), ("d", "e"), ("b", "e")], |i| i != 2), "a.rs");
        assert_eq!(both.ways.iter().map(|w| (w.from, w.to, w.solid)).collect::<Vec<_>>(), [(0, 3, true), (3, 8, true)]);
    }

    #[test]
    fn a_way_that_runs_on_in_one_function_is_no_hollow_line() {
        let canvas = Canvas { nodes: vec![step("a", "a", at("a.rs", 1)), step("b", "b", at("a.rs", 4))], edges: vec![Edge { from: "a".into(), to: "b".into(), ..Edge::default() }], ..Canvas::default() };
        let mut checked = Checked::default();
        checked.runs = vec![true];
        let v = CanvasView::new(std::sync::Arc::new(canvas.clone()), lines::layout(&canvas), marks(&canvas, &checked));
        assert_eq!(file_walk(&v, "a.rs").ways.iter().map(|w| w.solid).collect::<Vec<_>>(), [true], "it needs no call, as the canvas draws it thin");
    }

    #[test]
    fn what_ends_without_a_place_is_in_the_note() {
        let end = |id: &str, title: &str, at| Node { kind: Kind::Note, ..step(id, title, at) };
        let nodes = vec![step("a", "The cart is checked", at("a.rs", 1)), end("x", "Nothing is bought", None), end("y", "Logged elsewhere", at("log.rs", 8)), step("b", "Then it is priced", at("a.rs", 4))];
        let mut v = view(nodes, &[("a", "x"), ("a", "y"), ("a", "b")], |_| true);
        let walk = file_walk(&v, "a.rs");
        assert!(walk.exits.is_empty());
        assert_eq!(walk.notes[0].text.as_deref(), Some("Ends: Nothing is bought\nEnds: Logged elsewhere (log.rs, line 8)"));
        // A hidden step has no mark, and the line goes on past it.
        v.hide();
        assert_eq!(file_walk(&v, "a.rs").stops.len(), 1);
    }

    #[test]
    fn a_step_whose_code_is_gone_or_changed() {
        let canvas = |here: Here| { let mut v = view(vec![step("a", "a", at("a.rs", 1)), step("b", "b", at("a.rs", 4))], &[("a", "b")], |_| true); let mut marks = v.marks().clone(); marks.stops[1].here = here; v.mark(marks); file_walk(&v, "a.rs") };
        assert_eq!(canvas(Here::Changed).stops.iter().map(|m| (m.line, m.changed)).collect::<Vec<_>>(), [(0, false), (3, true)]);
        assert!(canvas(Here::Changed).notes[1].changed);
        assert_eq!(canvas(Here::Moved(7, 7)).stops[1].line, 6);
        assert_eq!((canvas(Here::Gone).stops.len(), canvas(Here::Gone).ways.len()), (1, 0));
    }

    #[test]
    fn a_changed_step_goes_with_the_lines_around_it() {
        let mut v = view(vec![step("a", "a", at("a.rs", 3)), step("b", "b", at("a.rs", 6)), step("c", "c", at("b.rs", 6)), step("d", "d", at("a.rs", 40))], &[], |_| true);
        let mut here = |all: [Here; 4]| { let mut marks = v.marks().clone(); for (stop, here) in marks.stops.iter_mut().zip(all) { stop.here = here; } v.mark(marks); (0..4).map(|row| v.place(row).unwrap().1).collect::<Vec<_>>() };
        use Here::{Changed, Moved, Same};
        // Two lines more above and another line 6 in one go: it is two lines further down, and the one alone in its file stays.
        assert_eq!(here([Moved(5, 5), Changed, Changed, Moved(42, 42)]), [5, 8, 6, 42]);
        assert_eq!(here([Moved(4, 4), Changed, Same, Moved(43, 43)]), [4, 7, 6, 43]);
        // Typed over after it moved, it stays where it was then.
        assert_eq!(here([Moved(4, 4), Same, Moved(9, 9), Moved(43, 43)]), [4, 6, 9, 43]);
        assert_eq!(here([Moved(4, 4), Same, Changed, Changed]), [4, 6, 9, 43]);
        // The way back to the top ends there.
        assert_eq!(here([Moved(90, 90), Changed, Same, Same])[0..2], [90, 92]);
        assert_eq!(here([Moved(1, 1), Changed, Same, Changed])[0..2], [1, 3]);
    }

    #[test]
    fn next_leaves_out_what_is_in_no_file() {
        let mut v = view(vec![step("a", "a", None), step("b", "b", at("a.rs", 4)), step("c", "c", None), step("d", "d", at("b.rs", 4)), step("e", "e", None)], &[("a", "b"), ("b", "c"), ("c", "d"), ("d", "e")], |_| true);
        assert_eq!((near(&v), leads(&v, Step::Next)), (Some(1), Some(1)));
        v.select(1);
        assert_eq!([Step::First, Step::Back, Step::Next, Step::Last].map(|s| leads(&v, s)), [None, None, Some(3), Some(3)]);
        v.select(4);
        assert_eq!((near(&v), leads(&v, Step::Next), leads(&v, Step::First)), (Some(3), None, Some(1)));
        assert_eq!(near(&view(vec![step("a", "a", None)], &[], |_| true)), None);
    }

    #[test]
    fn a_file_is_called_by_its_name() {
        assert_eq!([("src/pricing.ts", "src/checkout.ts"), ("src/cart/mod.rs", "src/mod.rs"), ("mod.rs", "src/mod.rs"), ("a/b/c/mod.rs", "a/mod.rs")].map(|(file, from)| short(file, from)), ["pricing.ts", "cart/mod.rs", "mod.rs", "c/mod.rs"]);
    }
}
