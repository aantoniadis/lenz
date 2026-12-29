//! Where a statement names its tables, joins and clauses: what the steps of its plan are matched to. The full parser
//! reads the statement; it says where names stand but not where `GROUP BY` does, so the clauses come from the tokens of
//! their own `SELECT`.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::{ControlFlow, Range};

use code_core::sql_metadata::Catalog;
use sqlparser::ast::{
    BinaryOperator, Expr, FromTable, GroupByExpr, Ident, InTarget, JoinConstraint, JoinOperator, ObjectName, Query, Select, SelectItem,
    SelectItemQualifiedWildcardKind, SetExpr, Spanned, Statement, TableFactor, TableObject, TableWithJoins, UpdateTableFromKind, Value, Visit, Visitor,
};
use sqlparser::parser::Parser;
use sqlparser::tokenizer::{Token, Tokenizer};

use crate::connections::Kind;
use crate::split::{dialect, offset};

/// The places of one table or of a common table expression's name in a `FROM`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// Its name in the statement, with its schema if written.
    pub range: Range<usize>,
    /// The table's name in lower case, without its schema.
    pub table: String,
    pub schema: Option<String>,
    pub alias: Option<String>,
    /// The query a common table expression's name stands for.
    pub cte: Option<usize>,
    /// Not a table the catalog knows, but a view or nothing known: other tables are read in its place.
    pub opaque: bool,
    /// It stands in a view's definition and not in the statement: its range is empty.
    pub outside: bool,
    /// The columns the table has, when known.
    pub has: Option<BTreeSet<String>>,
    /// The columns the statement uses of it, and whether that is all of them.
    pub columns: BTreeSet<String>,
    pub exact: bool,
    /// Those it cannot do without: a database leaves out what nothing uses.
    pub needed: BTreeSet<String>,
    /// The columns and values of the conditions that speak only of it, and the columns of those that join it.
    pub filter: Words,
    pub joined: BTreeSet<String>,
    /// What a database may move to it from conditions elsewhere: on the output of a query around it, or on a column
    /// that is equal to one of its own.
    pub moved: Words,
    /// The query whose `FROM` it stands in, and how often that may be carried out: a common table expression as often as it is named.
    pub query: usize,
    pub times: usize,
    pub homes: BTreeSet<Home>,
}

/// What conditions say: their columns, and their values each with the column it is said of, in lower case.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words {
    pub columns: BTreeSet<String>,
    pub values: BTreeSet<String>,
    /// It has a placeholder, whose value is not known here.
    pub vague: bool,
}
impl Words {
    /// Adds one condition's `columns` and `values`.
    pub(super) fn add(&mut self, columns: &BTreeSet<String>, values: &BTreeSet<String>) {
        self.columns.extend(columns.iter().cloned());
        self.values.extend(columns.iter().flat_map(|c| values.iter().map(move |v| format!("{c} {v}"))));
    }
}

/// A common table expression carried out once, and whether an expression's query is around it there.
pub type Home = (Option<String>, bool);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role { Whole, Cte, Derived, Expression }

/// One query of the statement: the whole, a common table expression's, one in `FROM` or one in an expression.
#[derive(Clone, Debug)]
pub struct Level {
    pub role: Role,
    /// The query it stands in.
    pub around: Option<usize>,
    /// Its parentheses, or a common table expression's name; and that name, or its alias, in lower case.
    pub name: String,
    pub range: Range<usize>,
    /// What its `FROM`s name, and the places in its subqueries, which a database may read there too.
    pub reads: Vec<Source>,
    pub inside: Vec<usize>,
    pub group: Option<Range<usize>>,
    pub distinct: Option<Range<usize>>,
    pub windows: Vec<Range<usize>>,
    pub order: Option<Range<usize>>,
    pub limit: Option<Range<usize>>,
    /// The names its columns are given beside its own, and the byte its first `SELECT` starts at.
    pub columns: Vec<String>,
    pub starts: Option<usize>,
}

/// One thing a `FROM` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source { Place(usize), Query(usize) }

/// A condition that joins: where it stands, what it speaks of and, for a `JOIN`'s, what that joins to the rest.
#[derive(Clone, Debug)]
pub struct Link { pub range: Range<usize>, pub of: Vec<Source>, pub right: Option<Source> }

#[derive(Clone, Debug, Default)]
pub struct Sources {
    pub places: Vec<Place>,
    pub levels: Vec<Level>,
    pub links: Vec<Link>,
    /// The tables read by more than its places, in lower case: by the views it names, or named outside a `FROM` as
    /// `x IN t` does; `None`: any.
    pub hidden: Option<BTreeSet<String>>,
    /// The table a write changes.
    pub target: Option<(String, Range<usize>)>,
}

impl Sources {
    /// Counts how often each place may be read: as often as the statement names the common table expressions around it,
    /// but for those carried out `once` for all. `both`: SQLite carries one out for one of its names and makes it a part of
    /// the query around another.
    pub fn count(&mut self, once: &BTreeSet<String>, both: bool) {
        let mut times = vec![None; self.levels.len()];
        for q in 0..times.len() { self.times(q, once, both, &mut times); }
        let mut homes = vec![None; self.levels.len()];
        for q in 0..homes.len() { self.homes(q, once, both, &mut homes); }
        for p in &mut self.places {
            p.times = times.get(p.query).copied().flatten().unwrap_or(1);
            p.homes = homes.get(p.query).cloned().flatten().unwrap_or_default();
        }
    }
    /// What query `q` can be carried out in: the common table expression done once for all, or none, and whether it is
    /// then in an expression's query.
    fn homes(&self, q: usize, once: &BTreeSet<String>, both: bool, known: &mut Vec<Option<BTreeSet<Home>>>) -> BTreeSet<Home> {
        if let Some(Some(h)) = known.get(q) { return h.clone(); }
        let Some(level) = self.levels.get(q) else { return BTreeSet::new() };
        if let Some(k) = known.get_mut(q) { *k = Some(BTreeSet::new()); }
        let mut around = |q| self.homes(q, once, both, known);
        let h: BTreeSet<Home> = match level.role {
            Role::Whole => BTreeSet::from([(None, false)]),
            Role::Cte => {
                let own = once.contains(&level.name).then(|| (Some(level.name.clone()), false));
                let uses = self.places.iter().filter(|p| p.cte == Some(q) && p.query != q && (both || own.is_none())).flat_map(|p| around(p.query)).collect::<Vec<_>>();
                own.into_iter().chain(uses).collect()
            }
            Role::Derived => level.around.map(around).unwrap_or_default(),
            Role::Expression => level.around.map(around).unwrap_or_default().into_iter().map(|h| (h.0, true)).collect(),
        };
        if let Some(k) = known.get_mut(q) { *k = Some(h.clone()); }
        h
    }
    fn times(&self, q: usize, once: &BTreeSet<String>, both: bool, known: &mut Vec<Option<usize>>) -> usize {
        if let Some(Some(n)) = known.get(q) { return *n; }
        let Some(level) = self.levels.get(q) else { return 1 };
        // One that names itself counts once for that.
        if let Some(k) = known.get_mut(q) { *k = Some(1); }
        let n = match level.role {
            Role::Whole => 1,
            Role::Cte if !both && once.contains(&level.name) => 1,
            // One never named is not carried out.
            Role::Cte => self.places.iter().filter(|p| p.cte == Some(q) && p.query != q).map(|p| self.times(p.query, once, both, known)).fold(usize::from(once.contains(&level.name)), usize::saturating_add).min(64),
            Role::Derived | Role::Expression => level.around.map_or(1, |o| self.times(o, once, both, known)),
        };
        if let Some(k) = known.get_mut(q) { *k = Some(n); }
        n
    }
}

/// Reads `sql`; `None` when the parser cannot. A view it names is read as the query `views` says it stands for.
pub fn sources(sql: &str, kind: Kind, catalog: Option<&Catalog>, views: &[(String, String)]) -> Option<Sources> {
    let mut whole = Spread(vec![(sql.to_owned(), Some(0))]);
    let mut found = once(&whole, kind, catalog, views)?;
    for _ in 0..8 {
        let text = whole.text();
        let mut named: Vec<(Range<usize>, String)> = found.places.iter().filter(|p| p.opaque).filter_map(|p| Some((p.range.clone(), written(p, views, kind)?))).collect();
        named.sort_by_key(|n| std::cmp::Reverse(n.0.start));
        if named.is_empty() || text.len() > 256 * 1024 { break; }
        let mut next = whole.clone();
        for (at, query) in named { next.replace(at, query); }
        // A definition the parser cannot read leaves the view as it is: what it reads is then told by its words.
        let Some(more) = once(&next, kind, catalog, views) else { break };
        (whole, found) = (next, more);
    }
    let back = |r: &mut Range<usize>| *r = whole.back(r);
    for p in &mut found.places { back(&mut p.range); p.outside = p.range.is_empty(); }
    for l in &mut found.levels {
        if l.role != Role::Whole { back(&mut l.range); }
        for r in l.group.iter_mut().chain(&mut l.distinct).chain(&mut l.windows).chain(&mut l.order).chain(&mut l.limit) { back(r); }
    }
    for l in &mut found.links { back(&mut l.range); }
    if let Some((_, r)) = &mut found.target { back(r); }
    Some(found)
}

/// The query a view's place stands for, as a query in a `FROM` is written.
fn written(p: &Place, views: &[(String, String)], kind: Kind) -> Option<String> {
    let (_, text) = views.iter().find(|(n, _)| last(n) == p.table && p.schema.as_ref().is_none_or(|s| !n.contains('.') || n.to_lowercase().trim_matches('"').starts_with(s.as_str())))?;
    let tokens = Tokens::read(text, kind)?;
    let first = tokens.word(0)?;
    // SQLite and DuckDB keep the CREATE VIEW; what follows its AS is the query, after the names of its columns.
    let (from, columns) = if first == "CREATE" {
        let i = (1..tokens.list.len()).find(|i| tokens.word(*i).as_deref() == Some("AS") && tokens.list.get(*i).is_some_and(|t| t.2 == 0))?;
        let open = tokens.list.iter().take(i).find(|t| t.0 == Token::LParen).map(|t| t.1.start);
        let close = tokens.list.iter().take(i).rfind(|t| t.0 == Token::RParen).map(|t| t.1.end);
        (tokens.list.get(i + 1)?.1.start, open.zip(close).and_then(|(a, b)| text.get(a..b)).unwrap_or_default())
    } else { (0, "") };
    let query = text.get(from..)?.trim().trim_end_matches(';');
    // Its alias, or its own name, follows; on lines of their own, as a comment may end the definition.
    Some(match (&p.alias, columns) { (Some(_), "") => format!("(\n{query}\n)"), (Some(_), _) => return None, (None, c) => format!("(\n{query}\n) AS \"{}\"{c}", p.table) })
}

/// A text made of the statement's own parts and of others put between them.
#[derive(Clone)]
struct Spread(Vec<(String, Option<usize>)>);
impl Spread {
    fn text(&self) -> String { self.0.iter().map(|p| p.0.as_str()).collect() }
    /// Puts `text` in the place of the bytes `at`.
    fn replace(&mut self, at: Range<usize>, text: String) {
        let (mut out, mut start, mut text) = (Vec::new(), 0, Some(text));
        for (part, old) in std::mem::take(&mut self.0) {
            let end = start + part.len();
            let cut = |r: Range<usize>| part.get(r.clone()).filter(|p| !p.is_empty()).map(|p| (p.to_owned(), old.map(|o| o + r.start)));
            if at.start >= end || at.end <= start { out.push((part, old)); start = end; continue; }
            out.extend(cut(0..at.start.saturating_sub(start)));
            if let Some(text) = text.take() { out.push((text, None)); }
            out.extend(cut((at.end - start).min(part.len())..part.len()));
            start = end;
        }
        self.0 = out;
    }
    /// Which part byte `at` is in, and whether that was put in.
    fn part(&self, at: usize) -> Option<usize> {
        let mut start = 0;
        self.0.iter().position(|(part, _)| { start += part.len(); at < start }).filter(|i| self.0.get(*i).is_some_and(|p| p.1.is_none()))
    }
    /// Where the bytes `r` are in the statement; empty when they begin or end in what was put in.
    fn back(&self, r: &Range<usize>) -> Range<usize> {
        let one = |at: usize| {
            let mut start = 0;
            for (part, old) in &self.0 { if at < start + part.len() { return old.map(|o| o + at - start); } start += part.len(); }
            None
        };
        match (one(r.start), r.end.checked_sub(1).and_then(one)) { (Some(a), Some(b)) if a <= b => a..b + 1, _ => 0..0 }
    }
}

fn once(whole: &Spread, kind: Kind, catalog: Option<&Catalog>, views: &[(String, String)]) -> Option<Sources> {
    let sql = &whole.text();
    let tokens = Tokens::read(sql, kind)?;
    let parse = |sql: &str| Parser::new(dialect(kind)).try_with_sql(sql).ok()?.parse_statements().ok();
    let parsed = parse(sql).or_else(|| parse(&tokens.without_materialized(sql)?))?;
    let [statement] = parsed.as_slice() else { return None };
    let mut walk = Walk { tokens: &tokens, whole, scopes: Vec::new(), queries: Vec::new(), roles: HashMap::new(), stack: Vec::new(), conditions: Vec::new(), links: Vec::new(), equal: Vec::new(), uses: Vec::new(), relations: Vec::new(), places: Vec::new(), target: None };
    walk.statement(statement);
    let _ = Visit::visit(statement, &mut walk);
    let names = std::mem::take(&mut walk.relations);
    let mut found = walk.finish(catalog);
    let mut named = names;
    for p in &found.places { if let Some(i) = named.iter().position(|n| *n == p.table) { named.swap_remove(i); } }
    if let (Statement::Insert(_), Some((target, _))) = (statement, &found.target) && let Some(i) = named.iter().position(|n| n == target) { named.swap_remove(i); }
    found.hidden = hidden(&found.places, views).map(|mut h| { h.extend(named); h });
    Some(found)
}

/// The last part of a table's name, without its quotes.
fn last(name: &str) -> String { name.rsplit('.').next().unwrap_or_default().trim_matches('"').to_lowercase() }

/// The tables that the views among `places` read, through other views too, from the words of the views' definitions: a
/// word that is no table does no harm. `None` when a definition is not at hand.
fn hidden(places: &[Place], views: &[(String, String)]) -> Option<BTreeSet<String>> {
    let mut todo: Vec<String> = places.iter().filter(|p| p.opaque).map(|p| p.table.clone()).collect();
    let (mut seen, mut out) = (BTreeSet::new(), BTreeSet::new());
    while let Some(view) = todo.pop() {
        if !seen.insert(view.clone()) { continue; }
        let mut known = false;
        for (_, text) in views.iter().filter(|(n, _)| last(n) == view) {
            known = true;
            for word in text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != ' ').flat_map(|quoted| std::iter::once(quoted).chain(quoted.split(' '))).map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()) {
                if views.iter().any(|(n, _)| last(n) == word) { todo.push(word.clone()); }
                out.insert(word);
            }
        }
        if !known { return None; }
    }
    Some(out)
}

/// The statement's tokens with their byte ranges and depth of parentheses: these have the depth of what is around them.
struct Tokens { list: Vec<(Token, Range<usize>, usize)>, starts: Vec<usize>, text: String }

impl Tokens {
    /// `sql` with blanks for the `[NOT] MATERIALIZED` of its common table expressions, which the parser knows of
    /// PostgreSQL only.
    fn without_materialized(&self, sql: &str) -> Option<String> {
        let mut out = sql.to_owned();
        for i in (0..self.list.len()).filter(|i| self.word(*i).as_deref() == Some("MATERIALIZED")) {
            let not = i.checked_sub(1).filter(|n| self.word(*n).as_deref() == Some("NOT"));
            if not.unwrap_or(i).checked_sub(1).and_then(|a| self.word(a)).as_deref() != Some("AS") { continue; }
            for i in not.into_iter().chain([i]) { if let Some((_, r, _)) = self.list.get(i) { out.replace_range(r.clone(), &" ".repeat(r.len())); } }
        }
        (out != sql).then_some(out)
    }
    fn read(sql: &str, kind: Kind) -> Option<Self> {
        let starts: Vec<usize> = std::iter::once(0).chain(sql.match_indices('\n').map(|(at, _)| at + 1)).collect();
        let (mut depth, mut list) = (0usize, Vec::new());
        for t in Tokenizer::new(dialect(kind), sql).tokenize_with_location().ok()? {
            if matches!(t.token, Token::Whitespace(_) | Token::EOF) { continue; }
            let range = offset(sql, &starts, t.span.start.line, t.span.start.column)?..offset(sql, &starts, t.span.end.line, t.span.end.column)?;
            if t.token == Token::RParen { depth = depth.saturating_sub(1); }
            let at = depth;
            if t.token == Token::LParen { depth += 1; }
            list.push((t.token, range, at));
        }
        Some(Self { list, starts, text: sql.to_owned() })
    }

    /// The byte range of what the parser says stands at `span`.
    fn range(&self, span: sqlparser::tokenizer::Span) -> Option<Range<usize>> {
        let r = offset(&self.text, &self.starts, span.start.line, span.start.column)?..offset(&self.text, &self.starts, span.end.line, span.end.column)?;
        (r.start < r.end).then_some(r)
    }

    /// The token that starts at byte `at`, or the last before it.
    fn index(&self, at: usize) -> usize { self.list.partition_point(|(_, r, _)| r.start <= at).saturating_sub(1) }

    fn word(&self, i: usize) -> Option<String> {
        match self.list.get(i) { Some((Token::Word(w), ..)) if w.quote_style.is_none() => Some(w.value.to_ascii_uppercase()), _ => None }
    }

    /// Whether the word at `i` starts another clause, so the one before it ends there.
    fn ends(&self, i: usize) -> bool {
        let next = self.list.get(i + 1).map(|t| &t.0);
        match self.word(i).as_deref() {
            Some("WHERE" | "GROUP" | "HAVING" | "WINDOW" | "QUALIFY" | "ORDER" | "LIMIT" | "OFFSET" | "FETCH" | "FOR" | "UNION" | "INTERSECT" | "EXCEPT" | "JOIN" | "INNER"
                | "CROSS" | "FULL" | "NATURAL" | "RETURNING" | "ON" | "USING" | "FROM") => true,
            // Also functions.
            Some("LEFT" | "RIGHT") => next != Some(&Token::LParen),
            _ => false,
        }
    }

    /// The clause that starts with token `i`: to the next one of the same depth, or the parenthesis around it.
    fn clause(&self, i: usize, skip: usize) -> Range<usize> {
        let (start, depth) = self.list.get(i).map_or((0, 0), |t| (t.1.start, t.2));
        let mut end = self.list.get(i).map_or(0, |t| t.1.end);
        for (j, (token, range, d)) in self.list.iter().enumerate().skip(i + 1) {
            if *d < depth || *d == depth && (*token == Token::SemiColon || j >= i + skip && self.ends(j)) { break; }
            end = range.end;
        }
        start..end
    }
}

/// A `SELECT` or a write, whose `FROM` its names are looked up in.
struct Scope { query: usize, parent: Option<usize>, sources: Vec<Named>, outputs: BTreeSet<String>, aliases: BTreeSet<String>, items: Vec<Item> }
/// One item of a `SELECT`'s list: its name and the columns it is made of, or `*` of one source or of all.
struct Item { name: String, of: Vec<(Option<String>, String)> }
type Column = Result<(Option<String>, String), usize>;
struct Named { alias: String, source: Source, columns: Option<BTreeSet<String>> }

/// A name met in a scope, `*` for all columns.
struct Use { scope: usize, qualifier: Option<String>, name: String }

type Condition = (usize, Expr, Range<usize>, Option<Option<Source>>);

struct Walk<'a> {
    tokens: &'a Tokens,
    whole: &'a Spread,
    scopes: Vec<Scope>,
    queries: Vec<Level>,
    /// The role of the queries still to be met, by where the parser holds them, with a common table expression's name.
    roles: HashMap<usize, (Role, Range<usize>, usize)>,
    stack: Vec<Frame>,
    /// The conditions met, each with its scope, where it stands and, for a `JOIN`'s, what is joined.
    conditions: Vec<Condition>,
    links: Vec<Link>,
    /// Columns said to be equal: each of its scope, or the first of a query's output by where that starts.
    equal: Vec<(usize, Column, Column)>,
    uses: Vec<Use>,
    /// Every table's name met.
    relations: Vec<String>,
    places: Vec<Place>,
    target: Option<(String, Range<usize>)>,
}
/// A query being walked: its scopes so far, and the common table expressions it names; `recursive`: they may name themselves.
struct Frame { query: usize, scopes: Vec<usize>, ctes: Vec<(String, usize)>, recursive: bool, operand: bool }

fn lower(ident: &Ident) -> String { ident.value.to_lowercase() }
fn parts(name: &ObjectName) -> Vec<String> { name.0.iter().filter_map(|p| p.as_ident().map(lower)).collect() }

/// The conditions `AND` joins, in `out`.
fn conjuncts(e: &Expr, out: &mut Vec<Expr>) {
    match e {
        Expr::BinaryOp { left, op: BinaryOperator::And, right } => { conjuncts(left, out); conjuncts(right, out); }
        Expr::Nested(e) if matches!(**e, Expr::BinaryOp { op: BinaryOperator::And, .. }) => conjuncts(e, out),
        e => out.push(e.clone()),
    }
}

fn constraint(op: &JoinOperator) -> Option<&JoinConstraint> {
    use JoinOperator as J;
    match op {
        J::Join(c) | J::Inner(c) | J::Left(c) | J::LeftOuter(c) | J::Right(c) | J::RightOuter(c) | J::FullOuter(c) | J::CrossJoin(c) | J::Semi(c) | J::LeftSemi(c)
        | J::RightSemi(c) | J::Anti(c) | J::LeftAnti(c) | J::RightAnti(c) | J::AsOf { constraint: c, .. } | J::StraightJoin(c) => Some(c),
        J::CrossApply | J::OuterApply | J::ArrayJoin | J::LeftArrayJoin | J::InnerArrayJoin => None,
    }
}

impl Walk<'_> {
    /// A new query of the statement: its frame is on the stack until it is left.
    fn enter(&mut self, role: Role, range: Range<usize>) -> usize {
        self.queries.push(Level { role, name: String::new(), around: self.stack.last().map(|f| f.query), range, reads: Vec::new(), inside: Vec::new(), group: None, distinct: None, windows: Vec::new(), order: None, limit: None, columns: Vec::new(), starts: None });
        self.queries.len() - 1
    }

    /// A write: its table and the `FROM` beside it, before its queries are walked.
    fn statement(&mut self, statement: &Statement) {
        let (tables, table, conditions): (Vec<&TableWithJoins>, _, _) = match statement {
            Statement::Insert(i) => {
                if let TableObject::TableName(name) = &i.table { self.target = self.named(name); }
                return;
            }
            Statement::Update(u) => {
                let from = match &u.from { Some(UpdateTableFromKind::BeforeSet(f) | UpdateTableFromKind::AfterSet(f)) => f.iter().collect(), None => Vec::new() };
                (std::iter::once(&u.table).chain(from).collect(), Some(&u.table), u.selection.as_ref())
            }
            Statement::Delete(d) => {
                let (FromTable::WithFromKeyword(from) | FromTable::WithoutKeyword(from)) = &d.from;
                (from.iter().chain(d.using.iter().flatten()).collect(), from.first(), d.selection.as_ref())
            }
            _ => return,
        };
        if let Some(TableWithJoins { relation: TableFactor::Table { name, .. }, .. }) = table { self.target = self.named(name); }
        let query = self.enter(Role::Whole, 0..self.tokens.text.len());
        self.stack.push(Frame { query, scopes: Vec::new(), ctes: Vec::new(), recursive: false, operand: false });
        let scope = self.scope(&tables);
        if let Some(e) = conditions { self.filters(scope, e); }
    }

    fn named(&self, name: &ObjectName) -> Option<(String, Range<usize>)> { Some((parts(name).pop()?, self.tokens.range(name.span())?)) }

    /// The scope of `tables` in the query on top of the stack, with their joins' conditions.
    fn scope(&mut self, tables: &[&TableWithJoins]) -> usize {
        let parent = self.stack.iter().rev().skip(1).find_map(|f| f.scopes.last().copied());
        let query = self.stack.last().map_or(0, |f| f.query);
        self.scopes.push(Scope { query, parent, sources: Vec::new(), outputs: BTreeSet::new(), aliases: BTreeSet::new(), items: Vec::new() });
        let scope = self.scopes.len() - 1;
        for t in tables { self.with_joins(scope, t); }
        if let Some(f) = self.stack.last_mut() { f.scopes.push(scope); }
        scope
    }

    fn named_sources(&self, scope: usize) -> Vec<Source> { self.scopes.get(scope).map(|s| s.sources.iter().map(|n| n.source).collect()).unwrap_or_default() }

    /// From the keyword `word` before byte `at`: its clause.
    fn clause_before(&self, word: &str, at: usize) -> Range<usize> {
        let i = self.tokens.index(at);
        (0..=i).rev().find(|i| self.tokens.word(*i).as_deref() == Some(word)).map_or(at..at, |i| self.tokens.clause(i, 1))
    }

    fn with_joins(&mut self, scope: usize, t: &TableWithJoins) {
        self.factor(scope, &t.relation);
        for j in &t.joins {
            let before = self.named_sources(scope).len();
            self.factor(scope, &j.relation);
            let sources = self.named_sources(scope);
            let right = if sources.len() == before + 1 { sources.last().copied() } else { None };
            match constraint(&j.join_operator) {
                Some(JoinConstraint::On(e)) => {
                    let Some(at) = self.tokens.range(e.span()) else { continue };
                    let range = self.clause_before("ON", at.start);
                    let mut all = Vec::new();
                    conjuncts(e, &mut all);
                    self.conditions.extend(all.into_iter().map(|c| (scope, c, range.clone(), Some(right))));
                }
                Some(JoinConstraint::Using(names) | JoinConstraint::UsingAlias(names, _)) => {
                    let Some(first) = names.first().and_then(|n| self.tokens.range(n.span())) else { continue };
                    let range = self.clause_before("USING", first.start);
                    let columns: Vec<String> = names.iter().filter_map(|n| parts(n).pop()).collect();
                    // Each side has the columns; which table of the left side is not told, so all may.
                    for source in &sources {
                        if let Source::Place(p) = source && let Some(p) = self.places.get_mut(*p) { p.joined.extend(columns.iter().cloned()); p.columns.extend(columns.iter().cloned()); }
                    }
                    if let Some(Source::Place(_) | Source::Query(_)) = right && let Some(name) = self.scopes.get(scope).and_then(|s| s.sources.last()).map(|n| n.alias.clone()) {
                        let others: Vec<String> = self.scopes.get(scope).map(|s| s.sources.iter().map(|n| n.alias.clone()).filter(|n| *n != name).collect()).unwrap_or_default();
                        for c in &columns { for o in &others { self.equal.push((scope, Ok((Some(o.clone()), c.clone())), Ok((Some(name.clone()), c.clone())))); } }
                    }
                    self.links.push(Link { range, of: sources, right });
                }
                Some(JoinConstraint::Natural) => for s in sources { if let Source::Place(p) = s && let Some(p) = self.places.get_mut(p) { p.exact = false; } },
                Some(JoinConstraint::None) | None => {}
            }
        }
    }

    /// The common table expression `name` means here: the nearest, but in the body of one only those before it,
    /// and in a view's definition only its own.
    fn cte(&self, name: &str, at: usize) -> Option<usize> {
        let mut below = None;
        self.stack.iter().rev().find_map(|f| {
            let body = f.ctes.iter().position(|(_, q)| Some(*q) == below).filter(|_| !f.recursive);
            below = Some(f.query);
            f.ctes.iter().take(body.unwrap_or(usize::MAX)).rev().find(|(n, q)| n == name && self.queries.get(*q).is_some_and(|l| self.whole.part(l.range.start) == self.whole.part(at))).map(|(_, q)| *q)
        })
    }

    fn factor(&mut self, scope: usize, factor: &TableFactor) {
        let named = match factor {
            TableFactor::Table { name, alias, args: None, .. } => {
                let parts = parts(name);
                let (Some(table), Some(range)) = (parts.last().cloned(), self.tokens.range(name.span())) else { return };
                let schema = parts.len().checked_sub(2).and_then(|i| parts.get(i).cloned());
                let cte = if schema.is_none() { self.cte(&table, range.start) } else { None };
                let alias = alias.as_ref().map(|a| lower(&a.name));
                self.places.push(Place { range, table: table.clone(), schema, alias: alias.clone(), cte, opaque: false, outside: false, has: None, moved: Words::default(), columns: BTreeSet::new(), needed: BTreeSet::new(), exact: true,
                    filter: Words::default(), joined: BTreeSet::new(), query: self.stack.last().map_or(0, |f| f.query), times: 1, homes: BTreeSet::new() });
                Named { alias: alias.unwrap_or(table), source: Source::Place(self.places.len() - 1), columns: None }
            }
            TableFactor::Derived { subquery, alias, .. } => {
                let query = self.enter(Role::Derived, 0..0);
                if let (Some(q), Some(a)) = (self.queries.get_mut(query), alias) { q.name = lower(&a.name); }
                if let (Some(l), Some(a)) = (self.queries.get_mut(query), alias) { l.columns = a.columns.iter().map(|c| lower(&c.name)).collect(); }
                self.roles.insert(std::ptr::from_ref::<Query>(subquery).addr(), (Role::Derived, 0..0, query));
                Named { alias: alias.as_ref().map(|a| lower(&a.name)).unwrap_or_default(), source: Source::Query(query), columns: None }
            }
            TableFactor::NestedJoin { table_with_joins, .. } => return self.with_joins(scope, table_with_joins),
            // A function's rows: nothing here is read from a table.
            _ => return,
        };
        if let Some(q) = self.stack.last().map(|f| f.query).and_then(|q| self.queries.get_mut(q)) { q.reads.push(named.source); }
        if let Some(s) = self.scopes.get_mut(scope) { s.sources.push(named); }
    }

    /// Notes the parts of a `WHERE`, each where it stands.
    fn filters(&mut self, scope: usize, e: &Expr) {
        let mut all = Vec::new();
        conjuncts(e, &mut all);
        for c in all {
            let at = self.tokens.range(c.span()).unwrap_or(0..0);
            self.conditions.push((scope, c, at, None));
        }
    }

    /// Finds the clauses of the query whose tokens start at `from`.
    fn clauses(&mut self, query: usize, from: usize, select: &Select, ordered: Option<&Query>) {
        let t = self.tokens;
        let Some(depth) = t.list.get(from).map(|x| x.2) else { return };
        let at_depth = |j: &usize| t.list.get(*j).is_some_and(|x| x.2 == depth);
        let until = (from + 1..t.list.len()).find(|j| t.list.get(*j).is_none_or(|x| x.2 < depth)).unwrap_or(t.list.len());
        let own = (from + 1..until).find(|j| at_depth(j) && matches!(t.word(*j).as_deref(), Some("UNION" | "INTERSECT" | "EXCEPT"))).unwrap_or(until);
        let find = |to: usize, words: [&str; 2]| (from..to).rev().find(|j| at_depth(j) && t.word(*j).as_deref() == Some(words[0]) && (words[1].is_empty() || t.word(j + 1).as_deref() == Some(words[1])));
        let group = if matches!(&select.group_by, GroupByExpr::Expressions(e, m) if e.is_empty() && m.is_empty()) { None } else { find(own, ["GROUP", "BY"]).map(|i| t.clause(i, 2)) };
        let distinct = if select.distinct.is_some() { find(own, ["DISTINCT", ""]).and_then(|i| t.list.get(i)).map(|x| x.1.clone()) } else { None };
        // A window's parentheses, after OVER, or its definition after WINDOW.
        let mut windows = Vec::new();
        for j in from..own {
            if t.word(j).as_deref() == Some("OVER") && let (Some(o), Some(next)) = (t.list.get(j), t.list.get(j + 1)) {
                // One in a subquery is that one's.
                let inside = (from..j).rev().take_while(|k| t.list.get(*k).is_some_and(|x| x.2 >= depth)).any(|k| t.word(k).as_deref() == Some("SELECT") && t.list.get(k).is_some_and(|x| x.2 > depth && (k..j).all(|m| t.list.get(m).is_some_and(|y| y.2 >= x.2))));
                if inside { continue; }
                let close = if next.0 == Token::LParen { (j + 2..own).find(|k| t.list.get(*k).is_some_and(|x| x.0 == Token::RParen && x.2 == next.2)) } else { Some(j + 1) };
                windows.push(o.1.start..close.and_then(|c| t.list.get(c)).map_or(next.1.end, |c| c.1.end));
            }
        }
        let set = own < until;
        if let Some(q) = self.queries.get_mut(query) {
            q.group = q.group.take().or(group);
            q.distinct = q.distinct.take().or(distinct);
            q.windows.extend(windows);
            if let Some(ordered) = ordered {
                if ordered.order_by.is_some() { q.order = find(until, ["ORDER", "BY"]).map(|i| t.clause(i, 2)); }
                if ordered.limit_clause.is_some() || ordered.fetch.is_some() { q.limit = find(until, ["LIMIT", ""]).or_else(|| find(until, ["FETCH", ""])).map(|i| t.clause(i, 1)); }
                // A set operation without ALL leaves out repeated rows itself.
                if set && t.word(own + 1).as_deref() != Some("ALL") { q.distinct = t.list.get(own).map(|x| x.1.clone()); }
            }
        }
    }

    fn finish(mut self, catalog: Option<&Catalog>) -> Sources {
        let known = |p: &Place| -> Option<(bool, BTreeSet<String>)> {
            let mut found: Vec<_> = catalog?.relations.iter().filter(|r| {
                let mut names = r.name.rsplit('.').map(|n| n.trim_matches('"').to_lowercase());
                names.next().as_deref() == Some(p.table.as_str()) && p.schema.as_ref().is_none_or(|s| names.next().is_none_or(|n| n == *s))
            }).collect();
            // Without its schema a name means the usual one's, where that has it.
            if found.len() > 1 && let Some(r) = found.iter().find(|r| r.name.starts_with("public.") || r.name.starts_with("main.")).copied() { found = vec![r]; }
            let columns = |r: &&code_core::sql_metadata::Relation| r.columns.iter().map(|c| c.name.to_lowercase()).collect::<BTreeSet<_>>();
            Some((found.iter().any(|r| r.view) || found.is_empty(), if found.len() == 1 { found.first().map(columns).unwrap_or_default() } else { BTreeSet::new() }))
        };
        for p in self.places.iter_mut().filter(|p| p.cte.is_none()) {
            if p.schema.is_none() { p.schema = usual(&p.table, catalog); }
            if let Some((opaque, has)) = known(p) { p.opaque = opaque; p.has = Some(has).filter(|h| !h.is_empty()); }
        }
        // The columns each name in a FROM has, when they are known.
        let outputs: Vec<Option<BTreeSet<String>>> = (0..self.queries.len()).map(|q| self.scopes.iter().find(|s| s.query == q).map(|s| s.outputs.clone()).filter(|o| !o.contains("*"))).collect();
        let columns: Vec<Vec<Option<BTreeSet<String>>>> = self.scopes.iter().map(|s| s.sources.iter().map(|n| match n.source {
            Source::Query(q) => outputs.get(q).cloned().flatten(),
            Source::Place(p) => self.places.get(p).and_then(|p| match p.cte { Some(q) => outputs.get(q).cloned().flatten(), None => p.has.clone() }),
        }).collect()).collect();
        for (s, columns) in self.scopes.iter_mut().zip(columns) { for (n, c) in s.sources.iter_mut().zip(columns) { n.columns = c; } }

        let uses = std::mem::take(&mut self.uses);
        for u in &uses {
            let all = u.name == "*";
            for (source, sure) in self.resolve(u.scope, u.qualifier.as_deref(), &u.name) {
                if let Source::Place(p) = source && let Some(p) = self.places.get_mut(p) {
                    if all || !sure { p.exact = false; }
                    if !all { p.columns.insert(u.name.clone()); }
                }
            }
        }
        let mut links = std::mem::take(&mut self.links);
        let mut classes = Classes::default();
        for (scope, a, b) in std::mem::take(&mut self.equal) { for a in self.bases_of(scope, &a) { for b in self.bases_of(scope, &b) { classes.join(&a, &b); } } }
        // What each condition says of the tables' own columns: applied when all that is equal is known.
        let mut said: Vec<(BTreeSet<Base>, Words)> = Vec::new();
        let mut own: Vec<(usize, BTreeSet<String>, u8, Words)> = Vec::new();
        for (scope, e, range, join) in std::mem::take(&mut self.conditions) {
            for (a, b) in equalities(&e, self.tokens) { for a in self.bases_of(scope, &a) { for b in self.bases_of(scope, &b) { classes.join(&a, &b); } } }
            let mut words = Said::default();
            let _ = Visit::visit(&e, &mut words);
            let mut of: BTreeMap<usize, (Source, BTreeSet<String>)> = BTreeMap::new();
            let null = matches!(e, Expr::IsNull(_) | Expr::IsNotNull(_));
            let (mut sure, mut bases) = (!words.subquery, BTreeSet::new());
            for (qualifier, name) in &words.names {
                bases.extend(self.bases(scope, qualifier.as_deref(), name, &mut BTreeSet::new()));
                for (source, certain) in self.resolve(scope, qualifier.as_deref(), name) {
                    sure &= certain;
                    let key = match source { Source::Place(p) => p * 2, Source::Query(q) => q * 2 + 1 };
                    of.entry(key).or_insert_with(|| (source, BTreeSet::new())).1.insert(name.clone());
                }
            }
            if of.len() > 1 || words.subquery {
                for (p, column) in &bases { if let Some(p) = self.places.get_mut(*p) { p.joined.insert(column.clone()); } }
            }
            if of.len() == 1 && sure && !null && let Some((Source::Place(p), columns)) = of.values().next() {
                own.push((*p, columns.clone(), compares(&e), Words { columns: columns.clone(), values: words.values.clone(), vague: words.vague }));
            }
            if !words.subquery && !null { for (p, column) in &bases { if let Some(p) = self.places.get_mut(*p) { p.needed.insert(column.clone()); } } }
            said.push((bases, Words { columns: BTreeSet::new(), values: words.values, vague: words.vague }));
            if of.len() > 1 {
                let of: Vec<Source> = of.into_values().map(|o| o.0).collect();
                match links.last_mut() { Some(l) if join.is_some() && l.range == range => l.of.extend(of), _ => links.push(Link { range, of, right: join.flatten() }) }
            }
        }
        // Of two conditions on one column a database keeps the stricter: beside `a = 7` nothing is left of `a < 100`.
        for (i, (place, columns, how, words)) in own.iter().enumerate() {
            let beside = |other: u8| own.iter().enumerate().any(|(j, o)| j != i && o.0 == *place && o.1 == *columns && o.2 & other != 0);
            let kept = *how == 0 || !beside(ONE) && !beside(*how);
            if kept && let Some(p) = self.places.get_mut(*place) {
                p.filter.add(&words.columns, &words.values);
                p.filter.vague |= words.vague;
            }
        }
        // What the statement answers with.
        let last: Vec<(usize, Option<String>, String)> = self.scopes.iter().enumerate().filter(|(_, s)| self.queries.get(s.query).is_some_and(|q| q.role == Role::Whole))
            .flat_map(|(i, s)| s.items.iter().flat_map(|i| i.of.iter()).filter(|o| o.1 != "*").map(move |o| (i, o.0.clone(), o.1.clone()))).collect();
        for (scope, qualifier, name) in last {
            for (p, column) in self.bases(scope, qualifier.as_deref(), &name, &mut BTreeSet::new()) { if let Some(p) = self.places.get_mut(p) { p.needed.insert(column); } }
        }
        for (bases, words) in said {
            for (p, column) in bases.iter().flat_map(|b| classes.all(b)).collect::<BTreeSet<_>>() {
                if let Some(p) = self.places.get_mut(p) { p.moved.add(&BTreeSet::from([column]), &words.values); p.moved.vague |= words.vague; }
            }
        }
        Sources { places: self.places, levels: self.queries, links, hidden: None, target: self.target }
    }

    fn bases_of(&self, scope: usize, column: &Column) -> BTreeSet<Base> {
        match column {
            Ok((qualifier, name)) => self.bases(scope, qualifier.as_deref(), name, &mut BTreeSet::new()),
            // A query's first output, found by where its SELECT starts.
            Err(at) => self.queries.iter().position(|q| q.starts == Some(*at)).map(|q| self.output(q, None, &mut BTreeSet::new())).unwrap_or_default(),
        }
    }

    /// The tables' own columns that a name in `scope` stands for, through the queries in `FROM`. `seen`: the outputs
    /// followed already.
    fn bases(&self, scope: usize, qualifier: Option<&str>, name: &str, seen: &mut BTreeSet<(usize, String)>) -> BTreeSet<Base> {
        let mut out = BTreeSet::new();
        for (source, _) in self.resolve(scope, qualifier, name) {
            let query = match source {
                Source::Query(q) => q,
                Source::Place(p) => match self.places.get(p).and_then(|p| p.cte) { Some(q) => q, None => { out.insert((p, name.to_owned())); continue; } },
            };
            if seen.insert((query, name.to_owned())) { out.extend(self.output(query, Some(name), seen)); }
        }
        out
    }

    /// The tables' own columns in the output `name` of query `q`, or in its first.
    fn output(&self, q: usize, name: Option<&str>, seen: &mut BTreeSet<(usize, String)>) -> BTreeSet<Base> {
        let mut out = BTreeSet::new();
        let scopes: Vec<(usize, &Scope)> = self.scopes.iter().enumerate().filter(|(_, s)| s.query == q).collect();
        let renamed = self.queries.get(q).and_then(|l| name.and_then(|n| l.columns.iter().position(|c| c == n)));
        // The operands of a set operation go by position, which the first one's names give.
        let at = match (name, renamed) { (None, _) => Some(0), (_, Some(i)) => Some(i), (Some(n), None) => scopes.first().and_then(|(_, s)| s.items.iter().position(|i| i.name == n)) };
        for (scope, s) in scopes {
            let star = s.items.iter().any(|i| i.of.iter().any(|o| o.1 == "*"));
            match at.and_then(|i| s.items.get(i)).filter(|_| !star) {
                // `count(*)` is of no column, but can be equal to one.
                Some(item) if item.of.is_empty() => { out.insert((usize::MAX - q, item.name.clone())); }
                Some(item) => for (qualifier, column) in &item.of { out.extend(self.bases(scope, qualifier.as_deref(), column, seen)); },
                None => if star && let Some(name) = name {
                    for item in &s.items { match item.of.as_slice() {
                        [(qualifier, all)] if all == "*" => out.extend(self.bases(scope, qualifier.as_deref(), name, seen)),
                        of if item.name == name => for (qualifier, column) in of { out.extend(self.bases(scope, qualifier.as_deref(), column, seen)); },
                        _ => {}
                    } }
                },
            }
        }
        out
    }

    /// What a column's name means in `scope`: the sources it may be of, and whether that is sure.
    fn resolve(&self, scope: usize, qualifier: Option<&str>, name: &str) -> Vec<(Source, bool)> {
        let mut at = Some(scope);
        while let Some(s) = at.and_then(|s| self.scopes.get(s)) {
            match qualifier {
                Some(q) => if let Some(n) = s.sources.iter().find(|n| n.alias == q) { return vec![(n.source, true)]; },
                None if name == "*" => return s.sources.iter().map(|n| (n.source, true)).collect(),
                None => {
                    // The name of a source itself: all of its row.
                    if let Some(n) = s.sources.iter().find(|n| n.alias == name && !n.columns.as_ref().is_some_and(|c| c.contains(name))) { return vec![(n.source, false)]; }
                    let has: Vec<_> = s.sources.iter().filter(|n| n.columns.as_ref().is_some_and(|c| c.contains(name))).map(|n| (n.source, true)).collect();
                    let unknown: Vec<_> = s.sources.iter().filter(|n| n.columns.is_none()).map(|n| (n.source, false)).collect();
                    if !has.is_empty() && unknown.is_empty() { return has; }
                    // What the SELECT itself names, as ORDER BY may.
                    if s.aliases.contains(name) { return if unknown.is_empty() { Vec::new() } else { unknown }; }
                    if !has.is_empty() || !unknown.is_empty() {
                        if s.sources.len() == 1 && s.parent.is_none() { return unknown.into_iter().map(|(n, _)| (n, true)).collect(); }
                        return has.into_iter().map(|(n, _)| (n, false)).chain(unknown).collect();
                    }
                }
            }
            at = s.parent;
        }
        Vec::new()
    }
}

impl Visitor for Walk<'_> {
    type Break = ();

    fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<()> {
        let role = self.roles.remove(&std::ptr::from_ref(q).addr());
        // An operand of a set operation is of the same query.
        if let Some((_, _, query)) = &role && *query == usize::MAX {
            let query = self.stack.last().map_or(0, |f| f.query);
            self.stack.push(Frame { query, scopes: Vec::new(), ctes: Vec::new(), recursive: false, operand: true });
        } else {
            let first = self.tokens.range(q.span()).map_or(0, |r| self.tokens.index(r.start));
            // The span of a query starts at its first name; back to its SELECT or WITH, and the parenthesis before that.
            let open = (0..=first).rev().find(|i| self.tokens.list.get(*i).is_some_and(|t| t.0 == Token::LParen && self.tokens.word(i + 1).is_some_and(|w| matches!(w.as_str(), "SELECT" | "WITH" | "VALUES" | "TABLE" | "FROM"))));
            let range = open.and_then(|o| { let (_, r, d) = self.tokens.list.get(o)?; let close = self.tokens.list.iter().skip(o + 1).find(|t| t.0 == Token::RParen && t.2 == *d)?; Some(r.start..close.1.end) });
            let query = match role {
                Some((Role::Derived, _, query)) => { if let (Some(l), Some(r)) = (self.queries.get_mut(query), range) { l.range = r; } query }
                Some((_, _, query)) => query,
                None if self.stack.is_empty() => self.enter(Role::Whole, 0..self.tokens.text.len()),
                None => self.enter(Role::Expression, range.unwrap_or(0..0)),
            };
            self.stack.push(Frame { query, scopes: Vec::new(), ctes: Vec::new(), recursive: false, operand: false });
        }
        let mut ctes = Vec::new();
        for c in q.with.iter().flat_map(|w| &w.cte_tables) {
            let range = self.tokens.range(c.alias.name.span).unwrap_or(0..0);
            let query = self.enter(Role::Cte, range.clone());
            self.roles.insert(std::ptr::from_ref::<Query>(&c.query).addr(), (Role::Cte, range, query));
            if let Some(l) = self.queries.get_mut(query) { l.name = lower(&c.alias.name); l.columns = c.alias.columns.iter().map(|c| lower(&c.name)).collect(); }
            ctes.push((lower(&c.alias.name), query));
        }
        if let Some(f) = self.stack.last_mut() { (f.ctes, f.recursive) = (ctes, q.with.as_ref().is_some_and(|w| w.recursive)); }
        fn operands(e: &SetExpr, roles: &mut HashMap<usize, (Role, Range<usize>, usize)>) {
            match e {
                SetExpr::SetOperation { left, right, .. } => { operands(left, roles); operands(right, roles); }
                SetExpr::Query(q) => { roles.insert(std::ptr::from_ref::<Query>(q).addr(), (Role::Whole, 0..0, usize::MAX)); }
                _ => {}
            }
        }
        operands(&q.body, &mut self.roles);
        // The first SELECT of the query holds its ORDER BY too.
        let query = self.stack.last().map_or(0, |f| f.query);
        let mut selects = Vec::new();
        fn each<'a>(e: &'a SetExpr, out: &mut Vec<&'a Select>) { match e { SetExpr::Select(s) => out.push(s), SetExpr::SetOperation { left, right, .. } => { each(left, out); each(right, out); } _ => {} } }
        each(&q.body, &mut selects);
        for (i, s) in selects.into_iter().enumerate() {
            if let Some(at) = self.tokens.range(s.select_token.0.span) {
                if i == 0 && let Some(q) = self.queries.get_mut(query) && q.starts.is_none() { q.starts = Some(at.start); }
                let from = self.tokens.index(at.start); self.clauses(query, from, s, (i == 0).then_some(q));
            }
        }
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _: &Query) -> ControlFlow<()> {
        if let Some(f) = self.stack.pop() && !f.operand {
            // An expression's query is read inside the one around it.
            let expression = self.queries.get(f.query).is_some_and(|q| q.role == Role::Expression);
            if expression && let Some(outer) = self.stack.last().map(|o| o.query).and_then(|q| self.queries.get_mut(q)) { outer.inside.push(f.query); }
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_select(&mut self, s: &Select) -> ControlFlow<()> {
        let scope = self.scope(&s.from.iter().collect::<Vec<_>>());
        if let Some(e) = &s.selection { self.filters(scope, e); }
        if let Some(e) = &s.having { self.filters(scope, e); }
        let mut items = Vec::new();
        let (mut outputs, mut aliases) = (BTreeSet::new(), BTreeSet::new());
        for item in &s.projection {
            items.push(made_of(item));
            match item {
                SelectItem::ExprWithAlias { alias, .. } => { outputs.insert(lower(alias)); aliases.insert(lower(alias)); }
                SelectItem::UnnamedExpr(Expr::Identifier(i)) => { outputs.insert(lower(i)); }
                SelectItem::UnnamedExpr(Expr::CompoundIdentifier(i)) => { outputs.extend(i.last().map(lower)); }
                SelectItem::UnnamedExpr(_) => {}
                SelectItem::ExprWithAliases { aliases, .. } => outputs.extend(aliases.iter().map(lower)),
                SelectItem::QualifiedWildcard(SelectItemQualifiedWildcardKind::ObjectName(name), _) => {
                    outputs.insert("*".into());
                    self.uses.push(Use { scope, qualifier: parts(name).pop(), name: "*".into() });
                }
                SelectItem::QualifiedWildcard(..) | SelectItem::Wildcard(_) => { outputs.insert("*".into()); self.uses.push(Use { scope, qualifier: None, name: "*".into() }); }
            }
        }
        if let Some(s) = self.scopes.get_mut(scope) { (s.outputs, s.aliases, s.items) = (outputs, aliases, items); }
        ControlFlow::Continue(())
    }

    fn pre_visit_relation(&mut self, name: &ObjectName) -> ControlFlow<()> { self.relations.extend(parts(name).pop()); ControlFlow::Continue(()) }

    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
        if let Some(scope) = self.stack.iter().rev().find_map(|f| f.scopes.last().copied()) {
            for (qualifier, name) in names(e) { self.uses.push(Use { scope, qualifier, name }); }
        }
        ControlFlow::Continue(())
    }
}

/// The column an expression names itself, with what it is qualified by: `a.b`, and also `b` for `a.b.c`, whose `c` may be
/// a field of the column `b`.
fn names(e: &Expr) -> Vec<(Option<String>, String)> {
    match e {
        Expr::Identifier(i) => vec![(None, lower(i))],
        Expr::CompoundIdentifier(i) => match i.as_slice() {
            [.., a, b] if i.len() == 2 => vec![(Some(lower(a)), lower(b))],
            [a, b, c, ..] => vec![(Some(lower(b)), lower(c)), (Some(lower(a)), lower(b))],
            _ => Vec::new(),
        },
        // `o.*` in a function: every column.
        Expr::QualifiedWildcard(name, _) => vec![(parts(name).pop(), "*".into())],
        _ => Vec::new(),
    }
}

/// The columns and values of one condition, those of its subqueries left out.
#[derive(Default)]
struct Said { names: Vec<(Option<String>, String)>, values: BTreeSet<String>, vague: bool, subquery: bool, deep: usize }
impl Visitor for Said {
    type Break = ();
    fn pre_visit_query(&mut self, _: &Query) -> ControlFlow<()> { self.subquery = true; self.deep += 1; ControlFlow::Continue(()) }
    fn post_visit_query(&mut self, _: &Query) -> ControlFlow<()> { self.deep -= 1; ControlFlow::Continue(()) }
    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
        if self.deep > 0 { return ControlFlow::Continue(()); }
        self.names.extend(names(e));
        if let Expr::Value(v) = e {
            match &v.value {
                Value::Placeholder(_) => self.vague = true,
                Value::Number(n, _) => { self.values.insert(value(n)); }
                Value::Boolean(_) | Value::Null => {}
                v => if let Some(s) = v.clone().into_string() { self.values.insert(value(&s)); },
            }
        } else if let Expr::TypedString(t) = e && let Some(s) = t.value.value.clone().into_string() { self.values.insert(value(&s)); }
        ControlFlow::Continue(())
    }
}

/// A value as databases may write it differently: `5.00` is `5`, `%gift%` is `gift`, midnight is its day.
pub fn value(text: &str) -> String {
    let t = text.trim().trim_matches('%').to_lowercase();
    let t = t.strip_suffix(" 00:00:00").unwrap_or(&t);
    match t.parse::<f64>() { Ok(n) if n.is_finite() => n.to_string(), _ => t.to_owned() }
}

/// What an item of a `SELECT`'s list is called and made of.
fn made_of(item: &SelectItem) -> Item {
    let columns = |e: &Expr| { let mut said = Said::default(); let _ = Visit::visit(e, &mut said); said.names };
    let all = |qualifier| Item { name: String::new(), of: vec![(qualifier, "*".into())] };
    match item {
        SelectItem::ExprWithAlias { expr, alias } => Item { name: lower(alias), of: columns(expr) },
        SelectItem::UnnamedExpr(e) => Item { name: names(e).first().map(|n| n.1.clone()).unwrap_or_default(), of: columns(e) },
        SelectItem::ExprWithAliases { expr, .. } => Item { name: String::new(), of: columns(expr) },
        SelectItem::QualifiedWildcard(SelectItemQualifiedWildcardKind::ObjectName(name), _) => all(parts(name).pop()),
        SelectItem::QualifiedWildcard(..) | SelectItem::Wildcard(_) => all(None),
    }
}

/// A column of a table's place.
type Base = (usize, String);

/// The schema an unqualified name means: the usual one, or the only one that has it.
fn usual(table: &str, catalog: Option<&Catalog>) -> Option<String> {
    let mut schemas: Vec<String> = catalog?.relations.iter().filter(|r| last(&r.name) == table).filter_map(|r| r.name.split_once('.').map(|(s, _)| s.trim_matches('"').to_lowercase())).collect();
    schemas.dedup();
    schemas.iter().find(|s| matches!(s.as_str(), "public" | "main")).cloned().or(if schemas.len() == 1 { schemas.pop() } else { None })
}

/// Which columns are equal to which.
#[derive(Default)]
struct Classes(Vec<BTreeSet<Base>>);
impl Classes {
    fn join(&mut self, a: &Base, b: &Base) {
        let mut one = BTreeSet::from([a.clone(), b.clone()]);
        self.0.retain(|c| { let mine = c.contains(a) || c.contains(b); if mine { one.extend(c.iter().cloned()); } !mine });
        self.0.push(one);
    }
    fn all(&self, b: &Base) -> BTreeSet<Base> { self.0.iter().find(|c| c.contains(b)).cloned().unwrap_or_else(|| BTreeSet::from([b.clone()])) }
}

/// A condition that holds its column to one value or a few; below one; above one.
const ONE: u8 = 1;
const BELOW: u8 = 2;
const ABOVE: u8 = 4;
fn compares(e: &Expr) -> u8 {
    use BinaryOperator as B;
    match e {
        Expr::Nested(e) => compares(e),
        Expr::BinaryOp { op: B::Eq, .. } | Expr::In { negated: false, .. } => ONE,
        Expr::BinaryOp { op: B::Lt | B::LtEq, .. } => BELOW,
        Expr::BinaryOp { op: B::Gt | B::GtEq, .. } => ABOVE,
        Expr::Between { negated: false, .. } => BELOW | ABOVE,
        _ => 0,
    }
}

/// The columns a condition says are equal: `a = b`, `a = (SELECT b …)` and `a IN (SELECT b …)`.
fn equalities(e: &Expr, tokens: &Tokens) -> Vec<(Column, Column)> {
    let query = |q: &Query| {
        fn first(e: &SetExpr) -> Option<&Select> { match e { SetExpr::Select(s) => Some(s), SetExpr::SetOperation { left, .. } => first(left), SetExpr::Query(q) => first(&q.body), _ => None } }
        first(&q.body).and_then(|s| tokens.range(s.select_token.0.span)).map(|r| Err(r.start))
    };
    let side = |e: &Expr| -> Option<Column> {
        let mut e = e;
        while let Expr::Nested(i) | Expr::Cast { expr: i, .. } = e { e = i; }
        match e { Expr::Subquery(q) => query(q), e => names(e).into_iter().next().map(Ok) }
    };
    match e {
        Expr::BinaryOp { left, op: BinaryOperator::Eq, right } => side(left).zip(side(right)).into_iter().collect(),
        Expr::In { expr, target: InTarget::Subquery(subquery), .. } => side(expr).zip(query(subquery)).into_iter().collect(),
        Expr::Nested(e) => equalities(e, tokens),
        _ => Vec::new(),
    }
}

/// The conditions that `AND` joins in the tokens of one a database wrote, without the parentheses around them.
pub(super) fn parts_of(tokens: &[Token]) -> Vec<&[Token]> {
    let step = |t: &Token| match t { Token::LParen => 1i32, Token::RParen => -1, _ => 0 };
    let mut t = tokens;
    while let [Token::LParen, inner @ .., Token::RParen] = t {
        let mut depth = 0;
        if inner.iter().any(|t| { depth += step(t); depth < 0 }) { break; }
        t = inner;
    }
    let word = |t: &Token, w: &str| matches!(t, Token::Word(x) if x.quote_style.is_none() && x.value.eq_ignore_ascii_case(w));
    let (mut out, mut depth, mut from, mut between) = (Vec::new(), 0, 0, false);
    for (i, x) in t.iter().enumerate() {
        depth += step(x);
        if depth != 0 { continue; }
        if word(x, "between") { between = true; }
        else if word(x, "and") { if between { between = false; } else { out.extend(t.get(from..i)); from = i + 1; } }
    }
    if from == 0 { return vec![t]; }
    out.extend(t.get(from..));
    out.into_iter().flat_map(parts_of).collect()
}
/// Whether a condition only says that something is, or is not, null.
pub(super) fn of_null(part: &[Token]) -> bool { matches!(part, [.., Token::Word(w)] if w.quote_style.is_none() && w.value.eq_ignore_ascii_case("null")) }
