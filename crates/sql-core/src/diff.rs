//! Two results side by side: rows matched by key or whole, columns by name, values as the database compares them. It
//! holds both results and a line per row, not their values again.
use std::{collections::HashMap, hash::{DefaultHasher, Hash, Hasher}, sync::{Arc, atomic::{AtomicBool, Ordering::Relaxed}}, time::{Duration, Instant}};

use crate::{Page, group, highlight::Lang, result::{Column, Rows, Value, View, float}, statement::seconds, table::Mark};

/// Rows of both together up to which a comparison is made at once; past it a thread makes it.
pub(crate) const AT_ONCE: usize = 20_000;
const NONE: u32 = u32::MAX;
/// How often a comparison looks whether it was stopped.
const LOOK: usize = 4096;

/// What a comparison does ([`crate::Command::Diff`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Compare the shown result with another: the one kept, or one chosen from a list.
    With,
    /// Show these rows alone, or with `None` every difference; what is shown already goes back to every difference.
    Show(Option<Sign>),
    /// The next of what [`Step::Show`] shows.
    Next,
    /// Choose the columns rows are matched by.
    Match,
    /// Type how small a difference between numbers is none.
    Under,
    /// What was compared, and what was not.
    About,
}

/// What became of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sign { Changed, New, Gone, Same }

impl Sign {
    pub const ALL: [Sign; 4] = [Sign::Changed, Sign::New, Sign::Gone, Sign::Same];
    /// Its sign and word, as the first column shows them.
    fn shown(self) -> &'static str { match self { Sign::Changed => "~ changed", Sign::New => "+ new", Sign::Gone => "− gone", Sign::Same => "= the same" } }
    fn word(self) -> &'static str { match self { Sign::Changed => "changed", Sign::New => "new", Sign::Gone => "gone", Sign::Same => "the same" } }
}

/// One of the two results, as it was when they were compared.
#[derive(Clone, Debug)]
pub struct Side {
    /// The statement it is; its tab may be closed since.
    pub(crate) statement: u64,
    pub(crate) title: String,
    /// Its connection's id and name.
    pub(crate) connection: (String, String),
    pub(crate) sql: String,
    pub(crate) rows: Arc<Rows>,
    pub(crate) ran: Instant,
    /// Its table's primary key, as columns of it, when it shows the whole of it.
    pub(crate) key: Vec<usize>,
    /// Its columns that name rows rather than measure them.
    pub(crate) names: Vec<bool>,
}

/// How rows find each other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum By {
    /// The primary key, else the first columns that name each row once in both, else whole rows.
    #[default]
    Itself,
    /// These columns, by name; none: whole rows.
    Columns(Vec<String>),
}

/// What the user chose for a comparison, kept for the next with the same earlier result.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wish {
    pub(crate) by: By,
    /// Numbers that differ by less than this are the same, as it was typed.
    pub(crate) under: Option<String>,
}

/// A line of the comparison: its row in each result, [`NONE`] where there is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Line { rows: [u32; 2], sign: Sign }

/// What comparing gives.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Made {
    lines: Vec<Line>,
    /// How many of each [`Sign::ALL`].
    counts: [usize; 4],
    /// The shared columns rows were matched by; none: whole rows.
    key: Vec<usize>,
    /// Keys that are there more than once in a result.
    twice: usize,
}

/// A comparison to make: what a thread needs of it.
pub(crate) struct Job {
    sides: [Side; 2],
    /// Each shared column's place in both.
    shared: Vec<[usize; 2]>,
    wish: Wish,
}

/// The comparison a tab shows.
#[derive(Debug)]
pub struct Diff {
    /// The earlier result, and the one compared with it.
    pub(crate) sides: [Side; 2],
    shared: Vec<[usize; 2]>,
    pub(crate) wish: Wish,
    made: Made,
    /// The rows shown; `None`: every difference.
    pub show: Option<Sign>,
    /// The comparison on its way, by number, and what stops it.
    pub(crate) working: Option<(u64, Arc<AtomicBool>)>,
    pub(crate) took: Duration,
    /// The first column's values, by sign.
    signs: [Value; 4],
}

/// A control in the line above a comparison or a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub label: String,
    /// What choosing it does.
    pub command: Option<crate::Command>,
    pub on: bool,
    /// How the rows it counts are drawn.
    pub mark: Mark,
}

fn number(v: &Value) -> Option<f64> { match v { Value::Integer(i) => Some(*i as f64), Value::Real(r) => Some(*r), Value::Decimal(t) => Some(float(t)), _ => None } }

/// Whether two values are the same one, as the database has it: `1`, `1.0` and `1.00` are, NULL and NULL, not NULL and
/// empty text.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Real(_), _) | (_, Value::Real(_)) => number(a).zip(number(b)).is_some_and(|(x, y)| x == y || x.is_nan() && y.is_nan()),
        (Value::Integer(x), Value::Integer(y)) => x == y,
        (Value::Integer(_) | Value::Decimal(_), Value::Integer(_) | Value::Decimal(_)) => a.compare(b).is_eq(),
        (Value::Text(x), Value::Text(y)) => x == y,
        (Value::Blob(x), Value::Blob(y)) => x == y,
        (Value::Boolean(x), Value::Boolean(y)) => x == y,
        _ => false,
    }
}

/// `after` less `before`, exact when both are; `None` when one is no finite number.
fn less(after: &Value, before: &Value) -> Option<Value> {
    if ![after, before].iter().all(|v| number(v).is_some_and(f64::is_finite)) { return None; }
    let turned = match before {
        Value::Integer(i) => i.checked_neg().map_or_else(|| Value::Real(-(*i as f64)), Value::Integer),
        Value::Real(r) => Value::Real(-r),
        other => { let t = other.display(); Value::Decimal(t.trim().strip_prefix('-').map_or_else(|| format!("-{}", t.trim().trim_start_matches('+')), str::to_owned)) }
    };
    Some(group::of([after, &turned].into_iter(), group::Aggregate::Sum))
}

/// Whether two numbers differ by less than `under`.
fn near(a: &Value, b: &Value, under: &Value) -> bool {
    less(a, b).is_some_and(|d| {
        let size = match d { Value::Integer(i) => i.checked_abs().map_or_else(|| Value::Real((i as f64).abs()), Value::Integer), Value::Real(r) => Value::Real(r.abs()), other => Value::Decimal(other.display().trim_start_matches('-').to_owned()) };
        size.compare(under).is_lt()
    })
}

/// Hashes `v` so that values that are the [`same`] hash the same.
fn hash(v: &Value, into: &mut DefaultHasher) {
    match v {
        Value::Null => 0u8.hash(into),
        Value::Boolean(b) => (1u8, b).hash(into),
        Value::Text(t) => (2u8, t).hash(into),
        Value::Blob(b) => (3u8, b).hash(into),
        Value::Integer(_) | Value::Real(_) | Value::Decimal(_) => {
            let x = number(v).unwrap_or_default();
            // One zero and one NaN.
            (4u8, if x.is_nan() { f64::NAN.to_bits() } else { (x + 0.0).to_bits() }).hash(into);
        }
    }
}

fn cell(rows: &Rows, r: u32, c: usize) -> &Value { rows.rows().get(r as usize).and_then(|row| row.get(c)).unwrap_or(&Value::Null) }

/// Each shared column's place in both: by name, one of several of a name with the one in the same place among them.
fn shared(before: &Rows, after: &Rows) -> Vec<[usize; 2]> {
    let mut taken = vec![false; before.columns().len()];
    let mut find = |column: &Column, exact: bool| {
        let at = before.columns().iter().enumerate().position(|(i, c)| !taken.get(i).copied().unwrap_or(true) && if exact { c.name == column.name } else { c.name.eq_ignore_ascii_case(&column.name) })?;
        if let Some(t) = taken.get_mut(at) { *t = true; }
        Some(at)
    };
    let mut found: Vec<Option<usize>> = after.columns().iter().map(|c| find(c, true)).collect();
    // `ID` is `id` when nothing else is.
    for (at, c) in found.iter_mut().zip(after.columns()) { if at.is_none() { *at = find(c, false); } }
    found.into_iter().enumerate().filter_map(|(after, before)| Some([before?, after])).collect()
}

/// Rows of one result by the hash of what they are looked up by, those of one hash in order.
struct Places { first: HashMap<u64, u32>, next: Vec<u32> }

impl Places {
    fn of(count: usize, mut hash: impl FnMut(u32) -> Option<u64>) -> Self {
        let mut places = Self { first: HashMap::with_capacity(count), next: vec![NONE; count] };
        for r in (0..count as u32).rev() {
            let Some(h) = hash(r) else { continue };
            let next = places.first.insert(h, r).unwrap_or(NONE);
            if let Some(n) = places.next.get_mut(r as usize) { *n = next; }
        }
        places
    }

    /// The first row of `h` that `is` the one looked for, taken out.
    fn take(&mut self, h: u64, is: impl Fn(u32) -> bool) -> Option<u32> {
        let (mut last, mut at) = (NONE, *self.first.get(&h)?);
        while at != NONE {
            let next = self.next.get(at as usize).copied().unwrap_or(NONE);
            if is(at) {
                if last != NONE { if let Some(n) = self.next.get_mut(last as usize) { *n = next; } }
                else if next == NONE { self.first.remove(&h); }
                else { self.first.insert(h, next); }
                return Some(at);
            }
            (last, at) = (at, next);
        }
        None
    }
}

impl Job {
    /// The shared columns that name each row once in both: their first ones, up to a measure.
    fn guess(&self, stop: &AtomicBool) -> Option<Vec<usize>> {
        let [before, after] = &self.sides;
        // The primary key, when both show the whole of it.
        let key = |side: usize| -> Vec<usize> {
            let mut at: Vec<usize> = self.sides[side].key.iter().filter_map(|c| self.shared.iter().position(|s| s[side] == *c)).collect();
            at.sort_unstable();
            if at.len() == self.sides[side].key.len() { at } else { Vec::new() }
        };
        let (a, b) = (key(0), key(1));
        if !a.is_empty() && a == b { return Some(a); }
        // Whether each row is told apart by the columns hashed so far and `c`.
        let once = |c: usize, hashes: &mut [Vec<DefaultHasher>; 2]| self.sides.iter().zip(hashes).enumerate().all(|(side, (of, hashes))| {
            if let Some(s) = self.shared.get(c) { for (r, h) in hashes.iter_mut().enumerate() { hash(cell(&of.rows, r as u32, s[side]), h); } }
            let mut seen: Vec<u64> = hashes.iter().map(Hasher::finish).collect();
            seen.sort_unstable();
            seen.windows(2).all(|w| w[0] != w[1])
        });
        let fresh = || [before, after].map(|s| vec![DefaultHasher::new(); s.rows.len()]);
        let named = |c: &usize| self.shared.get(*c).is_some_and(|s| before.names.get(s[0]) == Some(&true) && after.names.get(s[1]) == Some(&true));
        for c in (0..self.shared.len()).filter(named) {
            if stop.load(Relaxed) { return None; }
            if self.shared.len() > 1 && once(c, &mut fresh()) { return Some(vec![c]); }
        }
        let mut hashes = fresh();
        for c in 0..self.shared.len().saturating_sub(1) {
            if stop.load(Relaxed) { return None; }
            // A measure names nothing: that its values differ is chance.
            if self.shared.get(c).is_some_and(|s| before.rows.counts(s[0])[1] + after.rows.counts(s[1])[1] > 0) { break; }
            if once(c, &mut hashes) { return Some((0..=c).collect()); }
        }
        Some(Vec::new())
    }

    /// Compares them; `None` when stopped.
    pub(crate) fn run(&self, stop: &AtomicBool) -> Option<Made> {
        let rows = [&self.sides[0].rows, &self.sides[1].rows];
        let key = match &self.wish.by {
            By::Itself => self.guess(stop)?,
            By::Columns(names) => (0..self.shared.len()).filter(|c| names.iter().any(|n| Some(n) == self.name(*c))).collect(),
        };
        let all: Vec<usize> = (0..self.shared.len()).collect();
        let hashed = |side: usize, r: u32, columns: &[usize]| {
            let mut h = DefaultHasher::new();
            for c in columns { if let Some(s) = self.shared.get(*c) { hash(cell(rows[side], r, s[side]), &mut h); } }
            h.finish()
        };
        let alike = |b: u32, a: u32, columns: &[usize]| columns.iter().all(|c| self.shared.get(*c).is_none_or(|s| same(cell(rows[0], b, s[0]), cell(rows[1], a, s[1]))));
        let halt = |r: usize| r.is_multiple_of(LOOK) && stop.load(Relaxed);
        // Whole rows first: one that is the same is no difference, wherever it is and whatever else has its key.
        let mut partner = vec![NONE; rows[1].len()];
        let mut taken = vec![false; rows[0].len()];
        let mut places = Places::of(rows[0].len(), |r| Some(hashed(0, r, &all)));
        for (a, partner) in partner.iter_mut().enumerate() {
            if halt(a) { return None; }
            let Some(b) = places.take(hashed(1, a as u32, &all), |b| alike(b, a as u32, &all)) else { continue };
            *partner = b;
            if let Some(t) = taken.get_mut(b as usize) { *t = true; }
        }
        // Then what is left of both by its key, in order.
        let mut lines: Vec<Line> = Vec::with_capacity(rows[0].len().max(rows[1].len()));
        let under = self.wish.under.as_ref().map(|t| Value::Decimal(t.clone()));
        let settled = partner.clone();
        if !key.is_empty() {
            let mut places = Places::of(rows[0].len(), |r| (!taken.get(r as usize).copied().unwrap_or(true)).then(|| hashed(0, r, &key)));
            for (a, partner) in partner.iter_mut().enumerate().filter(|(_, p)| **p == NONE) {
                if halt(a) { return None; }
                let Some(b) = places.take(hashed(1, a as u32, &key), |b| alike(b, a as u32, &key)) else { continue };
                *partner = b;
                if let Some(t) = taken.get_mut(b as usize) { *t = true; }
            }
        }
        // The later result's order, with a row that is gone after the one it followed.
        let mut followed = vec![0u32; rows[0].len()];
        for (a, b) in partner.iter().enumerate() { if let Some(f) = followed.get_mut(*b as usize) { *f = a as u32 + 1; } }
        let mut gone: Vec<(u32, u32)> = Vec::new();
        let mut after = 0;
        for (b, taken) in taken.iter().enumerate() { if *taken { after = followed.get(b).copied().unwrap_or(after); } else { gone.push((after, b as u32)); } }
        gone.sort_by_key(|g| g.0);
        let mut gone = gone.into_iter().peekable();
        for a in 0..=partner.len() as u32 {
            while let Some((_, b)) = gone.next_if(|g| g.0 <= a) { lines.push(Line { rows: [b, NONE], sign: Sign::Gone }); }
            let Some(&b) = partner.get(a as usize) else { break };
            if halt(a as usize) { return None; }
            let close = |under: &Value| self.shared.iter().all(|s| { let (x, y) = (cell(rows[0], b, s[0]), cell(rows[1], a, s[1])); same(x, y) || near(x, y, under) });
            let sign = if b == NONE { Sign::New } else if settled.get(a as usize) == Some(&b) || under.as_ref().is_some_and(close) { Sign::Same } else { Sign::Changed };
            lines.push(Line { rows: [b, a], sign });
        }
        let counts = Sign::ALL.map(|s| lines.iter().filter(|l| l.sign == s).count());
        let twice = if key.is_empty() { 0 } else {
            let mut keys = Vec::new();
            for (side, rows) in rows.iter().enumerate() {
                let mut seen: Vec<u64> = (0..rows.len() as u32).map(|r| hashed(side, r, &key)).collect();
                seen.sort_unstable();
                keys.extend(seen.windows(2).filter(|w| w[0] == w[1]).map(|w| w[0]));
            }
            keys.sort_unstable();
            keys.dedup();
            keys.len()
        };
        Some(Made { lines, counts, key, twice })
    }

    fn name(&self, c: usize) -> Option<&String> { self.sides[1].rows.columns().get(self.shared.get(c)?[1]).map(|c| &c.name) }
}

pub(crate) fn plural(n: usize, one: &str, many: &str) -> String { format!("{} {}", grouped(n), if n == 1 { one } else { many }) }

/// `n` with its thousands apart.
pub(crate) fn grouped(n: usize) -> String {
    let digits = n.to_string();
    digits.bytes().enumerate().fold(String::new(), |mut out, (i, b)| { if i > 0 && (digits.len() - i).is_multiple_of(3) { out.push(','); } out.push(b.into()); out })
}

impl Diff {
    /// Two results to compare, or why they cannot be.
    pub(crate) fn new(sides: [Side; 2], wish: Wish) -> Result<Self, &'static str> {
        let shared = shared(&sides[0].rows, &sides[1].rows);
        if shared.is_empty() { return Err("The two results have no column of the same name"); }
        Ok(Self { sides, shared, wish, made: Made::default(), show: None, working: None, took: Duration::ZERO, signs: Sign::ALL.map(|s| Value::Text(s.shown().to_owned())) })
    }

    pub(crate) fn job(&self) -> Job { Job { sides: self.sides.clone(), shared: self.shared.clone(), wish: self.wish.clone() } }
    /// The rows of both together.
    pub(crate) fn size(&self) -> usize { self.sides.iter().map(|s| s.rows.len()).sum() }

    pub(crate) fn take(&mut self, made: Made) {
        self.made = made;
        // What was shown may have no rows any more.
        if self.show.is_some_and(|s| self.count(s) == 0) { self.show = None; }
    }

    pub fn count(&self, sign: Sign) -> usize { self.made.counts.get(sign as usize).copied().unwrap_or_default() }
    /// Whether no row differs.
    pub fn alike(&self) -> bool { self.count(Sign::Same) == self.made.lines.len() }
    /// Whether a result has rows that were not fetched, and so were not compared.
    fn partly(&self) -> bool { self.sides.iter().any(|s| s.rows.more || s.rows.truncated || s.rows.cut) }

    /// The columns it shows, without values: what became of the row, then those both have.
    pub(crate) fn heads(&self) -> Rows {
        let mut columns = vec![Column { name: "change".to_owned(), declared: Some(String::new()) }];
        let mut counts = vec![[0; 5]];
        for s in &self.shared {
            let of = |side: usize| &self.sides[side].rows;
            let Some(column) = of(1).columns().get(s[1]) else { continue };
            let was = of(0).columns().get(s[0]).and_then(|c| c.declared.as_deref());
            let declared = match (was, column.declared.as_deref()) { (Some(a), Some(b)) if a != b => Some(format!("{a} → {b}")), (_, b) => b.map(str::to_owned) };
            columns.push(Column { name: column.name.clone(), declared });
            let (a, b) = (of(0).counts(s[0]), of(1).counts(s[1]));
            counts.push(std::array::from_fn(|i| a[i] + b[i]));
        }
        Rows::headed(columns, counts)
    }

    fn line(&self, line: usize) -> Option<Line> { self.made.lines.get(line).copied() }
    pub fn sign(&self, line: usize) -> Option<Sign> { self.line(line).map(|l| l.sign) }

    fn side(&self, line: Line, column: usize, side: usize) -> Option<&Value> {
        let r = line.rows[side];
        if r == NONE { return None; }
        self.sides[side].rows.rows().get(r as usize)?.get(self.shared.get(column.checked_sub(1)?)?[side])
    }

    /// The value line `line` shows in `column`: the later one, or that of a row that is gone.
    pub(crate) fn value(&self, line: usize, column: usize) -> Option<&Value> {
        let l = self.line(line)?;
        if column == 0 { return self.signs.get(l.sign as usize); }
        self.side(l, column, 1).or_else(|| self.side(l, column, 0))
    }

    /// The earlier value of a cell that changed.
    pub(crate) fn was(&self, line: usize, column: usize) -> Option<&Value> {
        let l = self.line(line).filter(|l| l.sign == Sign::Changed)?;
        let (before, after) = (self.side(l, column, 0)?, self.side(l, column, 1)?);
        let under = self.wish.under.as_ref().map(|t| Value::Decimal(t.clone()));
        (!same(before, after) && !under.is_some_and(|u| near(before, after, &u))).then_some(before)
    }

    pub(crate) fn mark(&self, line: usize, column: usize) -> Mark {
        match self.sign(line) {
            Some(Sign::New) => Mark::Added,
            Some(Sign::Gone) => Mark::Deleted,
            Some(Sign::Changed) if self.was(line, column).is_some() => Mark::Edited,
            _ => Mark::None,
        }
    }

    /// The lines `view` shows, in its order.
    pub(crate) fn order(&self, view: &View) -> Vec<usize> {
        let wanted = |line: usize| self.sign(line).is_some_and(|s| self.show.map_or(s != Sign::Same, |w| w == s));
        view.order_of((0..self.made.lines.len()).filter(|&l| wanted(l)), self.shared.len() + 1, |l, c| self.value(l, c), |l, c| self.was(l, c))
    }

    fn name(&self, c: usize) -> &str { self.shared.get(c).and_then(|s| self.sides[1].rows.columns().get(s[1])).map_or("", |c| c.name.as_str()) }
    /// The columns rows are matched by, by name.
    pub(crate) fn key_names(&self) -> Vec<String> { self.made.key.iter().map(|c| self.name(*c).to_owned()).collect() }
    /// The columns both have, each with whether rows are matched by it.
    pub(crate) fn columns(&self) -> Vec<(String, bool)> { (0..self.shared.len()).map(|c| (self.name(c).to_owned(), self.made.key.contains(&c))).collect() }

    /// Whether `step` can be taken on it now, else why not.
    pub(crate) fn ready(&self, step: Step) -> Result<(), &'static str> {
        match step {
            Step::With => Err("This is a comparison: show one of its results first"),
            Step::Show(_) | Step::Next if self.made.lines.is_empty() => Err("There are no rows to show"),
            Step::Show(None) if self.show.is_none() => Err("Every difference is shown"),
            Step::Show(Some(s)) if self.count(s) == 0 => Err(match s { Sign::Changed => "No row changed", Sign::New => "No row is new", Sign::Gone => "No row is gone", Sign::Same => "No row is the same" }),
            Step::Match | Step::Under if self.working.is_some() => Err("They are being compared"),
            Step::Under if self.made.key.is_empty() => Err("Whole rows are compared: choose what rows are matched by first"),
            Step::Show(_) | Step::Next | Step::Match | Step::Under | Step::About => Ok(()),
        }
    }

    pub(crate) fn show(&mut self, step: Step) {
        self.show = match step {
            Step::Show(to) if to == self.show => None,
            Step::Show(to) => to,
            _ => {
                let all: Vec<Option<Sign>> = std::iter::once(None).chain(Sign::ALL.into_iter().filter(|s| self.count(*s) > 0).map(Some)).collect();
                let at = all.iter().position(|s| *s == self.show).unwrap_or_default();
                all.get((at + 1) % all.len()).copied().flatten()
            }
        };
    }

    /// Its tab's title: what was compared, or how the two differ where they are called the same.
    pub(crate) fn title(&self) -> String {
        let [a, b] = &self.sides;
        if a.title != b.title { return format!("± {} → {}", a.title, b.title); }
        if a.connection != b.connection { return format!("± {}: {} → {}", b.title, a.connection.1, b.connection.1); }
        format!("± {}", b.title)
    }

    /// Whether the two are the same in one word, with what that leaves out; else how many rows differ, in words.
    pub fn verdict(&self) -> String {
        if self.working.is_some() && self.made.lines.is_empty() { return format!("Comparing {} with {}…", plural(self.sides[0].rows.len(), "row", "rows"), plural(self.sides[1].rows.len(), "row", "rows")); }
        if self.alike() { return format!("Same: {}", plural(self.made.lines.len(), "row", "rows")); }
        Sign::ALL.into_iter().filter(|s| self.count(*s) > 0).map(|s| format!("{} {}", grouped(self.count(s)), s.word())).collect::<Vec<_>>().join(" · ")
    }

    /// The controls above its rows, the counts first.
    pub fn chips(&self) -> Vec<Chip> {
        let chip = |label: String, step: Option<Step>| Chip { label, command: step.map(crate::Command::Diff), on: false, mark: Mark::None };
        if self.working.is_some() && self.made.lines.is_empty() { return vec![chip(self.verdict(), None)]; }
        let mut chips = Vec::new();
        if self.alike() { chips.push(chip(self.verdict(), (!self.made.lines.is_empty()).then_some(Step::Show(Some(Sign::Same))))); }
        else {
            chips.extend(Sign::ALL.into_iter().filter(|s| self.count(*s) > 0).map(|s| Chip { label: format!("{} {}", grouped(self.count(s)), s.word()), command: Some(crate::Command::Diff(Step::Show(Some(s)))), on: self.show == Some(s),
                mark: match s { Sign::Changed => Mark::Edited, Sign::New => Mark::Added, Sign::Gone => Mark::Deleted, Sign::Same => Mark::None } }));
        }
        if self.partly() { chips.push(chip("Only the fetched rows".to_owned(), Some(Step::About))); }
        let left = self.left_out();
        if left.iter().any(|l| !l.is_empty()) { chips.push(chip(plural(left.iter().map(Vec::len).sum(), "column not compared", "columns not compared"), Some(Step::About))); }
        if self.made.twice > 0 { chips.push(chip(plural(self.made.twice, "key is there twice", "keys are there twice"), Some(Step::About))); }
        chips.push(chip(if self.working.is_some() { "Comparing…".to_owned() } else if self.made.key.is_empty() { "Whole rows matched".to_owned() } else { format!("Matched by {}", self.key_names().join(", ")) }, Some(Step::Match)));
        if !self.made.key.is_empty() { chips.push(chip(self.wish.under.as_ref().map_or_else(|| "Every difference counts".to_owned(), |u| format!("Under {u} ignored")), Some(Step::Under))); }
        chips
    }

    /// The columns only one of the two has, by side.
    fn left_out(&self) -> [Vec<&str>; 2] {
        [0, 1].map(|side| self.sides[side].rows.columns().iter().enumerate().filter(|(i, _)| !self.shared.iter().any(|s| s[side] == *i)).map(|(_, c)| c.name.as_str()).collect())
    }

    /// The line beside the tabs.
    pub(crate) fn summary(&self, shown: usize, filtered: bool) -> String {
        if self.working.is_some() { return self.verdict(); }
        if self.alike() && self.show.is_none() { return format!("{} · compared in {}", self.verdict(), seconds(self.took)); }
        let what = match self.show { None => plural(shown, "difference", "differences"), Some(s) => format!("{} {}", plural(shown, "row", "rows"), s.word()) };
        format!("{what}{} · compared in {}", if filtered { " shown by the filters" } else { "" }, seconds(self.took))
    }

    /// What was compared and what was not, as How It Was Compared shows it.
    pub(crate) fn pages(&self) -> Vec<Page> {
        let mut text = format!("{}\n", self.verdict());
        for (word, s) in ["Before", "After"].into_iter().zip(&self.sides) {
            let more = if s.rows.more || s.rows.cut { ": the database has more, not fetched and not compared" } else if s.rows.truncated { ": the most a result holds, the rest is not compared" } else { "" };
            text += &format!("\n{word}: {}\n  {} · ran {} · {}{more}\n", s.title, s.connection.1, crate::history::ago(s.ran.elapsed().as_secs()), plural(s.rows.len(), "row", "rows"));
        }
        text += &if self.made.key.is_empty() { "\nWhole rows are matched: a row is there or it is not, and how often counts.\n".to_owned() }
            else { format!("\nRows are matched by {}, wherever they are.\n", self.key_names().join(", ")) };
        if self.made.twice > 0 { text += &format!("{} more than once in one of them. Rows that are the same are matched first, the rest in order.\n", if self.made.twice == 1 { "1 key is there".to_owned() } else { format!("{} keys are there", grouped(self.made.twice)) }); }
        if let Some(under) = &self.wish.under { text += &format!("Numbers that differ by less than {under} are the same.\n"); }
        for (word, names) in ["before", "after"].into_iter().zip(self.left_out()) { if !names.is_empty() { text += &format!("Only in the one {word}, and not compared: {}.\n", names.join(", ")); } }
        let types: Vec<String> = self.shared.iter().filter_map(|s| {
            let (a, b) = (self.sides[0].rows.columns().get(s[0])?, self.sides[1].rows.columns().get(s[1])?);
            let (x, y) = (a.declared.as_ref()?, b.declared.as_ref()?);
            (x != y).then(|| format!("{} was {x} and is {y}", b.name))
        }).collect();
        if !types.is_empty() { text += &format!("Another type, which is no difference by itself: {}.\n", types.join("; ")); }
        let sql = |s: &Side| format!("{}\n", s.sql);
        vec![Page { label: "Comparison".into(), text, lang: Lang::Plain }, Page { label: "SQL Before".into(), text: sql(&self.sides[0]), lang: Lang::Sql }, Page { label: "SQL After".into(), text: sql(&self.sides[1]), lang: Lang::Sql }]
    }

    /// A changed cell in full for the value viewer: both values, and for numbers what is between them.
    pub(crate) fn viewed(&self, line: usize, column: usize, show: impl Fn(&Value) -> String) -> Option<String> {
        let (before, after) = (self.was(line, column)?, self.value(line, column)?);
        let gap = less(after, before).map_or(String::new(), |d| {
            let from = number(before).unwrap_or_default();
            // Of two floating-point numbers the digits both have, without the noise after them.
            let d = match d {
                Value::Real(r) => {
                    let whole = from.abs().max(number(after).unwrap_or_default().abs()).log10().floor().clamp(-300.0, 300.0) as i32 + 1;
                    Value::Real(format!("{r:.*}", usize::try_from(15 - whole).unwrap_or(0)).parse().unwrap_or(r))
                }
                exact => exact,
            };
            let by = number(&d).unwrap_or_default();
            let share = if from == 0.0 { String::new() } else { format!(" ({}{}%)", if by > 0.0 { "+" } else { "" }, crate::chart::short(by / from.abs() * 100.0)) };
            format!("\n\nDifference\n{}{}{share}", if by > 0.0 { "+" } else { "" }, d.display())
        });
        Some(format!("Before\n{}\n\nAfter\n{}{gap}", show(before), show(after)))
    }

    /// The lines `order` as a table to export: a column that changed somewhere has its earlier values beside it.
    pub(crate) fn table(&self, order: &[usize]) -> (Vec<String>, Vec<Vec<Value>>) {
        let moved: Vec<bool> = (0..=self.shared.len()).map(|c| order.iter().any(|&l| self.was(l, c).is_some())).collect();
        let mut names = vec!["change".to_owned()];
        for (c, _) in self.shared.iter().enumerate() {
            let name = self.name(c);
            if moved.get(c + 1) == Some(&true) { names.push(format!("{name} before")); names.push(format!("{name} after")); } else { names.push(name.to_owned()); }
        }
        let rows = order.iter().filter_map(|&l| {
            let line = self.line(l)?;
            let mut row = vec![Value::Text(line.sign.word().to_owned())];
            for c in 1..=self.shared.len() {
                if moved.get(c) == Some(&true) { for side in 0..2 { row.push(self.side(line, c, side).cloned().unwrap_or(Value::Null)); } }
                else { row.push(self.value(l, c).cloned().unwrap_or(Value::Null)); }
            }
            Some(row)
        }).collect();
        (names, rows)
    }

    /// Its results' rows, which it holds as long as it is there.
    pub(crate) fn holds(&self) -> impl Iterator<Item = &Arc<Rows>> { self.sides.iter().map(|s| &s.rows) }
}
