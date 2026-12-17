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
