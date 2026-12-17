use std::path::Path;

use super::*;

fn ids<'a>(hits: impl IntoIterator<Item = SourceHit<'a, 'a>>) -> Vec<(u32, &'a str)> { hits.into_iter().map(|h| (h.line, h.rule.id.as_str())).collect() }

#[test]
fn lenz_rules_load_and_every_rule_carries_examples_it_passes() {
    // Loading checks every example; a failing one would leave Lenz with no rules at all.
    let rules = Rules::parse(BUILTIN).unwrap_or_else(|problems| panic!("Lenz's rules do not load:\n{}", problems.join("\n")));
    assert!(rules.source_rules().len() >= 30 && rules.link_rules().len() >= 8, "{} sources, {} links", rules.source_rules().len(), rules.link_rules().len());
    let raw = read(BUILTIN).unwrap();
    for rule in &raw.source {
        assert!(!rule.matches.is_empty() && !rule.misses.is_empty(), "source rule {} needs examples it matches and misses", rule.id);
    }
    for rule in &raw.link {
        assert!(!rule.matches.is_empty() && !rule.misses.is_empty() && !rule.false_positives.is_empty(),
            "link rule {} needs examples it matches and misses, and its known false positives", rule.id);
    }
    // Every language Lenz reads has rules of its own beyond the "*" ones.
    for language in LANGUAGES {
        assert!(rules.source_rules().iter().any(|r| r.languages.iter().any(|l| l == language)), "no source rule for {language}");
        assert!(rules.link_rules().iter().any(|r| r.languages.iter().any(|l| l == language || l == "*")), "no link rule for {language}");
    }
    assert_eq!(Rules::builtin().source_rules().len(), rules.source_rules().len());
}

#[test]
fn a_rails_controller_marks_its_parameters_environment_database_and_clock_and_skips_comments() {
    let controller = "\
class OrdersController < ApplicationController
  # params[:qty] arrives as a string
  MAX_QTY = 10
  def create
    qty = params[:qty].to_i
    region = ENV.fetch('REGION', 'eu')
    order = Order.find_by!(id: params[:id])
    order.placed_at = Time.current
    total = qty * order.price
  end
end
";
    let rules = Rules::builtin();
    assert_eq!(ids(rules.sources("ruby", controller)), [
        (3, "named-constant"), (5, "rails-params"), (6, "ruby-env"), (7, "rails-params"), (7, "active-record"), (8, "clock"),
    ]);
    // Rules are per language: Python's request rule does not read Ruby, and Ruby's comments are not code.
    assert!(rules.sources("ruby", "data = request.GET['qty']").is_empty());
    assert_eq!(ids(rules.sources("python", "data = request.GET['qty']\n# request.GET['x']\n")), [(1, "python-request")]);
}

#[test]
fn each_language_has_fixture_sources() {
    let rules = Rules::builtin();
    type Case<'a> = (&'a str, &'a str, &'a [(u32, &'a str)]);
    let cases: [Case; 8] = [
        ("python", "import os\nqty = int(request.args['qty'])\nkey = os.environ['KEY']\nrow = cur.fetchone()\n", &[(2, "python-request"), (3, "python-env"), (4, "python-database")]),
        ("javascript", "// req.body is parsed by express.json()\nconst qty = Number(req.body.qty);\nconst id = crypto.randomUUID();\n", &[(2, "express-request"), (3, "random")]),
        ("typescript", "create(@Body() dto: Dto) {\n  const url = process.env.API_URL;\n  const res = await fetch(url);\n", &[(1, "nest-request"), (2, "node-env"), (3, "network")]),
        ("java", "public Order get(@PathVariable long id) {\n  /* System.getenv(\"X\") */\n  return repository.findById(id).orElseThrow();\n", &[(1, "spring-request"), (3, "jvm-database")]),
        ("kotlin", "val line = call.receive<Line>()\nval now = Instant.now()\n", &[(1, "ktor-request"), (2, "clock")]),
        ("rust", "async fn add(Json(line): Json<Line>) {\n    // env::var(\"X\")\n    let region = std::env::var(\"REGION\")?;\n", &[(1, "rust-extractors"), (3, "rust-env")]),
        ("bash", "#!/bin/sh\nqty=$1\nregion=${REGION:-eu}\nread -r answer\n", &[(2, "bash-positional"), (3, "bash-environment"), (4, "user-input")]),
        ("ruby", "rate = Rails.application.config_for(:shipping)\n", &[(1, "rails-config")]),
    ];
    for (language, text, expected) in cases {
        assert_eq!(ids(rules.sources(language, text)), expected, "{language}");
    }
}

#[test]
fn links_pair_emitters_and_receivers_by_key_and_say_why() {
    let rules = Rules::builtin();
    let checkout = "bus.emit('order.paid', order)\nbus.emit('order.shipped', order)\n// bus.emit('order.paid', fake)\n";
    let warehouse = "bus.on('order.paid', (order) => ship(order))\n";
    let hits = rules.links("typescript", checkout, None);
    let found: Vec<(u32, Side, &str)> = hits.iter().map(|h| (h.line, h.side, h.key.as_str())).collect();
    assert_eq!(found, [(1, Side::Emit, "order.paid"), (2, Side::Emit, "order.shipped")]);
    let paid: Vec<u32> = rules.links("typescript", checkout, Some("order.paid")).iter().map(|h| h.line).collect();
    assert_eq!(paid, [1], "the key filter keeps that key's lines; the comment is skipped");
    assert_eq!(rules.links("typescript", warehouse, None)[0].side, Side::Receive);

    assert_eq!(rules.link_between(("typescript", "bus.emit('order.paid', order)"), ("typescript", warehouse.trim_end())).as_deref(),
        Some("same event name \"order.paid\""));
    assert_eq!(rules.link_between(("typescript", "bus.emit('order.paid', order)"), ("typescript", "bus.on('order.shipped', f)")), None,
        "different keys");
    assert_eq!(rules.link_between(("typescript", "bus.emit('order.paid', a)"), ("typescript", "bus.emit('order.paid', b)")), None,
        "two emitters are not a hand-off");
    // Across languages: a Rails callback named by symbol and its method.
    assert_eq!(rules.link_between(("ruby", "before_action :set_order"), ("ruby", "  def set_order")).as_deref(),
        Some("a method named by the same symbol \"set_order\""));
    // Two mentions of a Koin name are linked; the side is not known.
    assert!(rules.link_between(("kotlin", "single(named(\"fast\")) { Fast() }"), ("kotlin", "val s: Shipping = get(named(\"fast\"))")).is_some());
}

#[test]
fn user_rules_add_replace_and_switch_off_lenz_rules_and_are_checked() {
    let user = r#"
[[source]]
id = "feature-flag"
languages = ["ruby"]
kind = "config"
note = "a feature flag"
pattern = '''\bFlipper\.enabled\?'''
matches = ["if Flipper.enabled?(:fast_ship)"]

[[source]]
id = "clock"
off = true

[[link]]
id = "events"
languages = ["typescript"]
kind = "event"
evidence = "same channel name"
emit = ['''\bpublish\(\s*'(?P<key>[\w.]+)''']
receive = ['''\bsubscribe\(\s*'(?P<key>[\w.]+)''']
"#;
    let rules = Rules::merged(user).unwrap();
    assert!(rules.source_rules().iter().any(|r| r.id == "feature-flag"));
    assert!(!rules.source_rules().iter().any(|r| r.id == "clock"));
    assert_eq!(ids(rules.sources("ruby", "on = Flipper.enabled?(:fast)\nnow = Time.now\n")), [(1, "feature-flag")]);
    assert_eq!(rules.link_between(("typescript", "publish('a.b', x)"), ("typescript", "subscribe('a.b', f)")).as_deref(), Some("same channel name \"a.b\""));
    assert_eq!(rules.link_between(("typescript", "bus.emit('a.b', x)"), ("typescript", "bus.on('a.b', f)")), None, "the user's events rule replaced Lenz's");

    let broken = r#"
[[source]]
id = "bad"
languages = ["cobol"]
kind = "config"
pattern = '''\bFlag\('''
matches = ["flag(1)"]
misses = ["Flag(2)"]

[[link]]
id = "keyless"
languages = ["*"]
kind = "event"
evidence = "same name"
emit = ['''emit\(''']
"#;
    assert_eq!(Rules::merged(broken).unwrap_err(), [
        "source rule \"bad\": \"cobol\" is not a language Lenz reads; use ruby, python, rust, javascript, typescript, java, kotlin, bash or \"*\"",
        "source rule \"bad\": it does not match its example \"flag(1)\"",
        "source rule \"bad\": it matches \"Flag(2)\", which it should miss",
        "link rule \"keyless\": \"emit\\\\(\" has no group named key",
        "link rule \"keyless\": it needs at least one emit, receive or mention pattern",
    ]);
    assert!(Rules::merged("[[source]]\nname = 1\n").unwrap_err()[0].contains("unknown field"));
}

#[test]
fn the_users_file_is_read_when_it_changes_and_a_broken_one_falls_back_to_lenzs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    let (rules, warning) = Rules::with_file(&path);
    assert!(warning.is_none() && Arc::ptr_eq(&rules, &Rules::builtin()), "no file: Lenz's rules");
    std::fs::write(&path, "[[source]]\nid = \"clock\"\noff = true\n").unwrap();
    let (rules, warning) = Rules::with_file(&path);
    assert!(warning.is_none() && !rules.source_rules().iter().any(|r| r.id == "clock"));
    let (again, _) = Rules::with_file(&path);
    assert!(Arc::ptr_eq(&rules, &again), "unchanged: the compiled rules are reused");
    std::fs::write(&path, "[[source]]\nid = \"x\"\nlanguages = [\"ruby\"]\n").unwrap();
    let (rules, warning) = Rules::with_file(&path);
    assert!(Arc::ptr_eq(&rules, &Rules::builtin()));
    assert!(warning.unwrap().ends_with("is not used until it is fixed: source rule \"x\": it needs a kind and a pattern"));
}

#[test]
fn file_languages() {
    assert_eq!(language(Path::new("app/models/order.rb"), ""), Some("ruby"));
    assert_eq!(language(Path::new("src/App.tsx"), ""), Some("typescript"));
    assert_eq!(language(Path::new("bin/deploy"), "#!/usr/bin/env bash"), Some("bash"));
    assert_eq!(language(Path::new("main.go"), ""), None);
}
