use super::*;

fn read_from<'a>(files: &'a [(&'a str, &'a str)]) -> impl FnMut(&str) -> Option<String> + 'a {
    move |name| files.iter().find(|(f, _)| *f == name).map(|(_, t)| (*t).to_owned())
}

#[test]
fn the_budget_is_half_the_window_and_half_the_question_limit_and_never_tiny() {
    assert_eq!(budget(None, None), 16_384, "an unknown window is taken as 32K");
    assert_eq!(budget(Some(200_000), None), 100_000);
    assert_eq!(budget(Some(200_000), Some(40_000)), 20_000, "the per-question limit holds the pack to half of it");
    assert_eq!(budget(Some(0), None), 16_384, "a window of 0 means unknown");
    assert_eq!(budget(Some(600), Some(100)), MIN_BUDGET);
    assert_eq!(tokens(""), 0);
    assert_eq!(tokens("abcd"), 2);
}

#[test]
fn a_rails_project_is_profiled_from_its_files_manifests_and_instructions() {
    let files = ["Gemfile", "Gemfile.lock", "Rakefile", "app/models/order.rb", "app/models/item.rb", "lib/tasks/x.rake", "spec/models/order_spec.rb",
        "bin/setup.sh", "AGENTS.md", "app/javascript/app.js"];
    let texts = [("Gemfile", "source 'https://rubygems.org'\ngem 'rails', '~> 8.0'\ngroup :test do\n  gem 'rspec-rails'\nend\n"), ("AGENTS.md", "Run bin/rspec.\n")];
    let profile = Profile::detect(&files, &mut read_from(&texts));
    assert_eq!(profile.languages, [("Ruby", 4), ("Bash", 1), ("JavaScript", 1)]);
    assert_eq!(profile.build, ["Bundler", "Rake"]);
    assert_eq!(profile.frameworks, ["Rails"]);
    assert_eq!(profile.tests, ["spec/", "*_spec.rb", "RSpec"]);
    assert_eq!(profile.conventions, [Convention { file: "AGENTS.md".into(), text: "Run bin/rspec.\n".into(), cut: false }]);
    assert_eq!(profile.summary(), "Languages: Ruby (4 files), Bash (1 files), JavaScript (1 files)\nBuild: Bundler, Rake\nFrameworks: Rails\nTests: spec/, *_spec.rb, RSpec\nInstructions for agents: AGENTS.md");
}

#[test]
fn lockfiles_name_the_package_manager_and_long_instructions_are_shortened() {
    let long = "x".repeat(MAX_CONVENTION_CHARS + 10);
    let node = ["package.json", "pnpm-lock.yaml", "src/a.ts", "src/a.test.ts", "CLAUDE.md"];
    let texts = [("package.json", "{\"dependencies\":{\"react\":\"19\",\"next\":\"16\"},\"devDependencies\":{\"vitest\":\"3\"}}"), ("CLAUDE.md", long.as_str())];
    let profile = Profile::detect(&node, &mut read_from(&texts));
    assert_eq!(profile.build, ["pnpm"]);
    assert_eq!(profile.frameworks, ["React", "Next.js"]);
    assert_eq!(profile.tests, ["*.test.ts", "Vitest"]);
    assert!(profile.conventions[0].cut && profile.conventions[0].text.chars().count() == MAX_CONVENTION_CHARS);
    let bare = Profile::detect(&["package.json", "index.js"], &mut |_| None);
    assert_eq!(bare.build, ["npm"], "without a lockfile npm reads package.json");
    let python = Profile::detect(&["pyproject.toml", "uv.lock", "app/main.py", "tests/test_main.py"], &mut read_from(&[("pyproject.toml", "dependencies = [\"fastapi\"]\n[dependency-groups]\ndev = [\"pytest\"]\n")]));
    assert_eq!((python.build, python.frameworks, python.tests), (vec!["uv"], vec!["FastAPI"], vec!["tests/".to_owned(), "test_*.py".into(), "pytest".into()]));
    assert_eq!(Profile::detect(&[], &mut |_| None), Profile::default());
    assert_eq!(Profile::default().summary(), "");
}

#[test]
fn the_map_ranks_files_by_how_many_other_files_mention_their_declarations() {
    let symbols = vec![
        Symbol::new("lib/money.rb", 1, "class", "Money", "class Money"),
        Symbol::new("lib/money.rb", 3, "method", "to_s", "  def to_s"),
        Symbol::new("app/order.rb", 2, "method", "total", "  def total(items)"),
        Symbol::new("app/order.rb", 1, "class", "Order", "class Order"),
        Symbol::new("app/util.rb", 1, "method", "go", "def go"),
    ];
    let texts = ["class Money\n  def to_s; end\nend", "class Order\n  def total(items) = Money.new\nend", "Money Money go", "Order.new.total + Money"];
    let owned: Vec<String> = symbols.iter().map(|s| s.name.clone()).collect();
    let names: HashSet<&str> = owned.iter().map(String::as_str).collect();
    let refs = count_references(&names, texts, &Cancel::default()).unwrap();
    assert_eq!(refs.get("Money"), Some(&4), "a file counts once however often it mentions a name");
    assert_eq!(refs.get("go"), Some(&1));
    let map = RepoMap::rank(symbols, &refs);
    assert_eq!(map.files.iter().map(|f| (f.file.as_str(), f.score)).collect::<Vec<_>>(), [("lib/money.rb", 3), ("app/order.rb", 2), ("app/util.rb", 0)],
        "the declaring file's own mention does not count, nor does a name under three characters");
    assert_eq!(map.files[1].render(), "app/order.rb\n  1: class Order\n  2: def total(items)", "declarations in line order, trimmed");
    let cancel = Cancel::default();
    cancel.cancel();
    assert_eq!(count_references(&names, texts, &cancel), None);
    let long = Symbol::new("a.rs", 1, "fn", "f", &format!("fn f({})", "x: u8, ".repeat(40)));
    assert_eq!(long.signature.chars().count(), MAX_SIGNATURE_CHARS);
    assert!(long.signature.ends_with('…'));
}

fn excerpt(file: &str, start: u32, lines: usize, why: &str, focus: Option<u32>) -> Excerpt {
    Excerpt { file: file.into(), lines: Lines { start, end: start + lines as u32 - 1 }, text: (0..lines).map(|i| format!("line {} of {file} with some code in it", start + i as u32)).collect(), why: why.into(), focus }
}

fn profile() -> Profile {
    Profile {
        languages: vec![("Ruby", 40)], build: vec!["Bundler"], frameworks: vec!["Rails"], tests: vec!["spec/".into()],
        conventions: vec![Convention { file: "AGENTS.md".into(), text: (0..30).map(|i| format!("Rule {i}: keep it tidy")).collect::<Vec<_>>().join("\n"), cut: false }],
    }
}

fn map() -> RepoMap {
    RepoMap { files: (0..40).map(|i| MapFile { file: format!("app/f{i:02}.rb"), score: 40 - i, symbols: vec![Symbol::new(&format!("app/f{i:02}.rb"), 1, "class", &format!("F{i}"), &format!("class F{i}"))] }).collect() }
}

fn question<'a>(profile: &'a Profile, map: &'a RepoMap) -> Question<'a> {
    Question {
        text: "Trace where `total` gets its value.",
        target: Some(excerpt("app/order.rb", 10, 40, "the asked method", Some(30))),
        profile: Some(profile),
        related: vec![excerpt("app/cart.rb", 5, 12, "caller", None), excerpt("lib/money.rb", 1, 8, "callee", None)],
        conventions: &profile.conventions,
        map: Some(map),
    }
}

/// Whole parts, then at most one shortened, then only left-out ones.
fn ordered(pack: &Pack) -> bool {
    let fits: Vec<u8> = pack.parts.iter().skip(1).map(|p| match p.fit { Fit::Whole => 0, Fit::Cut(_) => 1, Fit::Omitted => 2 }).collect();
    fits.windows(2).all(|w| w[0] <= w[1] && !(w[0] == 1 && w[1] == 1))
}

#[test]
fn a_pack_never_exceeds_its_budget_starts_with_the_asked_code_and_gives_up_the_end_first() {
    let (profile, map) = (profile(), map());
    let mut whole_before = 0;
    for budget in (MIN_BUDGET..6_000).step_by(37) {
        let pack = Pack::build(question(&profile, &map), budget);
        assert!(pack.used() <= budget, "{} tokens in a pack of {budget}", pack.used());
        assert_eq!(pack.parts[0].kind, PartKind::Question);
        assert_eq!(pack.parts[0].fit, Fit::Whole);
        assert!(pack.render().starts_with("Trace where `total` gets its value.\n\n## app/order.rb lines "), "the asked code comes right after the question");
        let target = &pack.parts[1];
        assert_eq!(target.kind, PartKind::Target);
        assert!(target.text.contains("line 30 of app/order.rb"), "the asked line is always sent (budget {budget})");
        if let Fit::Cut(Some(kept)) = &target.fit { assert!(kept.start <= 30 && 30 <= kept.end); }
        assert!(ordered(&pack), "budget {budget}: {:?}", pack.parts.iter().map(|p| &p.fit).collect::<Vec<_>>());
        let whole = pack.parts.iter().skip(1).take_while(|p| p.fit == Fit::Whole).count();
        assert!(whole >= whole_before, "a larger budget keeps at least as many parts whole");
        whole_before = whole;
    }
    let roomy = Pack::build(question(&profile, &map), 100_000);
    assert!(roomy.parts.iter().all(|p| p.fit == Fit::Whole));
    assert_eq!(roomy.parts.iter().map(|p| p.kind).collect::<Vec<_>>(), [PartKind::Question, PartKind::Target, PartKind::Profile, PartKind::Related, PartKind::Related, PartKind::Convention, PartKind::Map]);
    assert_eq!(roomy.summary(), "app/order.rb lines 10–49, the project profile, app/cart.rb lines 5–16, lib/money.rb lines 1–8, AGENTS.md and a map of 40 files");
}

#[test]
fn a_tight_pack_says_what_it_shortened_and_left_out() {
    let (profile, map) = (profile(), map());
    let pack = Pack::build(question(&profile, &map), MIN_BUDGET);
    assert!(matches!(pack.parts[1].fit, Fit::Cut(Some(_))), "40 lines do not fit 512 tokens: {:?}", pack.parts[1].fit);
    let contents = pack.contents();
    assert!(contents[0].starts_with("app/order.rb lines ") && contents[0].ends_with(" (shortened)"), "{contents:?}");
    assert_eq!(contents[1..], ["not the project profile (no room)", "not app/cart.rb lines 5–16 (no room)", "not lib/money.rb lines 1–8 (no room)", "not AGENTS.md (no room)", "not a map of 40 files (no room)"]);
    assert_eq!(pack.summary(), pack.parts[1].label);

    // Room for everything but most of the map: the map keeps its best-ranked files.
    let all_but_map = Pack::build(Question { map: None, ..question(&profile, &map) }, 100_000).used();
    let pack = Pack::build(question(&profile, &map), all_but_map + 60);
    let last = pack.parts.last().unwrap();
    assert_eq!(last.kind, PartKind::Map);
    assert!(matches!(last.fit, Fit::Cut(None)) && last.label.starts_with("a map of ") && last.label.ends_with(" of 40 files"), "{}", last.label);
    assert!(last.text.contains("app/f00.rb") && !last.text.contains("app/f39.rb"));

    // An instruction file is shortened at a line break.
    let to_convention = Pack::build(Question { map: None, ..question(&profile, &map) }, 100_000).used() - tokens(&pack.parts[5].text) - 1;
    let pack = Pack::build(question(&profile, &map), to_convention + 40);
    let convention = &pack.parts[5];
    assert_eq!(convention.fit, Fit::Cut(None));
    assert!(convention.text.starts_with("## AGENTS.md\nRule 0: keep it tidy") && convention.text.ends_with("keep it tidy"));
    assert_eq!(pack.parts[6].fit, Fit::Omitted);
}

#[test]
fn a_question_longer_than_the_budget_still_leaves_room_for_the_asked_code() {
    let (profile, map) = (profile(), map());
    let long = "Explain. ".repeat(2_000);
    let pack = Pack::build(Question { text: &long, ..question(&profile, &map) }, MIN_BUDGET);
    assert_eq!(pack.parts[0].fit, Fit::Cut(None));
    assert!(pack.parts[1].text.contains("line 30 of app/order.rb"));
    assert!(pack.used() <= MIN_BUDGET);
    let empty = Pack::build(Question { target: Some(Excerpt { text: vec![], ..excerpt("a.rb", 1, 1, "asked", None) }), profile: None, related: vec![], conventions: &[], map: None, text: "Q" }, MIN_BUDGET);
    assert_eq!(empty.parts[1].fit, Fit::Omitted);
    assert_eq!(empty.summary(), "the question");
    // A question about no particular code: the profile, the related code and the map still go.
    let related = vec![excerpt("app/cart.rb", 1, 4, "attached", None)];
    let none = Pack::build(Question { target: None, related, ..question(&profile, &map) }, 4_000);
    assert!(none.parts.iter().all(|p| p.kind != PartKind::Target));
    assert!(none.parts.iter().any(|p| p.kind == PartKind::Related && p.fit == Fit::Whole) && none.parts.iter().any(|p| p.kind == PartKind::Map && p.fit != Fit::Omitted), "{:?}", none.contents());
}
