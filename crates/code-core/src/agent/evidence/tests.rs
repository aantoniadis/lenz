use super::*;
use crate::agent::tests::project;

const CART: &str = "\
class Cart
  def add(item, qty)
    count = qty.to_i
    @total += price(item) * count
    count
  end

  def price(item)
    item.cost
  end
end
";
const CONTROLLER: &str = "\
class CartsController
  def create
    qty = params[:qty]
    added = Cart.new.add(item, qty)
    notify(added)
    ActiveSupport::Notifications.instrument('cart.added', qty: qty)
  end
end
";
const LISTENER: &str = "ActiveSupport::Notifications.subscribe('cart.added') do |event|\n  log(event)\nend\n";

fn at(file: &str, line: u32, symbol: &str) -> Anchor { Anchor { file: file.into(), start: line, end: line, symbol: Some(symbol.into()) } }

#[test]
fn names_assignments_calls_and_returns_are_confirmed_from_the_lines() {
    let (_d, ws) = project(&[("app/models/cart.rb", CART), ("app/controllers/carts_controller.rb", CONTROLLER), ("config/initializers/events.rb", LISTENER)]);
    let (cart, controller) = ("app/models/cart.rb", "app/controllers/carts_controller.rb");
    assert!(ws.symbol(&at(cart, 3, "count"), "count"));
    assert!(ws.symbol(&at(cart, 2, "Cart::add"), "Cart::add"), "a qualified name is looked for by its last part");
    assert!(!ws.symbol(&at(cart, 3, "total"), "total"), "not written on that line");
    assert!(!ws.symbol(&at(cart, 3, "co"), "co"), "a whole word only");

    // qty (controller) → add's qty parameter: passed by the call on line 4.
    let call = at(controller, 4, "add");
    assert!(ws.edge(&at(controller, 3, "qty"), &at(cart, 2, "qty"), Some(&call), EdgeKind::Passed));
    assert!(!ws.edge(&at(controller, 3, "added"), &at(cart, 2, "qty"), Some(&call), EdgeKind::Passed), "the call does not pass `added`");
    assert!(!ws.edge(&at(controller, 3, "qty"), &at(cart, 8, "item"), Some(&call), EdgeKind::Passed), "the call is not of `price`");
    // qty → count: assigned on line 3; count → @total: assigned with +=.
    assert!(ws.edge(&at(cart, 2, "qty"), &at(cart, 3, "count"), None, EdgeKind::Assigned));
    assert!(ws.edge(&at(cart, 3, "count"), &at(cart, 4, "@total"), None, EdgeKind::Assigned));
    assert!(!ws.edge(&at(cart, 3, "count"), &at(cart, 3, "qty"), None, EdgeKind::Assigned), "qty is read, not assigned");
    // count is returned from add to `added` in the controller.
    assert!(ws.edge(&at(cart, 5, "count"), &at(controller, 4, "added"), None, EdgeKind::Returned));
    assert!(!ws.edge(&at(cart, 5, "count"), &at(controller, 5, "added"), None, EdgeKind::Returned), "line 5 does not call add");
    // added merges into the notification.
    assert!(ws.edge(&at(controller, 4, "added"), &at(controller, 5, "notify"), None, EdgeKind::Merged));
    // Without symbols nothing is confirmed.
    let bare = Anchor { symbol: None, ..at(cart, 3, "") };
    assert!(!ws.edge(&bare, &at(cart, 4, "@total"), None, EdgeKind::Assigned));

    // An event name links the instrument call and the subscriber, as a Claimed edge's evidence.
    let link = ws.link(&at(controller, 6, "qty"), &at("config/initializers/events.rb", 1, "event"));
    assert_eq!(link.as_deref(), Some("same event name \"cart.added\""));
    assert_eq!(ws.link(&at(controller, 3, "qty"), &at(cart, 3, "count")), None);
}

#[test]
fn assignments_are_told_from_comparisons_hash_keys_and_arms() {
    assert!(assigns("let total: u32 = subtotal + ship;", "total", "subtotal"));
    assert!(assigns("total := subtotal", "total", "subtotal"));
    assert!(assigns("total -= discount", "total", "discount"));
    assert!(!assigns("if total == subtotal", "total", "subtotal"));
    assert!(!assigns("total => subtotal", "total", "subtotal"));
    assert!(!assigns("{ total: subtotal }", "total", "subtotal"));
    assert!(!assigns("subtotal = total", "total", "subtotal"), "total is read here");
    assert!(calls_with("    added = Cart.new.add(item, qty)", "add", "qty"));
    assert!(calls_with("add item, qty", "add", "qty"), "a call without parentheses");
    assert!(!calls_with("qty = add", "add", "qty"), "the value must be an argument");
}

const TOOLS: &str = "\
/// The most lines.
const MAX: usize = 9;

pub struct Toolbox<'a> { log: &'a str }

impl<'a> Toolbox<'a> {
    /// Runs a tool.
    /// It logs the call.
    pub fn call(&mut self) -> u32 {
        fn add(a: u32) -> u32 { a + 1 }
        add(self.run())
    }
    fn run(&mut self) -> u32 {
        // call is not called here
        list(MAX, render)
    }
}

impl std::fmt::Display for Toolbox<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.log) }
}
";

#[test]
fn a_place_belongs_to_the_declaration_around_it() {
    use lenz_agent::result::canvas;
    let (_d, ws) = project(&[("src/tools.rs", TOOLS), ("app/models/cart.rb", CART), ("notes.txt", "run the tools\n"), ("shop/cart.py", "LIMIT = 9\n\ndef add(qty):\n    return min(qty, LIMIT)\n")]);
    let declared = ws.declared("src/tools.rs").unwrap();
    let of = |name: &str| declared.iter().find(|d| d.name == name).map(|d| (d.lines.start, d.lines.end, d.constant));
    assert_eq!((of("Toolbox::call"), of("Toolbox::call::add"), of("Toolbox::fmt")), (Some((9, 12, false)), Some((10, 10, false)), Some((20, 20, false))), "{declared:?}");
    assert_eq!(declared.iter().filter(|d| d.name == "Toolbox").map(|d| (d.lines.start, d.lines.end)).collect::<Vec<_>>(), [(4, 4), (6, 17), (19, 21)], "a type and its impl blocks");
    assert_eq!(ws.declared("app/models/cart.rb").unwrap().iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["Cart", "Cart::add", "Cart::price"]);
    assert_eq!(ws.declared("shop/cart.py").unwrap().iter().map(|d| (d.name.as_str(), d.constant)).collect::<Vec<_>>(), [("LIMIT", true), ("add", false)]);

    let refused = |file: &str, name: &str, lines: [u32; 2]| {
        let doc = serde_json::json!({ "id": "c", "canvas": { "title": "t", "nodes": [{ "id": "n", "title": "n", "at": { "file": file, "name": name, "lines": lines } }] } });
        canvas::check(&doc.to_string(), &ws, &ws).err().map(|r| r.problems.join("; "))
    };
    for (name, lines) in [("Toolbox::call", [9, 12]), ("Toolbox::call", [7, 12]), ("call", [11, 11]), ("Toolbox", [4, 12]), ("Toolbox::fmt", [20, 20]), ("add", [10, 10]), ("Toolbox::call", [10, 10]), ("MAX", [1, 2]), ("tools::Toolbox::run", [13, 15]), ("render", [15, 15])] {
        assert_eq!(refused("src/tools.rs", name, lines), None, "{name} {lines:?}");
    }
    assert_eq!(refused("src/tools.rs", "Toolbox::call", [13, 16]).as_deref(), Some("nodes[0].at: lines 13-16 are in Toolbox::run, not Toolbox::call"));
    assert_eq!(refused("src/tools.rs", "Toolbox::run", [11, 14]), None, "it holds where run begins");
    assert_eq!(refused("src/tools.rs", "Toolbox::call", [11, 14]).as_deref(), Some("nodes[0].at: lines 11-14 run from Toolbox::call into Toolbox::run; keep to one of them"));
    assert_eq!(refused("shop/cart.py", "LIMIT", [4, 4]).as_deref(), Some("nodes[0].at: line 4 is in add, not LIMIT"), "a name that is declared is meant as that declaration");
    assert_eq!(refused("shop/cart.py", "LIMIT", [1, 2]), None);
    assert_eq!(refused("notes.txt", "Toolbox::run", [1, 1]), None, "a file without an index is not judged by names");
}

#[test]
fn a_call_is_written_where_the_name_is_used_and_not_where_it_is_declared() {
    let (_d, ws) = project(&[("src/tools.rs", TOOLS), ("app/controllers/carts_controller.rb", CONTROLLER), ("app/models/cart.rb", CART), ("src/draw.rs", "pub fn render() {}\n"), ("app/notify.rb", "def notify(what)\nend\n")]);
    let lines = |file: &str, start, end| Anchor { file: file.into(), start, end, symbol: None };
    let tools = |start, end| lines("src/tools.rs", start, end);
    let calls = |from: &Anchor, to: &Anchor, name: &str| ws.calls(from, to, name);
    assert!(calls(&tools(9, 12), &tools(13, 16), "run") && calls(&tools(9, 12), &tools(13, 16), "Toolbox::run"));
    assert!(calls(&tools(15, 15), &lines("src/draw.rs", 1, 1), "render"), "handed on as a value");
    assert!(calls(&lines("app/controllers/carts_controller.rb", 5, 5), &lines("app/notify.rb", 1, 2), "notify") && calls(&lines("app/controllers/carts_controller.rb", 4, 4), &lines("app/models/cart.rb", 2, 5), "Cart::add"));
    assert!(!calls(&tools(13, 13), &tools(13, 16), "run"), "its own declaration is no call");
    assert!(!calls(&tools(13, 16), &tools(9, 12), "call"), "a comment is no call");
    assert!(!calls(&tools(9, 12), &tools(15, 15), "list") && !calls(&tools(9, 12), &tools(15, 15), ""));
}

#[test]
fn a_call_of_another_function_with_that_name_confirms_nothing() {
    let shop = "pub struct Report;\nimpl Report {\n    pub fn run(&self) {}\n    pub fn new() -> Report { Report }\n}\npub fn helper() {}\npub fn total() { helper(); }\n";
    let uses = "fn a(report: Report) {\n    report.run();\n    let v = Vec::new();\n    let r = Report::new();\n    self.last_report.run();\n    shop::helper();\n    helper();\n    total();\n}\npub fn helper() {}\n";
    let (_d, ws) = project(&[("src/tools.rs", TOOLS), ("src/shop.rs", shop), ("src/uses.rs", uses)]);
    let lines = |file: &str, start, end| Anchor { file: file.into(), start, end, symbol: None };
    let calls = |from: (&str, u32), to: (&str, u32), name: &str| ws.calls(&lines(from.0, from.1, from.1), &lines(to.0, to.1, to.1), name);
    let run = ("src/shop.rs", 3);
    assert!(!calls(("src/tools.rs", 11), run, "Report::run"), "Toolbox's own run");
    assert!(calls(("src/tools.rs", 11), ("src/tools.rs", 13), "Toolbox::run") && calls(("src/tools.rs", 11), ("src/tools.rs", 13), "run"), "self, in the file that declares it");
    assert!(calls(("src/uses.rs", 2), run, "Report::run") && calls(("src/uses.rs", 5), run, "Report::run"), "what it is called on is named after its type");
    assert!(!calls(("src/uses.rs", 3), ("src/shop.rs", 4), "Report::new") && calls(("src/uses.rs", 4), ("src/shop.rs", 4), "Report::new"));
    assert!(calls(("src/uses.rs", 6), ("src/shop.rs", 6), "helper"), "by its module");
    assert!(!calls(("src/uses.rs", 7), ("src/shop.rs", 6), "helper") && calls(("src/uses.rs", 7), ("src/uses.rs", 10), "helper"), "two files have a helper: the one here is meant");
    assert!(calls(("src/uses.rs", 8), ("src/shop.rs", 7), "total"), "there is no other");

    let two = "class Cart:\n    def add(self):\n        self.check()\n    def check(self):\n        self.all[0].check()\n            .check()\nclass Order:\n    def add(self):\n        self.check()\n    def check(self):\n        pass\n";
    let (_d, ws) = project(&[("two.py", two)]);
    let calls = |from, to, name: &str| ws.calls(&lines("two.py", from, from), &lines("two.py", to, to), name);
    assert!(calls(3, 4, "Cart.check") && calls(9, 10, "Order.check") && calls(3, 4, "check"), "its own check");
    assert!(!calls(3, 10, "Order.check") && !calls(9, 4, "check"), "the other class's, whatever name the Agent gives it");
    assert!(calls(3, 5, "two.check"), "a name with the module's in front");
    assert!(!calls(5, 4, "Cart.check") && !calls(6, 4, "Cart.check"), "called on what Lenz cannot read here");

    let uses = "def a(cart, item)\n  cart.add(item)\n  cart.items.add(item)\n  Cart.new(order, [1, 2]).add(item)\n  Cart.new.add(item)\n  set.add(cart)\nend\n";
    let (_d, ws) = project(&[("app/models/cart.rb", CART), ("app/models/set.rb", "class Bag\n  def add(item)\n  end\nend\n"), ("app/uses.rb", uses)]);
    let confirmed: Vec<u32> = (1..=7).filter(|line| ws.calls(&lines("app/uses.rb", *line, *line), &lines("app/models/cart.rb", 2, 6), "Cart::add")).collect();
    assert_eq!(confirmed, [2, 4, 5], "what is in a cart is none, and neither is what one is handed to");
}

/// The documents a model wrote about a tree of Lenz, checked against that tree: `LENZ_CANVAS_TREE` is its folder and
/// `LENZ_CANVAS_DOCS` the documents'.
#[test]
#[ignore = "needs the folders of the canvas spike"]
fn a_models_own_documents_are_refused_only_for_wrong_names() {
    use lenz_agent::result::canvas;
    let (tree, docs) = (std::env::var("LENZ_CANVAS_TREE").unwrap(), std::env::var("LENZ_CANVAS_DOCS").unwrap());
    for doc in ["how-run", "how-read", "how-change", "map-limits"] {
        let mut canvas: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{docs}/{doc}.json")).unwrap()).unwrap();
        canvas.as_object_mut().unwrap().remove("states");
        canvas["shape"] = "steps".into();
        for node in canvas["nodes"].as_array_mut().unwrap() { node.as_object_mut().unwrap().remove("recorded"); }
        let names: std::collections::BTreeSet<String> = canvas["nodes"].as_array().unwrap().iter().chain(canvas["edges"].as_array().unwrap()).filter_map(|x| x["at"]["file"].as_str()).map(str::to_owned).collect();
        let files: Vec<(String, String)> = names.into_iter().map(|f| { let text = std::fs::read_to_string(format!("{tree}/{f}")).unwrap(); (f, text) }).collect();
        let (_d, ws) = project(&files.iter().map(|(f, t)| (f.as_str(), t.as_str())).collect::<Vec<_>>());
        match canvas::check(&serde_json::json!({ "id": doc, "canvas": canvas }).to_string(), &ws, &ws) {
            Ok(drawing) => { let solid = drawing.canvas.checked(&ws, &ws).solid; eprintln!("{doc}: taken, {} of {} ways confirmed", solid.iter().filter(|s| **s).count(), solid.len()); }
            Err(refusal) => eprintln!("{doc}: {:#?}", refusal.problems),
        }
    }
}
