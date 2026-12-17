use std::sync::{Arc, Mutex};

use lenz_agent::tools::{Backend, Request};
use serde_json::json;

use super::*;
use crate::agent::tests::{Fake, ask, project};

fn place(file: &str, line: u32, symbol: &str) -> Place { Place { file: file.into(), line, symbol: symbol.into() } }

const SHIPPING: &str = "class Shipping\n  def cost(speed, express: false)\n    0\n  end\nend\n";
const CART: &str = "s = Shipping.new\ns.cost(:fast, express: true)\ns.cost(:fast)\ns.cost(:pickup)\n# cost is documented\nhandler = method(:cost)\n";

#[test]
fn call_sites_bind_arguments_to_the_declared_parameters_without_a_language_server() {
    let (_d, ws) = project(&[("app/shipping.rb", SHIPPING), ("app/cart.rb", CART), ("notes.txt", "cost\n")]);
    let Answer::CallSites { parameters, calls, other, unread } = ask(&ws, Request::CallSites(place("app/cart.rb", 2, "s.cost"))).unwrap() else { panic!() };
    assert_eq!(parameters, Some(vec!["speed".into(), "express = false (by name)".into()]), "found by name in the index");
    let shown: Vec<(u32, Vec<String>)> = calls.iter().map(|c| (c.location.line, c.passed.iter()
        .map(|p| format!("{}={}{}", p.parameter, p.text, if p.default { "*" } else { "" })).collect())).collect();
    assert_eq!(shown, [(2, vec!["speed=:fast".into(), "express=true".into()]), (3, vec!["speed=:fast".into(), "express=false*".into()]),
        (4, vec!["speed=:pickup".into(), "express=false*".into()])]);
    assert_eq!(calls[0].location.text, "s.cost(:fast, express: true)");
    // The comment and `method(:cost)` are not calls; the declaration is not counted; the text file is not read.
    assert_eq!((other, unread), (2, 1));
    let rendered = lenz_agent::tools::render(&ws.answer(&Request::CallSites(place("app/cart.rb", 2, "cost")), &Cancel::default()).unwrap());
    assert!(rendered.contains("  speed: :fast ×2, :pickup ×1\n  express: false (default) ×2, true ×1\n"), "{rendered}");
}

#[test]
fn write_sites_list_assignments_and_updates_and_count_reads() {
    let order = "class Order:\n    def __init__(self):\n        self.total = 0\n    def add(self, n):\n        self.total += n\n        return self.total\n";
    let (_d, ws) = project(&[("shop/order.py", order)]);
    let Answer::Writes { writes, reads, unread } = ask(&ws, Request::WriteSites(place("shop/order.py", 3, "self.total"))).unwrap() else { panic!() };
    let shown: Vec<(u32, String)> = writes.iter().map(|w| (w.line, w.note.clone().unwrap())).collect();
    assert_eq!(shown, [(3, "assigns".into()), (5, "updates (+=)".into())]);
    assert_eq!((reads, unread), (1, 0));
}

#[test]
fn a_language_server_gives_the_references_and_marks_writes_syntax_misses() {
    let text = "let total = 0;\ntotal += 1;\nfor (total of xs) {}\nconsole.log(total);\n";
    let (d, ws) = project(&[("src/a.ts", text), ("src/b.ts", "total = 2;\n")]);
    let root = std::fs::canonicalize(d.path()).unwrap();
    let uri = crate::semantics::lsp::file_uri(&root.join("src/a.ts"));
    let at = |line: u32, character: u32| json!({ "uri": uri, "range": { "start": { "line": line, "character": character }, "end": { "line": line, "character": character + 5 } } });
    let fake = Arc::new(Fake(Mutex::new(vec![
        // The server's references leave out b.ts, which a text search would find.
        (Question::Usages, json!([at(1, 0), at(2, 5), at(3, 12)])),
        (Question::Highlight, json!([{ "range": at(2, 5)["range"], "kind": 3 }, { "range": at(3, 12)["range"], "kind": 2 }])),
    ]), Mutex::new(Vec::new())));
    let ws = ws.with_semantic(fake.clone());
    let Answer::Writes { writes, reads, .. } = ws.answer(&Request::WriteSites(place("src/a.ts", 1, "total")), &Cancel::default()).unwrap() else { panic!() };
    let shown: Vec<(String, u32, String)> = writes.iter().map(|w| (w.file.clone(), w.line, w.note.clone().unwrap())).collect();
    assert_eq!(shown, [("src/a.ts".into(), 1, "declares with a value".into()), ("src/a.ts".into(), 2, "updates (+=)".into()),
        ("src/a.ts".into(), 3, "writes (its language server says)".into())]);
    assert_eq!(reads, 1);
    // The highlight was asked at the file's first reference, in bytes and UTF-16 units.
    assert!(fake.1.lock().unwrap().iter().any(|q| matches!(q, AgentQuestion::At { question: Question::Highlight, line: 0, columns: (4, 4), .. })));
}

#[test]
fn ranges_take_a_server_column_or_every_whole_word_once() {
    let text = "total = total + subtotal\né total\n";
    let point = |line, column| Point { file: "a".into(), line, column };
    let (a, b, c) = (point(0, None), point(0, Some(8)), point(1, Some(2)));
    assert_eq!(ranges(text, &[&a, &b], "total"), [(0, 0..5), (0, 8..13)]);
    assert_eq!(ranges(text, &[&c], "total"), [(1, 28..33)], "UTF-16 column 2 is byte 3 after é");
    assert_eq!(words("subtotal total_x total", "total"), [17]);
    assert_eq!(shown(&Parameter { name: "opts".into(), default: None, kind: ParameterKind::KeywordRest }), "**opts");
    let cancelled = Cancel::default();
    cancelled.cancel();
    let (_d, ws) = project(&[("a.rb", "def f(x)\nend\nf(1)\n")]);
    assert_eq!(ws.answer(&Request::CallSites(place("a.rb", 3, "f")), &cancelled), Err("Cancelled".into()));
}
