use super::*;
use crate::result::lineage::{Direction, Edge, EdgeKind};
use crate::result::{Anchor, Pinned, Support, Value, ValueKind};

fn node(id: &str, kind: NodeKind, label: &str, symbol: Option<&str>, value: Option<&str>) -> Node {
    Node {
        id: id.into(), kind, source: None,
        anchor: Pinned { anchor: Anchor { file: "a.rb".into(), start: 1, end: 1, symbol: symbol.map(Into::into) }, hash: String::new(), first: None },
        label: label.into(), explanation: String::new(),
        value: value.map(|v| Value { text: v.into(), kind: ValueKind::Illustrative }), before: None, after: None, support: Support::Claimed,
    }
}

fn edge(from: usize, to: usize) -> Edge {
    Edge { from, to, kind: EdgeKind::Merged, explanation: String::new(), at: None, support: Support::Claimed, evidence: None }
}

fn lineage(nodes: Vec<Node>, edges: Vec<Edge>) -> Lineage {
    let steps = (0..nodes.len()).collect();
    Lineage { format: crate::result::FORMAT, direction: Direction::CameFrom, focus: nodes.len() - 1, nodes, edges, steps }
}

#[test]
fn an_expression_over_its_inputs_is_recomputed_and_a_wrong_value_flagged() {
    let shop = |total: &str| lineage(vec![
        node("sub", NodeKind::Transform, "subtotal", None, Some("10")),
        node("ship", NodeKind::Source, "shipping", None, Some("5")),
        node("total", NodeKind::Merge, "subtotal + shipping", None, Some(total)),
    ], vec![edge(0, 2), edge(1, 2)]);
    assert_eq!(shop("15").arithmetic(), [None, None, Some(Arith::Consistent)], "a bare name restates a value and is not checked");
    assert_eq!(shop("16").arithmetic()[2], Some(Arith::Mismatch { expected: "15".into() }));
    assert_eq!(shop("15.0").arithmetic()[2], Some(Arith::Consistent));
    assert_eq!(shop("\"15\"").arithmetic()[2], None, "a string is not a number");
    assert_eq!(shop("1_5").arithmetic()[2], Some(Arith::Consistent), "underscores group digits");
}

#[test]
fn symbols_numbers_precedence_and_parentheses_are_understood() {
    let l = lineage(vec![
        node("qty", NodeKind::Source, "params[:qty].to_i", Some("qty"), Some("3")),
        node("price", NodeKind::Source, "item.price", None, Some("2.5")),
        node("total", NodeKind::Merge, "(qty + 1) * item.price - 2 % 3", None, Some("8")),
    ], vec![edge(0, 2), edge(1, 2)]);
    assert_eq!(l.arithmetic()[2], Some(Arith::Consistent), "the input is named by its symbol, a dotted label by itself");
    let l = lineage(vec![
        node("a", NodeKind::Source, "a", None, Some("7")),
        node("half", NodeKind::Transform, "a / 2", None, Some("3")),
    ], vec![edge(0, 1)]);
    assert_eq!(l.arithmetic()[1], Some(Arith::Mismatch { expected: "3.5".into() }));
    let l = lineage(vec![node("a", NodeKind::Source, "a", None, Some("-4")), node("neg", NodeKind::Transform, "-a * -1", None, Some("-4"))], vec![edge(0, 1)]);
    assert_eq!(l.arithmetic()[1], Some(Arith::Consistent));
}

#[test]
fn what_lenz_cannot_compute_is_left_unchecked() {
    let with = |label: &str, value: Option<&str>| lineage(vec![node("a", NodeKind::Source, "a", None, Some("4")), node("b", NodeKind::Transform, label, None, value)], vec![edge(0, 1)]);
    for label in ["round(a)", "a + unknown", "items[0] + a", "a +", "a / 0", "a ** 2", "\"x\" + a", "(a + 1"] {
        assert_eq!(with(label, Some("5")).arithmetic()[1], None, "{label}");
    }
    assert_eq!(with("a + 1", None).arithmetic()[1], None, "no value to check");
    let no_input_value = lineage(vec![node("a", NodeKind::Source, "a", None, None), node("b", NodeKind::Transform, "a + 1", None, Some("5"))], vec![edge(0, 1)]);
    assert_eq!(no_input_value.arithmetic()[1], None);
    let constant = lineage(vec![node("c", NodeKind::Source, "2 * 3", None, Some("6"))], vec![]);
    assert_eq!(constant.arithmetic()[0], Some(Arith::Consistent), "numbers alone need no inputs");
}

#[test]
fn a_mutation_is_checked_by_its_value_after_the_change() {
    let mut count = node("count", NodeKind::Mutation, "count + step", None, None);
    count.before = Some(Value { text: "2".into(), kind: ValueKind::Illustrative });
    count.after = Some(Value { text: "5".into(), kind: ValueKind::Illustrative });
    let l = lineage(vec![node("step", NodeKind::Source, "step", None, Some("3")), node("start", NodeKind::Source, "count", None, Some("2")), count], vec![edge(0, 2), edge(1, 2)]);
    assert_eq!(l.arithmetic()[2], Some(Arith::Consistent));
}
