//! Simple arithmetic between Lineage steps, re-checked by Lenz: a step whose label is an expression over the labels
//! (or symbols) of the steps flowing into it, such as `subtotal + shipping`, must carry the value that expression
//! gives from their example values. Only numbers, names and `+ - * / %` with parentheses are understood; anything
//! else (a call, an index, a string) is not checked, and neither is a step whose inputs have no numeric value.
use std::collections::HashMap;

use super::{Lineage, Node, NodeKind};

/// What the re-check found for one step.
#[derive(Clone, Debug, PartialEq)]
pub enum Arith {
    /// The step's value is what its expression gives.
    Consistent,
    /// The model's value differs from what the expression gives: `expected`, as Lenz prints it.
    Mismatch { expected: String },
}

/// How close two results must be to agree, relative to their size.
const TOLERANCE: f64 = 1e-9;

impl Lineage {
    /// The arithmetic re-check of each node, by index: `None` where there is nothing Lenz can check.
    pub fn arithmetic(&self) -> Vec<Option<Arith>> {
        (0..self.nodes.len()).map(|i| self.check_node(i)).collect()
    }

    fn check_node(&self, i: usize) -> Option<Arith> {
        let node = &self.nodes[i];
        let claimed = number(&shown(node)?)?;
        let mut names: HashMap<&str, f64> = HashMap::new();
        for edge in self.edges.iter().filter(|e| e.to == i) {
            let input = self.nodes.get(edge.from)?;
            let Some(value) = shown_input(input).as_deref().and_then(number) else { continue };
            names.insert(input.label.trim(), value);
            if let Some(symbol) = &input.anchor.anchor.symbol { names.insert(symbol.trim(), value); }
        }
        let tokens = tokenize(&node.label)?;
        // A bare name or number restates a value; only an expression is re-checked.
        if !tokens.iter().any(|t| matches!(t, Token::Op(_))) { return None; }
        let expected = Parser { tokens: &tokens, at: 0, names: &names }.parse()?;
        if !expected.is_finite() { return None; }
        let agree = (expected - claimed).abs() <= TOLERANCE * expected.abs().max(claimed.abs()).max(1.0);
        Some(if agree { Arith::Consistent } else { Arith::Mismatch { expected: print(expected) } })
    }
}

/// A step's example value: after the change for a mutation.
fn shown(node: &Node) -> Option<String> {
    let value = if node.kind == NodeKind::Mutation { node.after.as_ref().or(node.value.as_ref()) } else { node.value.as_ref() };
    value.map(|v| v.text.clone())
}

/// The value an input hands on.
fn shown_input(node: &Node) -> Option<String> { shown(node) }

/// A plain number as a language prints it: `15`, `-3.5`, `1_000`, `2e3`.
fn number(text: &str) -> Option<f64> {
    let text = text.trim().replace('_', "");
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')) { return None; }
    text.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn print(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 { return format!("{}", n as i64); }
    let text = format!("{n:.6}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Name(String),
    Op(char),
    Open,
    Close,
}

/// The label's tokens; `None` for anything outside simple arithmetic.
fn tokenize(text: &str) -> Option<Vec<Token>> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    let name_char = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '@' | '$');
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() { i += 1; continue; }
        if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || matches!(chars[i], '.' | '_')) { i += 1; }
            tokens.push(Token::Number(number(&chars[start..i].iter().collect::<String>())?));
        } else if name_char(c) {
            let start = i;
            while i < chars.len() && name_char(chars[i]) { i += 1; }
            // A call or an index is not simple arithmetic.
            if chars[i..].iter().find(|c| !c.is_whitespace()).is_some_and(|c| matches!(c, '(' | '[')) { return None; }
            tokens.push(Token::Name(chars[start..i].iter().collect()));
        } else if matches!(c, '+' | '-' | '*' | '/' | '%') {
            tokens.push(Token::Op(c));
            i += 1;
        } else if c == '(' { tokens.push(Token::Open); i += 1; }
        else if c == ')' { tokens.push(Token::Close); i += 1; }
        else { return None; }
    }
    Some(tokens)
}

struct Parser<'a> {
    tokens: &'a [Token],
    at: usize,
    names: &'a HashMap<&'a str, f64>,
}

impl Parser<'_> {
    fn parse(mut self) -> Option<f64> {
        let value = self.sum()?;
        (self.at == self.tokens.len()).then_some(value)
    }

    fn next(&mut self) -> Option<&Token> {
        let t = self.tokens.get(self.at);
        self.at += 1;
        t
    }

    fn peek_op(&self, ops: &[char]) -> Option<char> {
        match self.tokens.get(self.at) { Some(Token::Op(c)) if ops.contains(c) => Some(*c), _ => None }
    }

    fn sum(&mut self) -> Option<f64> {
        let mut value = self.product()?;
        while let Some(op) = self.peek_op(&['+', '-']) {
            self.at += 1;
            let right = self.product()?;
            value = if op == '+' { value + right } else { value - right };
        }
        Some(value)
    }

    fn product(&mut self) -> Option<f64> {
        let mut value = self.factor()?;
        while let Some(op) = self.peek_op(&['*', '/', '%']) {
            self.at += 1;
            let right = self.factor()?;
            value = match op {
                '*' => value * right,
                _ if right == 0.0 => return None,
                '/' => value / right,
                _ => value % right,
            };
        }
        Some(value)
    }

    fn factor(&mut self) -> Option<f64> {
        match self.next()?.clone() {
            Token::Op('-') => Some(-self.factor()?),
            Token::Number(n) => Some(n),
            Token::Name(name) => self.names.get(name.as_str()).copied(),
            Token::Open => {
                let value = self.sum()?;
                matches!(self.next()?, Token::Close).then_some(value)
            }
            Token::Op(_) | Token::Close => None,
        }
    }
}

#[cfg(test)]
mod tests;
