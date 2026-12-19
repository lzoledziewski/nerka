//! NFD — the Nerka Filter DSL.
//!
//! ```text
//! level >= ERROR AND raw ~ /SSL|CERT/i AND NOT raw ~ /healthcheck/
//! ```
//!
//! Grammar (handwritten recursive descent, see docs/dev/architecture-analysis.md
//! for why not PEG):
//!
//! ```text
#![doc = include_str!("grammar.txt")]
//! ```
//!
//! Source fields (DLT `ecu`, `apid`, …) are parsed generically and resolved
//! by [`Query::bind`] against the source's schema, which also checks the
//! operator and value against the field's kind: text fields take `==`,
//! `!=`, `~`, `!~`; numeric fields (whole numbers, or with a fraction: a
//! JSON number, `temp > 20.5`) take every comparison, and `~`, `!~` on
//! their decimal text (`tmsp ~ /(?<up>\d+)/`: a signal can capture a
//! numeric field, e.g. one ECU's uptime); name fields (`proto`) are text
//! whose `==` and `!=` ignore case. A line without a
//! value for a field only satisfies `!=` and `!~`. As with `raw`, a STRING
//! after `~` / `!~` is a literal substring. Fields marked
//! [`FieldDef::costly`] (DLT `payload`, which decodes the message) are
//! evaluated after the cheap conditions.
//!
//! Signals (`@speed > 100`, `crate::signal`) are values that rows carry,
//! defined outside the language, per tab; the `@` keeps them apart from
//! source fields. `@x` is the signal's state (the value it holds at the
//! row), `@x.event` a value received on the row, `@x.changed` an event
//! that changed the state; the last two also stand alone (any event).
//! [`Query::with_signals`] resolves them and types the comparison by the
//! signal's kind: `num` takes every comparison, `enum` takes `==`, `!=`,
//! `~`, `!~`, `time` takes every comparison with a quoted date-time
//! (`@time >= "2026-10-17 10:00:01.5"`) or time of day (`"10:00:00"`:
//! compared with the value's time of day). As with fields, a row without a value only satisfies `!=`
//! and `!~`, and an unknown signal is an error.
//!
//! NFD's own fields (`raw`, `level`, `bookmark`) may be written `nfd.raw`,
//! `nfd.level`, `nfd.bookmark`; a source's field may be written with the
//! source's prefix (`json.msg`, a JSON record's key). A source field named
//! like one of NFD's own (a JSON key `raw`) is only `json.raw`, and a plain
//! `raw` or `bookmark` on that source is an error saying so (`level` isn't:
//! a JSON level key is the row's level, and `json.level` its text).
//!
//! Messages of several protocols in one view share fields of one name and
//! kind. A name two protocols give different kinds (DLT's `type` is text, a
//! definition's a number) is a field of each, written with the protocol's
//! lower-case name: `dlt.type`, `sens.type`; a plain `type` there is an
//! error saying which to write. A file of several protocols, or of none,
//! gives its file name instead (`trace.type`).
//!
//! `bookmark` (case-insensitive, like every field name) is the line's
//! bookmark, a regular field the tab supplies ([`Query::with_bookmarks`]):
//! alone it holds on a bookmarked line (`level >= ERROR OR bookmark`);
//! `==` / `!=` compare the bookmark's name (`bookmark == B2`), `~` / `!~`
//! match its name or its note (`bookmark ~ /fan/`). A line without a
//! bookmark only satisfies `!=` and `!~`; without bookmarks given, no line
//! has one.
//!
//! `before(30s, X)` holds on a line whose time is at most 30 s before a
//! line `X` keeps (or is that line), `after(5s, X)` up to 5 s after one,
//! `around(30s, 5s, X)` both: the lines around a condition, for one (an
//! agent's "what happened before the crash"). Either of `around`'s may be
//! negative, for a window apart from the line: `around(10s, -5s, X)` from
//! 10 s to 5 s before it, `around(-5s, 10s, X)` from 5 s to 10 s after (a
//! window ending before it starts is an error). `window(-10s, -5s, X)`
//! says the same with signed offsets from the line, from and to:
//! `window(-30s, 0, X)` is `before(30s, X)`. `X` is any query; it runs
//! once over the source before the search ([`Query::prepare`]), its lines'
//! times widened into windows. A line without a time is in none; a source
//! without times is an error there.
//!
//! The search boxes' Auto mode (`auto.rs`, `docs/dev/search-modes.md`) reads plain
//! words as text and rewrites them into this grammar; NFD itself has no
//! bare text.
//!
//! Keywords and field names are case-insensitive. Evaluation reorders AND/OR operands so
//! cheap checks run before regexes (spec §3.5).

mod auto;
mod parser;
pub(crate) mod spec_line;

/// The grammar above as text (`nerka help nfd`): one file, so the two can't
/// drift apart. Change the grammar in `grammar.txt`.
pub const GRAMMAR: &str = include_str!("grammar.txt");

use crate::event::{Event, FieldDef, FieldId, FieldKind, FieldValue, Level};
use crate::signal::{SignalDef, SignalKind, SignalScope, SignalSeries, SignalView, Signals, ValueRef};
use crate::time::{TIME_OF_DAY_END, parse_time};
use crate::{Bookmarks, LineNo, LogSource, Progress};
use regex::bytes::Regex;
use std::sync::Arc;

pub use auto::{AutoRead, Plain, read_auto, read_auto_in, read_auto_with};
pub use parser::parse;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Ge,
    Le,
    Gt,
    Lt,
}

impl CmpOp {
    fn test<T: Ord>(self, a: T, b: T) -> bool {
        match self {
            CmpOp::Eq => a == b,
            CmpOp::Ne => a != b,
            CmpOp::Ge => a >= b,
            CmpOp::Le => a <= b,
            CmpOp::Gt => a > b,
            CmpOp::Lt => a < b,
        }
    }

    fn test_f64(self, a: f64, b: f64) -> bool {
        match self {
            CmpOp::Eq => a == b,
            CmpOp::Ne => a != b,
            CmpOp::Ge => a >= b,
            CmpOp::Le => a <= b,
            CmpOp::Gt => a > b,
            CmpOp::Lt => a < b,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Cond {
    /// `raw ~ /re/`
    RawMatch(Regex),
    /// `raw == "text"` (whole line equality)
    RawEq(Vec<u8>),
    /// `level OP LEVEL`; lines without a detectable level only satisfy `!=`.
    Level(CmpOp, Level),
    /// `FIELD OP VALUE` on a source-supplied field.
    Field(FieldCond),
    /// `@SIGNAL OP VALUE`.
    Signal(SignalCond),
    /// `bookmark [OP VALUE]`.
    Bookmark(BookmarkCond),
    /// `before(…)`, `after(…)`, `around(…)`, `window(…)`.
    Window(WindowCond),
    /// `first(…)`.
    First(FirstCond),
}

/// `before(DUR, X)`, `after(DUR, X)`, `around(DUR, DUR, X)`,
/// `window(FROM, TO, X)`: a line whose
/// time is within `back` before or `ahead` after a line `inner` keeps.
#[derive(Debug, Clone)]
pub struct WindowCond {
    /// Seconds before and after a line of `inner`.
    pub back: f64,
    pub ahead: f64,
    pub inner: Box<Expr>,
    /// `inner` as written.
    pub inner_src: String,
    /// Byte offset of the word in the query.
    pub pos: usize,
    /// The windows (start, end) in seconds, merged and ascending, set by
    /// [`Query::prepare`]; without them no line is in one.
    pub spans: Option<Arc<Vec<(f64, f64)>>>,
}

impl WindowCond {
    fn eval(&self, ev: &Event<'_>) -> bool {
        let (Some(spans), Some(source)) = (&self.spans, ev.source()) else { return false };
        let Some(t) = source.time(ev.line()) else { return false };
        let k = spans.partition_point(|s| s.0 <= t);
        k > 0 && t <= spans[k - 1].1
    }

    /// `inner` as a query of its own.
    fn query(&self) -> Query {
        Query { expr: (*self.inner).clone(), source: self.inner_src.clone() }
    }

    /// Its windows in `source`: `inner`'s lines (one pass), their times
    /// widened and merged.
    fn prepare(&mut self, source: &dyn LogSource, progress: &Progress) -> crate::Result<()> {
        if !source.has_time() {
            return Err(crate::Error::Format(format!(
                "a window ({}) needs times, and {} has none",
                self.inner_src,
                source.name()
            )));
        }
        let filter = crate::Filter::Query(self.query()).prepare(source, progress)?;
        let lines = crate::engine::search::scan(source, &filter, progress)?;
        let times: Vec<f64> = lines.iter().filter_map(|&l| source.time(l)).collect();
        self.spans = Some(Arc::new(windows(times, self.back, self.ahead)));
        Ok(())
    }
}

/// `times` widened by `back` and `ahead`, overlaps merged, ascending.
fn windows(mut times: Vec<f64>, back: f64, ahead: f64) -> Vec<(f64, f64)> {
    times.sort_by(f64::total_cmp);
    let mut out: Vec<(f64, f64)> = Vec::new();
    for t in times {
        let (a, b) = (t - back, t + ahead);
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// `first(X)`, `first(X, LIFECYCLE)`: the first line `inner` keeps in each
/// file of the view, or in each run of a lifecycle (lines before its first
/// run are in none).
#[derive(Debug, Clone)]
pub struct FirstCond {
    pub inner: Box<Expr>,
    /// `inner` as written.
    pub inner_src: String,
    /// Byte offset of the word in the query.
    pub pos: usize,
    /// The lifecycle's name (lower case) and its offset, if one is given.
    pub life: Option<(String, usize)>,
    /// Set by [`Query::with_signals`]: the lifecycle named.
    pub def: Option<Arc<SignalDef>>,
    /// The lines kept (rows of the view), ascending, set by
    /// [`Query::prepare`]; without them no line is kept.
    pub lines: Option<Arc<Vec<LineNo>>>,
}

impl FirstCond {
    fn eval(&self, line: LineNo) -> bool {
        self.lines.as_ref().is_some_and(|l| l.binary_search(&line).is_ok())
    }

    /// `inner` as a query of its own.
    fn query(&self) -> Query {
        Query { expr: (*self.inner).clone(), source: self.inner_src.clone() }
    }

    fn attach(&mut self, signals: &Signals) -> Result<(), DslError> {
        self.inner.attach(signals)?;
        let Some((name, pos)) = &self.life else { return Ok(()) };
        match signals.get(name) {
            Some(def) if def.as_lifecycle().is_some() => {
                self.def = Some(def.clone());
                Ok(())
            }
            _ => {
                let names: Vec<&str> = signals.lifecycles().map(|l| l.name()).collect();
                let known = if names.is_empty() {
                    "no lifecycles are defined".to_owned()
                } else {
                    format!("lifecycles: {}", names.join(", "))
                };
                Err(DslError { msg: format!("'{name}' isn't a lifecycle ({known})"), pos: *pos })
            }
        }
    }

    /// Its lines in `source`: `inner`'s (one pass), the first of each file
    /// or lifecycle run.
    fn prepare(&mut self, source: &dyn LogSource, progress: &Progress) -> crate::Result<()> {
        let life = match (&self.life, &self.def) {
            (None, _) => None,
            (Some(_), Some(def)) => {
                let def = def.as_lifecycle().expect("attached as a lifecycle");
                Some(def.lifecycles(source, progress)?)
            }
            // Not attached: no line is kept.
            (Some(_), None) => {
                self.lines = Some(Arc::new(Vec::new()));
                return Ok(());
            }
        };
        let filter = crate::Filter::Query(self.query()).prepare(source, progress)?;
        let lines = crate::engine::search::scan(source, &filter, progress)?;
        // The view's files: a view sorted by time maps its rows to the
        // files' lines.
        let reorder = source.reordered();
        let files = reorder.as_ref().map_or_else(|| source.part_files(), |r| r.inner.part_files());
        let file_of = |row: LineNo| {
            let line = reorder.as_ref().map_or(row, |r| r.line_of[row as usize]);
            files.partition_point(|f| f.0 <= line).saturating_sub(1)
        };
        let mut seen = std::collections::HashSet::new();
        let kept = (lines.into_iter())
            .filter(|&row| {
                let group = match &life {
                    Some(l) => match l.at(row) {
                        Some((i, _)) => i,
                        None => return false,
                    },
                    None => file_of(row),
                };
                seen.insert(group)
            })
            .collect();
        self.lines = Some(Arc::new(kept));
        Ok(())
    }
}

/// `bookmark` alone (`test` is [`FieldTest::Any`]), `==` / `!=` on the
/// bookmark's name ([`FieldTest::Str`]) or `~` on its name or note
/// ([`FieldTest::Match`]).
#[derive(Debug, Clone)]
pub struct BookmarkCond {
    /// Byte offset of the word in the query.
    pub pos: usize,
    pub test: FieldTest,
    /// Set by [`Query::with_bookmarks`]; without them no line has one.
    pub marks: Option<Arc<Bookmarks>>,
}

impl BookmarkCond {
    fn eval(&self, line: LineNo) -> bool {
        let marks = self.marks.as_deref();
        let name = marks.and_then(|m| m.name(line));
        match (name, &self.test) {
            (Some(_), FieldTest::Any) => true,
            (Some(name), FieldTest::Str(op, want)) => op.test(name.as_bytes(), want.as_slice()),
            (Some(name), FieldTest::Match(re)) => {
                re.is_match(name.as_bytes())
                    || marks.and_then(|m| m.note(line)).is_some_and(|n| re.is_match(n.as_bytes()))
            }
            (None, FieldTest::Str(op, _)) => *op == CmpOp::Ne,
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SignalCond {
    /// Lower-case name, without the `@`.
    pub name: String,
    pub view: SignalView,
    /// Byte offsets of the `@` and the operator in the query.
    pub pos: usize,
    pub op_pos: usize,
    /// Set by [`Query::with_signals`]; its query is bound with the rest.
    pub def: Option<Arc<SignalDef>>,
    /// Typed by [`Query::with_signals`]: `Float` for `num`, `Str` /
    /// `Match` for `enum`; `Any` when the view stands alone.
    pub test: FieldTest,
    /// The signal's events in the source searched, set by
    /// [`Query::prepare`]; without them rows look them up in the cache.
    pub series: Option<Arc<SignalSeries>>,
}

#[derive(Debug, Clone)]
pub struct FieldCond {
    /// Lower-case field name.
    pub name: String,
    /// Byte offsets of the field name and operator in the query.
    pub pos: usize,
    pub op_pos: usize,
    /// Resolved by [`Query::bind`]; unbound conditions never match.
    pub id: Option<FieldId>,
    pub test: FieldTest,
    /// Set by [`Query::bind`] from [`FieldDef::costly`].
    pub costly: bool,
}

#[derive(Debug, Clone)]
pub enum FieldTest {
    /// As parsed: operator, value text and its position. Typed by `bind`.
    Literal(CmpOp, String, usize),
    /// Text field, `==` or `!=`.
    Str(CmpOp, Vec<u8>),
    /// A [`FieldKind::Name`], `==` or `!=` without case (the value lower case).
    StrNoCase(CmpOp, Vec<u8>),
    Num(CmpOp, u64),
    /// A `num` signal.
    Float(CmpOp, f64),
    /// No comparison: the signal has a value (`@x.event`).
    Any,
    /// A `time` signal: seconds, and whether only the time of day counts.
    Time(CmpOp, f64, bool),
    /// `~` (`!~` is `NOT ~`).
    Match(Regex),
}

#[derive(Debug, Clone)]
pub enum Expr {
    And(Vec<Expr>),
    Or(Vec<Expr>),
    Not(Box<Expr>),
    Cond(Cond),
}

impl Expr {
    pub fn eval(&self, ev: &mut Event<'_>) -> bool {
        match self {
            Expr::And(xs) => xs.iter().all(|x| x.eval(ev)),
            Expr::Or(xs) => xs.iter().any(|x| x.eval(ev)),
            Expr::Not(x) => !x.eval(ev),
            Expr::Cond(Cond::RawMatch(re)) => re.is_match(ev.raw()),
            Expr::Cond(Cond::RawEq(s)) => ev.raw() == s.as_slice(),
            Expr::Cond(Cond::Level(op, want)) => match ev.level() {
                Some(l) => op.test(l, *want),
                None => *op == CmpOp::Ne,
            },
            Expr::Cond(Cond::Field(f)) => match (f.id.and_then(|id| ev.field(id)), &f.test) {
                (Some(_), FieldTest::Any) => true,
                (Some(FieldValue::Str(v)), FieldTest::Str(op, want)) => op.test(&*v, want.as_slice()),
                (Some(FieldValue::Str(v)), FieldTest::StrNoCase(op, want)) => {
                    op.test(v.to_ascii_lowercase().as_slice(), want.as_slice())
                }
                (Some(FieldValue::U64(v)), FieldTest::Num(op, want)) => op.test(v, *want),
                (Some(FieldValue::Str(v)), FieldTest::Match(re)) => re.is_match(&v),
                (Some(FieldValue::U64(v)), FieldTest::Match(re)) => re.is_match(v.to_string().as_bytes()),
                (Some(FieldValue::F64(v)), FieldTest::Float(op, want)) => op.test_f64(v, *want),
                (Some(FieldValue::F64(v)), FieldTest::Match(re)) => re.is_match(v.to_string().as_bytes()),
                (
                    None,
                    FieldTest::Str(op, _)
                    | FieldTest::StrNoCase(op, _)
                    | FieldTest::Num(op, _)
                    | FieldTest::Float(op, _),
                ) => *op == CmpOp::Ne,
                _ => false,
            },
            Expr::Cond(Cond::Signal(s)) => s.eval(ev),
            Expr::Cond(Cond::Bookmark(b)) => b.eval(ev.line()),
            Expr::Cond(Cond::Window(w)) => w.eval(ev),
            Expr::Cond(Cond::First(f)) => f.eval(ev.line()),
        }
    }

    /// Resolve field names against `schema` and type their values.
    fn bind(&mut self, schema: &[FieldDef]) -> Result<(), DslError> {
        match self {
            Expr::And(xs) | Expr::Or(xs) => xs.iter_mut().try_for_each(|x| x.bind(schema)),
            Expr::Not(x) => x.bind(schema),
            Expr::Cond(Cond::Field(f)) => f.bind(schema),
            Expr::Cond(Cond::Window(w)) => {
                w.inner.bind(schema)?;
                let inner = std::mem::replace(&mut *w.inner, Expr::And(Vec::new()));
                *w.inner = inner.optimize();
                Ok(())
            }
            Expr::Cond(Cond::First(f)) => {
                if let (Some((name, pos)), None) = (&f.life, &f.def) {
                    let msg = format!("'{name}' isn't a lifecycle (no lifecycles are defined)");
                    return Err(DslError { msg, pos: *pos });
                }
                f.inner.bind(schema)?;
                let inner = std::mem::replace(&mut *f.inner, Expr::And(Vec::new()));
                *f.inner = inner.optimize();
                Ok(())
            }
            Expr::Cond(Cond::Signal(s)) => {
                let Some(def) = &s.def else {
                    return Err(DslError { msg: format!("unknown signal '@{}'", s.name), pos: s.pos });
                };
                let bound = def.bind(schema).map_err(|e| DslError {
                    msg: format!(
                        "signal '@{}': {} (at column {} of its query)",
                        s.name,
                        e.msg,
                        e.column(def.query().source())
                    ),
                    pos: s.pos,
                })?;
                s.def = Some(Arc::new(bound));
                Ok(())
            }
            Expr::Cond(_) => Ok(()),
        }
    }

    /// Resolve `@name` conditions against `signals` and type their values.
    fn attach(&mut self, signals: &Signals) -> Result<(), DslError> {
        match self {
            Expr::And(xs) | Expr::Or(xs) => xs.iter_mut().try_for_each(|x| x.attach(signals)),
            Expr::Not(x) => x.attach(signals),
            Expr::Cond(Cond::Signal(s)) => s.attach(signals),
            Expr::Cond(Cond::Window(w)) => w.inner.attach(signals),
            Expr::Cond(Cond::First(f)) => f.attach(signals),
            Expr::Cond(_) => Ok(()),
        }
    }

    /// Source fields the expression uses (lower-case, each once, in order;
    /// `raw` and `level` aren't source fields).
    pub fn field_names(&self) -> Vec<String> {
        fn walk(e: &Expr, out: &mut Vec<String>) {
            match e {
                Expr::And(xs) | Expr::Or(xs) => xs.iter().for_each(|x| walk(x, out)),
                Expr::Not(x) => walk(x, out),
                Expr::Cond(Cond::Field(f)) if !out.contains(&f.name) => out.push(f.name.clone()),
                Expr::Cond(Cond::Window(w)) => walk(&w.inner, out),
                Expr::Cond(Cond::First(f)) => walk(&f.inner, out),
                Expr::Cond(_) => {}
            }
        }
        let mut out = Vec::new();
        walk(self, &mut out);
        out
    }

    /// Rough relative cost used to order operands.
    fn cost(&self) -> u32 {
        match self {
            Expr::Cond(Cond::RawEq(_)) => 1,
            Expr::Cond(Cond::Field(f)) => {
                if f.costly {
                    10
                } else {
                    1
                }
            }
            Expr::Cond(Cond::Level(..)) => 2,
            // A lookup in the tab's bookmarks.
            Expr::Cond(Cond::Bookmark(_)) => 2,
            Expr::Cond(Cond::RawMatch(_)) => 10,
            // Runs the signal's whole query, then its capture.
            // A lookup in the signal's events (collected beforehand).
            Expr::Cond(Cond::Signal(_)) => 3,
            // A lookup in its windows (found beforehand).
            Expr::Cond(Cond::Window(_)) => 3,
            // A lookup in its lines (found beforehand).
            Expr::Cond(Cond::First(_)) => 3,
            Expr::Not(x) => x.cost(),
            Expr::And(xs) | Expr::Or(xs) => xs.iter().map(Expr::cost).sum(),
        }
    }

    /// Flatten nested AND/OR and sort operands cheapest-first.
    fn optimize(self) -> Expr {
        match self {
            Expr::And(xs) => Self::flatten(xs, true),
            Expr::Or(xs) => Self::flatten(xs, false),
            Expr::Not(x) => match x.optimize() {
                Expr::Not(inner) => *inner,
                other => Expr::Not(Box::new(other)),
            },
            c => c,
        }
    }

    fn flatten(xs: Vec<Expr>, and: bool) -> Expr {
        let mut out = Vec::with_capacity(xs.len());
        for x in xs.into_iter().map(Expr::optimize) {
            match (x, and) {
                (Expr::And(inner), true) | (Expr::Or(inner), false) => out.extend(inner),
                (x, _) => out.push(x),
            }
        }
        out.sort_by_key(Expr::cost);
        match (out.len(), and) {
            (1, _) => out.pop().unwrap(),
            (_, true) => Expr::And(out),
            (_, false) => Expr::Or(out),
        }
    }
}

impl FieldCond {
    fn bind(&mut self, schema: &[FieldDef]) -> Result<(), DslError> {
        // `json.msg` is the key `msg`: a source's field may be written with
        // its prefix (a clashing key is only that way: `json.raw`).
        let named = |n: &str| schema.iter().position(|d| d.name == n);
        let Some(id) = named(&self.name).or_else(|| self.name.strip_prefix("json.").and_then(named)) else {
            // Split by a clash of kinds in a view of several protocols
            // (`input::schema`): say which to write.
            let dotted = format!(".{}", self.name);
            let split: Vec<&str> = schema
                .iter()
                .map(|d| d.name.as_ref())
                .filter(|n| n.ends_with(&dotted) && !n.starts_with("net.") && !n.starts_with("json."))
                .collect();
            if split.len() > 1 {
                return Err(DslError {
                    msg: format!(
                        "'{}' is {} fields here, of different kinds: write {}",
                        self.name,
                        split.len(),
                        split.join(" or ")
                    ),
                    pos: self.pos,
                });
            }
            let mut known: Vec<&str> = vec!["raw", "level"];
            known.extend(schema.iter().map(|d| d.name.as_ref()));
            // A line's number is the signal @line (evaluation: an agent
            // wrote `line > 100`).
            let hint = if self.name.eq_ignore_ascii_case("line") { "; a line's number is @line" } else { "" };
            return Err(DslError {
                msg: format!("unknown field '{}' (this source has: {}{hint})", self.name, known.join(", ")),
                pos: self.pos,
            });
        };
        let name = &self.name;
        let fail = |msg: String, pos| Err(DslError { msg, pos });
        let test = std::mem::replace(&mut self.test, FieldTest::Num(CmpOp::Eq, 0));
        self.test = match (test, schema[id].kind) {
            // A field alone (`outside`): the row has it.
            (t @ FieldTest::Any, _) => t,
            (t @ (FieldTest::Match(_) | FieldTest::Str(..)), FieldKind::Str)
            | (t @ (FieldTest::Match(_) | FieldTest::StrNoCase(..)), FieldKind::Name)
            | (t @ (FieldTest::Num(..) | FieldTest::Match(_)), FieldKind::U64)
            | (t @ (FieldTest::Float(..) | FieldTest::Match(_)), FieldKind::F64) => t,
            (FieldTest::Literal(op, v, pos), FieldKind::F64) => match parse_f64(&v) {
                Some(n) => FieldTest::Float(op, n),
                None => return fail(format!("'{name}' is a number but '{v}' isn't"), pos),
            },
            (
                FieldTest::Str(..) | FieldTest::StrNoCase(..) | FieldTest::Num(..) | FieldTest::Time(..),
                FieldKind::F64,
            ) => {
                return fail(format!("'{name}' is a number: use ==, !=, >=, <=, >, <, ~ or !~"), self.op_pos);
            }
            (FieldTest::Literal(op @ (CmpOp::Eq | CmpOp::Ne), v, _), FieldKind::Str) => {
                FieldTest::Str(op, v.into_bytes())
            }
            (FieldTest::Literal(op @ (CmpOp::Eq | CmpOp::Ne), v, _), FieldKind::Name) => {
                FieldTest::StrNoCase(op, v.to_ascii_lowercase().into_bytes())
            }
            (
                FieldTest::Literal(..)
                | FieldTest::Num(..)
                | FieldTest::Float(..)
                | FieldTest::Time(..)
                | FieldTest::StrNoCase(..),
                FieldKind::Str,
            )
            | (
                FieldTest::Literal(..)
                | FieldTest::Num(..)
                | FieldTest::Float(..)
                | FieldTest::Time(..)
                | FieldTest::Str(..),
                FieldKind::Name,
            ) => {
                return fail(format!("'{name}' is text: use ==, !=, ~ or !~"), self.op_pos);
            }
            (FieldTest::Literal(op, v, pos), FieldKind::U64) => match parse_u64(&v) {
                Some(n) => FieldTest::Num(op, n),
                None => return fail(format!("'{name}' is a number but '{v}' isn't"), pos),
            },
            (
                FieldTest::Str(..) | FieldTest::StrNoCase(..) | FieldTest::Float(..) | FieldTest::Time(..),
                FieldKind::U64,
            ) => {
                return fail(format!("'{name}' is a number: use ==, !=, >=, <=, >, <, ~ or !~"), self.op_pos);
            }
        };
        self.id = Some(id);
        self.costly = schema[id].costly;
        Ok(())
    }
}

impl SignalCond {
    fn attach(&mut self, signals: &Signals) -> Result<(), DslError> {
        let Some(def) = signals.get(&self.name) else {
            let known = if signals.is_empty() {
                "no signals are defined".to_owned()
            } else {
                let names: Vec<String> = signals.iter().map(|d| format!("@{}", d.name())).collect();
                format!("defined: {}", names.join(", "))
            };
            return Err(DslError { msg: format!("unknown signal '@{}' ({known})", self.name), pos: self.pos });
        };
        if !def.is_linked() {
            return Err(DslError {
                msg: format!(
                    "'@{}' resets per lifecycle '{}', which isn't defined",
                    self.name,
                    def.per().unwrap_or_default()
                ),
                pos: self.pos,
            });
        }
        if let Some(why) = def.value_error() {
            return Err(DslError { msg: format!("'@{}': {why}", self.name), pos: self.pos });
        }
        if !def.is_queryable() {
            return Err(DslError {
                msg: format!(
                    "'@{}' is worked out from other signals' events (its value has no query): a filter can't use it",
                    self.name
                ),
                pos: self.pos,
            });
        }
        if def.scope() == SignalScope::Filtered {
            return Err(DslError {
                msg: format!(
                    "'@{}' takes its events from the filtered lines only: a filter can't use it (make it 'all')",
                    self.name
                ),
                pos: self.pos,
            });
        }
        let name = &self.name;
        let fail = |msg: String, pos| Err(DslError { msg, pos });
        let test = std::mem::replace(&mut self.test, FieldTest::Num(CmpOp::Eq, 0));
        if matches!(self.view, SignalView::Elapsed | SignalView::Remaining) {
            let view = if self.view == SignalView::Elapsed { "elapsed" } else { "remaining" };
            if def.is_from_source() {
                return fail(format!("'@{name}' changes on every line: it has no .{view}"), self.pos);
            }
            self.test = match test {
                FieldTest::Literal(op, v, pos) => {
                    match crate::lifecycle::parse_duration(&v).or_else(|| parse_f64(&v)) {
                        Some(n) => FieldTest::Float(op, n),
                        None => {
                            return fail(
                                format!("'@{name}.{view}' is a duration but '{v}' isn't (500ms, 12s, 2m)"),
                                pos,
                            );
                        }
                    }
                }
                FieldTest::Any => {
                    return fail(format!("'@{name}.{view}' needs a comparison (@{name}.{view} > 10s)"), self.op_pos);
                }
                _ => return fail(format!("'@{name}.{view}' is a duration: use ==, !=, >=, <=, >, <"), self.op_pos),
            };
            self.def = Some(def.clone());
            return Ok(());
        }
        self.test = match (test, def.kind()) {
            (t @ (FieldTest::Match(_) | FieldTest::Str(..)), SignalKind::Enum)
            | (t @ FieldTest::Float(..), SignalKind::Num)
            | (t @ FieldTest::Time(..), SignalKind::Time)
            | (t @ FieldTest::Any, _) => t,
            // Only fields of kind Name bind to it; the parser never makes one.
            (FieldTest::StrNoCase(..), _) => return fail(format!("'@{name}': no such comparison"), self.op_pos),
            (FieldTest::Literal(op @ (CmpOp::Eq | CmpOp::Ne), v, _), SignalKind::Enum) => {
                FieldTest::Str(op, v.into_bytes())
            }
            (
                FieldTest::Literal(..) | FieldTest::Float(..) | FieldTest::Num(..) | FieldTest::Time(..),
                SignalKind::Enum,
            ) => {
                return fail(format!("'@{name}' is an enum: use ==, !=, ~ or !~"), self.op_pos);
            }
            (FieldTest::Literal(op, v, pos), SignalKind::Num) => match parse_f64(&v) {
                Some(n) => FieldTest::Float(op, n),
                None => return fail(format!("'@{name}' is a number but '{v}' isn't"), pos),
            },
            (FieldTest::Match(_) | FieldTest::Str(..) | FieldTest::Num(..) | FieldTest::Time(..), SignalKind::Num) => {
                return fail(format!("'@{name}' is a number: use ==, !=, >=, <=, >, <"), self.op_pos);
            }
            (FieldTest::Literal(op, v, pos), SignalKind::Time) => match parse_time(&v) {
                Some(t) => FieldTest::Time(op, t, t < TIME_OF_DAY_END),
                None => {
                    return fail(
                        format!("'@{name}' is a time but '{v}' isn't (\"2026-10-17 10:00:01.5\" or \"10:00:00\")"),
                        pos,
                    );
                }
            },
            (
                FieldTest::Match(_) | FieldTest::Str(..) | FieldTest::Num(..) | FieldTest::Float(..),
                SignalKind::Time,
            ) => {
                return fail(format!("'@{name}' is a time: use ==, !=, >=, <=, >, < with a quoted time"), self.op_pos);
            }
        };
        self.def = Some(def.clone());
        Ok(())
    }

    fn eval(&self, ev: &mut Event<'_>) -> bool {
        if matches!(self.view, SignalView::Elapsed | SignalView::Remaining) {
            return self.test(self.timing(ev).map(ValueRef::Num));
        }
        let Some(def) = &self.def else { return false };
        let line = ev.line();
        match ev.source() {
            // The source's own time or uptime: every line is an event.
            Some(src) if def.is_from_source() => {
                let t = def.source_value(src, line);
                let v = match self.view {
                    SignalView::Changed if line > 0 && def.source_value(src, line - 1) == t => None,
                    _ => t,
                };
                self.test(v.map(ValueRef::Num))
            }
            Some(src) => {
                if let Some(v) = self.series.as_ref().and_then(|s| s.view(src, line, self.view)) {
                    return self.test(v);
                }
                // Not prepared for this source: the definition's cache.
                match def.series(src, &Progress::new()) {
                    Ok(series) => self.test(series.view(src, line, self.view).flatten()),
                    Err(_) => false,
                }
            }
            // A bare line: its own value is both its event and its state.
            None => {
                let v = def.value(ev);
                self.test(v.as_ref().map(|v| v.as_ref()))
            }
        }
    }

    /// `.elapsed` / `.remaining` at the event's line, in seconds: none
    /// without a time, outside a state with a value, or after the last
    /// state (`.remaining`).
    fn timing(&self, ev: &Event<'_>) -> Option<f64> {
        let def = self.def.as_ref()?;
        let src = ev.source()?;
        let line = ev.line();
        let cached;
        let series = match &self.series {
            Some(s) if s.whole_row(src, line).is_some() => s.as_ref(),
            // Not prepared for this source: the definition's cache.
            _ => {
                cached = def.series(src, &Progress::new()).ok()?;
                &cached
            }
        };
        def.timing(series, src, line, self.view)
    }

    fn test(&self, v: Option<ValueRef<'_>>) -> bool {
        match (v, &self.test) {
            (Some(_), FieldTest::Any) => true,
            (Some(ValueRef::Num(v)), FieldTest::Float(op, want)) => op.test_f64(v, *want),
            (Some(ValueRef::Num(v)), FieldTest::Time(op, want, of_day)) => {
                // A time of day is compared as it is shown (UTC or local).
                op.test_f64(if *of_day { crate::time::shown(v).rem_euclid(TIME_OF_DAY_END) } else { v }, *want)
            }
            (Some(ValueRef::Enum(v)), FieldTest::Str(op, want)) => op.test(v, want.as_slice()),
            (Some(ValueRef::Enum(v)), FieldTest::Match(re)) => re.is_match(v),
            (None, FieldTest::Str(op, _) | FieldTest::Float(op, _) | FieldTest::Time(op, ..)) => *op == CmpOp::Ne,
            _ => false,
        }
    }
}

/// A number compared with a `num` signal: decimal, float or `0x` hex.
fn parse_f64(s: &str) -> Option<f64> {
    parse_u64(s).map(|n| n as f64).or_else(|| s.parse::<f64>().ok().filter(|n| n.is_finite()))
}

/// Decimal or `0x` hexadecimal.
fn parse_u64(s: &str) -> Option<u64> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
}

/// A plain `raw` or `bookmark` (NFD's own) on a source with a field of that
/// name too (a JSON key, `json.raw`) is ambiguous: an error that says how
/// to write either. `level` isn't: a JSON level key is the row's level.
fn ambiguous(src: &str, schema: &[FieldDef]) -> Result<(), DslError> {
    let Ok(toks) = parser::tokens(src) else { return Ok(()) };
    for (i, (tok, at)) in toks.iter().enumerate() {
        let parser::Tok::Word(w) = tok else { continue };
        let w = w.to_ascii_lowercase();
        // A value (`apid == raw`) isn't a field.
        let value = i > 0 && matches!(toks[i - 1].0, parser::Tok::Op(_));
        let what = match w.as_str() {
            "raw" => "the line's text",
            "bookmark" => "the line's bookmark",
            _ => continue,
        };
        if !value && schema.iter().any(|d| d.name == format!("json.{w}")) {
            return Err(DslError {
                msg: format!("'{w}' is ambiguous here: write nfd.{w} ({what}) or json.{w} (the record's key)"),
                pos: at.start,
            });
        }
    }
    Ok(())
}

/// A compiled, optimized query.
#[derive(Debug, Clone)]
pub struct Query {
    expr: Expr,
    source: String,
}

impl Query {
    pub fn compile(src: &str) -> Result<Query, DslError> {
        Ok(Query { expr: parse(src)?.optimize(), source: src.to_owned() })
    }

    /// Compile and [`bind`](Self::bind) in one step.
    pub fn compile_for(src: &str, schema: &[FieldDef]) -> Result<Query, DslError> {
        Query::compile_in(src, schema, &Signals::default())
    }

    /// Compile, resolve signals ([`with_signals`](Self::with_signals)) and
    /// bind in one step.
    pub fn compile_in(src: &str, schema: &[FieldDef], signals: &Signals) -> Result<Query, DslError> {
        Query::compile(src)?.with_signals(signals)?.bind(schema)
    }

    /// Resolve `@name` conditions against the tab's `signals`. Unknown
    /// signals and operators that don't fit the signal's kind are errors.
    /// Comes before [`bind`](Self::bind), which binds the signals' queries
    /// too and refuses unresolved signals.
    pub fn with_signals(mut self, signals: &Signals) -> Result<Query, DslError> {
        self.expr.attach(signals)?;
        // Costs are known only now.
        self.expr = self.expr.optimize();
        Ok(self)
    }

    /// Give `bookmark` conditions the tab's bookmarks (their line numbers
    /// are the source's). Without, no line has a bookmark.
    pub fn with_bookmarks(mut self, marks: &Arc<Bookmarks>) -> Query {
        fn walk(e: &mut Expr, marks: &Arc<Bookmarks>) {
            match e {
                Expr::And(xs) | Expr::Or(xs) => xs.iter_mut().for_each(|x| walk(x, marks)),
                Expr::Not(x) => walk(x, marks),
                Expr::Cond(Cond::Bookmark(b)) => b.marks = Some(marks.clone()),
                Expr::Cond(Cond::Window(w)) => walk(&mut w.inner, marks),
                Expr::Cond(Cond::First(f)) => walk(&mut f.inner, marks),
                Expr::Cond(_) => {}
            }
        }
        walk(&mut self.expr, marks);
        self
    }

    /// Whether the query uses `bookmark`: its result changes with the
    /// bookmarks.
    pub fn uses_bookmarks(&self) -> bool {
        fn walk(e: &Expr) -> bool {
            match e {
                Expr::And(xs) | Expr::Or(xs) => xs.iter().any(walk),
                Expr::Not(x) => walk(x),
                Expr::Cond(Cond::Window(w)) => walk(&w.inner),
                Expr::Cond(Cond::First(f)) => walk(&f.inner),
                Expr::Cond(c) => matches!(c, Cond::Bookmark(_)),
            }
        }
        walk(&self.expr)
    }

    /// Collect the events of the signals the query uses in `source` (a
    /// pass per signal and file, unless cached), so rows only look them
    /// up. Comes after [`bind`](Self::bind).
    pub fn prepare(mut self, source: &dyn LogSource, progress: &Progress) -> crate::Result<Query> {
        fn walk(e: &mut Expr, source: &dyn LogSource, progress: &Progress) -> crate::Result<()> {
            match e {
                Expr::And(xs) | Expr::Or(xs) => xs.iter_mut().try_for_each(|x| walk(x, source, progress)),
                Expr::Not(x) => walk(x, source, progress),
                Expr::Cond(Cond::Signal(s)) => {
                    if let Some(def) = &s.def {
                        let series = def.series(source, progress)?;
                        // Where its states start, made here once, with the
                        // whole source's times.
                        if matches!(s.view, SignalView::Elapsed | SignalView::Remaining) && def.as_lifecycle().is_none()
                        {
                            series.runs(source);
                        }
                        s.series = Some(Arc::new(series));
                    }
                    Ok(())
                }
                Expr::Cond(Cond::Window(w)) => w.prepare(source, progress),
                Expr::Cond(Cond::First(f)) => f.prepare(source, progress),
                Expr::Cond(_) => Ok(()),
            }
        }
        walk(&mut self.expr, source, progress)?;
        Ok(self)
    }

    /// Progress units [`Self::prepare`] has to do on `source`.
    pub(crate) fn prepare_work(&self, source: &dyn LogSource) -> u64 {
        fn walk(e: &Expr, source: &dyn LogSource, seen: &mut Vec<String>) -> u64 {
            match e {
                Expr::And(xs) | Expr::Or(xs) => xs.iter().map(|x| walk(x, source, seen)).sum(),
                Expr::Not(x) => walk(x, source, seen),
                Expr::Cond(Cond::Signal(s)) if !seen.contains(&s.name) => {
                    seen.push(s.name.clone());
                    s.def.as_ref().map_or(0, |d| d.series_work(source))
                }
                Expr::Cond(Cond::Window(w)) => {
                    walk(&w.inner, source, seen) + crate::engine::search::work(source, &crate::Filter::Query(w.query()))
                }
                Expr::Cond(Cond::First(f)) => {
                    walk(&f.inner, source, seen) + crate::engine::search::work(source, &crate::Filter::Query(f.query()))
                }
                Expr::Cond(_) => 0,
            }
        }
        walk(&self.expr, source, &mut Vec::new())
    }

    /// The values `field` is compared with by `==` or `!=` (each once, in
    /// order, as written).
    pub fn values_compared(&self, field: &str) -> Vec<String> {
        fn walk(e: &Expr, field: &str, out: &mut Vec<String>) {
            match e {
                Expr::And(xs) | Expr::Or(xs) => xs.iter().for_each(|x| walk(x, field, out)),
                Expr::Not(x) => walk(x, field, out),
                Expr::Cond(Cond::Field(f)) if f.name == field => {
                    let v = match &f.test {
                        FieldTest::Literal(CmpOp::Eq | CmpOp::Ne, v, _) => v.clone(),
                        FieldTest::Str(CmpOp::Eq | CmpOp::Ne, v) | FieldTest::StrNoCase(CmpOp::Eq | CmpOp::Ne, v) => {
                            String::from_utf8_lossy(v).into_owned()
                        }
                        _ => return,
                    };
                    if !out.iter().any(|o| o.eq_ignore_ascii_case(&v)) {
                        out.push(v);
                    }
                }
                Expr::Cond(_) => {}
            }
        }
        let mut out = Vec::new();
        walk(&self.expr, &field.to_lowercase(), &mut out);
        out
    }

    /// Signals the query uses (lower-case, each once, in order).
    pub fn signal_names(&self) -> Vec<String> {
        fn walk(e: &Expr, out: &mut Vec<String>) {
            match e {
                Expr::And(xs) | Expr::Or(xs) => xs.iter().for_each(|x| walk(x, out)),
                Expr::Not(x) => walk(x, out),
                Expr::Cond(Cond::Signal(s)) if !out.contains(&s.name) => out.push(s.name.clone()),
                Expr::Cond(Cond::Window(w)) => walk(&w.inner, out),
                Expr::Cond(Cond::First(f)) => {
                    // Its lifecycle is a signal it uses: a change to it runs
                    // the query again (review 2026-12-19).
                    if let Some((life, _)) = &f.life
                        && !out.contains(life)
                    {
                        out.push(life.clone());
                    }
                    walk(&f.inner, out)
                }
                Expr::Cond(_) => {}
            }
        }
        let mut out = Vec::new();
        walk(&self.expr, &mut out);
        out
    }

    /// Whether the query uses `first(…)`: lines kept by the view's rows
    /// (its files, a lifecycle's runs), so it runs on the view's rows.
    pub fn uses_firsts(&self) -> bool {
        fn walk(e: &Expr) -> bool {
            match e {
                Expr::And(xs) | Expr::Or(xs) => xs.iter().any(walk),
                Expr::Not(x) => walk(x),
                Expr::Cond(Cond::Window(w)) => walk(&w.inner),
                Expr::Cond(c) => matches!(c, Cond::First(_)),
            }
        }
        walk(&self.expr)
    }

    /// Whether the query uses `before`, `after` or `around`: lines held by
    /// other lines' times.
    pub fn uses_windows(&self) -> bool {
        fn walk(e: &Expr) -> bool {
            match e {
                Expr::And(xs) | Expr::Or(xs) => xs.iter().any(walk),
                Expr::Not(x) => walk(x),
                Expr::Cond(c) => matches!(c, Cond::Window(_)),
            }
        }
        walk(&self.expr)
    }

    /// Resolve source-supplied field names (`apid == "NAV"`) against the
    /// schema of the source the query will run on. Unknown fields and
    /// operators that don't fit the field's kind are errors. Binding a
    /// bound query again is fine.
    pub fn bind(mut self, schema: &[FieldDef]) -> Result<Query, DslError> {
        ambiguous(&self.source, schema)?;
        self.expr.bind(schema)?;
        // Costs are known only now.
        self.expr = self.expr.optimize();
        Ok(self)
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn expr(&self) -> &Expr {
        &self.expr
    }

    /// Evaluate on a bare line (no source fields).
    pub fn matches(&self, raw: &[u8]) -> bool {
        self.expr.eval(&mut Event::new(raw))
    }

    pub fn matches_event(&self, ev: &mut Event<'_>) -> bool {
        self.expr.eval(ev)
    }

    /// A regex every matching line must contain, if one exists. The engine
    /// uses it to scan the raw buffer and only evaluates the full query on
    /// candidate lines.
    pub fn prefilter(&self) -> Option<&Regex> {
        // An event condition that rows without an event fail (not `!=`)
        // needs its signal's query to match: its prefilter will do.
        fn of(e: &Expr) -> Option<&Regex> {
            match e {
                Expr::Cond(Cond::RawMatch(re)) => Some(re),
                // A state holds on rows without an event: no prefilter.
                Expr::Cond(Cond::Signal(s)) => match (s.view, &s.test) {
                    (SignalView::State | SignalView::Elapsed | SignalView::Remaining, _)
                    | (
                        _,
                        FieldTest::Float(CmpOp::Ne, _) | FieldTest::Str(CmpOp::Ne, _) | FieldTest::Time(CmpOp::Ne, ..),
                    ) => None,
                    _ => s.def.as_ref().filter(|d| !d.is_builtin())?.query().prefilter(),
                },
                _ => None,
            }
        }
        match &self.expr {
            Expr::And(xs) => xs
                .iter()
                .find_map(|x| matches!(x, Expr::Cond(Cond::RawMatch(_))).then(|| of(x)).flatten())
                .or_else(|| xs.iter().find_map(of)),
            e => of(e),
        }
    }

    /// Regexes to highlight: positive (non-negated) raw matches.
    pub fn highlight_regexes(&self) -> Vec<Regex> {
        fn walk(e: &Expr, neg: bool, out: &mut Vec<Regex>) {
            match e {
                Expr::And(xs) | Expr::Or(xs) => xs.iter().for_each(|x| walk(x, neg, out)),
                Expr::Not(x) => walk(x, !neg, out),
                Expr::Cond(Cond::RawMatch(re)) if !neg => out.push(re.clone()),
                Expr::Cond(_) => {}
            }
        }
        let mut v = Vec::new();
        walk(&self.expr, false, &mut v);
        v
    }
}

/// `Display` gives the column in bytes (right for ASCII). Where the query
/// text is at hand, show [`DslError::column`] instead (see [`DslError::at`]).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{msg} (at column {})", .pos + 1)]
pub struct DslError {
    pub msg: String,
    /// Byte offset in the query string.
    pub pos: usize,
}

impl DslError {
    /// The 1-based column of the error in `src`, in characters, as a
    /// caret under the query lines up with it. A position past the end, or
    /// inside a character, counts up to the character before it.
    pub fn column(&self, src: &str) -> usize {
        let mut p = self.pos.min(src.len());
        while !src.is_char_boundary(p) {
            p -= 1;
        }
        src[..p].chars().count() + 1
    }

    /// `msg (at column N)` with the column counted in characters of `src`.
    pub fn at(&self, src: &str) -> String {
        format!("{} (at column {})", self.msg, self.column(src))
    }

    /// Spaces and a `^` under the error, for a line that shows `src`.
    pub fn caret(&self, src: &str) -> String {
        format!("{}^", " ".repeat(self.column(src) - 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(s: &str) -> Query {
        Query::compile(s).unwrap_or_else(|e| panic!("{s}: {e}"))
    }

    /// Review finding R5: columns count characters, so the message and the
    /// caret agree after non-ASCII text (`pos` stays a byte offset).
    #[test]
    fn error_columns_count_characters() {
        const SCHEMA: &[FieldDef] = &[FieldDef::new("ecu", FieldKind::Str, false)];
        let src = r#"raw ~ "żółw" AND lvl >= ERROR"#;
        let e = Query::compile_for(src, SCHEMA).unwrap_err();
        assert_eq!(e.pos, 20, "a byte offset");
        assert_eq!(e.column(src), 18);
        assert!(e.at(src).ends_with("(at column 18)"), "{}", e.at(src));
        assert_eq!(e.caret(src), format!("{}^", " ".repeat(17)));
        // A syntax error after them, too.
        let src = "raw ~ \"ąę\" AND AND";
        let e = Query::compile(src).unwrap_err();
        assert_eq!(e.column(src), src.chars().count() - 2);
        // Positions past the end or inside a character don't panic.
        let odd = DslError { msg: String::new(), pos: 1 };
        assert_eq!(odd.column("żx"), 1);
        assert_eq!(DslError { msg: String::new(), pos: 99 }.column("ab"), 3);
    }

    /// `before`, `after`, `around`: parsed with their durations and inner
    /// query; a field of that name is still a field; errors say where.
    #[test]
    fn windows_parse_and_say_where_they_are_wrong() {
        let w = |s: &str| match q(s).expr() {
            Expr::Cond(Cond::Window(w)) => (w.back, w.ahead, w.inner_src.clone()),
            e => panic!("{s}: {e:?}"),
        };
        assert_eq!(w("before(30s, /crash/)"), (30.0, 0.0, "/crash/".into()));
        assert_eq!(w("after(500ms, level >= ERROR)"), (0.0, 0.5, "level >= ERROR".into()));
        assert_eq!(w("AROUND(2m, 5, apid == NAV OR /x/)"), (120.0, 5.0, "apid == NAV OR /x/".into()));
        // A window apart from the line: from 10 s to 5 s before, 5 to 10 s after.
        assert_eq!(w("around(10s, -5s, /x/)"), (10.0, -5.0, "/x/".into()));
        assert_eq!(w("around(-5s, 10s, /x/)"), (-5.0, 10.0, "/x/".into()));
        assert_eq!(w("around(5s, -5s, /x/)"), (5.0, -5.0, "/x/".into()));
        // `window(FROM, TO, X)`: signed offsets from the line, the same
        // windows as the others.
        assert_eq!(w("window(-10s, -5s, /x/)"), (10.0, -5.0, "/x/".into()));
        assert_eq!(w("window(-30s, 0, /x/)"), w("before(30s, /x/)"));
        assert_eq!(w("window(0, 2s, /x/)"), w("after(2s, /x/)"));
        assert_eq!(w("window(-10s, 2s, /x/)"), w("around(10s, 2s, /x/)"));
        assert_eq!(w("Window(5s, 10s, /x/)"), (-5.0, 10.0, "/x/".into()));
        assert_eq!(w("window(5s, 5s, /x/)"), (-5.0, 5.0, "/x/".into()));
        assert!(q("before(1s, /a/) AND NOT after(1s, /b/)").uses_windows());
        assert!(!q("level >= ERROR").uses_windows());
        // A field named like one, compared: a field.
        const SCHEMA: &[FieldDef] = &[FieldDef::new("before", FieldKind::Str, false)];
        assert!(!Query::compile_for("before == x", SCHEMA).unwrap().uses_windows());
        let bad = |s: &str, pos: usize, msg: &str| {
            let e = Query::compile(s).unwrap_err();
            assert_eq!((e.pos, e.msg.as_str()), (pos, msg), "{s}");
        };
        bad("before(soon, /x/)", 7, "before(…) needs a duration here (30s, 500ms, 2m)");
        bad("before(5s /x/)", 10, "expected ',' but found regex { pat: \"x\", ci: false }");
        bad("around(5s, /x/)", 11, "around(…) needs a duration here (30s, 500ms, 2m)");
        bad("after(5s, /x/", 13, "expected ')' but found end of query");
        bad("after(5s, )", 10, "expected a condition but found ')'");
        let neg = "before(…) takes no negative duration; a window apart from the line: around(10s, -5s, …), from \
                   10 s to 5 s before it";
        bad("before(-5s, /x/)", 7, neg);
        bad("around(-soon, 5s, /x/)", 7, "around(…) needs a duration here (30s, 500ms, 2m)");
        bad(
            "around(2s, -5s, /x/)",
            11,
            "the window ends before it starts: around(B, A, …) runs from B before the line to A after it, so A \
             can't be below -B",
        );
        bad("window(-5s, /x/)", 12, "window(…) needs a duration here (30s, 500ms, 2m)");
        bad("window(-soon, 5s, /x/)", 7, "window(…) needs a duration here (30s, 500ms, 2m)");
        bad("window(-5s 5s, /x/)", 11, "expected ',' but found '5s'");
        bad(
            "window(-5s, -10s, /x/)",
            12,
            "the window ends before it starts: window(FROM, TO, …) runs from FROM to TO, offsets from the line \
             (-10s: 10 s before it), so TO can't be below FROM",
        );
        // A field named `window`, compared: a field.
        const WIN: &[FieldDef] = &[FieldDef::new("window", FieldKind::Str, false)];
        assert!(!Query::compile_for("window == x", WIN).unwrap().uses_windows());
    }

    #[test]
    fn deep_nesting_is_an_error_not_a_crash() {
        // Review 2026-12-19: a query nested deep (a pack, an agent's
        // filter) is an error, not a stack overflow.
        let parens = format!("{}level >= ERROR{}", "(".repeat(100_000), ")".repeat(100_000));
        let firsts = format!("{}level >= ERROR{}", "first(".repeat(50_000), ")".repeat(50_000));
        let nots = format!("{}level >= ERROR", "NOT ".repeat(100_000));
        for src in [parens, firsts, nots] {
            let e = Query::compile(&src).unwrap_err();
            assert!(e.msg.contains("nested"), "{}", e.msg);
        }
        let fine = format!("{}level >= ERROR{}", "(".repeat(100), ")".repeat(100));
        assert!(Query::compile(&fine).is_ok());
    }

    #[test]
    fn first_parses_and_says_where_it_is_wrong() {
        let f = |s: &str| match q(s).expr() {
            Expr::Cond(Cond::First(f)) => (f.inner_src.clone(), f.life.clone()),
            e => panic!("{s}: {e:?}"),
        };
        assert_eq!(f("first(/SW version/)"), ("/SW version/".into(), None));
        assert_eq!(f("FIRST(level >= ERROR OR /x/)"), ("level >= ERROR OR /x/".into(), None));
        assert!(q("first(/a/) AND NOT /b/").uses_firsts());
        assert!(!q("before(1s, /a/)").uses_firsts());
        // The lifecycle: its name, or as its signal.
        let sig = {
            let mut s = Signals::default();
            s.set(SignalDef::parse_spec("lifecycle ecu1: lines /boot/; start /boot/").unwrap());
            s.set(SignalDef::parse_spec("v=/v=(?<v>\\d+)/").unwrap());
            s
        };
        let life = |s: &str| match Query::compile(s).unwrap().with_signals(&sig).map(|q| q.expr().clone()) {
            Ok(Expr::Cond(Cond::First(f))) => (f.life.map(|l| l.0), f.def.map(|d| d.name().to_owned())),
            e => panic!("{s}: {e:?}"),
        };
        assert_eq!(life("first(/x/, ecu1)"), (Some("ecu1".into()), Some("ecu1".into())));
        assert_eq!(life("first(/x/, @ECU1)"), (Some("ecu1".into()), Some("ecu1".into())));
        let bad = |s: &str, pos: usize, msg: &str| {
            let e = Query::compile(s).and_then(|q| q.with_signals(&sig)).unwrap_err();
            assert_eq!((e.pos, e.msg.as_str()), (pos, msg), "{s}");
        };
        bad("first(/x/ ecu1)", 10, "expected ',' or ')' but found 'ecu1'");
        bad("first(/x/, ecu1", 15, "expected ')' but found end of query");
        bad("first(/x/, 5s)", 11, "'5s' isn't a lifecycle (lifecycles: ecu1)");
        bad("first(/x/, v)", 11, "'v' isn't a lifecycle (lifecycles: ecu1)");
        bad("first(/x/, /y/)", 11, "first(X, …) takes a lifecycle's name here, not regex { pat: \"y\", ci: false }");
        bad("first()", 6, "expected a condition but found ')'");
        // Without the tab's signals, a lifecycle is unknown when bound.
        let e = Query::compile("first(/x/, ecu1)").unwrap().bind(&[]).unwrap_err();
        assert_eq!((e.pos, e.msg.as_str()), (11, "'ecu1' isn't a lifecycle (no lifecycles are defined)"));
        // A field named `first`, compared: a field.
        const FIRST: &[FieldDef] = &[FieldDef::new("first", FieldKind::Str, false)];
        assert!(!Query::compile_for("first == x", FIRST).unwrap().uses_firsts());
    }

    #[test]
    fn spec_example() {
        let q = q("level >= ERROR\nAND raw ~ /SSL|CERT/\nAND NOT raw ~ /healthcheck/");
        assert!(q.matches(b"10:00 [ERROR] SSL handshake failed"));
        assert!(q.matches(b"10:00 [FATAL] CERT expired"));
        assert!(!q.matches(b"10:00 [WARN] SSL slow"));
        assert!(!q.matches(b"10:00 [ERROR] SSL healthcheck failed"));
        assert!(!q.matches(b"10:00 [ERROR] disk full"));
    }

    #[test]
    fn cheap_first_and_prefilter() {
        let q = q("raw ~ /SSL/ AND level >= ERROR");
        match q.expr() {
            Expr::And(xs) => assert!(matches!(xs[0], Expr::Cond(Cond::Level(..)))),
            e => panic!("{e:?}"),
        }
        assert!(q.prefilter().is_some());
        assert!(super::Query::compile("level >= ERROR OR raw ~ /x/").unwrap().prefilter().is_none());
    }

    #[test]
    fn shorthands_or_parens_flags() {
        let q = q(r#"(/timeout/i OR "refused") AND NOT level == DEBUG"#);
        assert!(q.matches(b"[INFO] Timeout waiting"));
        assert!(q.matches(b"[WARN] connection refused"));
        assert!(!q.matches(b"[DEBUG] timeout"));
        assert!(!q.matches(b"[INFO] ok"));
    }

    #[test]
    fn level_missing() {
        assert!(!q("level >= INFO").matches(b"plain line"));
        assert!(q("level != INFO").matches(b"plain line"));
    }

    #[test]
    fn highlight_skips_negated() {
        assert_eq!(q("/a/ AND NOT /b/ AND (/c/ OR level == INFO)").highlight_regexes().len(), 2);
    }

    #[test]
    fn errors_point_at_problem() {
        let e = Query::compile("level >= LOUD").unwrap_err();
        assert!(e.msg.contains("level"), "{e}");
        assert_eq!(e.pos, 9);
        assert!(Query::compile("raw ~ /(/").is_err());
        assert!(Query::compile("level >= ERROR AND").is_err());
        let e = Query::compile_for("service == api", &[]).unwrap_err();
        assert!(e.msg.contains("unknown field 'service'"), "{e}");
        assert_eq!(e.pos, 0);
        assert!(Query::compile("apid ~ 5").unwrap_err().msg.contains("regex"));
        // A slash meant inside a regex (or `\/` lost to JSON) ended it.
        let e = Query::compile("raw ~ /api/(get|put)/").unwrap_err();
        assert!(e.msg.contains("write [/]"), "{e}");
        assert_eq!(e.pos, 11);
        assert!(Query::compile(r"raw ~ /api\/(get|put)/").is_ok());
        assert!(!Query::compile("level >= ERROR )").unwrap_err().msg.contains("slash"));
        // `outside` alone: a records field; on a file without it, unknown
        // where it is written.
        assert!(Query::compile("NOT outside AND level >= ERROR").is_ok());
        let e = Query::compile_for("level >= WARN AND NOT outside", &[]).unwrap_err();
        assert!(e.msg.contains("unknown field 'outside'"), "{e}");
        assert_eq!(e.pos, 22);
        let schema = [FieldDef::new("outside", FieldKind::U64, false)];
        assert!(Query::compile_for("outside == 1", &schema).is_ok(), "with an operator: a number");
    }

    #[test]
    fn numbers_with_a_fraction_bind() {
        let schema = [FieldDef::new("temp", FieldKind::F64, false)];
        for ok in ["temp > 20.5", "temp == 7", "temp != 0x10", "temp ~ /^2/"] {
            let q = Query::compile_for(ok, &schema).unwrap();
            assert_eq!(q.expr().field_names(), ["temp"], "{ok}");
        }
        let e = Query::compile_for("temp >= warm", &schema).unwrap_err();
        assert_eq!((e.pos, e.msg.as_str()), (8, "'temp' is a number but 'warm' isn't"));
    }

    #[test]
    fn bookmark_parses_alone_or_compared() {
        let cond = |s: &str| match q(s).expr().clone() {
            Expr::Cond(Cond::Bookmark(b)) => b.test,
            Expr::Not(x) => match *x {
                Expr::Cond(Cond::Bookmark(b)) => b.test,
                e => panic!("{s}: {e:?}"),
            },
            e => panic!("{s}: {e:?}"),
        };
        assert!(matches!(cond("bookmark"), FieldTest::Any));
        assert!(matches!(cond("Bookmark == B2"), FieldTest::Str(CmpOp::Eq, n) if n == b"B2"));
        assert!(matches!(cond("bookmark != \"my mark\""), FieldTest::Str(CmpOp::Ne, n) if n == b"my mark"));
        assert!(matches!(cond("bookmark ~ /fan/i"), FieldTest::Match(_)));
        assert!(matches!(cond("bookmark !~ \"fan\""), FieldTest::Match(_)));
        assert!(q("level >= ERROR OR bookmark").uses_bookmarks());
        assert!(!q("level >= ERROR").uses_bookmarks());
        // A field name for the binding: bookmark isn't one of the source's.
        assert!(Query::compile_for("bookmark AND apid == NAV", &[]).is_err());
        assert!(Query::compile_for("bookmark", &[]).is_ok());
    }

    #[test]
    fn nfd_own_fields_may_be_written_nfd_dot() {
        assert!(matches!(q("nfd.level >= ERROR").expr(), Expr::Cond(Cond::Level(CmpOp::Ge, Level::Error))));
        assert!(matches!(q("NFD.Raw ~ /x/").expr(), Expr::Cond(Cond::RawMatch(_))));
        assert!(matches!(q("nfd.bookmark").expr(), Expr::Cond(Cond::Bookmark(_))));
        let e = Query::compile("level >= WARN OR nfd.apid == NAV").unwrap_err();
        assert_eq!((e.pos, e.msg.as_str()), (17, "'nfd.apid' isn't one of NFD's own fields (raw, level, bookmark)"));
        // A source field with its source's prefix.
        let schema = [FieldDef::new("msg", FieldKind::Str, false)];
        assert!(Query::compile_for("json.msg == hi", &schema).is_ok());
        assert!(Query::compile_for("json.nope == hi", &schema).is_err());
    }

    #[test]
    fn bookmark_errors_point_at_problem() {
        let e = Query::compile("bookmark >= B1").unwrap_err();
        assert_eq!((e.pos, e.msg.as_str()), (9, "bookmark supports ==, != (its name) and ~, !~ (name or note)"));
        let e = Query::compile("bookmark ~ B1").unwrap_err();
        assert_eq!((e.pos, e.msg.as_str()), (11, "expected /regex/ or \"text\" but found 'B1'"));
        let e = Query::compile("bookmark == /x/").unwrap_err();
        assert_eq!(e.pos, 12);
        assert!(e.msg.starts_with("expected a bookmark name"), "{e}");
        let e = Query::compile("bookmark AND").unwrap_err();
        assert_eq!(e.pos, 12);
    }

    #[test]
    fn field_binding_errors_point_at_problem() {
        use crate::input::mem::SCHEMA;
        let bind = |s: &str| Query::compile_for(s, SCHEMA);
        assert!(bind("Apid == NAV AND mcnt >= 0x2a").is_ok());

        let e = bind("level >= INFO AND ctid == X").unwrap_err();
        assert_eq!((e.pos, e.msg.as_str()), (18, "unknown field 'ctid' (this source has: raw, level, apid, mcnt)"));
        let e = bind("apid >= NAV").unwrap_err();
        assert_eq!(e.pos, 5);
        assert!(e.msg.contains("is text"), "{e}");
        let e = bind("mcnt == ten").unwrap_err();
        assert_eq!(e.pos, 8);
        assert!(e.msg.contains("'ten' isn't"), "{e}");
        // A numeric field matches a regex on its decimal text.
        let q = bind("mcnt ~ /^4[0-9]$/").unwrap();
        let src = crate::input::mem::MemSource::new(vec![
            crate::input::mem::Row { text: "a", apid: None, mcnt: Some(42), level: None },
            crate::input::mem::Row { text: "b", apid: None, mcnt: Some(142), level: None },
            crate::input::mem::Row { text: "c", apid: None, mcnt: None, level: None },
        ]);
        let hits: Vec<bool> = (0..3).map(|l| q.matches_event(&mut Event::from_source(&src, l))).collect();
        assert_eq!(hits, [true, false, false]);
        // A name split by a clash of kinds (review 2026-11-09, R9).
        let split = [
            FieldDef::new("proto", FieldKind::Name, false),
            FieldDef::new("dlt.type", FieldKind::Str, false),
            FieldDef::new("sens.type", FieldKind::U64, false),
        ];
        let e = Query::compile_for("proto == SENS AND type > 3", &split).unwrap_err();
        assert_eq!(
            (e.pos, e.msg.as_str()),
            (18, "'type' is 2 fields here, of different kinds: write dlt.type or sens.type")
        );
        assert!(Query::compile_for("sens.type > 3 OR dlt.type == log", &split).is_ok());
        let e = Query::compile("apid == (").unwrap_err();
        assert_eq!(e.pos, 8);
        let e = Query::compile("apid ~ NAV").unwrap_err();
        assert_eq!(e.pos, 7);
    }

    #[test]
    fn unbound_fields_never_match() {
        // Without binding (bare lines have no fields) only != holds.
        assert!(!q("apid == NAV").matches(b"NAV"));
        assert!(!q("apid != NAV").matches(b"NAV"));
        assert!(Query::compile_for("apid != NAV", crate::input::mem::SCHEMA).unwrap().matches(b"NAV"));
    }

    #[test]
    fn field_names_in_order_without_repeats() {
        let e = parse("APID == NAV AND (level >= WARN OR NOT ctid ~ /x/) AND raw ~ /y/ AND apid != X").unwrap();
        assert_eq!(e.field_names(), ["apid", "ctid"]);
        assert!(parse("level >= ERROR AND /x/").unwrap().field_names().is_empty());
    }

    #[test]
    fn costly_fields_run_last() {
        let schema = [FieldDef::new("payload", FieldKind::Str, true), FieldDef::new("apid", FieldKind::Str, false)];
        let q = Query::compile_for(r#"payload ~ "a.b" AND apid == NAV AND /x/"#, &schema).unwrap();
        let Expr::And(xs) = q.expr() else { panic!("{:?}", q.expr()) };
        assert!(matches!(&xs[0], Expr::Cond(Cond::Field(f)) if f.name == "apid"));
        // A string after ~ is a literal substring, as for raw.
        assert!(matches!(&xs[1], Expr::Cond(Cond::Field(f)) if f.costly
            && matches!(&f.test, FieldTest::Match(re) if re.as_str() == r"a\.b")));
    }

    fn tab_signals() -> Signals {
        let mut s = Signals::default();
        s.set(SignalDef::parse_spec(r"speed=/speed=(?<speed>\d+)/").unwrap());
        s.set(SignalDef::parse_spec(r"gear:enum=/gear=(?<gear>\w)/").unwrap());
        s
    }

    #[test]
    fn signals_are_apart_from_fields() {
        let sig = tab_signals();
        let q = Query::compile_in("@Speed > 50 AND apid == NAV", crate::input::mem::SCHEMA, &sig).unwrap();
        assert_eq!(q.signal_names(), ["speed"]);
        assert_eq!(q.expr().field_names(), ["apid"]);
        // A field named like a signal is still a field.
        let e = Query::compile_in("speed > 50", crate::input::mem::SCHEMA, &sig).unwrap_err();
        assert!(e.msg.contains("unknown field 'speed'"), "{e}");
        let q = Query::compile_in("@speed >= 1.5e1 AND @gear != D", &[], &sig).unwrap();
        assert!(q.matches(b"speed=20 gear=N"));
        assert!(!q.matches(b"speed=20 gear=D"));
        assert!(!q.matches(b"speed=12 gear=N"));
    }

    #[test]
    fn signal_errors_point_at_problem() {
        let sig = tab_signals();
        let c = |s: &str| Query::compile_in(s, &[], &sig).unwrap_err();
        let e = c("level >= INFO AND @rpm > 1");
        assert_eq!((e.pos, e.msg.as_str()), (18, "unknown signal '@rpm' (defined: @speed, @gear)"));
        let e = Query::compile_for("@rpm > 1", &[]).unwrap_err();
        assert_eq!((e.pos, e.msg.as_str()), (0, "unknown signal '@rpm' (no signals are defined)"));
        let e = c("@gear > D");
        assert_eq!(e.pos, 6);
        assert!(e.msg.contains("is an enum"), "{e}");
        let e = c("@speed ~ /1/");
        assert_eq!(e.pos, 7);
        assert!(e.msg.contains("is a number"), "{e}");
        let e = c("@speed == ten");
        assert_eq!(e.pos, 10);
        assert!(e.msg.contains("'ten' isn't"), "{e}");
        // Parse errors.
        let e = Query::compile("@ > 1").unwrap_err();
        assert_eq!((e.pos, e.msg.as_str()), (1, "expected a signal name after '@'"));
        let e = Query::compile("/x/ AND @speed").unwrap_err();
        assert_eq!(e.pos, 14);
        assert!(e.msg.contains("expected an operator after '@speed'"), "{e}");
        let e = Query::compile("@speed > (").unwrap_err();
        assert_eq!(e.pos, 9);
        let e = Query::compile("@gear ~ D").unwrap_err();
        assert_eq!(e.pos, 8);
        // Views.
        let e = Query::compile("@gear.now == D").unwrap_err();
        assert_eq!(
            (e.pos, e.msg.as_str()),
            (6, "unknown signal view '.now' (state, event, changed, elapsed, remaining)")
        );
        let e = Query::compile("@gear AND /x/").unwrap_err();
        assert_eq!(e.pos, 6);
        assert!(e.msg.contains("or @gear.event"), "{e}");
        let e = Query::compile("@gear.state").unwrap_err();
        assert_eq!(e.pos, 11);
        assert!(Query::compile("@gear.event AND NOT @gear.changed AND @gear.Changed == D").is_ok());
        // .elapsed and .remaining: durations, whatever the signal's kind.
        let ok = "@gear.elapsed > 12.5s AND @speed.remaining <= 500ms AND @gear.elapsed < 2m AND @gear.elapsed >= 3";
        assert!(Query::compile_in(ok, &[], &sig).is_ok());
        let e = c("@gear.elapsed > warm");
        assert_eq!((e.pos, e.msg.as_str()), (16, "'@gear.elapsed' is a duration but 'warm' isn't (500ms, 12s, 2m)"));
        let e = c("@gear.remaining ~ /x/");
        assert_eq!((e.pos, e.msg.as_str()), (16, "'@gear.remaining' is a duration: use ==, !=, >=, <=, >, <"));
        let e = c("/x/ AND @gear.elapsed");
        assert_eq!((e.pos, e.msg.as_str()), (21, "'@gear.elapsed' needs a comparison (@gear.elapsed > 10s)"));
    }

    #[test]
    fn time_signal_errors() {
        let mut sig = Signals::default();
        sig.set(SignalDef::parse_spec(r"t:time=/^(?<t>\S+)/").unwrap());
        let c = |s: &str| Query::compile_in(s, &[], &sig);
        assert!(c(r#"@t >= "2026-10-17 10:00:01.5" AND @t < "10:30:00""#).is_ok());
        let e = c("@t > soon").unwrap_err();
        assert_eq!(e.pos, 5);
        assert!(e.msg.contains("is a time but 'soon' isn't"), "{e}");
        let e = c("@t ~ /10/").unwrap_err();
        assert_eq!(e.pos, 3);
        assert!(e.msg.contains("is a time"), "{e}");
        assert!(c("@t > 1729771200").is_ok(), "seconds since the epoch");
        // On a bare line a time of day is itself.
        assert!(c(r#"@t >= "10:00:00""#).unwrap().matches(b"10:00:01 x"));
    }

    #[test]
    fn views_on_a_bare_line() {
        // Without a source a line's own value is its event and its state.
        let q = Query::compile_in("@gear.event AND @gear.changed AND @gear == N", &[], &tab_signals()).unwrap();
        assert!(q.matches(b"gear=N"));
        assert!(!q.matches(b"gear=D"));
        assert!(!q.matches(b"no gear"));
    }
}
