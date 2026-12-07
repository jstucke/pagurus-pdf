//! FormCalc scripts (ADR 0008): the subset the target forms use, parsed and evaluated here
//! rather than translated to JavaScript.
//!
//! The subset: numbers (`12`, `0.3`, `.5`, `1.5e2`), strings (`"…"`, `""` for a quote), `+ - * /`,
//! unary `-` and `+`, parentheses, references and assignments to them. A reference is a
//! bare name searched for from the script's node as JavaScript's names are, a dotted path
//! (`Form1.Costs.Train`, with `[n]` and `#class` steps), `$` (the node itself), `$.…`,
//! `$form.…` or `xfa.form.…` (`crate::som`), optionally ending in `.rawValue` (the same value).
//! Expressions follow one another, on separate lines or not; `;` and `//` start a comment to the
//! end of the line, as in FormCalc. Anything else (function calls, `if`, `var`, comparisons,
//! other properties such as `presence`, relative indexes `[+1]`, `[*]`…) doesn't parse.
//!
//! A reference in arithmetic is its field's value as a number: a string that isn't one counts
//! as 0, an empty field as 0 too unless every operand is empty (then the result is). A script's
//! value is its last expression's; an assignment's is what it assigned. A result written to a
//! field is rounded to 15 significant digits, so `12 * 0.3` gives `3.6`; one too large for a
//! number stops the script.

use crate::form::{Form, Kind, NodeId};
use crate::scripts::{raw_value, set_raw_value};
use crate::som::{self, Som};

/// A parsed script: its expressions in order.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Program(Vec<Expr>);

#[derive(Debug, Clone, PartialEq)]
enum Expr {
    Number(f64),
    Text(String),
    Ref(String),
    Negate(Box<Expr>),
    /// Unary `+`: its operand as a number.
    Plus(Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
    Assign(String, Box<Expr>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Add,
    Subtract,
    Multiply,
    Divide,
}

/// A value scripts work with.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    Null,
    Number(f64),
    Text(String),
}

impl Value {
    /// The value as a field stores it (None: null).
    pub(crate) fn into_text(self) -> Option<String> {
        match self {
            Value::Null => None,
            Value::Number(n) => Some(number_text(n)),
            Value::Text(t) => Some(t),
        }
    }

    /// The value in arithmetic: None if it's null.
    fn number(&self) -> Option<f64> {
        match self {
            Value::Null => None,
            Value::Number(n) => Some(*n),
            Value::Text(t) => Some(t.trim().parse().ok().filter(|n: &f64| n.is_finite()).unwrap_or(0.0)),
        }
    }
}

/// `n` as FormCalc writes a number: 15 significant digits at most, no trailing zeros.
fn number_text(n: f64) -> String {
    let rounded: f64 = format!("{n:.14e}").parse().unwrap_or(n);
    if rounded == 0.0 { "0".into() } else { rounded.to_string() }
}

/// Words FormCalc keeps for itself: never references.
const KEYWORDS: &[&str] = &[
    "and", "break", "continue", "do", "downto", "else", "elseif", "end", "endfor", "endfunc", "endif", "endwhile",
    "eq", "exit", "for", "foreach", "func", "ge", "gt", "if", "in", "infinity", "le", "lt", "nan", "ne", "not", "null",
    "or", "return", "step", "then", "throw", "upto", "var", "while",
];

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Text(String),
    Ref(String),
    /// `+ - * / = ( )`.
    Punct(char),
}

/// Parses `source` into the subset; the error says what's outside it.
pub(crate) fn parse(source: &str) -> Result<Program, String> {
    let mut parser = Parser { tokens: lex(source)?, at: 0 };
    let mut out = Vec::new();
    while parser.peek().is_some() {
        out.push(parser.expression()?);
    }
    Ok(Program(out))
}

fn lex(source: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let next = chars.get(i + 1).copied();
        if c.is_whitespace() {
            i += 1;
        } else if c == ';' || (c == '/' && next == Some('/')) {
            // To the line's end: Designer writes line breaks as CR (`&#xD;`).
            while chars.get(i).is_some_and(|&c| c != '\n' && c != '\r') {
                i += 1;
            }
        } else if c.is_ascii_digit() || (c == '.' && next.is_some_and(|n| n.is_ascii_digit())) {
            let start = i;
            while chars.get(i).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
                i += 1;
            }
            if chars.get(i).is_some_and(|c| matches!(c, 'e' | 'E')) {
                i += 1;
                if chars.get(i).is_some_and(|c| matches!(c, '+' | '-')) {
                    i += 1;
                }
                while chars.get(i).is_some_and(char::is_ascii_digit) {
                    i += 1;
                }
            }
            let text: String = chars[start..i].iter().collect();
            let number = text.parse().ok().filter(|n: &f64| n.is_finite());
            out.push(Token::Number(number.ok_or_else(|| format!("the number {text}"))?));
        } else if c == '"' {
            let mut text = String::new();
            i += 1;
            loop {
                match (chars.get(i), chars.get(i + 1)) {
                    (Some('"'), Some('"')) => {
                        text.push('"');
                        i += 2;
                    }
                    (Some('"'), _) => break,
                    (Some(&c), _) => {
                        text.push(c);
                        i += 1;
                    }
                    (None, _) => return Err("a string without its closing quote".into()),
                }
            }
            i += 1;
            out.push(Token::Text(text));
        } else if is_name_start(c) || c == '$' {
            let start = i;
            i = reference_end(&chars, i);
            let written: String = chars[start..i].iter().collect();
            let reference = checked_reference(&written)?;
            let after = chars[i..].iter().find(|c| !c.is_whitespace());
            if after == Some(&'(') {
                return Err(format!("calling {written}"));
            }
            out.push(Token::Ref(reference));
        } else if "+-*/()".contains(c) || (c == '=' && next != Some('=')) {
            out.push(Token::Punct(c));
            i += 1;
        } else {
            return Err(format!("the operator {c}"));
        }
    }
    Ok(out)
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '#'
}

/// Where the reference starting at `start` ends: name characters, `[…]` indexes, and dots
/// followed by another step.
fn reference_end(chars: &[char], start: usize) -> usize {
    let mut i = start + 1;
    loop {
        match chars.get(i) {
            Some(&c) if c.is_alphanumeric() || c == '_' || c == '$' => i += 1,
            Some('[') => match chars[i..].iter().position(|&c| c == ']') {
                Some(close) => i += close + 1,
                None => return i,
            },
            Some('.') if chars.get(i + 1).is_some_and(|&c| is_name_start(c)) => i += 2,
            _ => return i,
        }
    }
}

/// Properties of a node in FormCalc, never names of its children. Only `rawValue`, as the last
/// step, is in the subset: it's the field's value, as the reference alone.
const PROPERTIES: &[&str] = &[
    "rawValue",
    "formattedValue",
    "value",
    "presence",
    "parent",
    "index",
    "name",
    "className",
    "somExpression",
    "isNull",
    "mandatory",
    "access",
    "instanceManager",
    "all",
    "nodes",
    "length",
    "boundItem",
];

/// `reference` as the subset resolves it (without a last `.rawValue`): `$`, `$.…`, `$form.…`,
/// `xfa.form.…`, or names, with only `[n]` indexes, none a keyword or a property.
fn checked_reference(reference: &str) -> Result<String, String> {
    let bad = || format!("the reference {reference}");
    let full = reference.strip_suffix(".rawValue").unwrap_or(reference);
    let rest = match full {
        "$" => return Ok(full.into()),
        r if r.starts_with('$') => r.strip_prefix("$.").or_else(|| r.strip_prefix("$form.")).ok_or_else(bad)?,
        r if r == "xfa" || r.starts_with("xfa.") || r.starts_with("xfa[") => {
            r.strip_prefix("xfa.form.").or_else(|| r.strip_prefix("xfa[0].form[0].")).ok_or_else(bad)?
        }
        r => r,
    };
    for step in rest.split('.') {
        let (name, index) = match step.strip_suffix(']').and_then(|s| s.split_once('[')) {
            Some((name, index)) => (name, Some(index)),
            None => (step, None),
        };
        let plain = name.strip_prefix('#').unwrap_or(name);
        let bad_name = plain.is_empty()
            || plain.contains(['$', '#', '[', ']'])
            || KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(name))
            || PROPERTIES.contains(&name);
        // Digits only: `[+1]` and `[-1]` are relative to the script's own instance.
        let bad_index = index.is_some_and(|i| i.trim().is_empty() || !i.trim().bytes().all(|b| b.is_ascii_digit()));
        if bad_name || bad_index {
            return Err(bad());
        }
    }
    Ok(full.into())
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        token
    }

    /// Takes punctuation `c` if it's next.
    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(&Token::Punct(c));
        if found {
            self.at += 1;
        }
        found
    }

    fn expression(&mut self) -> Result<Expr, String> {
        if let (Some(Token::Ref(r)), Some(Token::Punct('='))) = (self.peek(), self.tokens.get(self.at + 1)) {
            let r = r.clone();
            self.at += 2;
            return Ok(Expr::Assign(r, Box::new(self.expression()?)));
        }
        self.additive()
    }

    fn additive(&mut self) -> Result<Expr, String> {
        let mut left = self.multiplicative()?;
        loop {
            let op = match self.peek() {
                Some(Token::Punct('+')) => Op::Add,
                Some(Token::Punct('-')) => Op::Subtract,
                _ => return Ok(left),
            };
            self.at += 1;
            left = Expr::Binary(op, Box::new(left), Box::new(self.multiplicative()?));
        }
    }

    fn multiplicative(&mut self) -> Result<Expr, String> {
        let mut left = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(Token::Punct('*')) => Op::Multiply,
                Some(Token::Punct('/')) => Op::Divide,
                _ => return Ok(left),
            };
            self.at += 1;
            left = Expr::Binary(op, Box::new(left), Box::new(self.unary()?));
        }
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat('-') {
            return Ok(Expr::Negate(Box::new(self.unary()?)));
        }
        if self.eat('+') {
            return Ok(Expr::Plus(Box::new(self.unary()?)));
        }
        match self.next() {
            Some(Token::Number(n)) => Ok(Expr::Number(n)),
            Some(Token::Text(t)) => Ok(Expr::Text(t)),
            Some(Token::Ref(r)) => Ok(Expr::Ref(r)),
            Some(Token::Punct('(')) => {
                let inner = self.expression()?;
                if !self.eat(')') {
                    return Err("a parenthesis left open".into());
                }
                Ok(inner)
            }
            Some(Token::Punct(c)) => Err(format!("{c} where a value belongs")),
            None => Err("the script ends where a value belongs".into()),
        }
    }
}

impl Program {
    /// Runs the script on node `node` of `form`: its value (None if it has no expression), or
    /// the error that stopped it (what it assigned before stays).
    pub(crate) fn run(&self, form: &mut Form, node: NodeId) -> Result<Option<Value>, String> {
        let mut last = None;
        for expr in &self.0 {
            last = Some(evaluate(expr, form, node)?);
        }
        Ok(last)
    }
}

fn evaluate(expr: &Expr, form: &mut Form, node: NodeId) -> Result<Value, String> {
    Ok(match expr {
        Expr::Number(n) => Value::Number(*n),
        Expr::Text(t) => Value::Text(t.clone()),
        Expr::Ref(r) => {
            let id = field(form, node, r)?;
            raw_value(form, id).map_or(Value::Null, Value::Text)
        }
        Expr::Negate(inner) => match evaluate(inner, form, node)?.number() {
            Some(n) => Value::Number(-n),
            None => Value::Null,
        },
        Expr::Plus(inner) => evaluate(inner, form, node)?.number().map_or(Value::Null, Value::Number),
        Expr::Binary(op, left, right) => {
            let (left, right) = (evaluate(left, form, node)?.number(), evaluate(right, form, node)?.number());
            if left.is_none() && right.is_none() {
                return Ok(Value::Null);
            }
            let (a, b) = (left.unwrap_or(0.0), right.unwrap_or(0.0));
            let n = match op {
                Op::Add => a + b,
                Op::Subtract => a - b,
                Op::Multiply => a * b,
                Op::Divide if b == 0.0 => return Err("division by zero".into()),
                Op::Divide => a / b,
            };
            if !n.is_finite() {
                return Err("a number too large".into());
            }
            Value::Number(n)
        }
        Expr::Assign(r, inner) => {
            let value = evaluate(inner, form, node)?;
            let id = field(form, node, r)?;
            set_raw_value(form, id, value.clone().into_text());
            value
        }
    })
}

/// The field or exclusion group `reference` names from node `node`.
fn field(form: &Form, node: NodeId, reference: &str) -> Result<NodeId, String> {
    match som::resolve(form, node, reference).into_iter().next() {
        Some(Som::Node(id)) if matches!(form.node(id).kind, Kind::Field | Kind::ExclGroup) => Ok(id),
        Some(_) => Err(format!("{reference} has no value")),
        None => Err(format!("{reference} names nothing")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_with_15_significant_digits() {
        assert_eq!(number_text(12.0 * 0.3), "3.6");
        assert_eq!(number_text(0.1 + 0.2), "0.3");
        assert_eq!(number_text(-0.0), "0");
        assert_eq!(number_text(1234.5), "1234.5");
        assert_eq!(number_text(-7.0), "-7");
    }

    #[test]
    fn designers_calculations_parse() {
        for code in [
            "$ = Kilometer * Pauschale",
            "$ = Form1.Page1.Travel.Train.Cost + Form1.Page1.Travel.Flight.Cost",
            "$ = Table1.Row1[2].#field[0] + $.parent_x",
            "$ = Straße_1 - 1",
        ] {
            assert!(parse(code).is_ok(), "{code}: {:?}", parse(code));
        }
    }

    #[test]
    fn assignment_binds_loosest_and_operators_left_to_right() {
        let Program(exprs) = parse("$ = 8 - 2 - 1").unwrap();
        let Expr::Assign(target, value) = &exprs[0] else { panic!("{exprs:?}") };
        assert_eq!(target, "$");
        let Expr::Binary(Op::Subtract, left, _) = value.as_ref() else { panic!("{value:?}") };
        assert!(matches!(left.as_ref(), Expr::Binary(Op::Subtract, ..)));
    }
}
