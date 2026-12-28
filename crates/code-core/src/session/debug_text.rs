//! How a debugger's values, threads and lines read, the same in both adapters: what it sends, without what nobody reads
//! (a path where a name will do, and where the debugger is `tidy` object addresses and runs of spaces).

use std::borrow::Cow;

use lenz_content::theme::{mix, readable, Palette};

/// The ground of the line the program is stopped on: the theme's accent, the colour of the arrow beside it.
pub fn execution_ground(p: &Palette) -> u32 { mix(p.bg, p.accent, 0.18) }

/// The ground of a line with a breakpoint, quiet: the mark beside it says it.
pub fn breakpoint_ground(p: &Palette) -> u32 { mix(p.bg, p.error, 0.08) }

/// The colour of the values shown after a line: between the dim text and the accent, read on both grounds.
pub fn inline_value_color(p: &Palette) -> u32 {
    let ground = execution_ground(p);
    readable(mix(p.ink(ground).secondary, p.accent, 0.35), ground, p.fg, 4.5)
}

/// `value` on one line as it is read; with `tidy` a run of blanks is one space, and an object's address goes
/// (`#<Order:0x00007f15 @id=1>` reads `#<Order @id=1>`). Copy Value still copies the whole value.
pub fn plain_value(value: &str, tidy: bool) -> String { plain_start(value, usize::MAX, tidy) }

/// The start of [`plain_value`], at most `max` characters: a row reads no more of a long value than it shows.
fn plain_start(value: &str, max: usize, tidy: bool) -> String {
    let mut out = String::with_capacity(value.len().min(256));
    let mut rest = value;
    let mut chars = rest.chars();
    let mut count = 0;
    while let Some(c) = chars.next().filter(|_| count < max) {
        if c.is_whitespace() {
            out.push(' ');
            count += 1;
            rest = if tidy { rest.trim_start() } else { chars.as_str() };
            chars = rest.chars();
            continue;
        }
        if tidy && let Some(address) = rest.strip_prefix(":0x") {
            let after = address.trim_start_matches(|c: char| c.is_ascii_hexdigit());
            // An address of a pointer's length, not a symbol or a hash's `a:0x1f`.
            if address.len() - after.len() >= 8 { rest = after; chars = rest.chars(); continue }
        }
        out.push(c);
        count += 1;
        rest = chars.as_str();
    }
    out
}

/// [`plain_value`] in at most `max` characters; one that is cut says so before its closing mark (`["a", "b…]`).
pub fn brief_value(value: &str, max: usize, tidy: bool) -> String {
    let plain = plain_start(value, max.saturating_add(1), tidy);
    if plain.chars().count() <= max { return plain }
    let close = match plain.chars().next() { Some('"') => "\"", Some('\'') => "'", Some('[') => "]", Some('(') => ")", Some('{') => "}", Some('#') if plain.starts_with("#<") => ">", _ => "" };
    let kept: String = plain.chars().take(max.saturating_sub(1 + close.len())).collect();
    format!("{}…{close}", kept.trim_end())
}

/// The type to show before a value, where the value does not say it: not `{Integer} 12`, `{Array} [1]`,
/// `{Order} #<Order …>` or `{[]int} []int len: 1…`. A Go type is written as in its code: `store.Level`, without the path
/// of its package.
pub fn shown_type<'a>(kind: Option<&'a str>, value: &str) -> Option<Cow<'a, str>> {
    let kind = kind.filter(|k| !k.is_empty() && *k != debug_core::FAILED)?;
    let in_path = |c: char| c.is_alphanumeric() || "_.-~%+/".contains(c);
    let kind = if kind.contains('/') { Cow::Owned(kind.split_inclusive(|c| !in_path(c)).map(|name| name.rsplit_once('/').map_or(name, |(_, last)| last)).collect()) } else { Cow::Borrowed(kind) };
    let said = match &*kind {
        "NilClass" | "TrueClass" | "FalseClass" | "Integer" | "Float" | "String" | "Symbol" | "int" | "float64" | "string" | "bool" | "str" | "float" | "NoneType" | "boolean" | "double" => true,
        // JavaScript's; Bun calls all that is no such value an object.
        "number" | "undefined" | "bigint" | "symbol" | "object" => true,
        // Rust's; LLDB knows only the size of a number.
        "i8" | "i16" | "i32" | "i64" | "i128" | "u8" | "u16" | "u32" | "u64" | "u128" | "f32" | "f64" | "&str" | "()" => true,
        "char" => value.starts_with('\''),
        "Function" | "function" | "class" => value.starts_with('ƒ') || value.starts_with("class "),
        // js-debug begins with the length: `(2) [1, 2]`.
        "Array" | "list" => value.starts_with('[') || value.strip_prefix('(').and_then(|v| v.split_once(") [")).is_some_and(|(n, _)| is_number(n)),
        "Hash" | "dict" | "Object" => value.starts_with('{'),
        "tuple" => value.starts_with('('),
        // Java writes an array's length in its type: `int[2]@66`.
        _ if kind.split_once("[]").is_some_and(|(of, _)| value.strip_prefix(of).is_some_and(|rest| rest.starts_with('[') && !rest.starts_with("[]"))) => true,
        // Python's own words for an object name its module too: `<shop.cart.Cart object at 0x7f00>`.
        _ if value.starts_with('<') && value.split(' ').next().and_then(|name| name.rsplit(['.', '<']).next()) == Some(&*kind) => true,
        _ => value.strip_prefix("#<").unwrap_or(value).strip_prefix(&*kind).is_some_and(|v| !v.starts_with(|c: char| c.is_alphanumeric() || c == '_')),
    };
    (!said).then_some(kind)
}

/// Whether `value` is a number and nothing else: a time (`2026-10-04 12:00:00`) or a duration (`5 minutes`) is an object.
pub(super) fn is_number(value: &str) -> bool { value.parse::<f64>().is_ok() }

/// The colour the editor gives a literal like `value`, or none (an object, a list).
pub fn value_color(value: &str, p: &Palette) -> Option<u32> {
    match value {
        "nil" | "null" | "undefined" | "true" | "false" | "None" | "True" | "False" => Some(p.syntax.keyword),
        _ if value.starts_with(['"', '\'', ':']) => Some(p.syntax.string),
        _ if is_number(value) => Some(p.syntax.number),
        _ => None,
    }
}

/// A thread's name as it reads: the gem names one without a name by its place (`#1 /srv/shop/bin/shop.rb:8:in
/// '<main>'`), of which the main thread reads `#1 main` and another `#3 worker.rb:12`. Delve names a goroutine by what
/// it runs (`* [Go 1] main.greet (Thread 812)`): `Go 1 main.greet`. java-debug writes `Thread [main]`.
pub fn thread_label(name: &str) -> String {
    if let Some((number, runs)) = name.trim_start_matches("* ").strip_prefix('[').and_then(|n| n.split_once("] ")) {
        return format!("{number} {}", runs.split(" (Thread ").next().unwrap_or(runs));
    }
    if let Some(name) = name.strip_prefix("Thread [").and_then(|n| n.strip_suffix(']')) { return name.to_owned() }
    let (number, place) = match name.split_once(' ') { Some((n, rest)) if n.starts_with('#') => (Some(n), rest), _ => (None, name) };
    if !place.starts_with('/') { return name.to_owned() }
    let place = if place.contains("<main>") { "main" } else {
        let file = place.rsplit('/').find(|part| part.contains(':')).unwrap_or(place);
        file.split(":in ").next().unwrap_or(file)
    };
    match number { Some(n) => format!("{n} {place}"), None => place.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_read_on_one_line_without_addresses_and_say_when_they_are_cut() {
        assert_eq!(plain_value("#<Order:0x00007f154aca7bd0 @id=1,\n  @book=#<Book:0x00007f154aca7b08>>", true), "#<Order @id=1, @book=#<Book>>");
        assert_eq!(plain_value("{a: :b, c:0x1f}", true), "{a: :b, c:0x1f}", "a short number is no address");
        assert_eq!(brief_value("[\"The Little Schemer      2\"]", 40, true), "[\"The Little Schemer 2\"]");
        assert_eq!(brief_value("\"abcdefghij\"", 8, true), "\"abcde…\"");
        assert_eq!(brief_value("[1, 2, 3, 4]", 8, true), "[1, 2,…]");
        assert_eq!(brief_value("#<Order:0x00007f154aca7bd0 @id=1, @lines=[]>", 14, true), "#<Order @id=…>");
        assert_eq!(plain_start(&"ab  ".repeat(100_000), 6, true), "ab ab ", "a long value is read no further than it shows");
        assert_eq!((brief_value("", 5, true), brief_value("été été", 5, true)), (String::new(), "été…".to_owned()));
    }

    #[test]
    fn a_type_shows_only_where_the_value_does_not_say_it() {
        for (kind, value) in [("Integer", "12"), ("NilClass", "nil"), ("Array", "[1]"), ("Hash", "{}"), ("Order", "#<Order:0x00007f154aca7bd0>")] {
            assert_eq!(shown_type(Some(kind), value), None, "{kind} {value}");
        }
        assert_eq!(shown_type(Some("Order"), "#<OrderLine>").as_deref(), Some("Order"), "another class's name");
        assert_eq!(shown_type(Some("Time"), "2026-10-04 12:00:00").as_deref(), Some("Time"));
        assert_eq!(shown_type(None, "1"), None);
    }

    #[test]
    fn go_values_are_shown_as_sent() {
        let value = "map[string]string [\"a\": \"x  y\",\n]";
        assert_eq!(plain_value(value, false), "map[string]string [\"a\": \"x  y\", ]");
        assert_eq!(plain_value("*main.node {next:0xc000012345}", false), "*main.node {next:0xc000012345}");
        assert_eq!(brief_value("\"abcdefghij\"", 8, false), "\"abcde…\"");
    }

    #[test]
    fn a_go_type_shows_only_where_the_value_does_not_say_it() {
        for (kind, value) in [("[]float64", "[]float64 len: 1, cap: 1, [1.5]"), ("string", "\"x\""), ("int", "2"), ("bool", "true"), ("float64", "3.75"), ("*main.visitor", "*main.visitor nil"), ("error", "error nil")] {
            assert_eq!(shown_type(Some(kind), value), None, "{kind} {value}");
        }
        for (kind, value) in [("int32", "2"), ("main.Level", "High (2)")] { assert_eq!(shown_type(Some(kind), value).as_deref(), Some(kind)) }
        // Delve names a type by its package's whole path, and a value by the package's name.
        for (kind, value) in [("*example.com/shop/api/store.Cart", "*store.Cart {Owner: \"Ada\"}"), ("[]example.com/shop/store.Item", "[]store.Item len: 0, cap: 0, nil"), ("map[example.com/a.Key]*example.com/b-c/d.Node", "map[a.Key]*d.Node nil")] {
            assert_eq!(shown_type(Some(kind), value), None, "{kind} {value}");
        }
        assert_eq!(shown_type(Some("example.com/shop/api/store.Level"), "Gold (1)").as_deref(), Some("store.Level"));
        assert_eq!(shown_type(Some(debug_core::FAILED), "could not find symbol value for nope"), None);
    }

    #[test]
    fn a_java_type_shows_only_where_the_value_does_not_say_it() {
        for (kind, value) in [("int", "5"), ("boolean", "true"), ("double", "1.500000"), ("String", "\"tea\""), ("null", "null"), ("Cart", "Cart@9"), ("Integer", "Integer@57 \"5\""), ("CartTest$Row", "CartTest$Row@54 \"Row[id=1]\""), ("ArrayList", "ArrayList@63 size=1"), ("int[]", "int[2]@66"), ("String[][]", "String[1][]@67")] {
            assert_eq!(shown_type(Some(kind), value), None, "{kind} {value}");
        }
        for (kind, value) in [("char", "x"), ("long", "5"), ("Cart", "CartLine@9"), ("int[]", "intx[2]@66")] { assert_eq!(shown_type(Some(kind), value).as_deref(), Some(kind), "{value}") }
        let p = &lenz_content::theme::builtin_entries()[0].palette;
        assert_eq!(value_color("null", p), Some(p.syntax.keyword));
    }

    #[test]
    fn a_javascript_value_shows_its_type_only_when_it_does_not_say_it() {
        for (kind, value) in [("number", "2"), ("string", "'tea'"), ("undefined", "undefined"), ("boolean", "true"), ("Function", "ƒ price(a) {\n  return a;\n}"), ("Function", "class Cart {}"), ("Array", "(2) [1, 2]"), ("Array", "[]"),
            ("Object", "{name: 'tea'}"), ("Cart", "Cart {items: Array(1)}"), ("object", "Cart {items: Array(1)}"), ("class", "class Cart {}")] {
            assert_eq!(shown_type(Some(kind), value), None, "{kind} {value}");
        }
        for (kind, value) in [("User", "{name: 'Ada'}"), ("Array", "(none)"), ("Object", "null")] { assert_eq!(shown_type(Some(kind), value).as_deref(), Some(kind), "{value}") }
        let p = &lenz_content::theme::DARCULA;
        assert_eq!((value_color("undefined", p), value_color("'tea'", p), value_color("2", p), value_color("ƒ f()", p)), (Some(p.syntax.keyword), Some(p.syntax.string), Some(p.syntax.number), None));
    }

    #[test]
    fn a_rust_value_shows_its_type_only_when_it_does_not_say_it() {
        for (kind, value) in [("i32", "2"), ("u8", "2"), ("f64", "3.5"), ("bool", "true"), ("String", "\"tea\""), ("&str", "\"tea\""), ("char", "'x'"), ("()", "")] { assert_eq!(shown_type(Some(kind), value), None, "{kind} {value}") }
        for (kind, value) in [("Vec<Item>", "size=1"), ("&Cart", "{items:size=1}"), ("Option<String>", "None"), ("Kind", "Sized{width:2}")] { assert_eq!(shown_type(Some(kind), value).as_deref(), Some(kind), "{value}") }
    }

    #[test]
    fn python_values_are_shown_as_sent() {
        assert_eq!(plain_value("{'a': 'x  y'}", false), "{'a': 'x  y'}");
        assert_eq!(plain_value("<shop.cart.Cart object at 0x7fc397adde80>", false), "<shop.cart.Cart object at 0x7fc397adde80>");
        assert_eq!((brief_value("'abcdefghij'", 8, false), brief_value("(1, 2, 3, 4)", 8, false)), ("'abcde…'".into(), "(1, 2,…)".into()));
        let p = &lenz_content::theme::builtin_entries()[0].palette;
        for (value, color) in [("None", Some(p.syntax.keyword)), ("True", Some(p.syntax.keyword)), ("'a'", Some(p.syntax.string)), ("3", Some(p.syntax.number)), ("[1]", None)] {
            assert_eq!(value_color(value, p), color, "{value}");
        }
    }

    #[test]
    fn a_python_type_shows_only_where_the_value_does_not_say_it() {
        for (kind, value) in [("int", "1"), ("str", "'a'"), ("list", "[1]"), ("dict", "{'a': 1}"), ("bool", "True"), ("float", "1.5"), ("tuple", "(1,)"), ("NoneType", "None"),
            ("Cart", "<shop.cart.Cart object at 0x7f00>"), ("Cart", "<shop.make.<locals>.Cart object at 0x7f00>"), ("Decimal", "Decimal('3.50')")] {
            assert_eq!(shown_type(Some(kind), value), None, "{kind} {value}");
        }
        for (kind, value) in [("Cart", "tea ×2"), ("Slow", "'slow'"), ("Cart", "<shop.cart.CartLine object at 0x7f00>")] {
            assert_eq!(shown_type(Some(kind), value).as_deref(), Some(kind), "{kind} {value}");
        }
    }

    #[test]
    fn goroutines_are_named_by_what_they_run() {
        assert_eq!(thread_label("* [Go 1] main.greet (Thread 812)"), "Go 1 main.greet");
        assert_eq!(thread_label("[Go 19] time.Sleep"), "Go 19 time.Sleep");
    }

    #[test]
    fn a_number_is_only_a_number() {
        for value in ["12", "-3", "24.720000000000002", "1.0e+20", "Infinity"] { assert!(is_number(value), "{value}"); }
        for value in ["2026-10-04 12:00:00 +0200", "5 minutes", "(1/2)", "", "\"12\"", "nil"] { assert!(!is_number(value), "{value}"); }
    }

    #[test]
    fn threads_are_named_by_what_they_are() {
        assert_eq!(thread_label("#1 /srv/shop/bin/shop.rb:8:in '<main>'"), "#1 main");
        assert_eq!(thread_label("#3 /srv/shop/lib/worker.rb:12:in 'Shop#run'"), "#3 worker.rb:12");
        assert_eq!((thread_label("#4 mailer"), thread_label("main")), ("#4 mailer".into(), "main".into()));
        assert_eq!(thread_label("Thread [http-nio-8080-exec-1]"), "http-nio-8080-exec-1");
    }

    #[test]
    fn the_stopped_line_and_its_values_read_in_every_theme() {
        for entry in lenz_content::theme::builtin_entries() {
            let p = &entry.palette;
            // As far as the theme's own text reads on its own ground.
            let own = lenz_content::theme::contrast(p.fg, p.bg);
            for (what, color, least) in [("text", p.fg, (own * 0.7).min(4.5)), ("values", inline_value_color(p), (own * 0.7).min(4.0))] {
                for ground in [execution_ground(p), breakpoint_ground(p), p.bg] {
                    let c = lenz_content::theme::contrast(color, ground);
                    assert!(c >= least, "{}: {what} {c:.1}", entry.label);
                }
            }
            let c = lenz_content::theme::contrast(execution_ground(p), p.bg);
            assert!(c >= 1.1, "{}: the stopped line shows, {c:.2}", entry.label);
        }
    }
}
