//! The Walkthrough in the terminal, by real keys, presses and the wheel: whole screens of 140, 80 and 30 columns, its steps over two
//! files with the keys in the file and in the terminal, the note at the foot, a press in the code, every step at each size. A
//! stand-in for Claude Code draws it over the real port; no file changes.
use super::*;
use super::companion::{asked_about, shows as shows_canvas, with_claude};
use code_core::session::{ClaudeStatus, StandInClaude, VimMode};
use serde_json::{json, Value};

const CHECKOUT: &str = "\
def checkout(cart):
    if not cart.items:
        return None
    total = price(cart.items)
    paid = charge(cart.card, total)
    save(cart, paid)
    return paid

def save(cart, paid):
    cart.paid = paid
    ORDERS.append(cart)
";
const PRICING: &str = "RATE = 2\n\ndef price(items):\n    return len(items) * RATE\n";
const NOTE: &str = "The card is charged with the whole total, after the price is known and before the order is kept.";

/// Steps as `(title, text, file, line)`, each leading to the next.
fn steps(of: &[(String, &str, &str, u32)]) -> Value {
    let nodes: Vec<Value> = of.iter().enumerate().map(|(n, (title, text, file, line))| json!({ "id": format!("s{n}"), "title": title, "text": text, "at": { "file": file, "lines": [line, line] } })).collect();
    let edges: Vec<Value> = (1..of.len()).map(|n| json!({ "from": format!("s{}", n - 1), "to": format!("s{n}") })).collect();
    json!({ "id": "steps", "canvas": { "shape": "steps", "title": "How checkout works", "nodes": nodes, "edges": edges } })
}

/// Five steps, of which the third is in the other file, and an end.
fn checkout(text: &str) -> Value {
    let mut drawn = steps(&[("An empty cart leaves here", 2), ("The cart is priced", 4), ("Each item costs the rate", 0), ("The card is charged", 5), ("The order is saved", 10)]
        .map(|(title, line)| (title.to_owned(), text, if line == 0 { "pricing.py" } else { "checkout.py" }, if line == 0 { 4 } else { line })));
    let canvas = &mut drawn["canvas"];
    canvas["nodes"].as_array_mut().unwrap().push(json!({ "id": "none", "kind": "note", "title": "Nothing is bought", "at": { "file": "checkout.py", "lines": [3, 3] } }));
    canvas["edges"].as_array_mut().unwrap().push(json!({ "from": "s0", "to": "none" }));
    drawn
}

/// Sixty functions of four lines, each with a line of 120 letters.
fn long() -> String { (0..60).map(|n| format!("def step_{n:02}(cart):\n    cart.note = \"{}\"\n    return cart\n\n", "word ".repeat(21))).collect() }

struct Shop { a: App, root: std::path::PathBuf, claude: StandInClaude, _dir: tempfile::TempDir }

impl Shop {
    /// `shop` with the canvas Claude drew and `checkout.py` in front.
    fn drawn(canvas: Value) -> Shop {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, root, mut claude) = with_claude(dir.path(), &[("checkout.py", CHECKOUT), ("pricing.py", PRICING), ("long.py", &long())], "checkout.py");
        a.enable_draft_input_for_test();
        shows_canvas(&mut a, &mut claude, &canvas);
        Shop { a, root, claude, _dir: dir }
    }

    /// The same with the canvas in the files, its first step in `file`.
    fn new(canvas: Value, file: &str) -> Shop {
        let mut shop = Shop::drawn(canvas);
        shop.a.run(CommandId::ShowInFiles);
        settle(&mut shop.a, |a| shows(a, file));
        // The folds are there before anything is looked at.
        settle(&mut shop.a, |a| { let s = a.session.state(); s.active().and_then(|t| s.view(t.id())).is_some_and(|v| v.folds().is_some()) });
        shop
    }

    fn unchanged(&self) {
        for (name, text) in [("checkout.py", CHECKOUT), ("pricing.py", PRICING)] { assert_eq!(std::fs::read_to_string(self.root.join(name)).unwrap(), text); }
    }
}

fn shows(a: &App, file: &str) -> bool { a.session.state().current_source().is_some_and(|s| s.source().ends_with(file)) }

/// The rows of the screen, without what is blank at their ends.
fn rows(a: &mut App, width: u16, height: u16) -> Vec<String> {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| a.draw(f)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..height).map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect::<String>().trim_end().to_owned()).collect()
}

/// What is under the tabs and the breadcrumbs and over the status line, without the scrollbar's column.
fn pane(a: &mut App, width: u16, height: u16) -> String {
    let all = rows(a, width, height);
    let cut = |row: &String| { let end = row.char_indices().nth(usize::from(width) - 1).map_or(row.len(), |(at, _)| at); row[..end].trim_end().to_owned() };
    format!("\n{}", all[3..all.len() - 1].iter().map(cut).collect::<Vec<_>>().join("\n").trim_end())
}

/// Where `text` stands on the screen: its first cell.
fn find(a: &mut App, (width, height): (u16, u16), text: &str) -> Option<(u16, u16)> {
    rows(a, width, height).iter().map(|row| format!("{row} ")).enumerate().find_map(|(y, row)| Some((unicode_width::UnicodeWidthStr::width(row.get(..row.find(text)?)?) as u16, y as u16)))
}

fn press(a: &mut App, size: (u16, u16), text: &str) {
    let (x, y) = find(a, size, text).unwrap_or_else(|| panic!("no {text:?} in\n{}", rows(a, size.0, size.1).join("\n")));
    click(a, x, y);
}

fn wheel(a: &mut App, down: bool, (x, y): (u16, u16)) {
    a.handle(Event::Mouse(MouseEvent { kind: if down { MouseEventKind::ScrollDown } else { MouseEventKind::ScrollUp }, column: x, row: y, modifiers: KeyModifiers::NONE }));
}

fn next(a: &mut App) { key(a, KeyCode::Char('N'), KeyModifiers::ALT | KeyModifiers::SHIFT); }
fn back(a: &mut App) { key(a, KeyCode::Char('P'), KeyModifiers::ALT | KeyModifiers::SHIFT); }

fn counted(a: &App) -> String { a.session.state().walk_head(a.session.state().focused_pane()).map_or_else(String::new, |h| h.counted) }

fn caret_line(a: &App) -> usize { let s = a.session.state(); s.view(s.active().unwrap().id()).unwrap().snapshot().line_of(s.selection().unwrap().head) + 1 }
fn head(a: &App) -> usize { a.session.state().selection().unwrap().head }

/// The numbers are those of the version before the Walkthrough, after a Python file's breakpoint column.
#[test]
fn nothing_moves_without_a_walkthrough() {
    let mut shop = Shop::drawn(checkout(NOTE));
    let a = &mut shop.a;
    for ((w, h), is) in [((140, 40), [40, 3, 99, 36]), ((80, 24), [28, 3, 51, 20]), ((30, 24), [8, 3, 21, 20]), ((12, 6), [7, 3, 5, 2])] {
        rows(a, w, h);
        let (g, text) = (&a.layout.panes[0], a.layout.panes[0].text);
        assert_eq!(([text.x, text.y, text.width, text.height], g.strip.width), (is, u16::from(w > 21)), "{w}x{h}");
    }
}

/// The notes stand beside the code, the open one at its line.
#[test]
fn walk_140_columns() {
    let mut shop = Shop::new(checkout(NOTE), "checkout.py");
    let a = &mut shop.a;
    next(a);
    // With the explorer there is no room for them.
    assert!(pane(a, 140, 24).contains("long.py") && a.layout.panes[0].text.width == 94);
    a.run(CommandId::ToggleExplorer);
    assert_eq!(pane(a, 140, 24), "
 How checkout works  Step 2 of 5                                                                  Previous   Next   Show as Canvas   Close
      1     ▾def checkout(cart):
      2  1  ▾    if not cart.items:                                                                      1 An empty cart leaves here
      3  ┃╰▸         return None
      4  2       total = price(cart.items)   3 in pricing.py                                             2 The cart is priced
      5  4       paid = charge(cart.card, total)                                                         The card is charged with the
      6  ┆       save(cart, paid)                                                                        whole total, after the price is
      7  ┆       return paid                                                                             known and before the order is
      8  ┆                                                                                               kept.
      9  ┆  ▾def save(cart, paid):                                                                        Ask Claude About This
     10  5  ▾    cart.paid = paid                                                                        4 The card is charged
     11          ORDERS.append(cart)                                                                     5 The order is saved
     12");
    shop.unchanged();
}

/// The open note is at the foot.
#[test]
fn walk_80_columns() {
    let mut shop = Shop::new(checkout(NOTE), "checkout.py");
    let a = &mut shop.a;
    next(a);
    assert_eq!(pane(a, 80, 24), "
   long.py         │ How checkout works  Step 2 of 5   Previous   Next   Close
   pricing.py    1 │      1     ▾def checkout(cart):
                   │      2  1  ▾    if not cart.items:
                   │      3  ┃╰▸         return None
                   │      4  2       total = price(cart.items) 3 in pricing.py
                   │      5  4       paid = charge(cart.card, total)
                   │      6  ┆       save(cart, paid)
                   │      7  ┆       return paid
                   │      8  ┆
                   │      9  ┆  ▾def save(cart, paid):
                   │     10  5  ▾    cart.paid = paid
                   │     11          ORDERS.append(cart)
                   │     12
                   │
                   │
                   │
                   │ 2 The cart is priced
                   │ The card is charged with the whole total, after the price
                   │ is known and before the order is kept.
                   │  Ask Claude About This");
    shop.unchanged();
}

#[test]
fn walk_30_columns() {
    let mut shop = Shop::new(checkout(NOTE), "checkout.py");
    let a = &mut shop.a;
    next(a);
    assert_eq!(pane(a, 30, 24), "
 How checkout wo…  ‹   ›   ×
      1     ▾def checkout(car
      2  1  ▾    if not cart.
      3  ┃╰▸         return N
      4  2       total = pric
      5  4       paid = charg
      6  ┆       save(cart, p
      7  ┆       return paid
      8  ┆
      9  ┆  ▾def save(cart, p
     10  5  ▾    cart.paid =
     11          ORDERS.appen
     12

 2 The cart is priced
 The card is charged with the
 whole total, after the price
 is known and before the
 order is kept.
  Ask Claude About This");
    shop.unchanged();
}

/// A way the project confirms is a whole line; the explorer says how many steps a file has.
#[test]
fn a_confirmed_way_is_a_whole_line() {
    let mut drawn = steps(&[("Both are called here".into(), "", "checkout.py", 5), ("The order is kept".into(), "", "checkout.py", 9)]);
    for (n, name) in ["checkout", "save"].into_iter().enumerate() { drawn["canvas"]["nodes"][n]["at"]["name"] = name.into(); }
    drawn["canvas"]["nodes"][0]["at"]["lines"] = json!([6, 6]);
    let mut shop = Shop::new(drawn, "checkout.py");
    let a = &mut shop.a;
    let screen = pane(a, 120, 30);
    assert!(screen.contains("     7  │       return paid") && screen.contains("     8  │\n"), "{screen}");
    next(a);
    let screen = pane(a, 120, 30);
    assert!(screen.contains("     7  ┃       return paid") && screen.contains("     8  ┃\n"), "{screen}");
    let all = rows(a, 120, 30);
    assert!(all.iter().any(|row| row.starts_with("   checkout.py       2 steps ")) && all.iter().any(|row| row.starts_with("   pricing.py                │")), "{}", all.join("\n"));
    shop.unchanged();
}

#[test]
fn next_and_previous_by_key_and_by_mouse() {
    let size = (110, 34);
    let mut shop = Shop::new(checkout("What happens here."), "checkout.py");
    let a = &mut shop.a;
    let at = |a: &App| (counted(a), caret_line(a), a.session.state().terminal().focused());
    let is = |step: usize, line: usize, typing: bool| (format!("Step {step} of 5"), line, typing);
    rows(a, size.0, size.1);
    assert_eq!(at(a), is(1, 2, false));
    next(a);
    assert_eq!(at(a), is(2, 4, false));
    press(a, size, " Next ");
    settle(a, |a| shows(a, "pricing.py"));
    assert_eq!(at(a), is(3, 4, false));
    back(a);
    settle(a, |a| shows(a, "checkout.py"));
    assert_eq!(at(a), is(2, 4, false));
    // The button after the line leads there too, and a number to its step.
    press(a, size, " 3 in pricing.py ");
    settle(a, |a| shows(a, "pricing.py"));
    press(a, size, " Previous ");
    settle(a, |a| shows(a, "checkout.py"));
    let (x, y) = find(a, size, "    10  5  ").unwrap();
    click(a, x + 8, y);
    assert_eq!(at(a), is(5, 10, false));
    press(a, size, " Next ");
    assert_eq!(at(a), is(5, 10, false));

    // With the keys in the terminal they stay there, whether a key or the pointer goes on.
    a.run(CommandId::ShowTerminal);
    settle(a, |a| a.session.state().terminal().active().is_some_and(|t| t.running()));
    rows(a, size.0, size.1);
    assert!(a.session.state().terminal().focused());
    back(a);
    assert_eq!(at(a), is(4, 5, true));
    press(a, size, " Previous ");
    settle(a, |a| shows(a, "pricing.py"));
    assert_eq!(at(a), is(3, 4, true));
    next(a);
    settle(a, |a| shows(a, "checkout.py"));
    assert_eq!(at(a), is(4, 5, true));

    press(a, size, " Show as Canvas ");
    assert!(a.session.state().canvas_active() && counted(a).is_empty());
    a.run(CommandId::ShowInFiles);
    settle(a, |a| shows(a, "checkout.py"));
    press(a, size, " Close ");
    let screen = rows(a, size.0, size.1).join("\n");
    assert!(counted(a).is_empty(), "{screen}");
    assert!(!screen.contains(" of 5") && !screen.contains("steps") && !screen.contains("┇") && !screen.contains("The card is charged"), "{screen}");
    shop.unchanged();
}

/// The notes beside the code go to their steps and take no press for the text. Ask puts the step into Claude's prompt.
#[test]
fn a_click_on_a_note_opens_it() {
    let size = (140, 30);
    let mut shop = Shop::new(checkout("What happens here."), "checkout.py");
    let a = &mut shop.a;
    a.run(CommandId::ToggleExplorer);
    press(a, size, "The order is saved");
    assert_eq!((counted(a), caret_line(a)), ("Step 5 of 5".to_owned(), 10));
    press(a, size, "The cart is priced");
    rows(a, size.0, size.1);
    let (before, text) = (head(a), a.layout.panes[0].text);
    for y in text.y..text.bottom() { if find(a, size, "The").is_some_and(|(_, at)| at != y) && y > text.y + 12 { click(a, text.right() + 10, y); } }
    a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Drag(MouseButton::Left), column: text.x + 3, row: text.y + 6, modifiers: KeyModifiers::NONE }));
    assert_eq!((head(a), a.session.state().selection().unwrap().range().is_empty()), (before, true));
    // The wheel there moves the code of that pane.
    a.run(CommandId::SplitRight);
    press(a, size, "Ask Claude About This");
    shop.unchanged();
    assert_eq!(asked_about(&mut shop.claude), Some(("checkout.py".into(), Some(3), Some(3))));
}

#[test]
fn the_note_at_the_foot_scrolls_to_its_end() {
    let note = format!("{}the end", "word ".repeat(398));
    let mut shop = Shop::new(checkout(&note), "checkout.py");
    let a = &mut shop.a;
    let ask = " Ask Claude About This";
    for (w, h) in [(80, 24), (34, 24), (80, 13), (80, 9), (140, 20)] {
        if w == 140 { a.run(CommandId::ToggleExplorer); }
        let about = format!("{w}x{h}");
        let screen = rows(a, w, h).join("\n");
        assert!(screen.contains("1 An empty cart leaves here") && !screen.contains("the end") && !screen.contains(ask), "{about}:\n{screen}");
        let (over, top) = (find(a, (w, h), "1 An empty").unwrap(), a.session.state().active().unwrap().top_line());
        let mut seen = false;
        for _ in 0..200 { wheel(a, true, over); seen |= rows(a, w, h).join("\n").contains("the end"); }
        assert!(seen && rows(a, w, h).join("\n").contains(ask), "{about}:\n{}", rows(a, w, h).join("\n"));
        assert_eq!(a.session.state().active().unwrap().top_line(), top, "{about}: the code stays");
        for _ in 0..200 { wheel(a, false, over); }
        assert!(rows(a, w, h).join("\n").contains("1 An empty cart leaves here"), "{about}");
        // By the keys, as everything here.
        a.run(CommandId::FocusBreadcrumbs);
        for _ in 0..200 { key(a, KeyCode::PageDown, KeyModifiers::NONE); rows(a, w, h); }
        assert!(rows(a, w, h).join("\n").contains(ask), "{about}");
        key(a, KeyCode::PageUp, KeyModifiers::NONE);
        key(a, KeyCode::Esc, KeyModifiers::NONE);
        // The next step's note starts at its top.
        next(a);
        let screen = rows(a, w, h).join("\n");
        assert!(screen.contains("2 The cart is priced"), "{about}:\n{screen}");
        back(a);
    }
    // In a higher window nothing is left to scroll past the end.
    let over = find(a, (140, 20), "1 An empty").unwrap();
    wheel(a, true, over);
    rows(a, 140, 120);
    assert!(rows(a, 140, 120).join("\n").contains("1 An empty cart leaves here"));
    shop.unchanged();
}

#[test]
fn the_claude_item_opens_what_arrived() {
    let mut shop = Shop::drawn(checkout("What happens here."));
    let (a, size) = (&mut shop.a, (80, 24));
    assert!(a.session.state().walk_head(0).is_none(), "nothing opens over the user's work");
    press(a, size, "Claude: new Walkthrough");
    settle(a, |a| a.session.state().walk_head(0).is_some());
    let screen = rows(a, 80, 24).join("\n");
    assert!(screen.contains("What happens here.") && !screen.contains("new Walkthrough"), "{screen}");
    assert_eq!(a.session.claude_status(), Some(ClaudeStatus::Ready("Claude")));
}

#[test]
fn vim_has_escape_before_the_note_at_the_foot() {
    let mut shop = Shop::new(checkout("What happens here."), "checkout.py");
    shop.a.dispatch(Command::SetVimEnabled(true));
    let mut after = |keys: &[KeyCode]| {
        for code in keys { key(&mut shop.a, *code, KeyModifiers::NONE); }
        (shop.a.session.state().vim_mode(), rows(&mut shop.a, 80, 24).join("\n").contains("What happens here."))
    };
    assert_eq!(after(&[KeyCode::Char('i')]), (VimMode::Insert, true));
    assert_eq!(after(&[KeyCode::Esc]), (VimMode::Normal, true), "it leaves the insert mode");
    assert_eq!(after(&[KeyCode::Char('v')]), (VimMode::Visual, true));
    assert_eq!(after(&[KeyCode::Esc]), (VimMode::Normal, true));
    assert_eq!(after(&[KeyCode::Char('d'), KeyCode::Esc]), (VimMode::Normal, true), "it drops a half-typed command");
    assert_eq!(after(&[KeyCode::Esc]), (VimMode::Normal, false), "with nothing left to do for Vim it closes the note");
    shop.unchanged();
}

#[test]
fn escape_closes_the_note_at_the_foot() {
    let size = (80, 24);
    let mut shop = Shop::new(checkout("What happens here."), "checkout.py");
    let a = &mut shop.a;
    let open = |a: &mut App| rows(a, size.0, size.1).join("\n").contains("What happens here.");
    assert!(open(a));
    // A press on it is its own, and the pointer is not over text.
    let (before, at) = (head(a), find(a, size, "What happens here.").unwrap());
    click(a, at.0, at.1);
    a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: at.0, row: at.1, modifiers: KeyModifiers::NONE }));
    assert_eq!((head(a), a.pointer_text), (before, false));
    key(a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(!open(a) && a.layout.panes[0].text.height == 19);
    // The step's number opens it again.
    let (x, y) = find(a, size, "     2  1  ").unwrap();
    click(a, x + 8, y);
    assert!(open(a));
    // In the terminal Escape belongs to its program.
    a.run(CommandId::ShowTerminal);
    settle(a, |a| a.session.state().terminal().active().is_some_and(|t| t.running()));
    key(a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.session.state().walk_head(0).is_some() && rows(a, 80, 40).join("\n").contains("What happens here."));
    shop.unchanged();
}

#[test]
fn a_click_in_the_code_lands_on_its_letter() {
    let mut shop = Shop::new(checkout("What happens here."), "checkout.py");
    let a = &mut shop.a;
    let byte = |line: usize, col: usize| CHECKOUT.split_inclusive('\n').take(line).map(str::len).sum::<usize>() + col;
    for size in [(140, 30), (80, 24), (60, 24), (26, 24)] {
        rows(a, size.0, size.1);
        for (line, col) in [(0, 4), (3, 12), (9, 4), (10, 9)] {
            let text = a.layout.panes[0].text;
            if text.width <= col { continue; }
            click(a, text.x + col, text.y + line);
            assert_eq!(head(a), byte(usize::from(line), usize::from(col)), "{size:?}: line {line}, letter {col}");
            rows(a, size.0, size.1);
        }
    }
    // A fold's mark stays beside the code. Closed, its line has the steps of what it hides.
    rows(a, 80, 24);
    let text = a.layout.panes[0].text;
    click(a, text.x - 1, text.y);
    let screen = pane(a, 80, 24);
    assert!(screen.contains("     1 1·2…▸def checkout(cart): …"), "{screen}");
    click(a, text.x - 4, text.y);
    let screen = pane(a, 80, 24);
    assert!(screen.contains("     2  1  ▾    if not cart.items:"), "{screen}");
    assert_eq!(caret_line(a), 2);
    shop.unchanged();
}

/// Every step's number is on the screen beside its line, whatever the size, the split and the wrapping.
#[test]
fn every_step_is_on_the_screen() {
    let mut named: Vec<(String, &str, &str, u32)> = [2, 118, 6, 238, 10, 12, 70].into_iter().enumerate().map(|(n, line)| (format!("Step {} has a name that is too long for the column it stands in", n + 1), NOTE, "long.py", line)).collect();
    named.insert(3, ("In the other file".into(), NOTE, "pricing.py", 4));
    for (split, wrap) in [(false, false), (false, true), (true, true)] {
        let mut shop = Shop::drawn(steps(&named));
        let a = &mut shop.a;
        if split { a.run(CommandId::SplitRight); }
        if wrap { a.run(CommandId::SoftWrap); }
        for (w, h) in [(140, 40), (80, 24), (60, 12), (30, 24), (80, 9), (22, 9)] {
            rows(a, w, h);
            a.run(CommandId::ShowInFiles);
            a.run(CommandId::CanvasFirst);
            for (n, (_, _, file, line)) in named.iter().enumerate() {
                let pane = a.session.state().walk_head(1).map_or(0, |_| 1);
                settle(a, |a| { let s = a.session.state(); s.shown(pane).is_some_and(|t| t.loaded() && t.source().ends_with(file)) && s.loading().is_none() });
                for _ in 0..3 { rows(a, w, h); while let Ok(c) = a.session.completions().try_recv() { a.apply(c); } }
                let g = &a.layout.panes[usize::from(pane)];
                let y = g.rows.iter().find(|(_, l, i)| *l + 1 == *line as usize && *i == 0).map(|r| r.0);
                assert!(y.is_some_and(|y| (g.text.y..g.text.bottom()).contains(&y)), "{w}x{h}, split {split}, wrap {wrap}, step {}: {:?} in {:?}", n + 1, g.rows, g.text);
                let row = rows(a, w, h)[usize::from(y.unwrap())].clone();
                assert!(row.contains(&format!(" {} ", n + 1)) || row.contains(&format!(" {}", n + 1)), "{w}x{h}, split {split}, wrap {wrap}: {row}");
                a.run(CommandId::CanvasNext);
            }
            a.run(CommandId::CloseWalkthrough);
        }
        shop.unchanged();
    }
}

/// Awkward ones at awkward sizes: two steps on one line, one that goes up, forty in a file.
#[test]
fn tiny_screens_do_not_panic() {
    let lines = (0..40).map(|n| match n { 3 => 2, 7 => 10, n => 2 + 4 * n });
    let named: Vec<(String, &str, &str, u32)> = lines.enumerate().map(|(n, line)| (format!("Step {} does a thing", n + 1), NOTE, "long.py", line)).collect();
    let mut shop = Shop::new(steps(&named), "long.py");
    let a = &mut shop.a;
    for split in [false, true] {
        if split { a.run(CommandId::SplitRight); }
        for (w, h) in (1..=20).flat_map(|w| (1..=5).map(move |h| (w, h))).chain((21..60).map(|w| (w, 8))).chain((5..24).map(|h| (34, h))) {
            rows(a, w, h);
            for (x, y) in [(0, 0), (w / 2, h / 2), (w - 1, h - 1), (w / 3, h - 1)] { wheel(a, true, (x, y)); }
            next(a);
            rows(a, w, h);
            if a.modal.is_some() { key(a, KeyCode::Esc, KeyModifiers::NONE); }
        }
    }
    rows(a, 100, 40);
    key(a, KeyCode::Esc, KeyModifiers::NONE);
    a.run(CommandId::CloseWalkthrough);
    assert!(!rows(a, 100, 40).join("\n").contains("How checkout works"));
    shop.unchanged();
}

/// Without the window's outline a note and a button stand out by their ground alone, in every theme.
#[test]
fn the_open_note_has_a_ground_of_its_own_in_every_theme() {
    use lenz_content::theme::{builtin_entries, contrast};
    let mut shop = Shop::new(checkout("What happens here."), "checkout.py");
    let a = &mut shop.a;
    a.run(CommandId::ToggleExplorer);
    let mut near = Vec::new();
    for e in builtin_entries() {
        a.dispatch(Command::PreviewTheme(Some(e.id.to_string())));
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 20)).unwrap();
        terminal.draw(|f| a.draw(f)).unwrap();
        let rgb = |c: ratatui::style::Color| match c { ratatui::style::Color::Rgb(r, g, b) => u32::from_be_bytes([0, r, g, b]), other => panic!("{other:?}") };
        for text in ["What happens", " 3 in pricing.py"] {
            let Some((x, y)) = find(a, (140, 20), text) else { panic!("{}: no {text}", e.label) };
            let cell = &terminal.backend().buffer()[(x + 1, y)];
            let stands = contrast(rgb(cell.bg), e.palette.bg);
            near.push((format!("{stands:.3}"), e.label.clone(), text));
            assert!(contrast(rgb(cell.fg), rgb(cell.bg)) >= 4.5, "{}: {text}", e.label);
        }
    }
    near.sort();
    assert!(near[0].0.parse::<f32>().unwrap() >= 1.08, "{:?}", &near[..6]);
}

/// What a frame of a file costs, still and while the wheel turns, without a Walkthrough and with twelve of its steps on the
/// screen. Run with `LENZ_PERF_JSON=1 cargo test --release -p code-tui --features gui-test walk_frames_perf -- --ignored
/// --nocapture`.
#[test]
#[ignore = "release-mode performance probe; LENZ_PERF_JSON=1 prints its samples"]
fn tui_walk_frames_perf() {
    let mut shop = Shop::drawn(steps(&(0..12).map(|n| (format!("Step {n} of the way"), "What happens here, in a sentence of a usual length.", "long.py", 4 * n + 1)).collect::<Vec<_>>()));
    let path = shop.root.join("long.py");
    let a = &mut shop.a;
    a.dispatch(Command::OpenRetained(path));
    settle(a, |a| shows(a, "long.py"));
    let timed = |a: &mut App, turns: bool| {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 56)).unwrap();
        let mut ms: Vec<f64> = (0..400).map(|n| {
            let started = Instant::now();
            if turns { wheel(a, n / 30 % 2 == 0, (60, 20)); }
            terminal.draw(|f| a.draw(f)).unwrap();
            started.elapsed().as_secs_f64() * 1e3
        }).collect();
        ms.sort_by(f64::total_cmp);
        [ms[200], ms[380]]
    };
    let bare = [timed(a, false), timed(a, true)];
    a.run(CommandId::ShowInFiles);
    rows(a, 160, 56);
    assert_eq!(a.session.state().agent_marks(a.session.state().active().unwrap().id()).walk.stops.len(), 12);
    let walked = [timed(a, false), timed(a, true)];
    if std::env::var_os("LENZ_PERF_JSON").is_some() {
        println!("{}", json!({ "schema": 1, "probe": "tui_walk_frames", "screen": "160x56", "draws": 400, "steps": 12, "frame_ms": { "without": bare[0], "with": walked[0] }, "scroll_frame_ms": { "without": bare[1], "with": walked[1] } }));
    }
}

/// `checkout` whose second step has an example, and the fourth a value from a run.
fn valued() -> Value {
    let mut drawn = checkout("What happens here.");
    let nodes = drawn["canvas"]["nodes"].as_array_mut().unwrap();
    for (node, title, value) in [(1, "total", "18.00"), (3, "paid", "True")] { (nodes[node]["title"], nodes[node]["value"]) = (json!(title), json!(value)); }
    nodes[3]["from_run"] = json!(true);
    drawn
}

/// The buttons to other files follow a value, which says that it is cut for them.
#[test]
fn a_value_leaves_room_for_the_buttons_after_it() {
    let mut canvas = valued();
    canvas["canvas"]["nodes"][1]["value"] = json!("[4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0]");
    let mut shop = Shop::new(canvas, "checkout.py");
    for width in [140, 120] {
        let screen = rows(&mut shop.a, width, 24);
        let row = screen.iter().find(|r| r.contains("price(cart.items)")).unwrap();
        assert!(row.contains("e.g. total = [4.5, ") && row.contains("…   3 in pricing.py"), "{width}: {row}");
    }
}

/// A press on a value opens all of it, laid out and in the code's colours; Escape closes it.
#[test]
fn a_value_opens_in_full() {
    let mut canvas = valued();
    canvas["canvas"]["nodes"][1]["value"] = json!(r#"[{"sku": "tea", "price": 4.5}, {"sku": "cup", "price": 12}]"#);
    let mut shop = Shop::new(canvas, "checkout.py");
    let a = &mut shop.a;
    let size = (140, 24);
    let caret = head(a);
    press(a, size, "e.g. total");
    settle(a, |a| a.session.state().documentation().is_some());
    let screen = rows(a, size.0, size.1).join("\n");
    for row in ["Value", "For example", "total = [", "  {\"sku\": \"tea\", \"price\": 4.5},", "  {\"sku\": \"cup\", \"price\": 12}"] { assert!(screen.contains(row), "{row:?} in\n{screen}"); }
    assert_eq!(head(a), caret, "the caret stays");
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(size.0, size.1)).unwrap();
    terminal.draw(|f| a.draw(f)).unwrap();
    let string = crate::render::color(a.session.state().palette().syntax_color(lenz_content::highlight::Capture::String));
    let (x, y) = find(a, size, "  {\"sku\": \"tea\"").unwrap();
    for x in x + 10..x + 15 { assert_eq!(terminal.backend().buffer()[(x, y)].fg, string, "cell {x}"); }
    let (x, y) = find(a, size, "total = [").unwrap();
    assert_ne!(terminal.backend().buffer()[(x, y)].fg, crate::render::color(a.session.state().palette().dim), "a name is no label");
    // The dialog takes the press; Escape closes it.
    click(a, 1, 22);
    key(a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.session.state().documentation().is_none() && a.modal.is_none());
    // The command menu has it for the caret's line.
    assert_eq!(a.session.disabled(CommandId::ShowValue), Some("No value on this line"));
    press(a, size, "total = price");
    a.run(CommandId::ShowValue);
    settle(a, |a| a.session.state().documentation().is_some());
    key(a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.modal.is_none());
    // At every width a press on a value's cells opens it, and one beside them does not.
    for width in 24..120 {
        rows(a, width, 24);
        let (values, text) = (a.layout.panes[0].values.clone(), a.layout.panes[0].text);
        for (at, line) in values {
            assert!(at.x >= text.x && at.right() <= text.right() && at.width > 0, "{width}: {at:?} in {text:?}");
            if a.layout.panes[0].over_walk(ratatui::layout::Position::new(at.x, at.y)) { continue; }
            click(a, at.x, at.y);
            settle(a, |a| a.session.state().documentation().is_some());
            let snapshot = a.session.state().view(a.session.state().active().unwrap().id()).unwrap().snapshot().clone();
            assert_eq!(snapshot.line_of(a.session.state().documentation().unwrap().at.start), line, "{width}");
            key(a, KeyCode::Esc, KeyModifiers::NONE);
            assert!(a.modal.is_none());
        }
    }
    shop.unchanged();
}

#[test]
fn a_value_from_a_run_says_so() {
    let mut shop = Shop::new(valued(), "checkout.py");
    let a = &mut shop.a;
    let screen = rows(a, 140, 24).join("\n");
    assert!(screen.contains("total = price(cart.items)   e.g. total = 18.00") && screen.contains("total)   in a run: paid = True"), "{screen}");
    let tab = a.session.state().active().unwrap().id();
    let chip = a.session.state().agent_marks(tab).chips[1].clone();
    let (ink, quiet) = (crate::render::color(chip.fg), crate::render::color(chip.quiet));
    assert_ne!(ink, quiet);
    // Cut anywhere, the words before the value keep their own colour, so that they are not taken for it.
    let mut cut = false;
    for width in 24..90 {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 24)).unwrap();
        terminal.draw(|f| a.draw(f)).unwrap();
        let buffer = terminal.backend().buffer();
        let fill = crate::render::color(chip.fill);
        for y in 0..24 {
            let cells: Vec<_> = (0..width).map(|x| &buffer[(x, y)]).filter(|c| c.bg == fill).collect();
            let text: String = cells.iter().map(|c| c.symbol()).collect();
            if !text.trim_start().starts_with("in a") { continue; }
            cut |= !text.contains(chip.lead);
            for (at, cell) in cells.iter().enumerate().filter(|(_, c)| c.symbol() != " ") { assert_eq!(cell.fg == quiet, at <= chip.lead.len(), "{width}: cell {at} of {text:?}"); }
        }
    }
    assert!(cut, "one width cut it inside its lead");
    shop.unchanged();
}
