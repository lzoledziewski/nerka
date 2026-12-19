//! Lexer + recursive-descent parser for NFD.

use super::{BookmarkCond, CmpOp, Cond, DslError, Expr, FieldCond, FieldTest, FirstCond, SignalCond, WindowCond};
use crate::event::Level;
use crate::signal::SignalView;
use regex::bytes::RegexBuilder;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Tok {
    LParen,
    RParen,
    /// `,` between the arguments of `before(…)`, `after(…)`, `around(…)`.
    Comma,
    And,
    Or,
    Not,
    Op(OpTok),
    Word(String),
    /// `@name`: a signal the tab defines.
    Signal(String, SignalView),
    Str(String),
    Regex {
        pat: String,
        ci: bool,
    },
    End,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum OpTok {
    Cmp(CmpOp),
    Match,
    NotMatch,
}

struct Lexer<'a> {
    s: &'a str,
    pos: usize,
}

fn err<T>(msg: impl Into<String>, pos: usize) -> Result<T, DslError> {
    Err(DslError { msg: msg.into(), pos })
}

impl<'a> Lexer<'a> {
    fn peek_char(&self) -> Option<char> {
        self.s[self.pos..].chars().next()
    }

    fn next(&mut self) -> Result<(Tok, usize), DslError> {
        while self.peek_char().is_some_and(char::is_whitespace) {
            self.pos += self.peek_char().unwrap().len_utf8();
        }
        let start = self.pos;
        let rest = &self.s[self.pos..];
        let Some(c) = rest.chars().next() else { return Ok((Tok::End, start)) };

        let two = rest.get(..2).unwrap_or("");
        let op2 = match two {
            "==" => Some(Tok::Op(OpTok::Cmp(CmpOp::Eq))),
            "!=" => Some(Tok::Op(OpTok::Cmp(CmpOp::Ne))),
            ">=" => Some(Tok::Op(OpTok::Cmp(CmpOp::Ge))),
            "<=" => Some(Tok::Op(OpTok::Cmp(CmpOp::Le))),
            "!~" => Some(Tok::Op(OpTok::NotMatch)),
            "&&" => Some(Tok::And),
            "||" => Some(Tok::Or),
            _ => None,
        };
        if let Some(t) = op2 {
            self.pos += 2;
            return Ok((t, start));
        }
        let one = match c {
            '(' => Some(Tok::LParen),
            ')' => Some(Tok::RParen),
            ',' => Some(Tok::Comma),
            '>' => Some(Tok::Op(OpTok::Cmp(CmpOp::Gt))),
            '<' => Some(Tok::Op(OpTok::Cmp(CmpOp::Lt))),
            '=' => Some(Tok::Op(OpTok::Cmp(CmpOp::Eq))),
            '~' => Some(Tok::Op(OpTok::Match)),
            '!' => Some(Tok::Not),
            _ => None,
        };
        if let Some(t) = one {
            self.pos += 1;
            return Ok((t, start));
        }
        if c == '/' || c == '"' {
            return self.delimited(c).map(|t| (t, start));
        }
        if c == '@' {
            let name = &rest[1..];
            let len = name.find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')).unwrap_or(name.len());
            if len == 0 {
                return err("expected a signal name after '@'", start + 1);
            }
            self.pos += 1 + len;
            let mut view = SignalView::State;
            if let Some(after) = name[len..].strip_prefix('.') {
                let vlen = after.find(|ch: char| !ch.is_ascii_alphabetic()).unwrap_or(after.len());
                let vpos = self.pos + 1;
                view = SignalView::parse(&after[..vlen]).ok_or_else(|| DslError {
                    msg: format!(
                        "unknown signal view '.{}' (state, event, changed, elapsed, remaining)",
                        &after[..vlen]
                    ),
                    pos: vpos,
                })?;
                self.pos = vpos + vlen;
            }
            return Ok((Tok::Signal(name[..len].to_ascii_lowercase(), view), start));
        }
        if c.is_alphanumeric() || c == '_' || c == '.' || c == '-' {
            let len = rest
                .find(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '.' || ch == '-'))
                .unwrap_or(rest.len());
            self.pos += len;
            let w = &rest[..len];
            let t = match w.to_ascii_uppercase().as_str() {
                "AND" => Tok::And,
                "OR" => Tok::Or,
                "NOT" => Tok::Not,
                _ => Tok::Word(w.to_owned()),
            };
            return Ok((t, start));
        }
        err(format!("unexpected character '{c}'"), start)
    }

    /// `/regex/flags` or `"string"`. Inside, `\<delim>` escapes the delimiter;
    /// for regexes every other backslash is kept for the regex engine.
    fn delimited(&mut self, delim: char) -> Result<Tok, DslError> {
        let start = self.pos;
        self.pos += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.peek_char() else {
                return err(format!("unterminated {}", if delim == '/' { "regex" } else { "string" }), start);
            };
            self.pos += c.len_utf8();
            if c == delim {
                break;
            }
            if c == '\\' {
                match self.peek_char() {
                    Some(n) if n == delim => {
                        out.push(n);
                        self.pos += 1;
                    }
                    Some('\\') if delim == '"' => {
                        out.push('\\');
                        self.pos += 1;
                    }
                    _ => out.push('\\'),
                }
                continue;
            }
            out.push(c);
        }
        if delim == '"' {
            return Ok(Tok::Str(out));
        }
        let mut ci = false;
        while let Some(f) = self.peek_char().filter(char::is_ascii_alphabetic) {
            match f {
                'i' => ci = true,
                _ => return err(format!("unknown regex flag '{f}' (supported: i)"), self.pos),
            }
            self.pos += 1;
        }
        Ok(Tok::Regex { pat: out, ci })
    }
}

struct Parser<'a> {
    lex: Lexer<'a>,
    tok: Tok,
    pos: usize,
    /// Parentheses, NOT, first( and windows open here.
    depth: usize,
}

/// Nesting deeper than this is an error, not a stack overflow (a query can
/// come from a pack, a saved check or an agent; review 2026-12-19).
pub const MAX_DEPTH: usize = 128;

/// Every token of `src` with its byte range (without the final `End`).
pub(super) fn tokens(src: &str) -> Result<Vec<(Tok, std::ops::Range<usize>)>, DslError> {
    let mut lex = Lexer { s: src, pos: 0 };
    let mut out = Vec::new();
    loop {
        let (t, start) = lex.next()?;
        if t == Tok::End {
            return Ok(out);
        }
        out.push((t, start..lex.pos));
    }
}

pub fn parse(src: &str) -> Result<Expr, DslError> {
    parse_query(src).map_err(|mut e| {
        // Right after a regex: often a slash meant inside it (`/api/(get|put)/`),
        // or `\/` lost to JSON, where `\/` is only `/`.
        let before = src.get(..e.pos).unwrap_or(src).trim_end();
        if e.msg.starts_with("unexpected") && before.ends_with('/') && before.matches('/').count() >= 2 {
            e.msg +=
                r"; a / ended the regex before it: for a slash inside a regex write [/] (or \/; in a JSON string \\/)";
        }
        e
    })
}

fn parse_query(src: &str) -> Result<Expr, DslError> {
    let mut lex = Lexer { s: src, pos: 0 };
    let (tok, pos) = lex.next()?;
    let mut p = Parser { lex, tok, pos, depth: 0 };
    if p.tok == Tok::End {
        return err("empty query", 0);
    }
    let e = p.or()?;
    if p.tok != Tok::End {
        return err(format!("unexpected {}", describe(&p.tok)), p.pos);
    }
    Ok(e)
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::End => "end of query".into(),
        Tok::Word(w) => format!("'{w}'"),
        Tok::Signal(s, _) => format!("'@{s}'"),
        Tok::RParen => "')'".into(),
        Tok::Comma => "','".into(),
        t => format!("{t:?}").to_lowercase(),
    }
}

impl Parser<'_> {
    fn bump(&mut self) -> Result<Tok, DslError> {
        let (t, p) = self.lex.next()?;
        self.pos = p;
        Ok(std::mem::replace(&mut self.tok, t))
    }

    fn or(&mut self) -> Result<Expr, DslError> {
        let mut xs = vec![self.and()?];
        while self.tok == Tok::Or {
            self.bump()?;
            xs.push(self.and()?);
        }
        Ok(if xs.len() == 1 { xs.pop().unwrap() } else { Expr::Or(xs) })
    }

    fn and(&mut self) -> Result<Expr, DslError> {
        let mut xs = vec![self.unary()?];
        while self.tok == Tok::And {
            self.bump()?;
            xs.push(self.unary()?);
        }
        Ok(if xs.len() == 1 { xs.pop().unwrap() } else { Expr::And(xs) })
    }

    /// Every nesting passes here: it is counted.
    fn unary(&mut self) -> Result<Expr, DslError> {
        if self.depth >= MAX_DEPTH {
            return err(format!("nested more than {MAX_DEPTH} deep (parentheses, NOT, first, windows)"), self.pos);
        }
        self.depth += 1;
        let e = self.unary_in();
        self.depth -= 1;
        e
    }

    fn unary_in(&mut self) -> Result<Expr, DslError> {
        if self.tok == Tok::Not {
            self.bump()?;
            return Ok(Expr::Not(Box::new(self.unary()?)));
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<Expr, DslError> {
        let pos = self.pos;
        match self.bump()? {
            Tok::LParen => {
                let e = self.or()?;
                if self.tok != Tok::RParen {
                    return err(format!("expected ')' but found {}", describe(&self.tok)), self.pos);
                }
                self.bump()?;
                Ok(e)
            }
            Tok::Regex { pat, ci } => Ok(Expr::Cond(Cond::RawMatch(regex(&pat, ci, pos)?))),
            Tok::Str(s) => Ok(Expr::Cond(Cond::RawMatch(regex(&regex::escape(&s), false, pos)?))),
            Tok::Word(word) => {
                // `nfd.raw`, `nfd.level`, `nfd.bookmark`: NFD's own fields,
                // when a source's field of that name (a JSON key) clashes.
                let lower = word.to_ascii_lowercase();
                let field = match lower.strip_prefix("nfd.") {
                    Some(own @ ("raw" | "level" | "bookmark")) => own,
                    Some(other) => {
                        return err(format!("'nfd.{other}' isn't one of NFD's own fields (raw, level, bookmark)"), pos);
                    }
                    None => &lower,
                };
                if matches!(field, "before" | "after" | "around" | "window") && self.tok == Tok::LParen {
                    return self.window(field, pos);
                }
                if field == "first" && self.tok == Tok::LParen {
                    return self.first(pos);
                }
                // `outside` alone: a row outside every record (records with
                // start= / end=; owner, 2026-11-25: `NOT outside` hides them).
                if field == "outside" && !matches!(self.tok, Tok::Op(_)) {
                    return Ok(Expr::Cond(Cond::Field(FieldCond {
                        name: "outside".into(),
                        pos,
                        op_pos: pos,
                        id: None,
                        test: FieldTest::Any,
                        costly: false,
                    })));
                }
                if field == "bookmark" { self.bookmark_condition(pos) } else { self.condition(field, pos) }
            }
            Tok::Signal(name, view) => self.signal_condition(name, view, pos),
            t => err(format!("expected a condition but found {}", describe(&t)), pos),
        }
    }

    /// `before(DUR, expr)`, `after(DUR, expr)`, `around(DUR, DUR, expr)`,
    /// `window(FROM, TO, expr)`; the current token is the `(`.
    fn window(&mut self, kind: &str, pos: usize) -> Result<Expr, DslError> {
        self.bump()?;
        let mut durs = Vec::new();
        let mut second = 0;
        let signed = matches!(kind, "around" | "window");
        for _ in 0..if signed { 2 } else { 1 } {
            let at = self.pos;
            second = at;
            // `around`'s may be negative (owner): a window apart from the
            // line, `around(10s, -5s, X)` from 10 s to 5 s before.
            // `window`'s are signed offsets from the line, `-` before it.
            let d = match self.bump()? {
                Tok::Word(w) => match w.strip_prefix('-') {
                    Some(rest) if signed => crate::lifecycle::parse_duration(rest).map(|d| -d),
                    Some(_) => {
                        return err(
                            format!(
                                "{kind}(…) takes no negative duration; a window apart from the line: around(10s, \
                                 -5s, …), from 10 s to 5 s before it"
                            ),
                            at,
                        );
                    }
                    None => crate::lifecycle::parse_duration(&w),
                },
                _ => None,
            };
            let Some(d) = d else {
                return err(format!("{kind}(…) needs a duration here (30s, 500ms, 2m)"), at);
            };
            durs.push(d);
            if self.tok != Tok::Comma {
                return err(format!("expected ',' but found {}", describe(&self.tok)), self.pos);
            }
            self.bump()?;
        }
        let start = self.pos;
        let inner = self.or()?;
        let end = self.pos;
        if self.tok != Tok::RParen {
            return err(format!("expected ')' but found {}", describe(&self.tok)), self.pos);
        }
        self.bump()?;
        let (back, ahead) = match kind {
            "before" => (durs[0], 0.0),
            "after" => (0.0, durs[0]),
            "window" => (-durs[0], durs[1]),
            _ => (durs[0], durs[1]),
        };
        if kind == "window" && back + ahead < 0.0 {
            return err(
                "the window ends before it starts: window(FROM, TO, …) runs from FROM to TO, offsets from the line \
                 (-10s: 10 s before it), so TO can't be below FROM"
                    .to_string(),
                second,
            );
        }
        if back + ahead < 0.0 {
            return err(
                "the window ends before it starts: around(B, A, …) runs from B before the line to A after it, \
                 so A can't be below -B"
                    .to_string(),
                second,
            );
        }
        Ok(Expr::Cond(Cond::Window(WindowCond {
            back,
            ahead,
            inner: Box::new(inner.optimize()),
            inner_src: self.lex.s[start..end].trim().to_owned(),
            pos,
            spans: None,
        })))
    }

    /// `first(expr)`, `first(expr, LIFECYCLE)`; the current token is the
    /// `(`.
    fn first(&mut self, pos: usize) -> Result<Expr, DslError> {
        self.bump()?;
        let start = self.pos;
        let inner = self.or()?;
        let end = self.pos;
        let mut life = None;
        if self.tok == Tok::Comma {
            self.bump()?;
            let at = self.pos;
            life = Some(match self.bump()? {
                Tok::Word(w) => (w.to_ascii_lowercase(), at),
                Tok::Signal(name, SignalView::State) => (name, at),
                t => return err(format!("first(X, …) takes a lifecycle's name here, not {}", describe(&t)), at),
            });
        }
        if self.tok != Tok::RParen {
            let want = if life.is_some() { "')'" } else { "',' or ')'" };
            return err(format!("expected {want} but found {}", describe(&self.tok)), self.pos);
        }
        self.bump()?;
        Ok(Expr::Cond(Cond::First(FirstCond {
            inner: Box::new(inner.optimize()),
            inner_src: self.lex.s[start..end].trim().to_owned(),
            pos,
            life,
            def: None,
            lines: None,
        })))
    }

    fn condition(&mut self, field: &str, field_pos: usize) -> Result<Expr, DslError> {
        let op_pos = self.pos;
        let Tok::Op(op) = self.bump()? else {
            return err(format!("expected an operator after '{field}' (==, !=, >=, <=, >, <, ~, !~)"), op_pos);
        };
        let val_pos = self.pos;
        let val = self.bump()?;
        match field.to_ascii_lowercase().as_str() {
            "raw" => {
                let (re_cond, negate) = match (op, val) {
                    (OpTok::Match | OpTok::NotMatch, Tok::Regex { pat, ci }) => {
                        (regex(&pat, ci, val_pos)?, op == OpTok::NotMatch)
                    }
                    (OpTok::Match | OpTok::NotMatch, Tok::Str(s)) => {
                        (regex(&regex::escape(&s), false, val_pos)?, op == OpTok::NotMatch)
                    }
                    (OpTok::Cmp(c @ (CmpOp::Eq | CmpOp::Ne)), Tok::Str(s) | Tok::Word(s)) => {
                        let e = Expr::Cond(Cond::RawEq(s.into_bytes()));
                        return Ok(if c == CmpOp::Ne { Expr::Not(Box::new(e)) } else { e });
                    }
                    (OpTok::Cmp(_), _) => return err("raw supports ~, !~, == and !=", op_pos),
                    (_, t) => return err(format!("expected /regex/ or \"text\" but found {}", describe(&t)), val_pos),
                };
                let e = Expr::Cond(Cond::RawMatch(re_cond));
                Ok(if negate { Expr::Not(Box::new(e)) } else { e })
            }
            "level" => {
                let OpTok::Cmp(c) = op else { return err("level supports ==, !=, >=, <=, >, <", op_pos) };
                let name = match val {
                    Tok::Word(w) | Tok::Str(w) => w,
                    t => return err(format!("expected a level name but found {}", describe(&t)), val_pos),
                };
                let Some(level) = Level::parse(&name) else {
                    return err(
                        format!("unknown level '{name}' (TRACE or VERBOSE, DEBUG, INFO, NOTICE, WARN, ERROR, FATAL)"),
                        val_pos,
                    );
                };
                Ok(Expr::Cond(Cond::Level(c, level)))
            }
            _ => {
                let test = match (op, val) {
                    (OpTok::Match | OpTok::NotMatch, Tok::Regex { pat, ci }) => {
                        FieldTest::Match(regex(&pat, ci, val_pos)?)
                    }
                    (OpTok::Match | OpTok::NotMatch, Tok::Str(s)) => {
                        FieldTest::Match(regex(&regex::escape(&s), false, val_pos)?)
                    }
                    (OpTok::Match | OpTok::NotMatch, t) => {
                        return err(format!("expected /regex/ or \"text\" but found {}", describe(&t)), val_pos);
                    }
                    (OpTok::Cmp(c), Tok::Word(w) | Tok::Str(w)) => FieldTest::Literal(c, w, val_pos),
                    (OpTok::Cmp(_), t) => return err(format!("expected a value but found {}", describe(&t)), val_pos),
                };
                let e = Expr::Cond(Cond::Field(FieldCond {
                    name: field.to_ascii_lowercase(),
                    pos: field_pos,
                    op_pos,
                    id: None,
                    test,
                    costly: false,
                }));
                Ok(if op == OpTok::NotMatch { Expr::Not(Box::new(e)) } else { e })
            }
        }
    }
}

impl Parser<'_> {
    fn signal_condition(&mut self, name: String, view: SignalView, pos: usize) -> Result<Expr, DslError> {
        let op_pos = self.pos;
        let Tok::Op(op) = self.tok else {
            // `@x.event` and `@x.changed` stand alone: any event (that
            // changed the state).
            if view != SignalView::State {
                let test = FieldTest::Any;
                return Ok(Expr::Cond(Cond::Signal(SignalCond {
                    name,
                    view,
                    pos,
                    op_pos,
                    def: None,
                    test,
                    series: None,
                })));
            }
            return err(
                format!("expected an operator after '@{name}' (==, !=, >=, <=, >, <, ~, !~; or @{name}.event)"),
                op_pos,
            );
        };
        self.bump()?;
        let val_pos = self.pos;
        let test = match (op, self.bump()?) {
            (OpTok::Match | OpTok::NotMatch, Tok::Regex { pat, ci }) => FieldTest::Match(regex(&pat, ci, val_pos)?),
            (OpTok::Match | OpTok::NotMatch, Tok::Str(s)) => {
                FieldTest::Match(regex(&regex::escape(&s), false, val_pos)?)
            }
            (OpTok::Match | OpTok::NotMatch, t) => {
                return err(format!("expected /regex/ or \"text\" but found {}", describe(&t)), val_pos);
            }
            (OpTok::Cmp(c), Tok::Word(w) | Tok::Str(w)) => FieldTest::Literal(c, w, val_pos),
            (OpTok::Cmp(_), t) => return err(format!("expected a value but found {}", describe(&t)), val_pos),
        };
        let e = Expr::Cond(Cond::Signal(SignalCond { name, view, pos, op_pos, def: None, test, series: None }));
        Ok(if op == OpTok::NotMatch { Expr::Not(Box::new(e)) } else { e })
    }
}

impl Parser<'_> {
    /// `bookmark` alone, or `bookmark OP VALUE` (`==`, `!=` on its name;
    /// `~`, `!~` on its name or note).
    fn bookmark_condition(&mut self, pos: usize) -> Result<Expr, DslError> {
        let op_pos = self.pos;
        let Tok::Op(op) = self.tok else {
            return Ok(Expr::Cond(Cond::Bookmark(BookmarkCond { pos, test: FieldTest::Any, marks: None })));
        };
        self.bump()?;
        let val_pos = self.pos;
        let test = match (op, self.bump()?) {
            (OpTok::Match | OpTok::NotMatch, Tok::Regex { pat, ci }) => FieldTest::Match(regex(&pat, ci, val_pos)?),
            (OpTok::Match | OpTok::NotMatch, Tok::Str(s)) => {
                FieldTest::Match(regex(&regex::escape(&s), false, val_pos)?)
            }
            (OpTok::Match | OpTok::NotMatch, t) => {
                return err(format!("expected /regex/ or \"text\" but found {}", describe(&t)), val_pos);
            }
            (OpTok::Cmp(c @ (CmpOp::Eq | CmpOp::Ne)), Tok::Word(w) | Tok::Str(w)) => FieldTest::Str(c, w.into_bytes()),
            (OpTok::Cmp(CmpOp::Eq | CmpOp::Ne), t) => {
                return err(format!("expected a bookmark name but found {}", describe(&t)), val_pos);
            }
            (OpTok::Cmp(_), _) => return err("bookmark supports ==, != (its name) and ~, !~ (name or note)", op_pos),
        };
        let e = Expr::Cond(Cond::Bookmark(BookmarkCond { pos, test, marks: None }));
        Ok(if op == OpTok::NotMatch { Expr::Not(Box::new(e)) } else { e })
    }
}

fn regex(pat: &str, ci: bool, pos: usize) -> Result<regex::bytes::Regex, DslError> {
    RegexBuilder::new(pat)
        .case_insensitive(ci)
        .multi_line(true)
        .crlf(true)
        .build()
        .map_err(|e| DslError { msg: format!("invalid regex: {}", e.to_string().lines().last().unwrap_or("")), pos })
}
