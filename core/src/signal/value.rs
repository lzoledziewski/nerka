//! A signal's advanced value, `value(EXPR)` (docs/dev/signal-values.md): a
//! value worked out on a line from constants, the line's regex groups
//! (`$g`) and signals' states (`@x`), instead of a group's capture.
//!
//! ```text
//! expr  := and ( "or" and )*
//! and   := not ( "and" not )*
//! not   := "not" not | cmp
//! cmp   := sum [ ( "==" | "!=" | "<" | "<=" | ">" | ">=" ) sum ]
//! sum   := term ( ( "+" | "-" ) term )*
//! term  := unary ( ( "*" | "/" ) unary )*
//! unary := "-" unary | atom
//! atom  := NUMBER | 'TEXT' | "TEXT" | WORD | "$" GROUP | "has($" GROUP ")"
//!        | "@" NAME [ ".elapsed" | ".remaining" ] | "(" expr ")"
//!        | "if(" expr "," expr "," expr ")"
//! ```
//!
//! A comparison of two values that read as numbers compares numbers, else
//! text; comparisons and `and` / `or` / `not` give 1 or 0. `if(C, A, B)`
//! is A where C holds (a number not 0, a text not empty), else B; only
//! the side chosen is worked out. A value that
//! needs what isn't there (a group that didn't match, a signal without a
//! state, a division by zero, arithmetic on text) is none: the line
//! carries no value.

use crate::signal::{SignalView, parse_num};

/// A parsed `value(…)`.
#[derive(Debug, Clone)]
pub struct ValueExpr {
    src: String,
    node: Node,
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Num(f64),
    Text(Vec<u8>),
    Group(String),
    Has(String),
    Signal(String, SignalView),
    Neg(Box<Node>),
    Not(Box<Node>),
    Bin(Op, Box<Node>, Box<Node>),
    If(Box<Node>, Box<Node>, Box<Node>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

/// A value while it is worked out.
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Num(f64),
    Text(Vec<u8>),
}

impl Val {
    fn num(&self) -> Option<f64> {
        match self {
            Val::Num(n) => Some(*n),
            Val::Text(t) => parse_num(t),
        }
    }

    fn truth(&self) -> bool {
        match self {
            Val::Num(n) => *n != 0.0,
            Val::Text(t) => !t.is_empty(),
        }
    }
}

fn bool_val(b: bool) -> Val {
    Val::Num(if b { 1.0 } else { 0.0 })
}

/// What a value reads on its line.
pub trait Inputs {
    /// Regex group `name` of the line's query, if it captured.
    fn group(&self, name: &str) -> Option<Vec<u8>>;
    /// Signal `name`'s state (or `.elapsed` / `.remaining`) on the line.
    fn signal(&self, name: &str, view: SignalView) -> Option<Val>;
}

/// An error and its byte position in the expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueError {
    pub msg: String,
    pub pos: usize,
}

impl ValueExpr {
    pub fn parse(src: &str) -> Result<ValueExpr, ValueError> {
        if src.len() > MAX_LEN {
            return Err(ValueError { msg: format!("longer than {MAX_LEN} characters"), pos: MAX_LEN });
        }
        let mut p = Parser { s: src.as_bytes(), at: 0, depth: 0 };
        p.blank();
        if p.at == p.s.len() {
            return Err(ValueError { msg: "an empty value".into(), pos: 0 });
        }
        let node = p.expr()?;
        p.blank();
        if p.at < p.s.len() {
            return Err(p.err("expected an operator or the end"));
        }
        Ok(ValueExpr { src: src.trim().to_owned(), node })
    }

    /// The expression as written.
    pub fn source(&self) -> &str {
        &self.src
    }

    /// The signals it reads (lower case, each once, in order).
    pub fn signals(&self) -> Vec<String> {
        let mut out = Vec::new();
        walk(&self.node, &mut |n| {
            if let Node::Signal(s, _) = n
                && !out.contains(s)
            {
                out.push(s.clone());
            }
        });
        out
    }

    /// The signals it reads with the side read (`@x`, `@x.elapsed`), each
    /// once.
    pub fn reads(&self) -> Vec<(String, SignalView)> {
        let mut out = Vec::new();
        walk(&self.node, &mut |n| {
            if let Node::Signal(s, view) = n
                && !out.iter().any(|(o, v)| o == s && v == view)
            {
                out.push((s.clone(), *view));
            }
        });
        out
    }

    /// The regex groups it reads (each once, in order).
    pub fn groups(&self) -> Vec<String> {
        let mut out = Vec::new();
        walk(&self.node, &mut |n| {
            if let Node::Group(g) | Node::Has(g) = n
                && !out.contains(g)
            {
                out.push(g.clone());
            }
        });
        out
    }

    /// Whether its result is text where it is written (a quoted text or a
    /// word at the top): its kind is then `enum`.
    pub fn gives_text(&self) -> bool {
        fn text(n: &Node) -> bool {
            match n {
                Node::Text(_) => true,
                Node::If(_, a, b) => text(a) && text(b),
                _ => false,
            }
        }
        text(&self.node)
    }

    /// The value on a line that reads `inputs`; none if it needs what
    /// isn't there.
    pub fn eval(&self, inputs: &dyn Inputs) -> Option<Val> {
        eval(&self.node, inputs)
    }
}

fn walk(n: &Node, f: &mut dyn FnMut(&Node)) {
    f(n);
    match n {
        Node::Neg(x) | Node::Not(x) => walk(x, f),
        Node::Bin(_, a, b) => {
            walk(a, f);
            walk(b, f);
        }
        Node::If(c, a, b) => {
            walk(c, f);
            walk(a, f);
            walk(b, f);
        }
        _ => {}
    }
}

fn eval(n: &Node, inputs: &dyn Inputs) -> Option<Val> {
    Some(match n {
        Node::Num(v) => Val::Num(*v),
        Node::Text(t) => Val::Text(t.clone()),
        Node::Group(g) => Val::Text(inputs.group(g)?),
        Node::Has(g) => bool_val(inputs.group(g).is_some()),
        Node::Signal(s, view) => inputs.signal(s, *view)?,
        Node::Neg(x) => Val::Num(-eval(x, inputs)?.num()?),
        Node::Not(x) => bool_val(!eval(x, inputs)?.truth()),
        Node::If(c, a, b) => eval(if eval(c, inputs)?.truth() { a } else { b }, inputs)?,
        Node::Bin(Op::And, a, b) => bool_val(eval(a, inputs)?.truth() && eval(b, inputs)?.truth()),
        Node::Bin(Op::Or, a, b) => bool_val(eval(a, inputs)?.truth() || eval(b, inputs)?.truth()),
        Node::Bin(op, a, b) => {
            let (a, b) = (eval(a, inputs)?, eval(b, inputs)?);
            let nums = a.num().zip(b.num());
            match op {
                Op::Add | Op::Sub | Op::Mul | Op::Div => {
                    let (x, y) = nums?;
                    let v = match op {
                        Op::Add => x + y,
                        Op::Sub => x - y,
                        Op::Mul => x * y,
                        _ if y == 0.0 => return None,
                        _ => x / y,
                    };
                    v.is_finite().then_some(Val::Num(v))?
                }
                _ => {
                    let ord = match nums {
                        Some((x, y)) => x.partial_cmp(&y)?,
                        None => text(&a).cmp(&text(&b)),
                    };
                    use std::cmp::Ordering::*;
                    bool_val(match op {
                        Op::Eq => ord == Equal,
                        Op::Ne => ord != Equal,
                        Op::Lt => ord == Less,
                        Op::Le => ord != Greater,
                        Op::Gt => ord == Greater,
                        _ => ord != Less,
                    })
                }
            }
        }
    })
}

/// A value as text, for comparing with text.
fn text(v: &Val) -> Vec<u8> {
    match v {
        Val::Num(n) => n.to_string().into_bytes(),
        Val::Text(t) => t.clone(),
    }
}

struct Parser<'a> {
    s: &'a [u8],
    at: usize,
    /// Parentheses, `not` and `-` open here.
    depth: usize,
}

/// A value longer than this, or nested deeper, is an error, not a stack
/// overflow: its tree is walked by recursion (review 2026-12-19).
pub const MAX_LEN: usize = 1024;
pub const MAX_DEPTH: usize = 64;

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

impl Parser<'_> {
    fn err(&self, msg: &str) -> ValueError {
        ValueError { msg: msg.into(), pos: self.at }
    }

    fn blank(&mut self) {
        while self.s.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    /// Takes `tok` (after blanks) if it is next; a keyword only as a whole word.
    fn eat(&mut self, tok: &str) -> bool {
        self.blank();
        let end = self.at + tok.len();
        let Some(next) = self.s.get(self.at..end) else { return false };
        if !next.eq_ignore_ascii_case(tok.as_bytes()) {
            return false;
        }
        if tok.bytes().all(is_word) && self.s.get(end).is_some_and(|&b| is_word(b)) {
            return false;
        }
        self.at = end;
        true
    }

    fn word(&mut self) -> &str {
        let start = self.at;
        while self.s.get(self.at).is_some_and(|&b| is_word(b)) {
            self.at += 1;
        }
        std::str::from_utf8(&self.s[start..self.at]).unwrap_or_default()
    }

    fn expr(&mut self) -> Result<Node, ValueError> {
        let mut a = self.and()?;
        while self.eat("or") {
            a = Node::Bin(Op::Or, Box::new(a), Box::new(self.and()?));
        }
        Ok(a)
    }

    fn and(&mut self) -> Result<Node, ValueError> {
        let mut a = self.not()?;
        while self.eat("and") {
            a = Node::Bin(Op::And, Box::new(a), Box::new(self.not()?));
        }
        Ok(a)
    }

    /// One level deeper: counted, past [`MAX_DEPTH`] an error.
    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, ValueError>) -> Result<T, ValueError> {
        if self.depth >= MAX_DEPTH {
            return Err(self.err(&format!("nested more than {MAX_DEPTH} deep")));
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    fn not(&mut self) -> Result<Node, ValueError> {
        if self.eat("not") {
            return Ok(Node::Not(Box::new(self.nested(Self::not)?)));
        }
        self.cmp()
    }

    fn cmp(&mut self) -> Result<Node, ValueError> {
        let a = self.sum()?;
        for (tok, op) in [("==", Op::Eq), ("!=", Op::Ne), ("<=", Op::Le), (">=", Op::Ge), ("<", Op::Lt), (">", Op::Gt)]
        {
            if self.eat(tok) {
                return Ok(Node::Bin(op, Box::new(a), Box::new(self.sum()?)));
            }
        }
        self.blank();
        if self.s.get(self.at) == Some(&b'=') {
            return Err(self.err("write == to compare"));
        }
        Ok(a)
    }

    fn sum(&mut self) -> Result<Node, ValueError> {
        let mut a = self.term()?;
        loop {
            let op = if self.eat("+") {
                Op::Add
            } else if self.eat("-") {
                Op::Sub
            } else {
                return Ok(a);
            };
            a = Node::Bin(op, Box::new(a), Box::new(self.term()?));
        }
    }

    fn term(&mut self) -> Result<Node, ValueError> {
        let mut a = self.unary()?;
        loop {
            let op = if self.eat("*") {
                Op::Mul
            } else if self.eat("/") {
                Op::Div
            } else {
                return Ok(a);
            };
            a = Node::Bin(op, Box::new(a), Box::new(self.unary()?));
        }
    }

    fn unary(&mut self) -> Result<Node, ValueError> {
        if self.eat("-") {
            return Ok(Node::Neg(Box::new(self.nested(Self::unary)?)));
        }
        self.atom()
    }

    fn group_name(&mut self) -> Result<String, ValueError> {
        let name = self.word().to_owned();
        if name.is_empty() {
            return Err(self.err("expected a group's name after $"));
        }
        Ok(name)
    }

    fn atom(&mut self) -> Result<Node, ValueError> {
        self.blank();
        let Some(&c) = self.s.get(self.at) else { return Err(self.err("expected a value")) };
        match c {
            b'(' => {
                self.at += 1;
                let e = self.nested(Self::expr)?;
                if !self.eat(")") {
                    return Err(self.err("expected )"));
                }
                Ok(e)
            }
            b'\'' | b'"' => {
                let start = self.at;
                let end =
                    self.s[start + 1..].iter().position(|&b| b == c).ok_or_else(|| self.err("text not closed"))?;
                self.at = start + 1 + end + 1;
                Ok(Node::Text(self.s[start + 1..start + 1 + end].to_vec()))
            }
            b'$' => {
                self.at += 1;
                Ok(Node::Group(self.group_name()?))
            }
            b'@' => {
                self.at += 1;
                let name = self.word().to_ascii_lowercase();
                if name.is_empty() {
                    return Err(self.err("expected a signal's name after @"));
                }
                let mut view = SignalView::State;
                if self.s.get(self.at) == Some(&b'.') {
                    self.at += 1;
                    let at = self.at;
                    view = match self.word().to_ascii_lowercase().as_str() {
                        "elapsed" => SignalView::Elapsed,
                        "remaining" => SignalView::Remaining,
                        _ => return Err(ValueError { msg: "a value reads .elapsed or .remaining".into(), pos: at }),
                    };
                }
                Ok(Node::Signal(name, view))
            }
            b'0'..=b'9' | b'.' => {
                let start = self.at;
                while self.s.get(self.at).is_some_and(|&b| b.is_ascii_alphanumeric() || b == b'.') {
                    self.at += 1;
                }
                parse_num(&self.s[start..self.at])
                    .map(Node::Num)
                    .ok_or(ValueError { msg: "not a number".into(), pos: start })
            }
            _ if is_word(c) => {
                let start = self.at;
                let w = self.word().to_owned();
                if w.eq_ignore_ascii_case("has") {
                    if !(self.eat("(") && self.eat("$")) {
                        return Err(self.err("write has($GROUP)"));
                    }
                    let g = self.group_name()?;
                    if !self.eat(")") {
                        return Err(self.err("expected )"));
                    }
                    return Ok(Node::Has(g));
                }
                if w.eq_ignore_ascii_case("if") && self.eat("(") {
                    return self.nested(|p| {
                        let part = |p: &mut Self, then: &str| {
                            let e = p.expr()?;
                            if p.eat(then) { Ok(e) } else { Err(p.err("write if(CONDITION, THEN, ELSE)")) }
                        };
                        let c = part(p, ",")?;
                        let a = part(p, ",")?;
                        let b = part(p, ")")?;
                        Ok(Node::If(Box::new(c), Box::new(a), Box::new(b)))
                    });
                }
                if ["and", "or", "not"].iter().any(|k| w.eq_ignore_ascii_case(k)) {
                    return Err(ValueError { msg: format!("expected a value, not '{w}'"), pos: start });
                }
                Ok(Node::Text(w.into_bytes()))
            }
            _ => Err(self.err("expected a value")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Line<'a> {
        groups: &'a [(&'a str, &'a str)],
        signals: &'a [(&'a str, Val)],
    }

    impl Inputs for Line<'_> {
        fn group(&self, name: &str) -> Option<Vec<u8>> {
            self.groups.iter().find(|(g, _)| *g == name).map(|(_, v)| v.as_bytes().to_vec())
        }
        fn signal(&self, name: &str, view: SignalView) -> Option<Val> {
            let v = self.signals.iter().find(|(s, _)| *s == name).map(|(_, v)| v.clone())?;
            match view {
                SignalView::State => Some(v),
                _ => Some(Val::Num(2.5)),
            }
        }
    }

    fn on(expr: &str) -> Option<Val> {
        let line = Line {
            groups: &[("s", "started"), ("v", "12"), ("w", "")],
            signals: &[("speed", Val::Num(50.0)), ("gear", Val::Text(b"D".to_vec())), ("n", Val::Num(3.0))],
        };
        ValueExpr::parse(expr).unwrap_or_else(|e| panic!("{expr}: {e:?}")).eval(&line)
    }

    #[test]
    fn values_on_a_line() {
        let n = |x: f64| Some(Val::Num(x));
        assert_eq!(on("1"), n(1.0));
        assert_eq!(on("0x10"), n(16.0));
        assert_eq!(on("$v * 3.6"), n(43.2));
        assert_eq!(on("($v + 3) / 5"), n(3.0));
        assert_eq!(on("-$v + 2 * 3"), n(-6.0));
        assert_eq!(on("$s == started"), n(1.0));
        assert_eq!(on("$s == 'stopped'"), n(0.0));
        assert_eq!(on("$s"), Some(Val::Text(b"started".to_vec())));
        assert_eq!(on("idle"), Some(Val::Text(b"idle".to_vec())));
        assert_eq!(on("$v == 12.0"), n(1.0), "numbers compare as numbers");
        assert_eq!(on("$v > 9"), n(1.0));
        assert_eq!(on("@speed / 2 + @n"), n(28.0));
        assert_eq!(on("@gear == D and @speed >= 50"), n(1.0));
        assert_eq!(on("not (@gear == D) or @n < 1"), n(0.0));
        assert_eq!(on("@speed.elapsed"), n(2.5));
        assert_eq!(on("has($s)"), n(1.0));
        assert_eq!(on("has($x)"), n(0.0));
        // What isn't there: no value.
        assert_eq!(on("$x"), None);
        assert_eq!(on("@nothing + 1"), None);
        assert_eq!(on("$v / 0"), None);
        assert_eq!(on("$s * 2"), None, "text isn't a number");
    }

    #[test]
    fn if_picks_one_side() {
        let t = |s: &str| Some(Val::Text(s.as_bytes().to_vec()));
        assert_eq!(on("if($v > 9, high, low)"), t("high"));
        assert_eq!(on("IF($v > 99, 'high', 'low')"), t("low"));
        assert_eq!(on("if(@speed > 100, 100, @speed)"), Some(Val::Num(50.0)));
        assert_eq!(on("if($s == reset, 0, @n + 1)"), Some(Val::Num(4.0)));
        assert_eq!(on("if($w, yes, no)"), t("no"), "empty text doesn't hold");
        assert_eq!(on("if($v == 1, on, if($v == 12, standby, off))"), t("standby"));
        assert_eq!(on("if(1, $v, $x)"), t("12"));
        assert_eq!(on("if(0, $x, 7)"), Some(Val::Num(7.0)), "the side not chosen isn't worked out");
        assert_eq!(on("if($x, 1, 2)"), None, "a condition that isn't there");
        assert_eq!(on("if(1, 2, 3) + 1"), Some(Val::Num(3.0)));
        assert_eq!(on("if"), t("if"), "a word without ( is text");
        let e = ValueExpr::parse("if($v > 9, high, low)").unwrap();
        assert!(e.gives_text());
        assert!(!ValueExpr::parse("if($v > 9, high, 0)").unwrap().gives_text());
        assert_eq!(ValueExpr::parse("if(@a, @b, $g)").unwrap().signals(), ["a", "b"]);
        assert_eq!(ValueExpr::parse("if(@a, @b, $g)").unwrap().groups(), ["g"]);
    }

    #[test]
    fn what_it_reads() {
        let e = ValueExpr::parse("@a + @B * has($g) - $h + @a.elapsed").unwrap();
        assert_eq!(e.signals(), ["a", "b"]);
        assert_eq!(e.groups(), ["g", "h"]);
        assert!(ValueExpr::parse("idle").unwrap().gives_text());
        assert!(!ValueExpr::parse("$s == idle").unwrap().gives_text());
        assert_eq!(ValueExpr::parse("  @a +  1 ").unwrap().source(), "@a +  1");
    }

    #[test]
    fn errors_say_where() {
        let e = |s: &str| ValueExpr::parse(s).unwrap_err();
        assert_eq!(e(""), ValueError { msg: "an empty value".into(), pos: 0 });
        assert_eq!(e("$s = on"), ValueError { msg: "write == to compare".into(), pos: 3 });
        assert_eq!(e("(1 + 2"), ValueError { msg: "expected )".into(), pos: 6 });
        assert_eq!(e("1 +"), ValueError { msg: "expected a value".into(), pos: 3 });
        assert_eq!(e("@x.speed"), ValueError { msg: "a value reads .elapsed or .remaining".into(), pos: 3 });
        assert_eq!(e("'open"), ValueError { msg: "text not closed".into(), pos: 0 });
        assert_eq!(e("has(s)"), ValueError { msg: "write has($GROUP)".into(), pos: 4 });
        assert_eq!(e("1 2"), ValueError { msg: "expected an operator or the end".into(), pos: 2 });
        assert_eq!(e("and"), ValueError { msg: "expected a value, not 'and'".into(), pos: 0 });
        assert_eq!(e("$"), ValueError { msg: "expected a group's name after $".into(), pos: 1 });
        assert_eq!(e("if(1, 2)"), ValueError { msg: "write if(CONDITION, THEN, ELSE)".into(), pos: 7 });
        assert_eq!(e("if(1, 2, 3"), ValueError { msg: "write if(CONDITION, THEN, ELSE)".into(), pos: 10 });
        assert_eq!(e("if(1 2, 3, 4)"), ValueError { msg: "write if(CONDITION, THEN, ELSE)".into(), pos: 5 });
    }

    /// Review 2026-12-19: a value nested deep, or a long chain, is an
    /// error, not a stack overflow (from a pack, a saved signal, an agent).
    #[test]
    fn a_deep_or_long_value_is_an_error_not_a_crash() {
        let deep = format!("{}1{}", "(".repeat(100_000), ")".repeat(100_000));
        let chain = format!("1{}", " + 1".repeat(100_000));
        for src in [deep, format!("{}1", "-".repeat(100_000)), format!("{}1", "not ".repeat(100_000)), chain] {
            assert!(ValueExpr::parse(&src).is_err(), "{} bytes parsed", src.len());
        }
        // Within the bounds: fine.
        assert!(ValueExpr::parse(&format!("{}1{}", "if(1, ".repeat(100), ", 0)".repeat(100))).is_err());
        let nested = format!("{}1{}", "(".repeat(50), ")".repeat(50));
        assert_eq!(on(&nested), Some(Val::Num(1.0)));
    }
}
