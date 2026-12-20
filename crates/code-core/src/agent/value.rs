//! A value as it is easiest to read: a list or a map that is long gets a line for each of its entries. It knows no language:
//! brackets, commas and quotes mean the same in the values of all of them.

/// A value of so many columns stays on one line.
const SHORT: usize = 40;
/// So does an entry of one that does not, where its line has no more than this.
const LINE: usize = 70;
/// A longer value, in bytes, stays as it is: it would be thousands of lines, and a file from someone else can hold one.
const LONGEST: usize = 64 * 1024;
/// What is nested deeper stays on one line too.
const DEEPEST: usize = 12;

/// A bracket or a comma outside quotes: its byte, its column, and for what opens a group the mark that closes it.
struct Mark { at: usize, column: usize, is: Is }
enum Is { Open(usize), Close, Comma }

/// `value` with each entry of a long list or map on a line of its own, and so the entries of one too long for its line. One that has lines already keeps them, and so does one
/// whose brackets do not match.
pub fn laid_out(value: &str) -> String {
    let value = value.trim();
    let Some(marks) = (if value.len() > LONGEST || value.contains('\n') { None } else { marks(value) }) else { return value.to_owned() };
    let (mut out, mut from, mut column, mut depth, mut next) = (String::new(), 0, 0, 0, 0);
    let part = |from: usize, to: usize| value.get(from..to).unwrap_or_default();
    // Past `at`, without the space that separated the entries.
    let after = |at: usize| value.len() - part(at + 1, value.len()).trim_start().len();
    while let Some(mark) = marks.get(next) {
        next += 1;
        match mark.is {
            Is::Open(close) if depth == DEEPEST || marks.get(close).is_some_and(|end| if depth == 0 { end.column - mark.column < SHORT } else {
                // With the comma after it.
                2 * depth + end.column + 2 - column <= LINE
            }) => { next = close + 1; continue; }
            Is::Comma if depth == 0 => continue,
            Is::Open(_) | Is::Comma => {
                out.push_str(part(from, mark.at + 1));
                depth += usize::from(matches!(mark.is, Is::Open(_)));
                from = after(mark.at);
                column = mark.column + 1 + part(mark.at + 1, from).chars().count();
            }
            Is::Close => {
                out.push_str(part(from, mark.at));
                out.truncate(out.trim_end().len());
                depth -= 1;
                (from, column) = (mark.at, mark.column);
            }
        }
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    }
    out + part(from, value.len())
}

/// `None` where the brackets do not match.
fn marks(value: &str) -> Option<Vec<Mark>> {
    let (mut marks, mut open, mut apostrophes) = (Vec::<Mark>::new(), Vec::new(), Vec::new());
    let mut chars = value.char_indices().enumerate();
    while let Some((column, (at, c))) = chars.next() {
        match c {
            '"' | '\'' | '`' if !apostrophes.contains(&c) => {
                let mut rest = chars.clone();
                let closed = loop { match rest.next() { None => break false, Some((_, (_, '\\'))) => { rest.next(); } Some((_, (_, q))) if q == c => break true, Some(_) => {} } };
                // Without a second one, none that follows has one either.
                if closed { chars = rest; } else { apostrophes.push(c); }
            }
            '[' | '{' | '(' => { open.push((c, marks.len())); marks.push(Mark { at, column, is: Is::Open(0) }); }
            ']' | '}' | ')' => {
                let (with, opened) = open.pop()?;
                if !matches!((with, c), ('[', ']') | ('{', '}') | ('(', ')')) { return None; }
                let close = marks.len();
                marks.get_mut(opened)?.is = Is::Open(close);
                marks.push(Mark { at, column, is: Is::Close });
            }
            ',' => marks.push(Mark { at, column, is: Is::Comma }),
            _ => {}
        }
    }
    open.is_empty().then_some(marks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_or_map_has_a_line_for_each_entry() {
        for (value, lines) in [
            (r#"[{"sku": "tea", "price": 4.5}, {"sku": "cup", "price": 12}]"#, "[\n  {\"sku\": \"tea\", \"price\": 4.5},\n  {\"sku\": \"cup\", \"price\": 12}\n]"),
            (r#"{"customer":{"name":"Ann","email":"ann@example.com","paid":true},"items":[1,2,3]}"#, "{\n  \"customer\":{\"name\":\"Ann\",\"email\":\"ann@example.com\",\"paid\":true},\n  \"items\":[1,2,3]\n}"),
            (r#"{"customer": {"name": "Ann Ericsson", "email": "ann.ericsson@example.com", "paid": true}}"#, "{\n  \"customer\": {\n    \"name\": \"Ann Ericsson\",\n    \"email\": \"ann.ericsson@example.com\",\n    \"paid\": true\n  }\n}"),
            ("Order(items=[Item('tea'), Item('cup')], total=Decimal('16.50'))", "Order(\n  items=[Item('tea'), Item('cup')],\n  total=Decimal('16.50')\n)"),
            ("[ 1000000001, 1000000002, 1000000003, 1000000004, ]", "[\n  1000000001,\n  1000000002,\n  1000000003,\n  1000000004,\n]"),
        ] {
            assert_eq!(laid_out(value), lines);
            assert_eq!(laid_out(lines), lines, "what has lines already keeps them");
        }
    }

    /// An entry keeps its line as long as that has no more than 70 columns.
    #[test]
    fn an_entry_that_fits_a_line_stays_on_it() {
        for (letters, lines) in [(60, 4), (61, 7)] {
            let value = format!("[[\"{}\", 1], 2]", "é".repeat(letters));
            let text = laid_out(&value);
            assert_eq!((text.lines().count(), text.lines().nth(1).unwrap().chars().count() <= 70), (lines, true), "{text}");
        }
    }

    #[test]
    fn what_is_short_or_no_list_stays_as_it_is() {
        for value in ["", "14.4", "[3, 5, 8]", r#"{"sku": "tea", "qty": 2}"#, "a sentence, with commas, that is longer than forty columns", "'a, [b], {c}, (d), and so on, for more than forty columns'",
            "first line\n  second, [line]"] { assert_eq!(laid_out(value), value); }
        assert_eq!(laid_out(" 3 "), "3");
    }

    #[test]
    fn quotes_hide_what_is_in_them() {
        assert_eq!(laid_out(r#"["a, b]", 'c, \' d', `e, (f`, "a name of some length"]"#), "[\n  \"a, b]\",\n  'c, \\' d',\n  `e, (f`,\n  \"a name of some length\"\n]");
        // One that is never closed is an apostrophe.
        assert_eq!(laid_out("{name: O'Brien, street: 12 Long Road, city: Dublin}"), "{\n  name: O'Brien,\n  street: 12 Long Road,\n  city: Dublin\n}");
    }

    #[test]
    fn what_does_not_close_stays_as_it_is() {
        for value in ["[1000000001, 1000000002, 1000000003, 1000000004", "1000000001, 1000000002], 1000000003, 1000000004]", "(1000000001, 1000000002, 1000000003, 1000000004]"] { assert_eq!(laid_out(value), value); }
    }

    #[test]
    fn the_worst_a_file_can_hold_is_laid_out_at_once() {
        let began = std::time::Instant::now();
        let much = |piece: &str, beside: usize| piece.repeat((LONGEST - beside) / piece.len());
        let half = LONGEST / 2;
        for value in [format!("{}{}", "[".repeat(half), "]".repeat(half)), much("'\\", 0), much("[1,", 0), format!("[{}]", much("\"a\",", 2)), much("\"`'", 0),
            format!("{}{}{}", "[".repeat(DEEPEST), much(",", 2 * DEEPEST), "]".repeat(DEEPEST))] {
            assert!(value.len() <= LONGEST && laid_out(&value).len() <= (2 * DEEPEST + 2) * value.len());
        }
        assert!(began.elapsed() < std::time::Duration::from_secs(1), "{:?}", began.elapsed());
        let more = format!("[{}]", "0,".repeat(half));
        assert_eq!(laid_out(&more), more, "nobody reads so many lines");
    }
}
