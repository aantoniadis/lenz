//! A Sketch of a method as long as real ones, with Cases, lines and values that do not fit in a row.
use super::*;
use std::rc::Rc;
use crate::session::sketch_demo::{priced, CHECKOUT, GOLD, PRICING, SILVER};

/// pricing.ts open in `quote`, whose callers are in checkout.ts.
fn pricing(d: &Path) -> Fixture { project(d, &[("pricing.ts", PRICING), ("checkout.ts", CHECKOUT)], 12, vec![priced(GOLD)]) }

/// The Case of `rule` asked and its Sketch there.
fn sketched(s: &mut Session, rule: &str, compare: bool) {
    if s.state().sketch().is_none() { proposals(s, false); }
    s.set_sketch_env(scripted(vec![priced(rule)]), None);
    sketch(s, SketchCommand::Ask { case: case("rule", rule), compare });
    settle(s, |s| !view(s).running());
    assert_eq!(view(s).runs.last().map(|r| r.status.clone()), Some(Status::Done), "{:?}", view(s).runs.last().map(|r| &r.log));
}

#[test]
fn cases_that_differ_only_after_eighty_characters_stay_two_and_can_be_sketched() {
    let d = tempfile::tempdir().unwrap();
    let mut f = pricing(d.path());
    let s = &mut f.s;
    assert_eq!(proposals(s, false)[..2], [GOLD, SILVER].map(|value| format!("{value} · 1 caller")));
    choose(s, GOLD);
    settle(s, |s| !view(s).running());
    let run = &view(s).runs[0];
    assert_eq!((&run.status, run.sketch.as_ref().map(|k| k.lines.len())), (&Status::Done, Some(25)), "{:?}", run.log);
    assert!(run.proven.contains(&lenz_agent::result::Lines { start: 35, end: 36 }), "the silver arm cannot run: {:?}", run.proven);
    // Each retold line comes from lines that follow the one before.
    let starts: Vec<u32> = run.sketch.iter().flat_map(|k| &k.lines).flat_map(|l| &l.origins).map(|o| { assert!(o.anchor.start <= o.anchor.end); o.anchor.start }).collect();
    assert!(starts.is_sorted(), "{starts:?}");
    sketched(s, SILVER, true);
    assert_eq!((view(s).runs.len(), view(s).comparison.is_some()), (2, true));
}

#[test]
fn only_stretches_lenz_proved_start_closed_and_each_opens_and_closes() {
    let d = tempfile::tempdir().unwrap();
    let mut f = pricing(d.path());
    let s = &mut f.s;
    sketched(s, GOLD, false);
    let shown = |s: &Session| view(s).stretches().iter().map(|k| (k.text(), k.open)).collect::<Vec<_>>();
    let before = shown(s);
    assert!(before.iter().all(|(text, open)| *open == text.ends_with("left out, says the Agent")), "{before:?}");
    assert!(before.iter().any(|(text, _)| text.ends_with("cannot run, proven by Lenz")) && before.iter().any(|(_, open)| *open), "{before:?}");
    // One by its first line; f closes all while any is open, then opens all.
    let first = view(s).stretches()[0].lines.start;
    sketch(s, SketchCommand::Fold(Some(first)));
    assert_eq!(shown(s)[0].1, !before[0].1);
    sketch(s, SketchCommand::Fold(Some(first)));
    assert_eq!(shown(s), before);
    key(s, "f");
    assert!(shown(s).iter().all(|(_, open)| !open));
    assert_eq!((CommandId::SketchFold.label(), s.disabled(CommandId::SketchFold)), ("Hide / Show Left Out Lines", None));
    let crate::actions::CatalogAction::Command(fold) = s.action(CommandId::SketchFold) else { panic!("{:?}", s.action(CommandId::SketchFold)) };
    s.command(fold);
    assert!(shown(s).iter().all(|(_, open)| *open));
    // Another Case starts as its own lines ask.
    sketched(s, GOLD, false);
    assert_eq!(shown(s), before);
    // What one Case of a Compare runs is no stretch.
    sketched(s, SILVER, true);
    let runs = |line: u32| view(s).code().iter().find(|l| l.number == line).is_some_and(|l| l.fade.is_none());
    assert!(runs(27) && runs(35) && !runs(40), "{:?}", shown(s));
}

#[test]
fn the_method_and_the_lines_that_run_have_their_colours_while_the_file_is_behind_the_sketch() {
    let d = tempfile::tempdir().unwrap();
    let mut f = pricing(d.path());
    let s = &mut f.s;
    sketched(s, GOLD, false);
    // No editor has the file's colours here: a worker finds them.
    let keyword = |text: &str, spans: &[(std::ops::Range<usize>, lenz_content::highlight::Capture)], word: &str| spans.iter().any(|(at, capture)| text.get(at.clone()) == Some(word) && *capture == lenz_content::highlight::Capture::Keyword);
    settle(s, |s| { let v = view(s); v.code().first().is_some_and(|l| keyword(&l.text, v.spans(l.number), "async")) });
    settle(s, |s| keyword("const customer", view(s).retold(0, 0), "const"));
    let colours = view(s).spans(9).to_vec();
    // They stay while the file shows in an editor, and come back for changed code.
    sketch(s, SketchCommand::Select { run: 0, line: 0 });
    s.dispatch(Command::OpenResultCode);
    wait_quiet(s);
    assert!(s.state().tabs().iter().any(|t| t.source.ends_with("pricing.ts") && s.state().active().is_some_and(|a| a.id == t.id)), "the code is in front");
    settle(s, |s| view(s).spans(9) == colours);
}

use crate::agent::canvas::chart::code::{board, Board, Layer, Part};
use crate::agent::canvas::chart::{Columns, Face, Measure, Plate, Sheet, Tone};
use crate::agent::sketch::page::Page;

fn cells(s: &Session, w: usize, h: usize) -> Board { board(view(s), [w as f32, h as f32], &Sheet::cells(), &Columns) }

/// A part of a page as its rows read, without its numbers, marks and lines.
fn words(layer: &Layer) -> Vec<String> {
    let mut rows: std::collections::BTreeMap<i32, Vec<(i32, String)>> = Default::default();
    for p in layer.pieces.iter().filter(|p| p.tone != Tone::Number) { rows.entry(p.area.y as i32).or_default().push((p.area.x as i32, p.text.trim().to_owned())); }
    rows.into_values().map(|mut row| { row.sort(); row.into_iter().map(|(_, t)| t).collect::<Vec<_>>().join(" ") }).collect()
}

/// No two pieces stand on each other and none leaves its part at the right.
fn tidy(board: &Board, w: usize) {
    for layer in [&board.still, &board.cases.layer, &board.code.layer, &board.runs.layer] {
        for (i, p) in layer.pieces.iter().enumerate() {
            assert!(p.area.x >= 0. && p.area.x + p.area.w <= w as f32 + 0.01, "{p:?} leaves a page {w} wide");
            for q in layer.pieces.iter().skip(i + 1).filter(|q| q.area.y == p.area.y) { assert!(p.area.x + p.area.w <= q.area.x || q.area.x + q.area.w <= p.area.x, "{p:?} over {q:?}"); }
        }
    }
}

#[test]
fn a_long_sketch_cuts_no_line_and_keeps_the_values_the_user_is_not_on_at_two_rows() {
    let d = tempfile::tempdir().unwrap();
    let mut f = pricing(d.path());
    let s = &mut f.s;
    sketched(s, GOLD, false);
    for width in [60, 120, 200] {
        for line in 0..25 {
            sketch(s, SketchCommand::Select { run: 0, line });
            let page = cells(s, width, 40);
            tidy(&page, width);
            let l = &view(s).runs[0].sketch.as_ref().unwrap().lines[line];
            let [top, end] = page.runs.at.unwrap();
            let on: String = page.runs.layer.pieces.iter().filter(|p| p.area.y >= top && p.area.y < end && p.tone != Tone::Number).map(|p| p.text.replace(' ', "")).collect();
            let has = |text: &str| on.contains(&text.replace(' ', ""));
            let cut: Vec<_> = page.runs.layer.pieces.iter().filter(|p| p.face == Face::Code && p.text.ends_with('…')).map(|p| &p.text).collect();
            assert!(cut.is_empty(), "{width}: {cut:?}");
            assert!(has(&l.text) && l.value.as_ref().is_none_or(|v| has(&v.text)), "{width}: {:?} is not whole in {on}", l.text);
            let number = page.runs.layer.pieces.iter().find(|p| p.area.y >= top && p.tone == Tone::Number).map(|p| p.text.clone());
            assert_eq!(number, Some(l.origins[0].anchor.start.to_string()));
            // Where a line comes from is there for each of them, and what is cut says so.
            let numbers = page.runs.layer.pieces.iter().filter(|p| p.tone == Tone::Number && p.face == Face::Code).count();
            assert!(numbers >= 25, "{numbers}");
            assert!(page.runs.layer.marks.len() == 25 && page.runs.layer.rails.iter().all(|r| r.thick));
        }
    }
    // The code is whole at any width, in its colours, but for the stretches that are closed.
    let page = cells(s, 120, 40);
    let all = words(&page.code.layer).concat().replace(' ', "");
    let hidden: Vec<_> = view(s).stretches().into_iter().filter(|k| !k.open).collect();
    for l in view(s).code().iter().filter(|l| !hidden.iter().any(|k| k.lines.start <= l.number && l.number <= k.lines.end)) { assert!(all.contains(&l.text.replace(' ', "")), "line {} is not whole", l.number); }
    assert!(!hidden.is_empty() && hidden.iter().all(|k| all.contains(&k.text().replace(' ', ""))), "{hidden:?}");
}

#[test]
fn an_operator_of_the_code_stays_in_one_row() {
    let code = "if (!line.cancelled && line.product !== undefined || (order) => order.total >= least) total += 1;";
    let sign = |c: char| "&|=<>!+".contains(c);
    for room in 8..60 {
        let rows = Columns.wrap(Face::Code, code, room as f32);
        assert_eq!(rows.iter().map(|r| &code[r.clone()]).collect::<String>(), code);
        for r in &rows { assert!(code[r.clone()].trim_end().len() <= room, "{room}: {:?}", &code[r.clone()]); }
        for r in rows.iter().skip(1) { assert!(!(code[..r.start].ends_with(sign) && code[r.start..].starts_with(sign)), "{room}: {:?}", &code[r.clone()]); }
    }
    // A long run of signs is no operator, and breaks where the row ends.
    assert_eq!(Columns.wrap(Face::Code, &"=".repeat(25), 10.).len(), 3);
}

#[test]
fn the_names_of_two_long_cases_differ_in_what_shows() {
    let d = tempfile::tempdir().unwrap();
    let mut f = pricing(d.path());
    let s = &mut f.s;
    proposals(s, false);
    for width in [30, 44, 60, 120, 200] {
        let page = cells(s, width, 40);
        let text = words(&page.cases.layer).join(" ") + &words(&page.still).join(" ");
        assert!(text.contains("gold\"") && text.contains("silver\"") && text.contains("Other…") && text.contains("Compare"), "{width}: {text}");
    }
    // On a page with little room the Cases scroll and the controls stay.
    let page = cells(s, 60, 8);
    assert!(page.cases.high > page.cases.area.h && words(&page.still).join(" ").contains("Other…"), "{:?}", page.cases.area);
}

#[test]
fn a_press_on_a_part_of_the_page_does_what_stands_there() {
    let d = tempfile::tempdir().unwrap();
    let mut f = pricing(d.path());
    let s = &mut f.s;
    sketched(s, GOLD, false);
    let mut page = Page::default();
    let size = [140., 40., 1., 1.];
    let lay = |s: &Session, page: &mut Page| page.board(view(s), size, || cells(s, 140, 40));
    let first = lay(s, &mut page);
    assert!(Rc::ptr_eq(&first, &lay(s, &mut page)), "the page is kept while nothing changes");
    let at = |b: &Board, page: &Page, part: Part, y: f32| { let (_, p) = b.panes().into_iter().find(|(p, _)| *p == part).unwrap(); b.hit(p.area.x + p.area.w / 2., p.area.y + y, page.scrolls()).map(|(_, c)| c.clone()) };
    assert_eq!(at(&first, &page, Part::Runs, 0.), Some(SketchCommand::Select { run: 0, line: 0 }));
    // Line 10 of the file is the first line that runs; the signature above it is nobody's.
    assert_eq!((at(&first, &page, Part::Code, 0.), at(&first, &page, Part::Code, 1.)), (None, Some(SketchCommand::Select { run: 0, line: 0 })));
    // The code follows the line the user goes to.
    sketch(s, SketchCommand::Select { run: 0, line: 24 });
    let last = lay(s, &mut page);
    let (code, lit) = (&last.code, last.code.at.unwrap());
    let shown = page.scrolls()[1];
    assert!(!Rc::ptr_eq(&first, &last) && shown > 0. && lit[0] >= shown && lit[1] <= shown + code.area.h, "{lit:?} in {shown} {}", code.area.h);
    // The wheel moves one part, to its ends.
    assert!(page.scroll(Part::Code, -1000.) && page.scrolls()[1] == 0. && !page.scroll(Part::Code, -1.) && page.scrolls()[2] > 0.);
    lay(s, &mut page);
    assert_eq!(page.scrolls()[1], 0., "it stays where the user scrolled it");
    // The row of a closed stretch opens it.
    let closed = view(s).stretches().into_iter().find(|k| !k.open).unwrap();
    let (fold, _) = last.code.layer.hits.iter().find(|(_, c)| *c == SketchCommand::Fold(Some(closed.lines.start))).unwrap();
    page.scroll(Part::Code, fold.y);
    let command = at(&last, &page, Part::Code, fold.y - page.scrolls()[1]).unwrap();
    s.dispatch(Command::Sketch(command));
    assert!(view(s).stretches().into_iter().find(|k| k.lines == closed.lines).unwrap().open);
}

#[test]
fn the_picker_lists_the_whole_name_of_a_long_case_in_rows() {
    let d = tempfile::tempdir().unwrap();
    let mut f = pricing(d.path());
    proposals(&mut f.s, false);
    sketch(&mut f.s, SketchCommand::Pick(Pick::Other));
    let picker = f.s.state().case_picker().expect("Other… opens the picker");
    for cols in [1, 12, 40, 300] {
        let lines = picker.lines(cols);
        assert!(lines.iter().all(|(_, text)| lenz_content::wrap::width(text) <= cols.max(3)), "{cols}: {lines:#?}");
        let close = |text: &str| text.split_whitespace().collect::<String>();
        let whole: Vec<String> = (0..picker.proposals.len()).map(|i| close(&lines.iter().filter(|l| l.0 == i).map(|l| l.1.as_str()).collect::<String>())).collect();
        assert_eq!(whole, picker.rows().iter().map(|r| close(r)).collect::<Vec<_>>(), "{cols}");
        assert!(lines.is_sorted_by_key(|l| l.0) && (cols < 300 || lines.len() == picker.proposals.len()));
    }
}

#[test]
#[ignore = "prints the page, for a look at it"]
fn print_the_page() {
    let d = tempfile::tempdir().unwrap();
    let mut f = pricing(d.path());
    let s = &mut f.s;
    sketched(s, GOLD, false);
    let compare = std::env::var("COMPARE").is_ok();
    if compare { sketched(s, SILVER, true); }
    sketch(s, SketchCommand::Select { run: 0, line: 10 });
    let [w, h] = [("W", 170), ("H", 60)].map(|(name, usual)| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(usual));
    let mut page = Page::default();
    let board = page.board(view(s), [w as f32, h as f32, 1., 1.], || cells(s, w, h));
    let mut rows = vec![vec![' '; w]; h];
    let mut put = |layer: &Layer, (top, down, end): (f32, f32, f32)| {
        let mut set = |x: f32, y: f32, text: &str| { let y = y + down; if y >= top && y < end { for (i, c) in text.chars().enumerate() { if let Some(cell) = rows.get_mut(y as usize).and_then(|r| r.get_mut(x as usize + i)) { *cell = c; } } } };
        for r in &layer.rails { let mut y = r.top.floor(); while y <= r.end.floor() { set(r.x.floor(), y, if r.thick { "┃" } else { "│" }); y += 1.; } }
        for m in &layer.marks { set(m.area.x.floor(), m.area.y.floor(), if m.area.w > 1. { "○━○" } else if m.filled { "●" } else { "○" }); }
        for (a, open) in &layer.folds { set(a.x, a.y, if *open { "▾" } else { "▸" }); }
        for (a, _) in &layer.dots { set(a.x, a.y, if a.w > 1. { "━━" } else { "•" }); }
        for p in &layer.pieces { set(p.area.x, p.area.y, &p.text); }
        for (a, plate) in &layer.plates { if matches!(plate, Plate::Case(_) | Plate::Other) { set(a.x, a.y, "["); set(a.x + a.w - 1., a.y + a.h - 1., "]"); } }
    };
    put(&board.still, (0., 0., h as f32));
    for ((_, pane), scroll) in board.panes().into_iter().zip(page.scrolls()) { put(&pane.layer, (pane.area.y, pane.area.y - scroll, pane.area.y + pane.area.h)); }
    for row in rows { println!("{}", row.into_iter().collect::<String>().trim_end()); }
}
