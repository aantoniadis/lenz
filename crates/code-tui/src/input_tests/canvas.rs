//! Canvases through the terminal's real keys, clicks and the wheel: their lanes cell by cell; the way through one with the
//! arrows, the header and presses; one that lands while the user types; two beside each other; a dialog over it; tiny terminals
//! and both theme kinds. A stand-in for Claude Code draws them over the real port; no file changes.
use super::*;
use super::companion::{opened, shows, with_claude};
use crate::render::canvas::CanvasGeometry;
use code_core::agent::canvas::chart::{Face, Plate};
use code_core::agent::canvas::CanvasId;
use code_core::session::canvas_demo::{checkout, split, total, way, CART, ORDERS};
use code_core::session::{CanvasCommand, CommandId, StandInClaude};
use ratatui::layout::{Position, Rect};

/// The one canvas on screen.
fn canvas(a: &App) -> CanvasGeometry {
    assert_eq!(a.layout.canvases.len(), 1, "one pane shows a canvas");
    a.layout.canvases[0].clone()
}

/// The rows of the canvas on screen, without the cells after their last letter.
fn shown(a: &mut App, w: u16, h: u16) -> Vec<String> {
    let screen = lines(&draw_screen(a, w, h), usize::from(w));
    let at = canvas(a).area;
    screen[usize::from(at.y)..usize::from(at.bottom())].iter().map(|row| row.chars().skip(usize::from(at.x)).take(usize::from(at.width)).collect::<String>().trim_end().to_owned()).collect()
}

/// The cell of a stop's mark.
fn mark(a: &App, row: usize) -> (u16, u16) {
    let c = canvas(a);
    (c.body.y..c.body.bottom()).flat_map(|y| (c.body.x..c.body.right()).map(move |x| (x, y))).find(|(x, y)| c.mark(row) == Some(Position::new(*x, *y))).unwrap_or_else(|| panic!("stop {row} is not on screen"))
}

fn button(a: &App, id: CommandId) -> Rect { a.layout.controls.iter().find(|(c, _)| *c == id).map(|(_, r)| *r).unwrap_or_else(|| panic!("no {id:?} button in {:?}", a.layout.controls)) }

fn push(a: &mut App, id: CommandId) {
    draw(a, 100, 40);
    let at = button(a, id);
    click(a, at.x + 1, at.y);
}

fn press(a: &mut App, code: KeyCode) { key(a, code, KeyModifiers::NONE); }

/// Where the user is, which stops are open and how many are hidden.
fn state(a: &App) -> (usize, Vec<usize>, usize) {
    let c = a.session.state().canvas().unwrap();
    (c.at(), (0..c.rows()).filter(|row| c.is_open(*row)).collect(), c.hidden())
}

fn mouse(a: &mut App, kind: MouseEventKind, x: u16, y: u16) {
    a.handle(Event::Mouse(MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE }));
}

fn lines(screen: &str, width: usize) -> Vec<String> { screen.chars().collect::<Vec<_>>().chunks(width).map(|r| r.iter().collect()).collect() }

/// `area` as drawn in a dark and a light theme: every text cell is at least 4.5:1 on its ground, a canvas's marks and the
/// turns of its lines 3:1 (the borders, the rules and the scrollbar's thumb are not text). With `LENZ_SHOT_DIR` set, each screen is also written there as
/// `name`-theme.html (cells, colours, weights), to look at.
fn shot_of(a: &mut App, width: u16, height: u16, name: &str, area: impl Fn(&App) -> ratatui::layout::Rect) {
    use lenz_content::theme::{contrast, ThemeCommand, ThemeSelection};
    use ratatui::style::{Color, Modifier};
    let rgb = |c: Color| if let Color::Rgb(r, g, b) = c { Some(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)) } else { None };
    for theme in ["github-light", "darcula"] {
        a.dispatch(Command::Theme(ThemeCommand::Select(ThemeSelection::from_id(theme).unwrap())));
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| a.draw(f)).unwrap();
        let (buffer, area) = (terminal.backend().buffer(), area(a));
        assert!(!area.is_empty(), "{name}: it is drawn");
        let mut text = 0;
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                let cell = &buffer[(x, y)];
                if cell.symbol().trim().is_empty() || ["─", "┃", "│"].contains(&cell.symbol()) { continue; }
                let (Some(fg), Some(bg)) = (rgb(cell.fg), rgb(cell.bg)) else { panic!("{name} in {theme}: {:?} at {x},{y} has no theme colour", cell.symbol()) };
                let least = if "◉○□●■━┊╏┈╍┼┤├┴┬╯╮╰╭╴↺".contains(cell.symbol()) { 3.0 } else { 4.5 };
                assert!(contrast(fg, bg) >= least, "{name} in {theme}: {:?} at {x},{y} is {:.2}:1 (#{fg:06x} on #{bg:06x})", cell.symbol(), contrast(fg, bg));
                text += 1;
            }
        }
        assert!(text > 20, "{name} in {theme}: its text was looked at");
        let Some(dir) = std::env::var_os("LENZ_SHOT_DIR") else { continue };
        let mut html = String::from("<meta charset=utf-8><pre style=\"font:16px/1.25 'JetBrains Mono',monospace;margin:0;display:inline-block\">");
        for (n, cell) in buffer.content.iter().enumerate() {
            let m = cell.modifier;
            let more = format!("{}{}{}", if m.contains(Modifier::BOLD) { ";font-weight:bold" } else { "" }, if m.contains(Modifier::ITALIC) { ";font-style:italic" } else { "" }, if m.contains(Modifier::UNDERLINED) { ";text-decoration:underline" } else { "" });
            let symbol = cell.symbol().replace('&', "&amp;").replace('<', "&lt;");
            html.push_str(&format!("<span style=\"color:#{:06x};background:#{:06x}{more}\">{symbol}</span>", rgb(cell.fg).unwrap_or(0xcccccc), rgb(cell.bg).unwrap_or(0x222222)));
            if (n + 1) % usize::from(width) == 0 { html.push('\n'); }
        }
        std::fs::write(Path::new(&dir).join(format!("{name}-{theme}.html")), html).unwrap();
    }
}

/// cart.rb in front, orders.rb beside it, both indexed: what Lenz confirms of a canvas depends on it.
fn cart(dir: &Path) -> (App, std::path::PathBuf, StandInClaude) {
    let mut all = with_claude(dir, &[("cart.rb", CART), ("orders.rb", ORDERS)], "cart.rb");
    settle(&mut all.0, |a| a.session.state().index_coverage().indexed == 2);
    all
}

/// A terminal with `canvas` in front, with the keys.
fn one(dir: &Path, canvas: serde_json::Value) -> (App, std::path::PathBuf) {
    let (mut a, root, mut claude) = cart(dir);
    shows(&mut a, &mut claude, &canvas);
    a.show_result();
    draw(&mut a, 100, 40);
    assert!(a.result_keys());
    (a, root)
}

/// A terminal with a canvas of `notes` steps.
fn steps(dir: &Path, notes: usize) -> (App, std::path::PathBuf) { one(dir, way("how-add", "How an item is added", notes)) }

/// Until the code of the canvas in front has its colours.
fn coloured(a: &mut App) { settle(a, |a| a.session.state().canvas().is_some_and(|c| c.snippets().iter().any(|s| s.spans.iter().any(|row| !row.is_empty())))); }

/// No file changed, on disk or open.
fn unchanged(a: &mut App, root: &Path) {
    a.dispatch(Command::Open(root.join("cart.rb")));
    opened(a, "cart.rb");
    assert_eq!([("cart.rb", CART), ("orders.rb", ORDERS)].map(|(name, text)| std::fs::read_to_string(root.join(name)).unwrap() == text), [true; 2]);
    let s = a.session.state().current_source().unwrap();
    assert_eq!(s.copy_range(0..s.len_bytes()).unwrap(), CART, "the open document is unedited");
}

/// What a total is made of: three values that meet at the asked one. Lenz can confirm one of the ways.
fn three() -> serde_json::Value {
    let stop = |id: &str, title: &str, value: &str, text: &str, file: &str, line: u32| serde_json::json!({"id": id, "kind": "data", "title": title, "value": value, "text": text, "at": {"file": file, "lines": [line, line]}});
    serde_json::json!({"id": "three", "canvas": {"shape": "steps", "title": "What the total is made of", "asked": "total", "nodes": [
        stop("param", "qty", "\"3\"", "Arrives with the request.", "orders.rb", 3),
        stop("qty", "qty", "\"3\"", "add receives it.", "cart.rb", 2),
        stop("item", "item", "nil", "Nothing is passed.", "orders.rb", 4),
        stop("cart", "Cart.new", "#<Cart>", "A new cart for each order.", "orders.rb", 4),
        stop("total", "@total", "6", "Twice the count.", "cart.rb", 4)], "edges": [
        {"from": "param", "to": "qty", "kind": "passed", "at": {"file": "orders.rb", "lines": [4, 4]}},
        {"from": "qty", "to": "total", "kind": "assigned"},
        {"from": "item", "to": "total", "kind": "merged"},
        {"from": "cart", "to": "total", "kind": "merged"}]}})
}

const THREE: &str = r##" What the total is made of
  Lines  Sheet     ‹  Stop 5 of 5  ›     Show in Files     Expand All
  Save As…

 ◉     1 qty  e.g. "3"
 ┃       starts here · orders.rb:3
 ┃
 ○     2 qty  e.g. "3"
 │       passed · cart.rb:2
 │
 │ ◉   3 item  e.g. nil
 │ ┊     starts here · orders.rb:4
 │ ┊
 │ ┊ ◉ 4 Cart.new  e.g. #<Cart>
 │ ┊ ┊   starts here · orders.rb:4
 │ ┊ ┊
 ●─┴─╯ 5 @total  e.g. 6   You asked here
         assigned, merged · cart.rb:4

         Twice the count.

            2   def add(item, qty)
            3     count = qty.to_i
            4     @total = count * 2
            5   end
            6 end

         So far                                what is known at this stop
         qty "3"
         item nil
         Cart.new #<Cart>
         @total 6

          Go to Code



 ● You are here    ○ Stop    ◉ Starts here    ○─╮ Paths part or meet
 ┃ Call found in the code    │ Runs on in the same function
 ┊ No call found    ┃┃ A colour for each path
 e.g.: from the agent, not seen in a run"##;

/// Lines that part and meet to both sides, a check that ends early, and a way back.
const TURNS: &str = r##" Turns
  Lines  Sheet     ‹  Stop 1 of 7  ›     Show in Files     Expand All
  Save As…

 ●─┬───╮ 1 Step a
 ┊ ┊   ┊   starts here
 ┊ ┊   ┊
 ○ ┊   ┊ 2 Step b
 ┊ ┊   ┊
 ┊ ○─╮ ┊ 3 Step d
 ┊ ┊ ┊ ┊
 ○─╯ ┊ ┊ 4 Step e
 ┊   ┊ ┊
 ┊   ┊ ○ 5 Step c
 ┊   ┊ ┊   ╴ empty: It stops
 ┊   ┊ ┊
 ┊   ╰─○ 6 Step f
 ┊     ┊
 ○─────╯ 7 Step g
           ↺ more: back to stop 2 (Step b)


















 ● You are here    ○ Stop    ◉ Starts here    ○─╮ Paths part or meet
 ╴ Ends early    ↺ Goes back    ┊ No call found
 ┃┃ A colour for each path"##;

#[test]
fn a_canvas_draws_its_lanes_as_a_commit_graph() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = one(dir.path(), three());
    let rows = shown(&mut a, 100, 44);
    assert_eq!(rows.join("\n").trim_end(), THREE, "\n{}", rows.join("\n"));
    unchanged(&mut a, &root);
}

#[test]
fn a_drawing_turns_its_lines_where_they_part_and_meet() {
    let dir = tempfile::tempdir().unwrap();
    let node = |id: &str| serde_json::json!({"id": id, "title": format!("Step {id}"), "text": "Some words."});
    let way = |from: &str, to: &str| serde_json::json!({"from": from, "to": to});
    let mut nodes: Vec<_> = ["a", "b", "c", "d", "e", "f", "g"].iter().map(|id| node(id)).collect();
    nodes.push(serde_json::json!({"id": "x", "kind": "note", "title": "It stops"}));
    let mut edges: Vec<_> = [("a", "b"), ("a", "c"), ("a", "d"), ("b", "e"), ("c", "f"), ("d", "e"), ("d", "f"), ("e", "g"), ("f", "g")].iter().map(|(from, to)| way(from, to)).collect();
    edges.push(serde_json::json!({"from": "c", "to": "x", "label": "empty"}));
    edges.push(serde_json::json!({"from": "g", "to": "b", "label": "more"}));
    let (mut a, root) = one(dir.path(), serde_json::json!({"id": "turns", "canvas": {"shape": "steps", "title": "Turns", "nodes": nodes, "edges": edges}}));
    press(&mut a, KeyCode::Char(' '));
    let rows = shown(&mut a, 100, 44);
    assert_eq!(rows.join("\n").trim_end(), TURNS, "\n{}", rows.join("\n"));
    unchanged(&mut a, &root);
}

/// A plan of three lines as a list, as it is now, with the first stop open.
const NOW: &str = r##" ━━ Order
 ● POST /checkout
 ┊
 ┊ ┈┈ to Orders#create
 ┊
 ┊
 ○ Orders#create
 ┊ orders.rb:2–5
 ┊
 ○ check the cart   Goes away
 ┊
 ○ add up the price   Goes away   e.g. 6
 ┊ cart.rb:2–5
 ┊
 ○ charge the card   Goes away
 ┊ also on Money
 ┊
 ○ send the receipt   Goes away
 ┊ also on Receipt
 ┊
 ○ save the order   Goes away
 ┊
 □ orders

 ━━ Money
 ○ charge the card
 ┊
 □ Stripe
   the total

 ━━ Receipt
 ○ send the receipt
 ┊
 □ Mail server


 ━━ Order    ━━ Money    ━━ Receipt    ● You are here    ○ Stop    □ Data
 ┊ No call found    e.g.: from the agent, not seen in a run"##;

/// Ways that leave a line and come back to it, which the list names, over code that Lenz can confirm one of them in.
const FORK: &str = r##" Fork
  Lines  Sheet     ‹  Stop 1 of 5  ›     Show in Files     Expand All
  Save As…

 ━━ Order
 ● Step a
 ┊ ┈┈ to Step c: when it is empty
 ┊
 ○ Step b
   ┈┈ to Step d

 ○ Step c
 ┊
 ○ Step d
   ↺  back to Step a: once more

   On no line here
 ○ Step e"##;

#[test]
fn a_map_is_a_list_with_a_block_for_each_line() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = one(dir.path(), checkout());
    let rows = shown(&mut a, 100, 45);
    let from = usize::from(canvas(&a).body.y - canvas(&a).area.y);
    assert_eq!(rows[from..].join("\n").trim_end(), NOW, "\n{}", rows.join("\n"));
    // The colour of its line is on a block's heading, its marks' lines and the key.
    let c = canvas(&a);
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 45)).unwrap();
    terminal.draw(|f| a.draw(f)).unwrap();
    let fg = |x: u16, y: u16| terminal.backend().buffer()[(x, y)].fg;
    let line = |text: &str| c.area.y + rows.iter().position(|r| r.contains(text)).unwrap() as u16;
    let x = c.body.x + 1;
    let hues = ["━━ Order", "━━ Money", "━━ Receipt"].map(|head| fg(x, line(head)));
    assert!(hues[0] != hues[1] && hues[1] != hues[2] && hues[0] != hues[2], "{hues:?}");
    assert_eq!([line("□ Stripe") - 1, line("□ Mail server") - 1].map(|y| fg(x, y)), [hues[1], hues[2]]);
    unchanged(&mut a, &root);

    let node = |id: &str| serde_json::json!({"id": id, "title": format!("Step {id}")});
    let way = |from: &str, to: &str, label: Option<&str>| serde_json::json!({"from": from, "to": to, "line": "order", "label": label});
    let fork = serde_json::json!({"id": "fork", "canvas": {"shape": "map", "title": "Fork", "lines": [{"id": "order", "label": "Order"}], "nodes": (["a", "b", "c", "d", "e"].map(node)),
        "edges": [way("a", "b", None), way("a", "c", Some("when it is empty")), way("b", "d", None), way("c", "d", None), way("d", "a", Some("once more"))]}});
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = one(dir.path(), fork);
    press(&mut a, KeyCode::Char(' '));
    let rows = shown(&mut a, 100, 40);
    assert_eq!(rows[..19].join("\n").trim_end(), FORK, "\n{}", rows.join("\n"));
}

#[test]
fn a_map_is_walked_pressed_hidden_and_switched() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = one(dir.path(), checkout());
    let on = |a: &App| { let c = a.session.state().canvas().unwrap(); c.node(c.at()).unwrap().id.clone() };
    let find = |a: &App, id: &str| { let c = a.session.state().canvas().unwrap(); (0..c.rows()).find(|row| c.node(*row).unwrap().id == id).unwrap() };
    // Down goes from row to row of the list, through every block to its end.
    let mut last = 0;
    for id in ["create", "check", "price", "charge", "send", "save", "orders", "stripe", "mail", "mail"] {
        press(&mut a, KeyCode::Down);
        draw(&mut a, 100, 30);
        let (row, c) = (find(&a, id), canvas(&a));
        let top = c.chart.stops.iter().find(|s| s.row == row).unwrap().top as usize;
        assert!(on(&a) == id && (top > last || id == "mail") && c.mark(row).is_some(), "{id}: {} at {top}", on(&a));
        last = top;
    }
    // A press on a stop's name in another block goes to its own place, one on a way it names goes there too.
    let again = |a: &mut App, n: usize| { draw(a, 100, 60); let c = canvas(a); let at = c.place(&c.chart.again[n].pieces[0].area); click(a, at.x + 2, at.y); };
    again(&mut a, 0);
    assert_eq!(on(&a), "charge");
    draw(&mut a, 100, 60);
    let c = canvas(&a);
    let way = c.chart.stops.iter().find(|s| s.row == c.at).unwrap().back.last().unwrap().0;
    let at = c.place(&way);
    click(&mut a, at.x + 4, at.y);
    assert_eq!(on(&a), "stripe");
    // Its own name closes and opens it, and a second press goes to its code.
    press(&mut a, KeyCode::Home);
    press(&mut a, KeyCode::Down);
    draw(&mut a, 100, 60);
    let (create, at) = (find(&a, "create"), mark(&a, find(&a, "create")));
    for open in [false, true] {
        a.terminal_clicks = None;
        click(&mut a, at.0, at.1);
        draw(&mut a, 100, 60);
        assert_eq!((a.session.state().canvas().unwrap().is_open(create), mark(&a, create)), (open, at));
    }
    press(&mut a, KeyCode::Enter);
    opened(&mut a, "orders.rb");
    a.show_result();
    // Hidden, a stop is gone from every block; its line goes on.
    press(&mut a, KeyCode::Down);
    for _ in 0..3 { press(&mut a, KeyCode::Char('h')); }
    let rows = shown(&mut a, 100, 60);
    assert!(state(&a).2 == 3 && on(&a) == "send" && !rows.iter().any(|r| r.contains("○ charge the card")) && rows.iter().any(|r| r.contains("━━ Money")), "{rows:#?}");
    press(&mut a, KeyCode::Char('a'));
    press(&mut a, KeyCode::Char('l'));
    let rows = shown(&mut a, 100, 60);
    assert!(!rows.iter().any(|r| r.contains("Stripe")) && rows.iter().any(|r| r.contains("Mail server")), "its own lines: {rows:#?}");
    press(&mut a, KeyCode::Char('a'));

    // The switch shows the plan on the same stop: what is new, planned ways with their own line, and code that is in no file yet.
    for code in [KeyCode::Home, KeyCode::Down, KeyCode::Char('s')] { press(&mut a, code); }
    let rows = shown(&mut a, 100, 60);
    assert!(on(&a) == "create" && state(&a).0 == create);
    for said in ["Orders#create   Changes", "Not written yet", "╍╍ to Pricing.quote", "Orders.save   New", "□ order.placed   New", "╏ Planned"] { assert!(rows.iter().any(|r| r.contains(said)), "{said}: {rows:#?}"); }
    unchanged(&mut a, &root);
}

#[test]
fn a_map_survives_tiny_terminals() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = one(dir.path(), checkout());
    press(&mut a, KeyCode::Char('e'));
    for (w, h) in [(20, 6), (10, 3), (1, 1), (40, 10), (8, 3), (0, 0), (3, 30), (4, 8), (100, 40), (160, 12)] {
        for code in [KeyCode::End, KeyCode::Up, KeyCode::PageDown, KeyCode::PageUp, KeyCode::Char('s'), KeyCode::Home, KeyCode::End] {
            draw(&mut a, w, h);
            press(&mut a, code);
        }
        draw(&mut a, w, h);
        for c in a.layout.canvases.clone() {
            assert!(c.area.right() <= w && c.area.bottom() <= h && !c.body.is_empty() && c.body.bottom() <= c.area.bottom(), "{w}x{h}: {:?} {:?}", c.area, c.body);
            assert!((0.0..=c.placed.most).contains(&c.placed.scroll) && c.placed.most_across == 0.0, "{w}x{h}: {:?}", c.placed);
            assert!(c.mark(c.at).is_some(), "{w}x{h}: the stop the user is on is in sight");
            // Wherever it is pressed it goes on working.
            for y in c.body.y..c.body.bottom() { a.terminal_clicks = None; click(&mut a, c.body.x + c.body.width / 2, y); draw(&mut a, w, h); }
        }
    }
    unchanged(&mut a, &root);
}

/// The layout keeps lines from crossing where it can: every turn on its own.
#[test]
fn a_line_turns_to_where_it_goes() {
    let signs = |across: (bool, bool)| [(true, true), (true, false), (false, true), (false, false)].map(|(up, down)| crate::render::canvas::turn(up, down, across.0, across.1));
    assert_eq!(signs((true, true)), ["┼", "┴", "┬", "─"], "in the middle");
    assert_eq!(signs((true, false)), ["┤", "╯", "╮", "─"], "at the right end");
    assert_eq!(signs((false, true)), ["├", "╰", "╭", "─"], "at the left end");
}

#[test]
fn keys_and_presses_do_what_the_window_does() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root, mut claude) = cart(dir.path());
    draw(&mut a, 100, 40);
    assert!(a.layout.canvases.is_empty(), "nothing shows before Claude draws");
    shows(&mut a, &mut claude, &total());
    a.run(CommandId::GoToCanvas);
    let rows = shown(&mut a, 120, 40);
    assert!(a.result_keys() && rows[0].contains("How the total comes to be") && rows[1].contains("Stop 4 of 4"), "{rows:#?}");
    let c = canvas(&a);
    let of = |row: usize, face: Face| c.chart.stops[row].pieces.iter().filter(|p| p.face == face).map(|p| p.text.as_str()).collect::<Vec<_>>().join("|");
    assert_eq!((of(1, Face::Name), of(1, Face::Value), of(1, Face::Small)), ("qty".into(), "\"3\"".into(), "2|e.g. |passed · cart.rb:2".into()), "what the window says");

    // Keys the canvas has no use for change nothing, nor does a paste.
    for c in ['x', 'y'] { press(&mut a, KeyCode::Char(c)); }
    a.handle(Event::Paste("must not reach the document".into()));
    assert_eq!(state(&a), (3, vec![3], 0));
    for (code, at) in [(KeyCode::Up, 2), (KeyCode::Left, 1), (KeyCode::Down, 2), (KeyCode::Right, 3), (KeyCode::Home, 0), (KeyCode::End, 3), (KeyCode::Down, 3)] {
        press(&mut a, code);
        assert_eq!(state(&a).0, at, "{code:?}");
    }
    press(&mut a, KeyCode::Char(' '));
    assert_eq!(state(&a), (3, vec![], 0));
    for c in [' ', 'h'] { press(&mut a, KeyCode::Char(c)); }
    // Beside the explorer the buttons flow under the title where they do not fit.
    let head = shown(&mut a, 100, 40)[..3].join("\n");
    assert!(state(&a).2 == 1 && head.contains("Stop 3 of 4") && head.contains("1 hidden") && head.contains("Show All"), "{head}");
    push(&mut a, CommandId::CanvasShowAll);
    assert_eq!(state(&a).2, 0);
    for (id, at) in [(CommandId::CanvasBack, 1), (CommandId::CanvasNext, 2)] { push(&mut a, id); assert_eq!(state(&a).0, at, "{id:?}"); }

    // Expand All opens every stop and Collapse All closes them, as E does; the stop the user is on stays in its place.
    draw(&mut a, 120, 20);
    let (before, all) = (mark(&a, 2), button(&a, CommandId::CanvasExpandAll));
    click(&mut a, all.x + 1, all.y);
    draw(&mut a, 120, 20);
    assert_eq!((state(&a), mark(&a, 2)), ((2, vec![0, 1, 2, 3], 0), before));
    assert!(canvas(&a).chart.stops.iter().all(|s| s.plates.iter().any(|p| p.1 == Plate::Code)), "each with its code");
    push(&mut a, CommandId::CanvasExpandAll);
    assert_eq!(state(&a), (2, vec![], 0));
    for code in [KeyCode::Char('e'), KeyCode::Char('e'), KeyCode::Char(' '), KeyCode::End] { press(&mut a, code); }
    assert_eq!(state(&a), (3, vec![2, 3], 0));
    for code in [KeyCode::Char(' '), KeyCode::Char(' '), KeyCode::Up, KeyCode::Char(' ')] { press(&mut a, code); }

    // Show in Files, or F, goes back to the code with the Walkthrough over it, at the same step.
    for back in ["press", "f"] {
        draw(&mut a, 120, 40);
        if back == "f" { press(&mut a, KeyCode::Char('f')); } else { push(&mut a, CommandId::ShowInFiles); }
        opened(&mut a, "cart.rb");
        draw(&mut a, 120, 40);
        assert!(a.layout.canvases.is_empty() && a.session.state().walk_head(0).is_some_and(|h| h.counted == "Step 3 of 4"), "{back}");
        a.run(CommandId::ShowAsCanvas);
        assert_eq!(state(&a).0, 2);
    }

    // A press goes to a stop, another one closes it, the next opens it again; it stays under the pointer.
    draw(&mut a, 100, 40);
    let at = mark(&a, 0);
    for open in [vec![0, 3], vec![3], vec![0, 3]] {
        a.terminal_clicks = None;
        click(&mut a, at.0, at.1);
        assert_eq!(state(&a), (0, open, 0));
        draw(&mut a, 100, 40);
        assert_eq!(mark(&a, 0), at);
    }
    // A second press at once opens its code, as Enter and Go to Code do; its stop stays open.
    a.terminal_clicks = None;
    click(&mut a, at.0, at.1);
    draw(&mut a, 100, 40);
    click(&mut a, at.0, at.1);
    opened(&mut a, "orders.rb");
    assert!(!a.result_keys());
    a.show_result();
    assert_eq!(state(&a), (0, vec![0, 3], 0));
    press(&mut a, KeyCode::Enter);
    opened(&mut a, "orders.rb");
    a.show_result();
    draw(&mut a, 100, 40);
    let c = canvas(&a);
    let code = c.place(&c.chart.stops[0].controls[0].2);
    click(&mut a, code.x + 1, code.y);
    opened(&mut a, "orders.rb");
    a.show_result();
    // Escape keeps the tab, as any other; Close closes it.
    press(&mut a, KeyCode::Esc);
    assert!(a.result_keys());
    a.run(CommandId::Close);
    settle(&mut a, |a| a.session.state().loading().is_none());
    draw(&mut a, 100, 40);
    assert!(a.layout.canvases.is_empty() && a.canvases.is_empty());
    unchanged(&mut a, &root);
}

#[test]
fn a_canvas_lands_while_the_user_types_in_the_editor() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root, mut claude) = cart(dir.path());
    a.enable_draft_input_for_test();
    draw(&mut a, 140, 40);
    let text = |a: &App| { let s = a.session.state().current_source().unwrap(); s.copy_range(0..s.len_bytes()).unwrap() };
    press(&mut a, KeyCode::Char('a'));
    shows(&mut a, &mut claude, &way("how-add", "How an item is added", 3));
    press(&mut a, KeyCode::Char('h'));
    draw(&mut a, 140, 40);
    assert!(a.layout.canvases.is_empty() && !a.result_keys(), "the file stays in front");
    assert_eq!(text(&a), format!("ah{CART}"), "every letter is the editor's");
    // Letters typed more than half a second apart, as on a busy computer, are two steps to undo.
    for _ in 0..2 { key(&mut a, KeyCode::Char('z'), KeyModifiers::CONTROL); }
    settle(&mut a, |a| a.session.state().tabs().iter().all(|t| !a.session.state().tab_dirty(t.id())));

    // Asked for, it comes to the front with the keys; its way back leads to the stop it names.
    a.show_result();
    a.dispatch(Command::Canvas(CanvasCommand::Select(3)));
    let rows = shown(&mut a, 140, 40);
    assert!(a.result_keys() && rows[0].contains("How an item is added") && rows.iter().any(|r| r.contains("↺ more items: back to stop 2 (Step 1)")), "{rows:#?}");
    let c = canvas(&a);
    let back = c.place(&c.chart.stops[3].back[0].0);
    click(&mut a, back.x, back.y);
    assert_eq!(state(&a).0, 1);
    // Drawn again while the user is on it, it changes in its place and they stay where they are.
    shows(&mut a, &mut claude, &way("how-add", "How an item is added now", 4));
    let rows = shown(&mut a, 140, 40);
    assert!(a.result_keys() && rows[0].contains("How an item is added now") && state(&a).0 == 1, "{rows:#?}");
    unchanged(&mut a, &root);
}

#[test]
fn the_key_stays_at_the_foot_of_the_pane() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = one(dir.path(), three());
    let foot = |a: &mut App, h: u16| shown(a, 160, h).last().unwrap().trim().to_owned();
    let key = "● You are here    ○ Stop    ○ Not reached yet    ◉ Starts here    ○─╮ Paths part or meet";
    press(&mut a, KeyCode::Char('e'));
    assert!(foot(&mut a, 30).contains("e.g.: from the agent, not seen in a run"));
    for code in [KeyCode::Home, KeyCode::PageDown, KeyCode::End, KeyCode::PageUp] {
        press(&mut a, code);
        let rows = shown(&mut a, 160, 30);
        let c = canvas(&a);
        assert!(c.placed.most > 0. && rows.iter().filter(|row| row.contains(key)).count() == 1 && rows[rows.len() - 2].contains(key), "{rows:#?}");
        // A press on it goes nowhere.
        let before = state(&a);
        mouse(&mut a, MouseEventKind::Down(MouseButton::Left), c.area.x + 2, c.area.bottom() - 2);
        assert_eq!(state(&a), before);
    }
    // A low pane gives all its rows to the stops; the key comes after the last one.
    press(&mut a, KeyCode::Home);
    assert!(!shown(&mut a, 160, 12).iter().any(|row| row.contains("You are here")));
    for _ in 0..40 { press(&mut a, KeyCode::PageDown); draw(&mut a, 160, 12); }
    assert!(foot(&mut a, 12).contains("e.g.: from the agent, not seen in a run"));
}

#[test]
fn a_canvas_survives_tiny_terminals() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = steps(dir.path(), 20);
    for (w, h) in [(20, 6), (10, 3), (1, 1), (40, 10), (8, 3), (0, 0), (3, 30), (100, 40), (160, 12)] {
        for code in [KeyCode::End, KeyCode::Up, KeyCode::PageDown, KeyCode::PageUp, KeyCode::Home, KeyCode::End] {
            draw(&mut a, w, h);
            press(&mut a, code);
        }
        draw(&mut a, w, h);
        assert_eq!(state(&a).0, 20);
        for c in a.layout.canvases.clone() {
            assert!(c.area.right() <= w && c.area.bottom() <= h && !c.body.is_empty() && c.body.bottom() <= c.area.bottom(), "{w}x{h}: {:?} {:?}", c.area, c.body);
            assert!((0.0..=c.placed.most).contains(&c.placed.scroll), "{w}x{h}: {:?}", c.placed);
            assert!(c.mark(20).is_some(), "{w}x{h}: the stop the user is on is in sight");
            for (id, r) in a.layout.controls.iter().filter(|(_, r)| c.area.intersects(*r)) { assert!(r.right() <= c.area.right() && r.bottom() <= c.body.y, "{w}x{h}: {id:?} at {r:?}"); }
        }
    }
    // The wheel stops at the ends; scrolled down, a larger and a smaller terminal show no empty page.
    draw(&mut a, 60, 12);
    let c = canvas(&a);
    let wheel = |a: &mut App, kind| for _ in 0..80 { mouse(a, kind, c.body.x + 2, c.body.y); };
    wheel(&mut a, MouseEventKind::ScrollUp);
    draw(&mut a, 60, 12);
    assert_eq!(canvas(&a).placed.scroll, 0.0);
    wheel(&mut a, MouseEventKind::ScrollDown);
    draw(&mut a, 60, 12);
    let end = canvas(&a).placed;
    assert!(end.most > 0.0 && end.scroll == end.most, "{end:?}");
    draw(&mut a, 60, 400);
    assert_eq!(canvas(&a).placed.scroll, 0.0, "all of it shows");
    draw(&mut a, 60, 12);
    assert!(canvas(&a).placed.scroll <= canvas(&a).placed.most);
    // Dismissed at a tiny size.
    draw(&mut a, 8, 3);
    a.run(CommandId::Close);
    draw(&mut a, 100, 40);
    assert!(a.layout.canvases.is_empty() && a.canvases.is_empty());
    unchanged(&mut a, &root);
}

/// Save As writes the canvas, its file opens as a canvas again, and that one goes to its text and back.
#[test]
fn a_canvas_is_saved_and_opened_from_its_file() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = one(dir.path(), total());
    let path = root.join("how-the-total-comes-to-be.canvas.json");
    let asks = |a: &App| matches!(a.modal.as_ref().map(|m| (&m.kind, m.input.as_str())), Some((Prompt::SaveAs(_), input)) if input == path.display().to_string());
    assert!(!a.layout.controls.iter().any(|(id, _)| *id == CommandId::ShowInSource), "it has no file yet");
    push(&mut a, CommandId::SaveAs);
    assert!(asks(&a));
    press(&mut a, KeyCode::Esc);
    // The canvas's own keys are letters in the field.
    let before = state(&a);
    key(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    press(&mut a, KeyCode::End);
    for c in "efhla ".chars() { press(&mut a, KeyCode::Char(c)); }
    assert_eq!(a.modal.as_ref().unwrap().input, format!("{}efhla ", path.display()));
    press(&mut a, KeyCode::Esc);
    draw(&mut a, 100, 40);
    assert_eq!((state(&a), a.layout.canvases.len()), (before, 1));
    key(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    assert!(asks(&a));
    press(&mut a, KeyCode::Enter);
    let said = "Saved the canvas as how-the-total-comes-to-be.canvas.json".to_owned();
    settle(&mut a, |a| a.session.state().notices().contains(&said));

    // A second time it asks; Escape leaves the file.
    let saved = std::fs::read(&path).unwrap();
    push(&mut a, CommandId::SaveAs);
    press(&mut a, KeyCode::Enter);
    assert!(a.session.save_as_prompt().is_some());
    assert!(draw_screen(&mut a, 100, 40).contains("already exists"));
    press(&mut a, KeyCode::Esc);
    assert!(a.session.save_as_prompt().is_none());

    let from_file = |a: &App| a.session.state().canvas_in(0).is_some_and(|c| c.file);
    a.dispatch(Command::Open(path.clone()));
    settle(&mut a, from_file);
    // Its header has one button more: readable in a narrow pane and in half a split, and no row of it leaves a tiny one.
    coloured(&mut a);
    shot_of(&mut a, 48, 34, "canvas-file-narrow", |a| a.layout.canvases[0].area);
    let head = shown(&mut a, 48, 34)[..5].join("\n");
    for id in [CommandId::ShowInFiles, CommandId::SaveAs, CommandId::ShowInSource] { assert!(head.contains(id.label()), "{head}"); }
    for (w, h) in [(40, 10), (20, 6), (10, 3), (3, 30), (1, 1), (160, 12)] {
        draw(&mut a, w, h);
        for c in a.layout.canvases.clone() {
            assert!(!c.body.is_empty() && c.body.bottom() <= c.area.bottom() && c.area.right() <= w && c.area.bottom() <= h, "{w}x{h}: {:?} {:?}", c.area, c.body);
            for (id, r) in a.layout.controls.iter().filter(|(_, r)| c.area.intersects(*r)) { assert!(r.right() <= c.area.right() && r.bottom() <= c.body.y, "{w}x{h}: {id:?} at {r:?}"); }
        }
    }
    push(&mut a, CommandId::ShowInSource);
    opened(&mut a, "how-the-total-comes-to-be.canvas.json");
    draw(&mut a, 100, 40);
    assert!(a.layout.canvases.is_empty());
    a.run(CommandId::ShowAsCanvas);
    settle(&mut a, from_file);
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    unchanged(&mut a, &root);
}

#[test]
fn two_panes_show_two_canvases() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root, mut claude) = cart(dir.path());
    for canvas in [way("how-add", "How an item is added", 12), way("how-pay", "How it is paid", 4)] { shows(&mut a, &mut claude, &canvas); }
    let show = |a: &mut App, name: &str| a.dispatch(Command::ShowCanvas(CanvasId(name.into())));
    // Both have a tab: one that is new opens where a canvas shows.
    for name in ["how-pay", "how-add"] { show(&mut a, name); }
    a.leave_panels();
    a.dispatch(Command::Split(code_core::session::Split::Columns));
    a.dispatch(Command::FocusPane(0));
    show(&mut a, "how-pay");
    draw(&mut a, 160, 24);
    let head = |a: &mut App| { let rows = lines(&draw_screen(a, 160, 24), 160); a.layout.canvases.iter().map(|c| rows[usize::from(c.area.y)..usize::from(c.body.y)].iter().map(|row| row.chars().skip(usize::from(c.area.x)).take(usize::from(c.area.width)).collect::<String>()).collect::<String>()).collect::<Vec<_>>() };
    let heads = head(&mut a);
    assert!(heads.len() == 2 && heads[0].contains("How it is paid") && heads[1].contains("How an item is added"), "{heads:#?}");
    assert_eq!((a.layout.canvases[0].pane, a.layout.canvases[1].pane, a.session.state().focused_pane()), (0, 1, 0));
    // The wheel scrolls the one under it, which keeps its place while the other is worked with.
    let there = a.layout.canvases[1].body;
    mouse(&mut a, MouseEventKind::ScrollDown, there.x + 2, there.y + 2);
    draw(&mut a, 160, 24);
    assert_eq!(a.layout.canvases.iter().map(|c| c.placed.scroll).collect::<Vec<_>>(), [0.0, 3.0]);
    press(&mut a, KeyCode::Down);
    let heads = head(&mut a);
    assert!(heads[0].contains("Stop 2 of 5") && heads[1].contains("Stop 1 of 13"), "{heads:#?}");
    // A press in the other one gives it the keys and does what it says there.
    let over = a.layout.canvases[1].area;
    let next = a.layout.controls.iter().find(|(id, r)| *id == CommandId::CanvasNext && over.intersects(*r)).unwrap().1;
    click(&mut a, next.x + 1, next.y);
    let heads = head(&mut a);
    assert!(a.session.state().focused_pane() == 1 && heads[0].contains("Stop 2 of 5") && heads[1].contains("Stop 2 of 13"), "{heads:#?}");
    unchanged(&mut a, &root);
}

#[test]
fn a_dialog_over_a_canvas_keeps_its_keys() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = steps(dir.path(), 8);
    let before = state(&a);
    let body = canvas(&a).body;
    press(&mut a, KeyCode::F(10));
    assert!(a.modal.is_some());
    draw(&mut a, 100, 40);
    for code in [KeyCode::Down, KeyCode::Char('h'), KeyCode::Char(' '), KeyCode::End] { press(&mut a, code); }
    mouse(&mut a, MouseEventKind::ScrollDown, body.x, body.bottom() - 1);
    draw(&mut a, 100, 40);
    assert_eq!((state(&a), canvas(&a).placed.scroll), (before, 0.0));
    while a.modal.is_some() { press(&mut a, KeyCode::Esc); }
    press(&mut a, KeyCode::Char('h'));
    assert_eq!(state(&a).2, 1, "then the keys are the canvas's again");
    unchanged(&mut a, &root);
}

#[test]
fn canvases_are_readable_in_a_dark_and_a_light_theme() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = one(dir.path(), three());
    coloured(&mut a);
    let area = |a: &App| a.layout.canvases[0].area;
    shot_of(&mut a, 100, 34, "canvas", area);
    shot_of(&mut a, 48, 34, "canvas-narrow", area);
    for code in [KeyCode::Home, KeyCode::Right] { press(&mut a, code); }
    shot_of(&mut a, 160, 40, "canvas-wide", area);
    a.focus = Focus::Tree;
    shot_of(&mut a, 100, 34, "canvas-unfocused", area);
    // A plan, as it is and as it will be: in the order it happens, and as a map.
    for (drawn, kind, keys) in [(split(), "canvas", "e"), (checkout(), "map", "")] {
        let plan = tempfile::tempdir().unwrap();
        let (mut a, _) = one(plan.path(), drawn);
        press(&mut a, KeyCode::Down);
        for key in keys.chars() { press(&mut a, KeyCode::Char(key)); }
        for name in ["now", "after"] {
            coloured(&mut a);
            shot_of(&mut a, 100, 44, &format!("{kind}-{name}"), area);
            shot_of(&mut a, 40, 44, &format!("{kind}-{name}-narrow"), area);
            press(&mut a, KeyCode::Char('s'));
        }
    }
}

#[test]
fn the_switch_shows_the_code_as_it_will_be() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = one(dir.path(), split());
    let planned = |a: &App| a.session.state().canvas().unwrap().state();
    let at = |a: &mut App, n: usize| { draw(a, 100, 40); let s = canvas(a).states[n]; click(a, s.x + 1, s.y); };
    let now = shown(&mut a, 100, 40);
    assert!(now[0] == " Split Cart#add" && now[1].starts_with("  Now  After     Lines  Sheet     ‹  Stop 1 of 3  ›"), "{now:#?}");
    assert!(now.iter().any(|r| r.contains("@total   Goes away   e.g. 6")) && !now.iter().any(|r| r.contains('╏')), "{now:#?}");
    // By a press and by S, there and back; a press on the one that shows does nothing.
    press(&mut a, KeyCode::Down);
    at(&mut a, 1);
    let after = shown(&mut a, 100, 40);
    assert_eq!((planned(&a), state(&a).0), (1, 1));
    for said in ["Cart#add   Changes   e.g. 6", "Not written yet", "price(qty.to_i)", "Cart#price   New", "╏ Planned"] { assert!(after.iter().any(|r| r.contains(said)), "{said}: {after:#?}"); }
    assert!(after.iter().any(|r| r.trim_start().starts_with('╏') && !r.contains("Planned")), "the way to it: {after:#?}");
    at(&mut a, 1);
    assert_eq!(planned(&a), 1);
    press(&mut a, KeyCode::Char('s'));
    assert_eq!(planned(&a), 0);
    a.run(CommandId::CanvasSwitchState);
    assert_eq!(planned(&a), 1);
    at(&mut a, 0);
    assert_eq!(planned(&a), 0);
    // The menus list the setting for motion, and say why it does nothing here.
    draw(&mut a, 100, 40);
    click(&mut a, 2, 0);
    for label in ["View ›", "Editor Appearance ›"] {
        let at = a.choices().iter().position(|c| c.label == label).unwrap_or_else(|| panic!("no {label} in {:?}", a.choices().iter().map(|c| c.label.clone()).collect::<Vec<_>>()));
        a.modal.as_mut().unwrap().at = at;
        press(&mut a, KeyCode::Right);
    }
    let at = a.choices().iter().position(|c| c.label.starts_with("Animations")).unwrap_or_else(|| panic!("{:?}", a.choices().iter().map(|c| c.label.clone()).collect::<Vec<_>>()));
    assert_eq!(a.choices()[at].disabled, Some("The terminal has no animations"));
    a.modal.as_mut().unwrap().at = at;
    press(&mut a, KeyCode::Enter);
    assert!(a.modal.is_some() && !a.session.state().animations());
    press(&mut a, KeyCode::Esc);
    press(&mut a, KeyCode::Esc);
    press(&mut a, KeyCode::Esc);
    assert!(a.modal.is_none());
    // In narrow and tiny terminals it is the last of the header to go.
    for (w, h) in [(60, 20), (30, 12), (16, 9), (14, 5), (6, 3), (1, 1), (0, 0)] {
        draw(&mut a, w, h);
        press(&mut a, KeyCode::Char('s'));
        draw(&mut a, w, h);
        for c in a.layout.canvases.clone() {
            for s in &c.states { assert!(s.x >= c.area.x && s.right() <= c.area.right() && s.bottom() <= c.body.y, "{w}x{h}: {s:?} in {:?}", c.area); }
            assert!(c.states.len() == 2 || c.area.width < 16 || c.area.height < 5, "{w}x{h}: {:?}", c.states);
        }
    }
    unchanged(&mut a, &root);
}

/// The terminal as it shows, cell by cell.
fn screen(a: &mut App, w: u16, h: u16) -> ratatui::buffer::Buffer {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
    t.draw(|f| a.draw(f)).unwrap();
    t.backend().buffer().clone()
}

/// The colours of a cell, and those of the canvas's title: ink on its ground.
fn colours(b: &ratatui::buffer::Buffer, c: &CanvasGeometry, (x, y): (u16, u16)) -> ((ratatui::style::Color, ratatui::style::Color), (ratatui::style::Color, ratatui::style::Color)) {
    let (cell, title) = (&b[(x, y)], &b[(c.area.x + 1, c.area.y)]);
    ((cell.fg, cell.bg), (title.fg, title.bg))
}

#[test]
fn sheet_by_its_switch() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = one(dir.path(), total());
    let rows = shown(&mut a, 100, 40);
    assert!(rows.iter().take(3).any(|r| r.contains(" Lines  Sheet ")), "{rows:#?}");
    assert!(!canvas(&a).chart.sheet && a.layout.controls.iter().any(|(id, _)| *id == CommandId::CanvasExpandAll));
    // The look that shows is in reverse, as a state that shows.
    let reverse = |a: &mut App, n: usize| { let c = canvas(a); let r = c.looks[n]; let ((fg, bg), (ink, ground)) = colours(&screen(a, 100, 40), &c, (r.x + 1, r.y)); (fg, bg) == (ground, ink) };
    assert!(reverse(&mut a, 0) && !reverse(&mut a, 1));
    let at = |a: &mut App, n: usize| { draw(a, 100, 40); let r = canvas(a).looks[n]; click(a, r.x + 1, r.y); draw(a, 100, 40); };
    at(&mut a, 0);
    assert!(!a.session.state().canvas_sheet(), "a press on the one that shows does nothing");
    at(&mut a, 1);
    assert!(a.session.state().canvas_sheet() && canvas(&a).chart.sheet);
    assert!(reverse(&mut a, 1) && !reverse(&mut a, 0));
    assert!(!a.layout.controls.iter().any(|(id, _)| *id == CommandId::CanvasExpandAll), "every stop shows whole");
    let before = state(&a);
    press(&mut a, KeyCode::Char(' '));
    assert_eq!(state(&a), before, "nothing opens or closes");
    at(&mut a, 0);
    assert!(!a.session.state().canvas_sheet() && !canvas(&a).chart.sheet);
    unchanged(&mut a, &root);
}

#[test]
fn sheet_at_tiny_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = steps(dir.path(), 20);
    a.run(CommandId::CanvasSheet);
    for (w, h) in [(20, 6), (40, 12), (80, 24), (10, 3), (1, 1), (0, 0), (160, 12)] {
        for code in [KeyCode::End, KeyCode::PageDown, KeyCode::PageUp, KeyCode::Home, KeyCode::End, KeyCode::Up] {
            draw(&mut a, w, h);
            press(&mut a, code);
        }
        draw(&mut a, w, h);
        assert_eq!(state(&a).0, 19);
        for c in a.layout.canvases.clone() {
            assert!(c.chart.sheet && c.area.right() <= w && c.area.bottom() <= h && c.body.bottom() <= c.area.bottom(), "{w}x{h}: {:?} {:?}", c.area, c.body);
            assert!((0.0..=c.placed.most).contains(&c.placed.scroll), "{w}x{h}: {:?}", c.placed);
            let stop = c.chart.stops.iter().find(|s| s.row == 19).unwrap();
            assert!(stop.top < c.placed.scroll + f32::from(c.body.height) && stop.top + stop.high > c.placed.scroll, "{w}x{h}: the stop the user is on is in sight");
            for (id, r) in a.layout.controls.iter().filter(|(_, r)| c.area.intersects(*r)) { assert!(r.right() <= c.area.right() && r.bottom() <= c.body.y, "{w}x{h}: {id:?} at {r:?}"); }
        }
    }
    unchanged(&mut a, &root);
}

#[test]
fn sheet_draws_numbers_beside_code_and_notes() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = one(dir.path(), total());
    a.run(CommandId::CanvasSheet);
    coloured(&mut a);
    draw(&mut a, 170, 40);
    let c = canvas(&a);
    assert!(c.area.width >= 131, "notes beside the code: {}", c.area.width);
    let b = screen(&mut a, 170, 40);
    let mut seen = 0;
    for stop in c.chart.stops.iter().filter(|s| s.pieces.iter().any(|p| p.face == Face::Code)) {
        let numbers: Vec<_> = stop.pieces.iter().filter(|p| p.face == Face::Tag && p.text == (stop.row + 1).to_string()).collect();
        assert_eq!(numbers.len(), 2, "stop {}: beside its code and before its note", stop.row);
        assert!(numbers[0].area.y == numbers[1].area.y && stop.pieces.iter().any(|p| p.face == Face::Code && p.area.y == numbers[0].area.y), "stop {}: on the row of its first line", stop.row);
        for n in numbers {
            let r = c.place(&n.area);
            if r.height == 0 { continue; }
            seen += 1;
            let (cell, (ink, ground)) = colours(&b, &c, (r.x, r.y));
            if stop.row == c.at { assert_eq!(cell, (ground, ink), "the stop the user is on is filled"); } else { assert!(cell.0 == ink && cell.1 != ground && cell.1 != ink, "stop {}: hollow, {cell:?}", stop.row); }
        }
    }
    assert!(seen >= 4, "numbers in sight: {seen}");
    assert!(shown(&mut a, 170, 40).iter().any(|r| r.contains('↓')), "a way goes down to the next figure");
    shot_of(&mut a, 170, 40, "sheet", |a| canvas(a).area);
    unchanged(&mut a, &root);
}
