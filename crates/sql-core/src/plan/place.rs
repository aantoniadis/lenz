//! Finds the place in the statement of each step of its plan. A wrong mark is worse than none, so a step is marked only
//! when no other way to give the steps their places fits as well: not when it is merely the likely one.
//!
//! A step that reads a table is compared with the places that name that table, by the columns and values in its condition
//! and the columns it hands on. PostgreSQL's aliases rule places out but never decide: of two `o` it calls the first in
//! the text `o_1`. Then a join, a grouping, a sort and a subquery have their places by the reads under them.
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use super::sources::{Home, Level, Place, Role, Source, Sources};
use super::{Evidence, Shows, Spot, Step, StepKind};

/// The reads of one table past which none is placed: matching them takes the cube of their number.
const READS: usize = 48;
/// Far below any sum of fits, and far from where sums of it would overflow.
const NEVER: i64 = -1_000_000_000;
/// Another way less than this below the best is as good: one column of difference is not proof.
const CLOSE: i64 = 2;
const FAR: i64 = 1_000_000_000_000_000;

/// Gives `steps` their places in the statement `found` was read from.
pub(super) fn place(steps: &mut [Step], evidence: &mut [Evidence], found: &mut Sources) {
    found.count(&steps.iter().filter(|s| s.kind == StepKind::Cte).map(|s| s.detail.to_lowercase()).collect(), evidence.iter().any(|e| e.partial));
    let found = &*found;
    let children = children(steps);
    let units = units(steps, evidence, found);
    let within = within(steps);
    let mut of: Vec<Option<usize>> = vec![None; steps.len()];
    for (name, mine) in &units {
        let places: Vec<usize> = (0..found.places.len()).filter(|p| found.places.get(*p).is_some_and(|p| p.table == name.0 && p.cte.is_some() == name.1 && !p.opaque)).collect();
        // A view may read this table as well.
        let hidden = !name.1 && found.hidden.as_ref().is_none_or(|h| h.contains(&name.0));
        matched(steps, evidence, &within, found, &places, hidden, mine, &mut of);
    }
    // Those known by an alias alone, that several tables have.
    let mut lost: BTreeMap<String, Vec<Unit>> = BTreeMap::new();
    for (i, (s, e)) in steps.iter().zip(evidence.iter()).enumerate() { if let (true, Some(t)) = (e.lost, &s.table) { lost.entry(t.name.to_lowercase()).or_default().push(vec![i]); } }
    for (alias, mine) in &lost {
        let places: Vec<usize> = (0..found.places.len()).filter(|p| found.places.get(*p).is_some_and(|p| p.alias.as_deref().unwrap_or(&p.table) == alias)).collect();
        // It may be the rows of a query in FROM as well. And a common table expression carried out apart for one of its
        // names may be a part of the query around another.
        let hidden = places.iter().any(|p| found.places.get(*p).is_some_and(|p| p.cte.is_some())) || found.places.iter().any(|p| p.opaque) || found.levels.iter().any(|l| l.role == Role::Derived && l.name == *alias);
        matched(steps, evidence, &within, found, &places, hidden, mine, &mut of);
        for i in mine.iter().flatten() {
            let (Some(p), Some(s), Some(e)) = (of.get(*i).copied().flatten().and_then(|p| found.places.get(p)), steps.get_mut(*i), evidence.get_mut(*i)) else { continue };
            if let Some(t) = &mut s.table { (t.name, t.schema) = (p.table.clone(), p.schema.clone()); }
            e.cte = p.cte.map(|_| p.table.clone());
        }
    }
    let evidence = &*evidence;
    for (i, s) in steps.iter_mut().enumerate() {
        if s.kind != StepKind::Read || s.table.is_none() { continue; }
        s.spot = match of.get(i).copied().flatten().and_then(|p| found.places.get(p)) {
            Some(p) if p.outside => Spot::Outside,
            Some(p) => Spot::At(p.range.clone()),
            None if evidence.get(i).is_some_and(|e| e.lost) => Spot::Unsure,
            None if named(s, evidence.get(i), found) => Spot::Unsure,
            None if found.places.iter().any(|p| p.opaque) => Spot::Outside,
            None => Spot::Unsure,
        };
    }
    let scanned: BTreeSet<usize> = (0..found.places.len()).filter(|p| found.places.get(*p).is_some_and(|p| p.cte.is_some() && evidence.iter().any(|e| e.cte.as_deref() == Some(p.table.as_str())))).collect();
    let tree = Tree { steps: &*steps, children: &children, of: &of, found, scanned: &scanned };
    let reads: Vec<Option<BTreeSet<usize>>> = (0..tree.steps.len()).map(|i| tree.reads(i)).collect();
    let spots = tree.others(&reads);
    for (i, at) in spots { if let Some(s) = steps.get_mut(i) { s.spot = if at.is_empty() { Spot::Outside } else { Spot::At(at) }; } }
}

/// What each step is carried out in: the common table expression done once, and whether the plan calls it a subquery's
/// there. An `InitPlan` tells nothing: PostgreSQL finds a lone `max()` by one too.
fn within(steps: &[Step]) -> Vec<Home> {
    let mut out: Vec<Home> = Vec::with_capacity(steps.len());
    for s in steps {
        let mut home = s.parent.and_then(|p| out.get(p)).cloned().unwrap_or_default();
        if s.kind == StepKind::Cte { home = (Some(s.detail.to_lowercase()), false); }
        if s.kind == StepKind::Subquery && (s.name.starts_with("SubPlan") || s.name.contains("SUBQUERY")) { home.1 = true; }
        out.push(home);
    }
    out
}

fn children(steps: &[Step]) -> Vec<Vec<usize>> {
    let mut out = vec![Vec::new(); steps.len()];
    for (i, s) in steps.iter().enumerate() { if let Some(c) = s.parent.and_then(|p| out.get_mut(p)) { c.push(i); } }
    out
}

/// Whether the statement names the table that `s` reads.
fn named(s: &Step, e: Option<&Evidence>, found: &Sources) -> bool {
    s.table.as_ref().is_some_and(|t| found.places.iter().any(|p| p.table == t.name.to_lowercase() && p.cte.is_some() == e.is_some_and(|e| e.cte.is_some())))
}

/// The alias a step says, without the number PostgreSQL adds to one it met before.
pub(super) fn base(alias: &str) -> &str {
    match alias.rsplit_once('_') { Some((a, n)) if !a.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => a, _ => alias }
}
fn alias_fits(step: &Step, place: &Place) -> bool {
    let Some(alias) = step.table.as_ref().and_then(|t| t.alias.as_deref()) else { return true };
    let written = place.alias.as_deref().unwrap_or(&place.table);
    let alias = alias.to_lowercase();
    alias == written || base(&alias) == written
}

/// Steps that read one table in one place: a single one, or the partitions of a table.
type Unit = Vec<usize>;

/// The reads by the table they are of; with the partitions of a table together, as one read of it.
fn units(steps: &[Step], evidence: &[Evidence], found: &Sources) -> BTreeMap<(String, bool), Vec<Unit>> {
    let mut out: BTreeMap<(String, bool), Vec<Unit>> = BTreeMap::new();
    let mut families: Vec<(Option<usize>, String, &super::sources::Words, Unit)> = Vec::new();
    let opaque = found.places.iter().any(|p| p.opaque);
    for (i, (s, e)) in steps.iter().zip(evidence).enumerate() {
        let Some(t) = s.table.as_ref().filter(|_| s.kind == StepKind::Read && !e.lost) else { continue };
        if named(s, Some(e), found) { out.entry((t.name.to_lowercase(), e.cte.is_some())).or_default().push(vec![i]); continue; }
        let (Some(alias), None) = (t.alias.as_deref(), &e.cte) else { continue };
        let append = s.parent.filter(|p| steps.get(*p).is_some_and(|p| matches!(p.name.as_str(), "Append" | "Merge Append")));
        // Beside a view it could be one of that's tables, unless it is one of several under the same alias.
        if opaque && append.is_none() { continue; }
        let alias = base(alias).to_lowercase();
        match families.iter_mut().find(|(a, b, w, _)| append.is_some() && *a == append && *b == alias && **w == e.words) { Some(f) => f.3.push(i), None => families.push((append, alias, &e.words, vec![i])) }
    }
    for (_, _, _, unit) in families {
        let Some(first) = unit.first().and_then(|i| steps.get(*i)) else { continue };
        let mut tables = found.places.iter().filter(|p| p.cte.is_none() && !p.opaque && alias_fits(first, p)).map(|p| p.table.clone()).collect::<BTreeSet<_>>().into_iter();
        if let (Some(table), None) = (tables.next(), tables.next()) { out.entry((table, false)).or_default().push(unit); }
    }
    out
}

/// How well a step fits a place. `strange`: what the step says that the statement does not say of that place, nor of
/// anything a database could have moved to it.
#[derive(Clone, Copy, Debug)]
struct Fit { score: i64, strange: i64 }
const NONE: Fit = Fit { score: NEVER, strange: 1 };

fn fit(step: &Step, e: &Evidence, place: &Place) -> Fit {
    let schema = step.table.as_ref().and_then(|t| t.schema.as_deref()).map(str::to_lowercase);
    match (&schema, &place.schema) {
        (Some(s), Some(p)) if s != p => return NONE,
        _ => {}
    }
    if !alias_fits(step, place) || place.times == 0 { return NONE; }
    let count = |n: usize| i64::try_from(n).unwrap_or(1000);
    let (w, own, moved) = (&e.words, &place.filter, &place.moved);
    let (mut score, mut strange) = (0, 0);
    if !own.vague && !moved.vague { strange += count(w.values.iter().filter(|v| !own.values.contains(*v) && !moved.values.contains(*v)).count()); }
    // Of an index or a condition, a column that table does not have.
    if e.partial && place.has.as_ref().is_some_and(|h| !w.columns.is_subset(h)) { return NONE; }
    if place.exact { strange += count(w.columns.union(&e.joined).filter(|c| !place.columns.contains(*c)).count()); }
    let bounds = &e.bounds;
    score += 3 * count(own.values.iter().filter(|v| w.values.contains(*v) || bounds.values.contains(*v)).count()) - 3 * strange;
    if !w.vague { score -= 3 * count(own.values.iter().filter(|v| !w.values.contains(*v) && !bounds.values.contains(*v)).count()); }
    score += count(own.columns.intersection(&w.columns).count() + place.joined.intersection(if e.partial { &w.columns } else { &e.joined }).filter(|c| !e.partial || !own.columns.contains(*c)).count());
    if !e.partial { score -= count(own.columns.iter().filter(|c| !w.columns.contains(*c) && !bounds.columns.contains(*c)).count()); }
    if let Some(shown) = e.shown.as_ref().filter(|_| place.exact) {
        if shown.is_subset(&place.columns) { score -= count(place.needed.iter().filter(|c| !shown.contains(*c) && !w.columns.contains(*c) && !e.joined.contains(*c) && !bounds.columns.contains(*c)).count()); }
        // A scan that hands on nothing but what is needed cannot be of a place that never says that column.
        else if e.shows == Shows::Needed || e.shows == Shows::NeededOrAll && place.has.as_ref().is_some_and(|h| h != shown) { return NONE; }
    }
    Fit { score, strange }
}

/// Places the steps `units` in `of`, each in one of `places`; `hidden`: a view may read the same.
#[allow(clippy::too_many_arguments)]
fn matched(steps: &[Step], evidence: &[Evidence], within: &[Home], found: &Sources, places: &[usize], hidden: bool, units: &[Unit], of: &mut [Option<usize>]) {
    // Each place as often as it may be read.
    let seats: Vec<usize> = places.iter().flat_map(|p| std::iter::repeat_n(*p, found.places.get(*p).map_or(1, |p| p.times.min(units.len())))).collect();
    if units.len() > READS || seats.len() > READS { return; }
    let fits = |unit: &Unit, p: usize| match (found.places.get(p), unit.first().and_then(|i| Some((steps.get(*i)?, evidence.get(*i)?, within.get(*i)?)))) {
        (Some(place), Some((s, e, home))) if place.homes.iter().any(|h| h.0 == home.0 && (h.1 || !home.1)) => fit(s, e, place),
        _ => NONE,
    };
    let give = |i: &Unit, p: usize, of: &mut [Option<usize>]| for i in i { if let Some(o) = of.get_mut(*i) { *o = Some(p); } };
    // The only place that names it: every read of it is there, however many.
    if let ([p], false) = (places, hidden) {
        for u in units { if fits(u, *p).score != NEVER { give(u, *p, of); } }
        return;
    }
    // One of them could be a view's, of which nothing is known.
    if hidden { return; }
    // With a read left out as not needed the best fit proves nothing: only one that can be of no other place is placed.
    // Nor where SQLite, which says little of each, carries out a part of the statement more than once.
    let partial = units.iter().flatten().any(|i| evidence.get(*i).is_some_and(|e| e.partial));
    if units.len() < seats.len() || partial && units.len() > seats.len() {
        for u in units {
            let mut can = places.iter().filter(|p| fits(u, **p).strange == 0);
            if let (Some(p), None) = (can.next(), can.next()) { give(u, *p, of); }
        }
        return;
    }
    // Rows: the reads. Columns: the seats, then for each read not to be placed, far below any fit but for a view's.
    let none = -1000;
    let weights: Vec<Vec<i64>> = units.iter().map(|u| seats.iter().map(|p| fits(u, *p).score).chain(std::iter::repeat_n(none, units.len())).collect()).collect();
    let (best, chosen) = assign(&weights);
    for (i, (unit, seat)) in units.iter().zip(&chosen).enumerate() {
        let Some(place) = seats.get(*seat).copied() else { continue };
        // Without this place for it, is another way as good?
        let mut without = weights.clone();
        if let Some(row) = without.get_mut(i) { for (w, p) in row.iter_mut().zip(&seats) { if *p == place { *w = NEVER; } } }
        if assign(&without).0 + CLOSE <= best { give(unit, place, of); }
    }
}

/// The assignment of every row to a column of its own with the most weight: its sum and each row's column (the Hungarian
/// method). There are at least as many columns as rows.
fn assign(weights: &[Vec<i64>]) -> (i64, Vec<usize>) {
    let (n, m) = (weights.len(), weights.first().map_or(0, Vec::len));
    let cost = |i: usize, j: usize| weights.get(i).and_then(|r| r.get(j)).map_or(-NEVER, |w| -*w);
    let at = |v: &[i64], i: usize| v.get(i).copied().unwrap_or(0);
    let (mut u, mut v, mut row, mut way) = (vec![0i64; n + 1], vec![0i64; m + 1], vec![0usize; m + 1], vec![0usize; m + 1]);
    for i in 1..=n {
        if let Some(r) = row.first_mut() { *r = i; }
        let (mut j0, mut least, mut used) = (0, vec![FAR; m + 1], vec![false; m + 1]);
        loop {
            if let Some(u) = used.get_mut(j0) { *u = true; }
            let i0 = row.get(j0).copied().unwrap_or(0);
            let (mut delta, mut j1) = (FAR, 0);
            for j in 1..=m {
                if used.get(j) == Some(&true) { continue; }
                let c = cost(i0.wrapping_sub(1), j - 1) - at(&u, i0) - at(&v, j);
                if c < at(&least, j) && let (Some(l), Some(w)) = (least.get_mut(j), way.get_mut(j)) { (*l, *w) = (c, j0); }
                if at(&least, j) < delta { (delta, j1) = (at(&least, j), j); }
            }
            for j in 0..=m {
                if used.get(j) == Some(&true) {
                    if let Some(x) = row.get(j).and_then(|r| u.get_mut(*r)) { *x += delta; }
                    if let Some(x) = v.get_mut(j) { *x -= delta; }
                } else if let Some(l) = least.get_mut(j) { *l -= delta; }
            }
            j0 = j1;
            if row.get(j0).copied().unwrap_or(0) == 0 || j0 == 0 { break; }
        }
        while j0 != 0 {
            let j1 = way.get(j0).copied().unwrap_or(0);
            let r = row.get(j1).copied().unwrap_or(0);
            if let Some(x) = row.get_mut(j0) { *x = r; }
            j0 = j1;
        }
    }
    let mut chosen = vec![usize::MAX; n];
    for (j, r) in row.iter().enumerate().skip(1) { if let Some(c) = r.checked_sub(1).and_then(|r| chosen.get_mut(r)) { *c = j - 1; } }
    let sum = chosen.iter().enumerate().map(|(i, j)| weights.get(i).and_then(|r| r.get(*j)).copied().unwrap_or(NEVER)).sum();
    (sum, chosen)
}

/// The steps with their reads placed: what the places of the others are found by.
struct Tree<'a> { steps: &'a [Step], children: &'a [Vec<usize>], of: &'a [Option<usize>], found: &'a Sources, scanned: &'a BTreeSet<usize> }

impl Tree<'_> {
    fn step(&self, i: usize) -> Option<&Step> { self.steps.get(i) }

    /// The places read under step `i`, what is carried out apart from it left out; `None` when one of them has no
    /// known place.
    fn reads(&self, i: usize) -> Option<BTreeSet<usize>> {
        let s = self.step(i)?;
        let mut out = BTreeSet::new();
        if s.kind == StepKind::Read && s.table.is_some() && (s.spot != Spot::Outside || self.of.get(i).copied().flatten().is_some()) {
            // A function's rows are no table's; the parser's places leave them out too.
            if !s.name.contains("Function") { out.insert(self.of.get(i).copied().flatten()?); }
        } else if s.kind == StepKind::Read && s.name.contains("CTE") { return None; }
        for c in self.children.get(i)? { if !self.step(*c)?.aside { out.extend(self.reads(*c)?); } }
        Some(out)
    }

    /// The places query `q` reads: those it must, and with `all` those in its subqueries too, which a database may read
    /// apart. `known` keeps each query's, as one may be named many times.
    fn of_level(&self, q: usize, all: bool, known: &mut Vec<Option<BTreeSet<usize>>>) -> BTreeSet<usize> {
        match known.get(q) { Some(Some(set)) => return set.clone(), Some(None) => {} None => return BTreeSet::new() }
        // One that names itself has nothing more by that.
        if let Some(k) = known.get_mut(q) { *k = Some(BTreeSet::new()); }
        let mut out = BTreeSet::new();
        if let Some(level) = self.found.levels.get(q) {
            for s in &level.reads { out.extend(self.of_source(*s, all, known)); }
            if all { for q in &level.inside { out.extend(self.of_level(*q, true, known)); } }
        }
        if let Some(k) = known.get_mut(q) { *k = Some(out.clone()); }
        out
    }
    fn of_source(&self, s: Source, all: bool, known: &mut Vec<Option<BTreeSet<usize>>>) -> BTreeSet<usize> {
        match s {
            Source::Query(q) => self.of_level(q, all, known),
            Source::Place(p) => match self.found.places.get(p) {
                Some(place) if place.opaque => BTreeSet::new(),
                Some(Place { cte: Some(q), .. }) if !self.scanned.contains(&p) => self.of_level(*q, all, known),
                _ => BTreeSet::from([p]),
            },
        }
    }

    /// How deep query `q` is in the statement; a common table expression is under the deepest that names it.
    fn depth(&self, q: usize, known: &mut Vec<Option<usize>>) -> usize {
        if let Some(Some(d)) = known.get(q) { return *d; }
        let Some(l) = self.found.levels.get(q) else { return 0 };
        if let Some(k) = known.get_mut(q) { *k = Some(0); }
        let depth = match l.role {
            Role::Whole => 0,
            Role::Cte => 1 + self.found.places.iter().filter(|p| p.cte == Some(q) && p.query != q).map(|p| self.depth(p.query, known)).max().unwrap_or(0),
            Role::Derived | Role::Expression => 1 + l.around.map_or(0, |a| self.depth(a, known)),
        };
        if let Some(k) = known.get_mut(q) { *k = Some(depth); }
        depth
    }

    /// The places of the steps that do not read.
    fn others(&self, reads: &[Option<BTreeSet<usize>>]) -> Vec<(usize, Range<usize>)> {
        let mut out: BTreeMap<usize, Range<usize>> = BTreeMap::new();
        let n = self.found.levels.len();
        let (mut must, mut may, mut deep) = (vec![None; n], vec![None; n], vec![None; n]);
        let levels: Vec<(usize, &Level, BTreeSet<usize>, BTreeSet<usize>)> = self.found.levels.iter().enumerate().map(|(q, l)| (q, l, self.of_level(q, false, &mut must), self.of_level(q, true, &mut may))).collect();
        let fits = |set: &BTreeSet<usize>, must: &BTreeSet<usize>, may: &BTreeSet<usize>| !set.is_empty() && must.is_subset(set) && set.is_subset(may);
        // The one query in an expression that reads just these.
        let expression = |set: &BTreeSet<usize>, beside: Option<&BTreeSet<usize>>| {
            // Joined, it is joined to what the query around it reads.
            let joined = |l: &Level| beside.is_none_or(|b| l.around.and_then(|a| levels.get(a)).is_some_and(|a| !b.is_disjoint(&a.2)));
            let mut all = levels.iter().filter(|(_, l, must, may)| l.role == Role::Expression && fits(set, must, may) && joined(l));
            match (all.next(), all.next()) { (Some(l), None) => Some(l.1.range.clone()), _ => None }
        };
        let links = self.found.links.iter().map(|l| {
            let of = l.of.iter().filter(|s| Some(**s) != l.right).map(|s| self.of_source(*s, false, &mut must)).collect();
            (&l.range, l.right.map(|r| self.of_source(r, false, &mut must)), of)
        }).collect::<Vec<(_, _, Vec<_>)>>();
        for (i, s) in self.steps.iter().enumerate() {
            match s.kind {
                StepKind::Subquery => if let Some(at) = reads.get(i).and_then(Option::as_ref).and_then(|r| expression(r, None)) { out.insert(i, at); },
                StepKind::Cte => {
                    let mut named = self.found.levels.iter().zip(0..).filter(|(l, q)| l.role == Role::Cte && self.found.places.iter().any(|p| p.cte == Some(*q) && p.table == s.detail.to_lowercase()));
                    if let (Some((l, _)), None) = (named.next(), named.next()) { out.insert(i, l.range.clone()); }
                }
                StepKind::Write => if let (Some((name, at)), true) = (&self.found.target, s.parent.is_none_or(|p| self.step(p).is_some_and(|p| p.kind != StepKind::Write)))
                    && s.table.as_ref().is_none_or(|t| t.name.to_lowercase() == *name) { out.insert(i, at.clone()); },
                StepKind::Join => {
                    let sides: Vec<&BTreeSet<usize>> = self.children.get(i).into_iter().flatten().filter(|c| self.step(**c).is_some_and(|c| !c.aside)).filter_map(|c| reads.get(*c)?.as_ref()).collect();
                    let [a, b] = sides.as_slice() else { continue };
                    // What a subquery reads, joined to what is outside it.
                    let sub = |side: &BTreeSet<usize>, other: &BTreeSet<usize>| expression(side, Some(other)).filter(|_| side.is_disjoint(other));
                    if let Some(at) = sub(b, a).or_else(|| sub(a, b)) { out.insert(i, at); continue; }
                    let joins = |right: &BTreeSet<usize>, other: &BTreeSet<usize>, x: &BTreeSet<usize>, y: &BTreeSet<usize>| !right.is_empty() && right.is_subset(x) && !other.is_disjoint(y);
                    let mut all = links.iter().filter(|(_, right, of)| match right {
                        Some(r) => of.iter().any(|o| joins(r, o, a, b) || joins(r, o, b, a)),
                        None => of.iter().enumerate().any(|(i, o)| of.iter().skip(i + 1).any(|p| joins(o, p, a, b) || joins(o, p, b, a))),
                    });
                    // Conditions in a WHERE may be several; a JOIN's own place comes before them.
                    let first = all.next();
                    if let (Some(l), None) = (first, all.next()) { out.insert(i, l.0.clone()); }
                }
                _ => {}
            }
        }
        type Clauses = fn(&Level) -> Vec<Range<usize>>;
        let clauses: [(StepKind, Clauses); 4] = [
            (StepKind::Group, |l| l.group.iter().chain(&l.distinct).cloned().collect()),
            (StepKind::Window, |l| l.windows.clone()),
            (StepKind::Sort, |l| l.order.iter().cloned().collect()),
            (StepKind::Limit, |l| l.limit.iter().cloned().collect()),
        ];
        for (kind, clause) in clauses {
            // Steps that do the same over the same reads, the deepest first.
            let mut alike: BTreeMap<Vec<usize>, Vec<usize>> = BTreeMap::new();
            for (i, s) in self.steps.iter().enumerate().rev() {
                if s.kind != kind || s.name == "Aggregate" && s.detail.is_empty() || s.name.starts_with("UNGROUPED") || kind == StepKind::Group && s.quiet || self.helps(i) { continue; }
                if let Some(Some(set)) = reads.get(i) && !set.is_empty() { alike.entry(set.iter().copied().collect()).or_default().push(i); }
            }
            for (set, steps) in alike {
                let set: BTreeSet<usize> = set.into_iter().collect();
                let mut of: Vec<(usize, Vec<Range<usize>>)> = levels.iter().filter(|(_, l, must, may)| fits(&set, must, may) && !clause(l).is_empty()).map(|(q, l, ..)| (self.depth(*q, &mut deep), clause(l))).collect();
                of.sort_by_key(|o| std::cmp::Reverse(o.0));
                // Two at one depth are beside each other: which is whose cannot be told.
                if of.windows(2).any(|w| matches!(w, [a, b] if a.0 == b.0)) { continue; }
                let all: Vec<Range<usize>> = of.into_iter().flat_map(|o| o.1).collect();
                if all.len() == steps.len() && steps.windows(2).all(|w| matches!(w, [a, b] if self.above(*b, *a))) { out.extend(steps.into_iter().zip(all)); }
            }
        }
        // A sort made for the join or grouping above it is part of that.
        for (i, s) in self.steps.iter().enumerate() {
            if s.kind == StepKind::Sort && self.helps(i) && let Some(at) = self.spoken(i).and_then(|p| out.get(&p)).cloned() { out.insert(i, at); }
        }
        out.into_iter().collect()
    }

    /// The first step above `i` that is not merely passing rows on.
    fn spoken(&self, i: usize) -> Option<usize> {
        let mut at = self.step(i)?.parent;
        while let Some(p) = at.and_then(|p| self.step(p)) && p.quiet && p.kind == StepKind::Other { at = p.parent; }
        at
    }
    /// Whether step `i` sorts for the step above it: PostgreSQL does for joins, groupings and windows.
    fn helps(&self, i: usize) -> bool {
        self.step(i).is_some_and(|s| s.name.ends_with("Sort")) && self.spoken(i).and_then(|p| self.step(p)).is_some_and(|p| matches!(p.kind, StepKind::Join | StepKind::Group | StepKind::Window) || p.name == "Merge Append")
    }
    fn above(&self, up: usize, i: usize) -> bool {
        let mut at = self.step(i).and_then(|s| s.parent);
        while let Some(p) = at { if p == up { return true; } at = self.step(p).and_then(|s| s.parent); }
        false
    }
}
