use super::*;
use Language::*;

/// The byte range of the `nth` (from 1) whole-word `name` in `text`.
fn word(text: &str, name: &str, nth: usize) -> Range<usize> {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    let at = text.match_indices(name).map(|(at, _)| at).filter(|&at| {
        !text[..at].chars().next_back().is_some_and(part) && !text[at + name.len()..].chars().next().is_some_and(part)
    }).nth(nth - 1).unwrap_or_else(|| panic!("no {name} #{nth}"));
    at..at + name.len()
}

fn read(lang: Language, text: &str, name: &str, uses: &[usize], declaration: Option<usize>) -> Sites {
    let ask = Ask { uses: uses.iter().map(|&n| word(text, name, n)).collect(), declaration: declaration.map(|n| word(text, name, n)) };
    sites_now(lang, text, &ask, &|| true).expect("read")
}

fn call(arguments: &[(Option<&str>, &str, ArgumentKind)]) -> Use {
    Use::Call(arguments.iter().map(|(name, text, kind)| Argument { name: name.map(str::to_owned), text: (*text).to_owned(), kind: *kind }).collect())
}

fn param(name: &str, default: Option<&str>, kind: ParameterKind) -> Parameter { Parameter { name: name.into(), default: default.map(str::to_owned), kind } }

/// `parameter = text` pairs, defaults marked `(default)`.
fn bound(lang: Language, sites: &Sites, call: usize) -> Vec<String> {
    let Use::Call(arguments) = &sites.uses[call] else { panic!("not a call: {:?}", sites.uses[call]) };
    bind(lang, sites.parameters.as_deref().unwrap_or_default(), arguments).iter()
        .map(|b| format!("{} = {}{}", b.parameter, b.text, if b.default { " (default)" } else { "" })).collect()
}

use ArgumentKind::{Block, Named, NamedSpread, Positional, Spread};

#[test]
fn ruby() {
    let text = "def cost(speed, express: false, *rest, **opts, &blk)\nend\ncost(:fast, express: true)\ncart.cost :pickup do |x| x end\n\
                cart.cost(:a).cost(:b)\ncost(*list, **more)\ncost\n";
    let sites = read(Ruby, text, "cost", &[2, 3, 4, 5, 6, 7], Some(1));
    assert_eq!(sites.parameters, Some(vec![
        param("speed", None, ParameterKind::Positional), param("express", Some("false"), ParameterKind::Keyword),
        param("rest", None, ParameterKind::Rest), param("opts", None, ParameterKind::KeywordRest), param("blk", None, ParameterKind::Block),
    ]));
    assert_eq!(sites.uses[0], call(&[(None, ":fast", Positional), (Some("express"), "true", Named)]));
    assert_eq!(sites.uses[1], call(&[(None, ":pickup", Positional), (None, "do |x| x end", Block)]));
    // A chain: each call its own arguments.
    assert_eq!((&sites.uses[2], &sites.uses[3]), (&call(&[(None, ":a", Positional)]), &call(&[(None, ":b", Positional)])));
    assert_eq!(sites.uses[4], call(&[(None, "*list", Spread), (None, "**more", NamedSpread)]));
    assert_eq!(sites.uses[5], Use::Read, "a bare call reads like a variable (documented)");
    assert_eq!(bound(Ruby, &sites, 0), ["speed = :fast", "express = true"]);
    assert_eq!(bound(Ruby, &sites, 1), ["speed = :pickup", "blk = do |x| x end", "express = false (default)"]);
    assert_eq!(bound(Ruby, &sites, 4), ["rest = *list", "opts = **more", "express = false (default)"]);

    let text = "self.total = 3\ntotal += 1\nputs total\nitems[0] = 1\n@count ||= 2\na, total = 1, 2\n";
    let writes = read(Ruby, text, "total", &[1, 2, 3, 4], None);
    assert_eq!(writes.uses, [Use::Write(Write::Assign), Use::Write(Write::Update("+=".into())), Use::Read, Use::Write(Write::Assign)]);
    assert_eq!(read(Ruby, text, "items", &[1], None).uses, [Use::Write(Write::Element)]);
}

#[test]
fn python() {
    let text = "def cost(speed, express=False, *rest, key: int = 3, **opts):\n    pass\ncost('fast', express=True, *xs)\n\
                obj.cost(1).cost(speed=2)\nhandler = cost\n";
    let sites = read(Python, text, "cost", &[2, 3, 4, 5], Some(1));
    assert_eq!(sites.parameters, Some(vec![
        param("speed", None, ParameterKind::Positional), param("express", Some("False"), ParameterKind::Positional),
        param("rest", None, ParameterKind::Rest), param("key", Some("3"), ParameterKind::Keyword), param("opts", None, ParameterKind::KeywordRest),
    ]));
    assert_eq!(sites.uses[0], call(&[(None, "'fast'", Positional), (Some("express"), "True", Named), (None, "*xs", Spread)]));
    assert_eq!(sites.uses[3], Use::Read, "passed as a value");
    assert_eq!(bound(Python, &sites, 0), ["speed = 'fast'", "express = True", "rest = *xs", "key = 3 (default)"]);
    assert_eq!(bound(Python, &sites, 2), ["speed = 2", "express = False (default)", "key = 3 (default)"]);

    let text = "self.total = 3\ntotal += 1\nprint(total)\nfor total in xs: pass\nif (total := 5): pass\nrows[i] = 2\na, total = 1, 2\n";
    let writes = read(Python, text, "total", &[1, 2, 3, 4, 5, 6], None);
    assert_eq!(writes.uses, [Use::Write(Write::Assign), Use::Write(Write::Update("+=".into())), Use::Read, Use::Write(Write::Assign),
        Use::Write(Write::Assign), Use::Write(Write::Assign)]);
    assert_eq!(read(Python, text, "rows", &[1], None).uses, [Use::Write(Write::Element)]);
}

#[test]
fn rust() {
    let text = "fn cost(speed: Speed, n: u32) -> u32 { 0 }\nfn main() {\n    cost(Speed::Fast, 2);\n    cart.cost(a).cost(b);\n    let f = cost;\n    let mut total = 1;\n    total += 2;\n    s.total = 3;\n    total = 4;\n    v[0] = total;\n}\n";
    let sites = read(Rust, text, "cost", &[2, 3, 4, 5], Some(1));
    assert_eq!(sites.parameters, Some(vec![param("speed", None, ParameterKind::Positional), param("n", None, ParameterKind::Positional)]));
    assert_eq!(sites.uses[0], call(&[(None, "Speed::Fast", Positional), (None, "2", Positional)]));
    assert_eq!((&sites.uses[1], &sites.uses[2], &sites.uses[3]), (&call(&[(None, "a", Positional)]), &call(&[(None, "b", Positional)]), &Use::Read));
    assert_eq!(bound(Rust, &sites, 0), ["speed = Speed::Fast", "n = 2"]);

    let writes = read(Rust, text, "total", &[1, 2, 3, 4, 5], None);
    assert_eq!(writes.uses, [Use::Write(Write::Declare), Use::Write(Write::Update("+=".into())), Use::Write(Write::Assign), Use::Write(Write::Assign), Use::Read]);
    assert_eq!(read(Rust, text, "v", &[1], None).uses, [Use::Write(Write::Element)]);
}

#[test]
fn javascript() {
    let text = "function cost(speed, express = false, ...rest) {}\ncost('fast', true, ...more);\ncart.cost(a).then(b);\nnew cost(1);\n\
                const f = (a, b = 2) => a;\nf(1);\nlet total = 1; total += 2; total++; this.total = 4; total = 5;\nconst { total: t } = x;\n";
    let sites = read(JavaScript, text, "cost", &[2, 3, 4], Some(1));
    assert_eq!(sites.parameters, Some(vec![
        param("speed", None, ParameterKind::Positional), param("express", Some("false"), ParameterKind::Positional), param("rest", None, ParameterKind::Rest),
    ]));
    assert_eq!(sites.uses[0], call(&[(None, "'fast'", Positional), (None, "true", Positional), (None, "...more", Spread)]));
    assert_eq!((&sites.uses[1], &sites.uses[2]), (&call(&[(None, "a", Positional)]), &call(&[(None, "1", Positional)])));
    assert_eq!(bound(JavaScript, &sites, 0), ["speed = 'fast'", "express = true", "rest = ...more"]);
    let arrow = read(JavaScript, text, "f", &[2], Some(1));
    assert_eq!(bound(JavaScript, &arrow, 0), ["a = 1", "b = 2 (default)"]);

    let writes = read(JavaScript, text, "total", &[1, 2, 3, 4, 5], None);
    assert_eq!(writes.uses, [Use::Write(Write::Declare), Use::Write(Write::Update("+=".into())), Use::Write(Write::Update("++".into())),
        Use::Write(Write::Assign), Use::Write(Write::Assign)]);
}

#[test]
fn typescript() {
    let text = "function cost(speed: Speed, express?: boolean, n: number = 2, ...more: number[]) {}\ncost(Speed.Fast);\n\
                class C { total = 0; cost(this: C, a: number) { this.total += a; } }\nnew C().cost(3);\n";
    let sites = read(TypeScript, text, "cost", &[2], Some(1));
    assert_eq!(sites.parameters, Some(vec![
        param("speed", None, ParameterKind::Positional), param("express", None, ParameterKind::Positional),
        param("n", Some("2"), ParameterKind::Positional), param("more", None, ParameterKind::Rest),
    ]));
    assert_eq!(bound(TypeScript, &sites, 0), ["speed = Speed.Fast", "n = 2 (default)"]);
    let method = read(TypeScript, text, "cost", &[4], Some(3));
    assert_eq!(method.parameters, Some(vec![param("a", None, ParameterKind::Positional)]), "`this` is not a parameter");
    assert_eq!(bound(TypeScript, &method, 0), ["a = 3"]);
    assert_eq!(read(TypeScript, text, "total", &[2], None).uses, [Use::Write(Write::Update("+=".into()))]);
}

#[test]
fn java() {
    let text = "class C { int total; int cost(Speed speed, int... n) { total = 1; total += 2; this.total = 3; total++; int k = total; rows[0] = 1; return 0; }\n\
                void f() { cost(Speed.FAST, 2, 3); new C(1); a.cost(x).cost(y); } }\n";
    let sites = read(Java, text, "cost", &[2, 3, 4], Some(1));
    assert_eq!(sites.parameters, Some(vec![param("speed", None, ParameterKind::Positional), param("n", None, ParameterKind::Rest)]));
    assert_eq!(bound(Java, &sites, 0), ["speed = Speed.FAST", "n = 2", "n = 3"]);
    assert_eq!((&sites.uses[1], &sites.uses[2]), (&call(&[(None, "x", Positional)]), &call(&[(None, "y", Positional)])));
    assert_eq!(read(Java, text, "C", &[2], None).uses, [call(&[(None, "1", Positional)])], "a constructor call");
    let writes = read(Java, text, "total", &[2, 3, 4, 5, 6], None);
    assert_eq!(writes.uses, [Use::Write(Write::Assign), Use::Write(Write::Update("+=".into())), Use::Write(Write::Assign),
        Use::Write(Write::Update("++".into())), Use::Read]);
    assert_eq!(read(Java, text, "k", &[1], None).uses, [Use::Write(Write::Declare)]);
    assert_eq!(read(Java, text, "rows", &[1], None).uses, [Use::Write(Write::Element)]);
}

#[test]
fn kotlin() {
    let text = "fun cost(speed: Speed, express: Boolean = false, vararg n: Int, block: () -> Unit) {}\n\
                fun f() {\n cost(Speed.FAST, express = true) { }\n cart.cost(a).cost(b)\n total = 1\n total += 2\n total++\n val k = total\n this.total = 3\n}\n";
    let sites = read(Kotlin, text, "cost", &[2, 3, 4], Some(1));
    assert_eq!(sites.parameters, Some(vec![
        param("speed", None, ParameterKind::Positional), param("express", Some("false"), ParameterKind::Positional),
        param("n", None, ParameterKind::Rest), param("block", None, ParameterKind::Positional),
    ]));
    assert_eq!(sites.uses[0], call(&[(None, "Speed.FAST", Positional), (Some("express"), "true", Named), (None, "{ }", Block)]));
    assert_eq!(bound(Kotlin, &sites, 0), ["speed = Speed.FAST", "express = true", "block = { }"], "a trailing lambda is the last parameter");
    assert_eq!((&sites.uses[1], &sites.uses[2]), (&call(&[(None, "a", Positional)]), &call(&[(None, "b", Positional)])));
    let writes = read(Kotlin, text, "total", &[1, 2, 3, 4, 5], None);
    assert_eq!(writes.uses, [Use::Write(Write::Assign), Use::Write(Write::Update("+=".into())), Use::Write(Write::Update("++".into())), Use::Read, Use::Write(Write::Assign)]);
    assert_eq!(read(Kotlin, text, "k", &[1], None).uses, [Use::Write(Write::Declare)]);
}

#[test]
fn bash() {
    let text = "cost() { echo \"$1\"; }\ncost fast \"$x\" --flag\nx=1\nx+=2\nlocal x=3\nread -r x\nfor x in a b; do :; done\necho \"$x\"\n";
    let sites = read(Bash, text, "cost", &[2], Some(1));
    assert_eq!(sites.parameters, Some(vec![]));
    assert_eq!(bound(Bash, &sites, 0), ["$1 = fast", "$2 = \"$x\"", "$3 = --flag"]);
    let writes = read(Bash, text, "x", &[1, 2, 3, 4, 5, 6, 7], None);
    assert_eq!(writes.uses, [Use::Read, Use::Write(Write::Assign), Use::Write(Write::Update("+=".into())), Use::Write(Write::Declare),
        Use::Write(Write::Input), Use::Write(Write::Assign), Use::Read]);
}

#[test]
fn long_arguments_are_shortened_to_one_line_and_other_languages_are_not_read() {
    let text = format!("cost(\n  {},\n  2)\n", "a".repeat(2 * MAX_TEXT));
    let sites = read(Python, &text, "cost", &[1], None);
    let Use::Call(arguments) = &sites.uses[0] else { panic!() };
    assert_eq!(arguments[0].text.chars().count(), MAX_TEXT);
    assert!(arguments[0].text.ends_with('…'));
    assert!(!has_sites(Language::Go) && sites_while(Language::Go, "f(1)".into(), Ask::default(), || true).is_none());
    // An unknown declaration is no function: no parameters, arguments numbered.
    let sites = read(Python, "x = 1\nx(2)\n", "x", &[2], Some(1));
    assert_eq!(sites.parameters, None);
    assert_eq!(bound(Python, &sites, 0), ["#1 = 2"]);
}
