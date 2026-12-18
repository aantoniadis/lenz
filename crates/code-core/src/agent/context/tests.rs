use super::*;
use crate::agent::tests::project;
use lenz_agent::context::{Fit, PartKind};

const ORDER: &str = "\
class Order
  def total(items)
    subtotal = items.sum(&:price)
    Money.new(subtotal + shipping)
  end

  def shipping
    Money.new(5)
  end
end
";
const MONEY: &str = "class Money\n  def initialize(cents)\n    @cents = cents\n  end\nend\n";
const CART: &str = "class Cart\n  def checkout\n    Order.new.total(@items)\n  end\nend\n";
const GEMFILE: &str = "gem 'rails'\ngem 'rspec-rails'\n";

fn shop() -> (tempfile::TempDir, Workspace) {
    project(&[("app/models/order.rb", ORDER), ("lib/money.rb", MONEY), ("app/models/cart.rb", CART), ("Gemfile", GEMFILE),
        ("CLAUDE.md", "Prefer service objects.\n"), ("spec/models/order_spec.rb", "describe Order do\nend\n"), ("README.md", "# Shop\n")])
}

#[test]
fn the_profile_and_map_come_from_the_captured_project() {
    let (_d, ws) = shop();
    let profile = ws.profile();
    assert_eq!(profile.languages, [("Ruby", 4)]);
    assert_eq!(profile.build, ["Bundler"]);
    assert_eq!(profile.frameworks, ["Rails"]);
    assert_eq!(profile.tests, ["spec/", "*_spec.rb", "RSpec"]);
    assert_eq!(profile.conventions.iter().map(|c| c.file.as_str()).collect::<Vec<_>>(), ["CLAUDE.md"]);

    let (map, counted) = ws.repo_map(&Cancel::default()).unwrap();
    // Order is mentioned by the cart and its spec, total by the cart; Money by the order; the cart by nothing.
    assert_eq!(map.files.iter().map(|f| (f.file.as_str(), f.score)).collect::<Vec<_>>(), [("app/models/order.rb", 3), ("lib/money.rb", 1), ("app/models/cart.rb", 0)]);
    assert_eq!(map.files[1].render(), "lib/money.rb\n  1: class Money\n  2: def initialize(cents)");
    assert!(map.files.iter().all(|f| f.file != "README.md"), "a Markdown heading is not code");
    assert_eq!((counted.files, counted.skipped), (5, 0), "the four Ruby files and the Gemfile are read once each");
    let cancel = Cancel::default();
    cancel.cancel();
    assert!(ws.repo_map(&cancel).is_err());
}

#[test]
fn the_asked_method_is_the_innermost_declaration_holding_the_line() {
    let (_d, ws) = shop();
    assert_eq!(ws.enclosing("app/models/order.rb", 3), Some(Lines { start: 2, end: 5 }));
    assert_eq!(ws.enclosing("app/models/order.rb", 6), Some(Lines { start: 1, end: 10 }), "between methods: the class");
    assert_eq!(ws.enclosing("app/models/order.rb", 11), None);
    assert_eq!(ws.enclosing("nowhere.rb", 1), None);
}

#[test]
fn a_pack_sends_the_asked_method_first_and_fits_any_budget() {
    let (_d, ws) = shop();
    let ask = Ask {
        text: "Trace where `total` gets its value.".into(),
        target: Some(Wanted { file: "app/models/order.rb".into(), lines: Lines { start: 2, end: 5 }, why: "the asked method".into(), focus: Some(4) }),
        related: vec![
            Wanted { file: "app/models/cart.rb".into(), lines: Lines { start: 2, end: 4 }, why: "caller".into(), focus: Some(3) },
            Wanted { file: "gone.rb".into(), lines: Lines { start: 1, end: 2 }, why: "caller".into(), focus: None },
        ],
    };
    let roomy = ws.pack(&ask, 100_000, false, &Cancel::default()).unwrap();
    assert!(roomy.render().starts_with("Trace where `total` gets its value.\n\n## app/models/order.rb lines 2–5 (the asked method)\n    2    def total(items)"));
    assert_eq!(roomy.summary(), "app/models/order.rb lines 2–5, the project profile, app/models/cart.rb lines 2–4, CLAUDE.md and a map of 3 files",
        "an excerpt that cannot be read is left out");
    for budget in [lenz_agent::context::MIN_BUDGET, 600, 2_000] {
        let pack = ws.pack(&ask, budget, false, &Cancel::default()).unwrap();
        assert!(pack.used() <= budget);
        assert_eq!(pack.parts[1].kind, PartKind::Target);
        assert!(pack.parts[1].text.contains("Money.new(subtotal + shipping)"), "the focus line is always sent");
        assert_ne!(pack.parts[1].fit, Fit::Omitted);
    }
    let missing = Ask { target: Some(Wanted { file: "app/models/order.rb".into(), lines: Lines { start: 40, end: 41 }, why: "asked".into(), focus: None }), ..ask };
    assert_eq!(ws.pack(&missing, 1_000, false, &Cancel::default()).unwrap_err(), "app/models/order.rb has no line 40");
}

/// The map's second pass reads each picked file again: an open document's unsaved text counts, and a code file that
/// turns out binary is skipped rather than counted.
#[test]
fn the_map_counts_open_documents_text_and_skips_binary_code_files() {
    let (d, ws) = project(&[("lib/money.rb", MONEY), ("app/models/cart.rb", "class Cart\nend\n"), ("app/blob.rb", "x")]);
    std::fs::write(d.path().join("app/blob.rb"), b"Money\0\x01\x02").unwrap();
    let unsaved = "class Cart\n  def total\n    Money.new(1)\n  end\nend\n";
    let document = crate::document::Document::decode(d.path().join("app/models/cart.rb"), 1, unsaved.as_bytes());
    let ws = ws.with_open("app/models/cart.rb".into(), std::sync::Arc::new(crate::text::TextSnapshot::from_document(crate::text::BufferId(1), &document)));
    let (map, counted) = ws.repo_map(&Cancel::default()).unwrap();
    assert_eq!(map.files.iter().map(|f| (f.file.as_str(), f.score)).collect::<Vec<_>>(), [("lib/money.rb", 1), ("app/models/cart.rb", 0)],
        "Money is mentioned only in the cart's unsaved text; the binary file's bytes count for nothing");
    assert_eq!((counted.files, counted.skipped), (2, 1));
}
